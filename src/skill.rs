
use serde_json::{json, Value};

use crate::event::{BackpackCard, BackpackSkill, Member, Party};
use crate::scenario_runtime::read_owned_skill;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MemberStatus {
    pub(crate) level: u8,
    pub(crate) vanished: bool,
    pub(crate) vanish_pending: bool,
    hp: u32,
    max_hp: u32,
    poison: u8,
    paralysis: u8,
    mentality: Option<(Mentality, u16)>,
    conditions: [u16; 4],
    enhancements: [(i32, u16); 4],
}

#[derive(Clone, Copy)]
pub(crate) enum LifeStatus {
    Active,
    Inactive,
    Alive,
    Dead,
    Fine,
    Injured,
    HeavyInjured,
    InjuredAll,
    Unconscious,
    Poisoned,
    Paralyzed,
    Petrified,
    Normal,
    Mentality(Mentality),
    Timed(TimedCondition),
    Enhanced(Enhancement, bool),
}

impl LifeStatus {
    pub(crate) fn read(status: u8) -> Result<LifeStatus, String> {
        Ok(match status {
            0 => LifeStatus::Active,
            1 => LifeStatus::Inactive,
            2 => LifeStatus::Alive,
            3 => LifeStatus::Dead,
            4 => LifeStatus::Fine,
            5 => LifeStatus::Injured,
            6 => LifeStatus::HeavyInjured,
            7 => LifeStatus::Unconscious,
            8 => LifeStatus::Poisoned,
            9 => LifeStatus::Mentality(Mentality::Sleep),
            10 => LifeStatus::Timed(TimedCondition::Bind),
            11 => LifeStatus::Paralyzed,
            12 => LifeStatus::Mentality(Mentality::Confuse),
            13 => LifeStatus::Mentality(Mentality::Overheat),
            14 => LifeStatus::Mentality(Mentality::Brave),
            15 => LifeStatus::Mentality(Mentality::Panic),
            16 => LifeStatus::Timed(TimedCondition::Silence),
            17 => LifeStatus::Timed(TimedCondition::FaceUp),
            18 => LifeStatus::Timed(TimedCondition::AntiMagic),
            19..=26 => {
                LifeStatus::Enhanced(Enhancement::ALL[(status as usize - 19) % 4], status < 23)
            }
            _ => return Err(format!("unsupported branch status {status}")),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Enhancement {
    Action,
    Avoidance,
    Resistance,
    Defense,
}

impl Enhancement {
    pub(crate) const ALL: [Self; 4] = [
        Self::Action,
        Self::Avoidance,
        Self::Resistance,
        Self::Defense,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Mentality {
    Sleep,
    Confuse,
    Overheat,
    Brave,
    Panic,
}

impl Mentality {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Sleep => "sleep",
            Self::Confuse => "confuse",
            Self::Overheat => "overheat",
            Self::Brave => "brave",
            Self::Panic => "panic",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TimedCondition {
    Bind,
    Silence,
    FaceUp,
    AntiMagic,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PocketAction {
    Equip,
    Unequip,
    Use,
}

impl MemberStatus {
    pub(crate) fn matches_classic_life_status(
        &self,
        condition: LifeStatus,
        reversed: bool,
    ) -> bool {
        match condition {
            LifeStatus::Active | LifeStatus::Alive if reversed => false,
            LifeStatus::Inactive | LifeStatus::Dead if reversed => !self.vanished,
            _ => self.matches_life_status(condition),
        }
    }

    pub(crate) fn matches_life_status(&self, condition: LifeStatus) -> bool {
        if self.vanished {
            return false;
        }
        let alive = self.hp > 0 && self.paralysis == 0;
        let active = alive
            && !self.has_mentality(Mentality::Sleep)
            && self.condition_turns(TimedCondition::Bind) == 0;
        match condition {
            LifeStatus::Active => active,
            LifeStatus::Inactive => !active,
            LifeStatus::Alive => alive,
            LifeStatus::Dead => !alive,
            LifeStatus::Unconscious => self.hp == 0,
            LifeStatus::Fine => self.hp > 0 && self.hp == self.max_hp,
            LifeStatus::Injured => self.hp > self.max_hp / 5 && self.hp < self.max_hp,
            LifeStatus::HeavyInjured => self.hp > 0 && self.hp <= self.max_hp / 5,
            LifeStatus::InjuredAll => self.hp < self.max_hp,
            LifeStatus::Poisoned => self.poison > 0,
            LifeStatus::Paralyzed => self.paralysis > 0,
            LifeStatus::Petrified => self.paralysis > 20,
            LifeStatus::Normal => self.mentality.is_none(),
            LifeStatus::Mentality(mentality) => self.has_mentality(mentality),
            LifeStatus::Timed(condition) => self.condition_turns(condition) > 0,
            LifeStatus::Enhanced(kind, positive) => {
                let value = self.enhancement(kind);
                if positive {
                    value > 0
                } else {
                    value < 0
                }
            }
        }
    }

    pub(crate) fn vanish(&mut self, pending: bool) {
        self.vanished = true;
        self.vanish_pending = pending;
    }

    pub(crate) fn cancel_pending_vanish(&mut self) {
        if std::mem::take(&mut self.vanish_pending) {
            self.vanished = false;
        }
    }

    pub(crate) fn new(level: u8) -> Self {
        Self::with_max_hp(level, 7 * (u32::from(level) + 1) + 3)
    }

    fn with_max_hp(level: u8, max_hp: u32) -> Self {
        Self {
            level,
            vanished: false,
            vanish_pending: false,
            hp: max_hp,
            max_hp,
            poison: 0,
            paralysis: 0,
            mentality: None,
            conditions: [0; 4],
            enhancements: [(0, 0); 4],
        }
    }

    pub(crate) fn for_cast(level: u8, hp: u32, max_hp: u32, poison: u32) -> Self {
        Self {
            level,
            hp: hp.min(max_hp),
            max_hp,
            poison: poison.min(40) as u8,
            ..Self::new(level)
        }
    }

    pub(crate) fn for_member(member: &mut Member) -> Result<Self, String> {
        let status = if let Some(aptitudes) = &member.aptitudes {
            let max_hp = aptitudes.max_life(member.level)?;
            Self::with_max_hp(member.level, max_hp)
        } else {
            Self::new(member.level)
        };
        status.restore_skill_uses(member)?;
        Ok(status)
    }

    fn equip(&self, party: &mut Party, slot: usize, index: usize, camp_transfer: bool) -> Result<(), String> {
        let Some(BackpackCard::NextSkill(card)) = party.backpack.get(index) else {
            return Err("no NEXT skill at that backpack index".into());
        };
        let skill = read_owned_skill(card)?;
        if !skill.backpack_compatible { return Err("習得した技能は荷物袋に移せません。".into()); }
        let member = &mut party.members.as_mut().ok_or("no registered party")?[slot];
        if member.equipped_card_count() >= member.pocket_capacity() {
            return Err("the member's skill pocket is full".into());
        }
        let limit = skill_use_limit(self.level, skill.level);
        let mut card = card.clone();
        let uses = match card.return_uses {
            Some((owner, uses)) if owner == slot => { card.return_uses = None; uses },
            _ => card.remaining_uses.unwrap_or(if camp_transfer { 0 } else { limit }),
        };
        card.learned = false;
        card.remaining_uses = Some(uses.min(limit));
        member.skills.push(card);
        party.backpack.remove(index);
        Ok(())
    }

    pub(crate) fn apply_skill_action(
        &mut self,
        party: &mut Party,
        slot: usize,
        index: usize,
        action: PocketAction,
        remember_move: bool,
        camp_transfer: bool,
    ) -> Result<Option<u32>, String> {
        if action == PocketAction::Equip {
            self.equip(party, slot, index, camp_transfer)?;
            return Ok(None);
        }
        let skills = &mut party
            .members
            .as_mut()
            .map(|members| &mut members[slot])
            .ok_or("no equipped skill at that index")?
            .skills;
        let card = skills
            .get_mut(index)
            .ok_or("no equipped skill at that index")?;
        if action == PocketAction::Unequip {
            if !read_owned_skill(card)?.backpack_compatible {
                return Err("習得した技能は荷物袋に移せません。".into());
            }
            let mut card = skills.remove(index);
            card.learned = false;
            if remember_move {
                if let Some(uses) = card.remaining_uses.filter(|uses| *uses > 0) {
                    card.return_uses.get_or_insert((slot, uses));
                }
            }
            card.remaining_uses = Some(0);
            party.backpack.push(BackpackCard::NextSkill(card));
            return Ok(None);
        }
        self.use_skill(card).map(Some)
    }

    fn use_skill(&mut self, card: &mut BackpackSkill) -> Result<u32, String> {
        let remaining = card.remaining_uses.expect("equipped skill has uses");
        if remaining == 0 {
            return Err("the skill has no uses left".into());
        }
        if !self.matches_life_status(LifeStatus::Active) {
            return Err("member cannot act".into());
        }
        let skill = read_owned_skill(card)?;
        let magnitude = skill.self_heal.ok_or("unsupported NEXT skill effect")?;
        let healed = self.heal(magnitude);
        card.remaining_uses = Some(remaining - 1);
        Ok(healed)
    }

    pub(crate) fn damage(&mut self, amount: u32) {
        self.lose_hp(roll_amount(amount, self.hp, &crate::debug_rng::Dice::new()));
    }

    pub(crate) fn damage_with_defense(&mut self, base: u32, defense: f64, resisted: bool) -> u32 {
        let cap = self.hp.saturating_mul(100);
        let rolled = roll_amount(base, cap, &crate::debug_rng::Dice::new());
        self.damage_fixed_with_defense(rolled, defense, resisted)
    }

    pub(crate) fn damage_fixed_with_defense(
        &mut self,
        rolled: u32,
        defense: f64,
        resisted: bool,
    ) -> u32 {
        let rolled = u64::from(rolled);
        let rolled = if resisted { rolled.div_ceil(2) } else { rolled };
        let damage = if defense >= 10.0 {
            0
        } else if defense <= -10.0 {
            rolled * 4
        } else {
            (rolled * (100.0 - defense * 10.0) as u64 / 100).max(1)
        };
        let damage = damage.min(u64::from(self.hp)) as u32;
        self.lose_hp(damage);
        if self.has_mentality(Mentality::Sleep) {
            self.mentality = None;
        }
        damage
    }

    fn lose_hp(&mut self, damage: u32) {
        self.hp -= damage;
        if self.hp == 0 {
            self.mentality = None;
            self.conditions.fill(0);
            self.enhancements.fill((0, 0));
        }
    }

    pub(crate) fn set_enhancement(&mut self, kind: Enhancement, value: i32, turns: u32) {
        let turns = if value == 0 || self.hp == 0 {
            0
        } else {
            turns.min(999) as u16
        };
        let value = if turns == 0 { 0 } else { value.clamp(-10, 10) };
        let current = &mut self.enhancements[kind as usize];
        if current.0 != value || current.1 < turns {
            *current = (value, turns);
        }
    }

    pub(crate) fn enhancement(&self, kind: Enhancement) -> i32 {
        self.enhancements[kind as usize].0
    }

    pub(crate) fn change_poison(&mut self, delta: i32) {
        self.poison = (i32::from(self.poison) + delta).clamp(0, 40) as u8;
    }

    pub(crate) fn change_paralysis(&mut self, delta: i32) {
        self.paralysis = (i32::from(self.paralysis) + delta).clamp(0, 40) as u8;
        if self.paralysis > 0 {
            self.mentality = None;
        }
    }

    fn has_mentality(&self, mentality: Mentality) -> bool {
        self.mentality
            .is_some_and(|(current, _)| current == mentality)
    }

    pub(crate) fn set_mentality(&mut self, mentality: Option<Mentality>, turns: u16) {
        self.mentality = mentality
            .filter(|_| turns > 0 && self.matches_life_status(LifeStatus::Alive))
            .map(|new| {
                let previous = self.mentality.filter(|(current, _)| *current == new);
                (
                    new,
                    previous.map_or(turns, |(_, remaining)| remaining.max(turns)),
                )
            });
    }

    pub(crate) fn set_condition(&mut self, condition: TimedCondition, turns: u16) {
        let remaining = &mut self.conditions[condition as usize];
        *remaining = if turns == 0 || self.hp == 0 {
            0
        } else {
            (*remaining).max(turns)
        };
    }

    pub(crate) fn elapse_turn(&mut self, recovery_aptitude: i32) {
        for remaining in &mut self.conditions {
            *remaining = remaining.saturating_sub(1);
        }
        self.mentality = self
            .mentality
            .and_then(|(kind, turns)| (turns > 1).then_some((kind, turns - 1)));
        for (value, turns) in &mut self.enhancements {
            *turns = turns.saturating_sub(1);
            if *turns == 0 {
                *value = 0;
            }
        }
        if self.hp == 0 || (self.poison == 0 && !(1..=20).contains(&self.paralysis)) {
            return;
        }
        let dice = crate::debug_rng::Dice::new();
        let roll_2d6 = |index: u8| {
            2 + (dice.hash_one(index * 2) % 6 + dice.hash_one(index * 2 + 1) % 6) as u32
        };
        let level = i32::from(self.level);
        let bonus = half_aptitude(recovery_aptitude);
        let recovers = |value, offset| {
            let recovery = bonus + level + roll_2d6(offset) as i32;
            let difficulty = i32::from(value) + roll_2d6(offset + 1) as i32;
            let automatic = roll_2d6(offset + 2);
            automatic == 12 || (automatic != 2 && recovery >= difficulty)
        };
        if self.poison > 0 && recovers(self.poison, 0) {
            self.poison -= 1;
        }
        if self.poison > 0 {
            self.damage(u32::from(self.poison));
        }
        if self.hp > 0 && (1..=20).contains(&self.paralysis) && recovers(self.paralysis, 3) {
            self.paralysis -= 1;
        }
    }

    pub(crate) fn heal(&mut self, amount: u32) -> u32 {
        let healed = roll_amount(amount, self.max_hp - self.hp, &crate::debug_rng::Dice::new());
        self.hp += healed;
        healed
    }

    pub(crate) fn heal_fixed(&mut self, amount: u32) -> u32 {
        let recovered = amount.min(self.max_hp - self.hp);
        self.hp += recovered;
        recovered
    }

    pub(crate) fn hp(&self) -> u32 {
        self.hp
    }

    pub(crate) fn max_hp(&self) -> u32 {
        self.max_hp
    }

    pub(crate) fn full_heal(&mut self) {
        self.hp = self.max_hp;
    }

    pub(crate) fn condition_turns(&self, condition: TimedCondition) -> u16 {
        self.conditions[condition as usize]
    }

    pub(crate) fn wsn_status_value(&self, state: u8, rounds: bool) -> i64 {
        match LifeStatus::read(state) {
            Ok(LifeStatus::Poisoned) => self.poison.into(),
            Ok(LifeStatus::Paralyzed) => self.paralysis.into(),
            Ok(LifeStatus::Mentality(mentality)) => self
                .mentality
                .filter(|(current, _)| *current == mentality)
                .map_or(0, |(_, turns)| turns.into()),
            Ok(LifeStatus::Timed(condition)) => self.condition_turns(condition).into(),
            Ok(LifeStatus::Enhanced(kind, true)) => {
                let (value, duration) = self.enhancements[kind as usize];
                if rounds {
                    duration.into()
                } else {
                    value.into()
                }
            }
            _ => 0,
        }
    }

    // Reboot shows status icons even when the enemy's life and durations are hidden.
    pub(crate) fn write_status_icons(&self, view: &mut Value) {
        let mut icons = Vec::new();
        if self.matches_life_status(LifeStatus::Petrified) {
            icons.push("petrified");
        } else if self.matches_life_status(LifeStatus::Paralyzed) {
            icons.push("paralysis");
        }
        if let Some((kind, _)) = self.mentality {
            icons.push(kind.key());
        }
        if self.matches_life_status(LifeStatus::Poisoned) {
            icons.push("poison");
        }
        for (condition, key) in [
            (TimedCondition::Bind, "bind"),
            (TimedCondition::Silence, "silence"),
            (TimedCondition::FaceUp, "face_up"),
            (TimedCondition::AntiMagic, "antimagic"),
        ] {
            if self.condition_turns(condition) > 0 {
                icons.push(key);
            }
        }
        for (kind, up, down) in [
            (Enhancement::Action, "action_up", "action_down"),
            (Enhancement::Avoidance, "avoidance_up", "avoidance_down"),
            (Enhancement::Resistance, "resistance_up", "resistance_down"),
            (Enhancement::Defense, "defense_up", "defense_down"),
        ] {
            match self.enhancement(kind) {
                0 => (),
                1.. => icons.push(up),
                _ => icons.push(down),
            }
        }
        if !icons.is_empty() {
            view["status_effects"] = json!(icons);
        }
    }

    // Presentation-only field status, independent of whether a battle or
    // input selection is active. Keep the standard gauge quantized.
    pub(crate) fn card_status(&self, reversed: bool) -> Value {
        if self.vanished {
            return json!({"vanished": true});
        }
        if reversed {
            return json!({"reversed": true});
        }
        let maximum = u64::from(self.max_hp);
        let hp = u64::from(self.hp.min(self.max_hp));
        let segments = if maximum == 0 { 0 } else { (hp * 5).div_ceil(maximum) };
        let injury = if self.matches_life_status(LifeStatus::Unconscious) {
            "unconscious"
        } else if self.matches_life_status(LifeStatus::HeavyInjured) {
            "heavy"
        } else if self.matches_life_status(LifeStatus::Injured) {
            "injured"
        } else {
            "healthy"
        };
        let mut view = json!({"hp_segments": segments, "injury": injury, "status_effects": []});
        self.write_status_icons(&mut view);
        if crate::numeric_display() {
            view["hp"] = json!(self.hp);
            view["max_hp"] = json!(self.max_hp);
        }
        view
    }

    pub(crate) fn write_life_view(&self, view: &mut Value) {
        view["level"] = json!(self.level);
        view["hp"] = json!(self.hp);
        view["max_hp"] = json!(self.max_hp);
        if self.paralysis > 0 {
            view["paralysis"] = json!(self.paralysis);
        }
        if let Some((kind, turns)) = self.mentality {
            view["mentality"] = json!(kind.key());
            view["mentality_turns"] = json!(turns);
        }
        for (condition, key) in [
            (TimedCondition::Bind, "bind_turns"),
            (TimedCondition::Silence, "silence_turns"),
            (TimedCondition::FaceUp, "face_up_turns"),
            (TimedCondition::AntiMagic, "antimagic_turns"),
        ] {
            let turns = self.condition_turns(condition);
            if turns > 0 {
                view[key] = json!(turns);
            }
        }
    }

    pub(crate) fn numeric_view(&self) -> Value {
        let enhancements = ["action", "avoidance", "resistance", "defense"]
            .into_iter()
            .zip(self.enhancements)
            .map(|(key, (value, turns))| (key.to_owned(), json!({"value": value, "turns": turns})))
            .collect::<serde_json::Map<_, _>>();
        json!({
            "hp": self.hp, "max_hp": self.max_hp, "poison": self.poison,
            "paralysis": self.paralysis, "mentality": self.mentality.map(|(kind, _)| kind.key()),
            "mentality_turns": self.mentality.map_or(0, |(_, turns)| turns),
            "bind_turns": self.condition_turns(TimedCondition::Bind),
            "silence_turns": self.condition_turns(TimedCondition::Silence),
            "face_up_turns": self.condition_turns(TimedCondition::FaceUp),
            "antimagic_turns": self.condition_turns(TimedCondition::AntiMagic),
            "enhancements": enhancements,
        })
    }

    pub(crate) fn public_conditions(&self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        for (condition, label) in [
            (LifeStatus::Unconscious, "unconscious"),
            (LifeStatus::HeavyInjured, "heavy_injured"),
            (LifeStatus::Injured, "injured"),
        ] {
            if self.matches_life_status(condition) {
                labels.push(label);
                break;
            }
        }
        for (condition, label) in [
            (LifeStatus::Petrified, "petrified"),
            (LifeStatus::Paralyzed, "paralyzed"),
            (LifeStatus::Poisoned, "poisoned"),
            (LifeStatus::Timed(TimedCondition::Bind), "bind"),
            (LifeStatus::Timed(TimedCondition::Silence), "silence"),
            (LifeStatus::Timed(TimedCondition::FaceUp), "face_up"),
            (LifeStatus::Timed(TimedCondition::AntiMagic), "antimagic"),
        ] {
            if self.matches_life_status(condition) {
                labels.push(label);
            }
        }
        if let Some((kind, _)) = self.mentality {
            labels.push(match kind {
                Mentality::Sleep => "sleep",
                Mentality::Confuse => "confuse",
                Mentality::Overheat => "overheat",
                Mentality::Brave => "brave",
                Mentality::Panic => "panic",
            });
        }
        labels
    }

    pub(crate) fn restore_skill_uses(&self, member: &mut Member) -> Result<(), String> {
        for card in &mut member.skills {
            let skill = read_owned_skill(card)?;
            card.remaining_uses = Some(skill_use_limit(self.level, skill.level));
        }
        Ok(())
    }

    pub(crate) fn view(&self, member: Option<&Member>, fallback_name: Option<&str>) -> Value {
        if self.vanished {
            return json!({"vanished": true, "active": false, "skills": []});
        }
        let name = member.map_or(fallback_name, |member| member.name.as_deref());
        let skills: Vec<_> = member
            .into_iter()
            .flat_map(|member| &member.skills)
            .map(|card| json!({"name": card.name, "remaining_uses": card.remaining_uses}))
            .collect();
        let mut view = json!({
            "name": name,
            "skills": skills,
            "active": self.matches_life_status(LifeStatus::Active),
        });
        self.write_status_icons(&mut view);
        self.write_life_view(&mut view);
        view
    }
}

impl Party {
    fn movable_skills(&mut self) -> impl Iterator<Item = &mut BackpackSkill> {
        self.members
            .iter_mut()
            .flatten()
            .flat_map(|member| &mut member.skills)
            .chain(self.backpack.iter_mut().filter_map(|card| match card {
                BackpackCard::NextSkill(skill) => Some(skill),
                _ => None,
            }))
    }

    pub(crate) fn finish_skill_moves(&mut self) {
        for card in self.movable_skills() {
            card.return_uses = None;
        }
    }
}

pub(crate) fn skill_use_limit(member_level: u8, skill_level: i32) -> u8 {
    // CardWirthPy-Reboot's classic-compatible level table.
    match i32::from(member_level).saturating_sub(skill_level) {
        ..=-3 => 1,
        -2 => 2,
        -1 => 3,
        0 => 5,
        1 => 7,
        2 => 8,
        _ => 9,
    }
}

pub(crate) fn half_aptitude(value: i32) -> i32 {
    (value + if value < 0 { 2 } else { 1 }).div_euclid(2)
}

fn roll_amount(base: u32, cap: u32, dice: &crate::debug_rng::Dice) -> u32 {
    // Normal magnitude rolls one d10 per five points, then a die for the remainder.
    let mut total = 0;
    for roll in 0..(base / 5) {
        if total >= cap {
            return cap;
        }
        total = total.saturating_add((dice.hash_one(roll) % 10) as u32 + 1);
    }
    let sides = (base % 5) * 2;
    if sides > 0 && total < cap {
        total = total.saturating_add((dice.hash_one(base / 5) % u64::from(sides)) as u32 + 1);
    }
    total.max(1).min(cap)
}

#[cfg(test)]
mod status_icon_tests {
    use super::*;

    #[test]
    fn field_gauge_uses_five_pips_and_omits_reversed_or_vanished_details() {
        for (hp, max, pips, injury) in [
            (0, 24, 0, "unconscious"), (1, 24, 1, "heavy"),
            (5, 24, 2, "injured"), (23, 24, 5, "injured"),
            (24, 24, 5, "healthy"),
            (u32::MAX, u32::MAX, 5, "healthy"),
        ] {
            let mut status = MemberStatus::for_cast(1, hp, max, 5);
            assert_eq!(status.card_status(false), json!({
                "hp_segments":pips, "injury":injury, "status_effects":["poison"]
            }));
            assert_eq!(status.card_status(true), json!({"reversed":true}));
            status.vanished = true;
            assert_eq!(status.card_status(false), json!({"vanished":true}));
        }
    }

    #[test]
    fn public_effects_do_not_expose_magnitudes_or_expired_bonuses() {
        let mut status = MemberStatus::new(1);
        status.set_condition(TimedCondition::Bind, 1);
        status.set_enhancement(Enhancement::Defense, -7, 1);
        status.set_enhancement(Enhancement::Action, 3, 1);
        let mut hidden = json!({});
        status.write_status_icons(&mut hidden);
        assert_eq!(
            hidden,
            json!({"status_effects":["bind","action_up","defense_down"]})
        );
        status.elapse_turn(0);
        assert!(status.view(None, None).get("status_effects").is_none());
    }

    #[test]
    fn paralysis_replaces_sleep_and_poison_survives_unconsciousness() {
        let mut status = MemberStatus::for_cast(1, 10, 10, 5);
        status.set_mentality(Some(Mentality::Sleep), 8);
        assert_eq!(
            status.view(None, None)["status_effects"],
            json!(["sleep", "poison"])
        );
        status.change_paralysis(20);
        assert_eq!(
            status.view(None, None)["status_effects"],
            json!(["paralysis", "poison"])
        );
        status.change_paralysis(1);
        assert_eq!(
            status.view(None, None)["status_effects"],
            json!(["petrified", "poison"])
        );
        status.change_paralysis(-21);
        status.lose_hp(10);
        assert_eq!(status.hp, 0);
        assert_eq!(status.view(None, None)["status_effects"], json!(["poison"]));
    }
}
