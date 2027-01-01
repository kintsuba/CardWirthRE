use super::event_cards::{PocketKind, PocketRemoval};
use super::*;

#[path = "auto_selection.rs"]
mod auto_selection;
use auto_selection::{PriorityEntry, SelectionPlans};

#[derive(Clone, Copy)]
pub(super) struct BattleProfile {
    dexterity: i32,
    agility: i32,
    strength: i32,
    mind: i32,
    intelligence: i32,
    vitality: i32,
    aggressive: i32,
    cheerful: i32,
    brave: i32,
    cautious: i32,
    trickish: i32,
    avoidance: i32,
    resistance: i32,
    defense: i32,
    traits: u8,
    elemental_weaknesses: u8,
}

impl Default for BattleProfile {
    fn default() -> Self {
        Self {
            dexterity: 6,
            agility: 6,
            strength: 6,
            mind: 6,
            intelligence: 6,
            vitality: 6,
            aggressive: 0,
            cheerful: 0,
            brave: 0,
            cautious: 0,
            trickish: 0,
            avoidance: 0,
            resistance: 0,
            defense: 0,
            traits: 0,
            elemental_weaknesses: 0,
        }
    }
}

impl BattleProfile {
    pub(super) fn read(input: &mut &[u8], traits: [u8; 2]) -> Result<Self, String> {
        Self::read_numbers(input, traits, signed_number, number)
    }

    pub(super) fn read_numbers(
        input: &mut &[u8],
        traits: [u8; 2],
        signed: fn(&mut &[u8], &str) -> Result<i32, String>,
        unsigned: fn(&mut &[u8], &str) -> Result<u32, String>,
    ) -> Result<Self, String> {
        let avoidance = signed(input, "cast avoidance")?.clamp(-10, 10);
        let resistance = signed(input, "cast resistance")?.clamp(-10, 10);
        let defense = signed(input, "cast defense")?.clamp(-10, 10);
        let mut physical = [0; 6];
        for value in &mut physical {
            *value = unsigned(input, "cast physical aptitude")?.min(65536) as i32;
        }
        let mut mental = [0; 5];
        for value in &mut mental {
            *value = signed(input, "cast mental aptitude")?.clamp(-65536, 65536);
        }
        Ok(Self {
            dexterity: physical[0],
            agility: physical[1],
            strength: physical[3],
            mind: physical[5],
            intelligence: physical[2],
            vitality: physical[4],
            aggressive: mental[0],
            cheerful: mental[1],
            brave: mental[2],
            cautious: mental[3],
            trickish: mental[4],
            avoidance,
            resistance,
            defense,
            traits: traits[0],
            elemental_weaknesses: traits[1],
        })
    }

    pub(super) fn from_wsn(props: roxmltree::Node<'_, '_>) -> Result<Self, String> {
        use crate::wsn::{bool_value, child, number};

        let ability = child(props, "Ability");
        let value = |group, key, default, min, max| {
            ability
                .and_then(|node| child(node, group))
                .and_then(|node| node.attribute(key))
                .map_or(Ok(default), |value| number(value, key))
                .map(|value| value.clamp(min, max))
        };
        let physical = |key| value("Physical", key, 6, 0, 65536);
        let mental = |key| value("Mental", key, 0, -65536, 65536);
        let bonus = |key| value("Enhance", key, 0, -10, 10);
        let feature = child(props, "Feature");
        let bit = |group, name| {
            feature
                .and_then(|node| child(node, group))
                .and_then(|node| node.attribute(name))
                .map_or(Ok(false), |value| bool_value(value, name))
                .map(u8::from)
        };
        let traits = [
            ("NoEffect", "weapon"),
            ("NoEffect", "magic"),
            ("Type", "undead"),
            ("Type", "automaton"),
            ("Type", "unholy"),
            ("Type", "constructure"),
            ("Resist", "fire"),
            ("Resist", "ice"),
        ]
        .into_iter()
        .enumerate()
        .try_fold(0, |flags, (index, (group, name))| {
            Ok::<_, String>(flags | bit(group, name)? << index)
        })?;
        Ok(Self {
            dexterity: physical("dex")?,
            agility: physical("agl")?,
            intelligence: physical("int")?,
            strength: physical("str")?,
            vitality: physical("vit")?,
            mind: physical("min")?,
            aggressive: mental("aggressive")?,
            cheerful: mental("cheerful")?,
            brave: mental("brave")?,
            cautious: mental("cautious")?,
            trickish: mental("trickish")?,
            avoidance: bonus("avoid")?,
            resistance: bonus("resist")?,
            defense: bonus("defense")?,
            traits,
            elemental_weaknesses: bit("Weakness", "fire")? | bit("Weakness", "ice")? << 1,
        })
    }

    pub(super) fn recruited_aptitudes(self, level: u8, maximum: u32) -> event::MemberAptitudes {
        let mut result = event::MemberAptitudes {
            growth: Default::default(),
            physical: [self.dexterity, self.agility, self.intelligence, self.strength, self.vitality, self.mind],
            mental: [self.aggressive, self.cheerful, self.brave, self.cautious, self.trickish],
            innate: event::InnateTraits { flags: self.traits, weaknesses: self.elemental_weaknesses,
                avoidance: self.avoidance, resistance: self.resistance, defense: self.defense },
            life: None,
        };
        result.import_life(level, maximum, None);
        result
    }

    pub(super) fn for_member(member: Option<&event::Member>) -> Self {
        let Some(aptitudes) = member.and_then(|member| member.aptitudes.as_ref()) else {
            return Self::default();
        };
        let [dexterity, agility, intelligence, strength, vitality, mind] =
            aptitudes.physical.map(|value| value.clamp(0, 65536));
        let [aggressive, cheerful, brave, cautious, trickish] =
            aptitudes.mental.map(|value| value.clamp(-65536, 65536));
        Self {
            dexterity,
            agility,
            intelligence,
            strength,
            vitality,
            mind,
            aggressive,
            cheerful,
            brave,
            cautious,
            trickish,
            avoidance: aptitudes.innate.avoidance.clamp(-10, 10),
            resistance: aptitudes.innate.resistance.clamp(-10, 10),
            defense: aptitudes.innate.defense.clamp(-10, 10),
            traits: aptitudes.innate.flags,
            elemental_weaknesses: aptitudes.innate.weaknesses,
        }
    }

    fn numeric_view(self, status: &MemberStatus) -> Value {
        json!({
            "physical": {"dexterity": self.dexterity, "agility": self.agility,
                "intelligence": self.intelligence, "strength": self.strength, "vitality": self.vitality, "mind": self.mind},
            "mental": {"aggressive": self.aggressive, "cheerful": self.cheerful,
                "brave": self.brave, "cautious": self.cautious, "trickish": self.trickish},
            "innate": {"avoidance": self.avoidance, "resistance": self.resistance, "defense": self.defense},
            "status": status.numeric_view(),
        })
    }

    pub(super) fn aptitude(self, physical: i32, mental: i32) -> i32 {
        let base = match physical {
            0 => self.dexterity,
            1 => self.agility,
            2 => self.intelligence,
            3 => self.strength,
            4 => self.vitality,
            5 => self.mind,
            _ => 6,
        };
        let trait_value = match mental.unsigned_abs() {
            1 => self.aggressive,
            2 => self.cheerful,
            3 => self.brave,
            4 => self.cautious,
            5 => self.trickish,
            _ => 0,
        };
        (base + trait_value * mental.signum()).clamp(-65536, 65536)
    }

    fn offensive_parameters(id: i8) -> (i32, i32, i32, i32) {
        // Same aptitude indices as authored cards; the action equation uses
        // an unbounded sum of the two specific abilities below.
        match id {
            1 => (3, 3, 0, 2), 2 => (3, 1, -2, 4),
            3 => (0, 3, 2, 3), 4 => (0, 5, 2, 0),
            _ => unreachable!("only offensive action cards have attack parameters"),
        }
    }

    fn attack(self, id: i8) -> (i32, i32, i32) {
        let (physical, mental, accuracy, power) = Self::offensive_parameters(id);
        let base = match physical { 3 => self.strength, 0 => self.dexterity, _ => unreachable!() };
        let mindset = match mental {
            1 => self.aggressive, 3 => self.brave, 5 => self.trickish, _ => unreachable!(),
        };
        (base + mindset, accuracy, power)
    }

    fn initiative(self) -> i32 {
        (self.agility - self.cautious + 1) * 14 / 10 + roll_2d6()
    }

    fn avoidance(self, status: &MemberStatus, cards: &[[i32; 3]]) -> i32 {
        combine_check_bonuses(
            [self.avoidance, status.enhancement(Enhancement::Avoidance)]
                .into_iter()
                .chain(cards.iter().map(|bonuses| bonuses[0])),
        )
    }

    pub(super) fn blocks_effect(self, effect: EffectAttribute, status: &MemberStatus) -> bool {
        let weapon_immunity = self.traits & 0x01 != 0;
        let innate_magic_immunity = self.traits & 0x02 != 0;
        let blocks_magic =
            innate_magic_immunity || status.condition_turns(TimedCondition::AntiMagic) > 0;
        match effect {
            EffectAttribute::Physical => weapon_immunity,
            EffectAttribute::Magic => blocks_magic,
            EffectAttribute::MagicalPhysical => weapon_immunity && innate_magic_immunity,
            EffectAttribute::PhysicalMagic => weapon_immunity || blocks_magic,
            EffectAttribute::None => false,
        }
    }

    pub(super) fn blocks_element(self, element: MotionElement) -> bool {
        match element {
            MotionElement::All => false,
            MotionElement::Health => self.traits & 0x04 != 0,
            MotionElement::Mind => self.traits & 0x08 != 0,
            MotionElement::Miracle => self.traits & 0x10 == 0,
            MotionElement::Arcane => self.traits & 0x20 == 0,
            MotionElement::Fire => self.traits & 0x40 != 0,
            MotionElement::Ice => self.traits & 0x80 != 0,
        }
    }

    pub(super) fn weak_to(self, element: MotionElement) -> bool {
        match element {
            MotionElement::Fire => self.elemental_weaknesses & 1 != 0,
            MotionElement::Ice => self.elemental_weaknesses & 2 != 0,
            _ => false,
        }
    }

    pub(super) fn defense(self, status: &MemberStatus, cards: &[[i32; 3]]) -> f64 {
        let values = cards
            .iter()
            .map(|bonuses| bonuses[2])
            .chain([self.defense, status.enhancement(Enhancement::Defense)]);
        let (full_bonuses, bonus, penalty) =
            values
                .clone()
                .fold((0, 1.0, 1.0), |(full, bonus, penalty), value| {
                    let factor = 1.0 - f64::from(value) / 10.0;
                    if value > 0 {
                        (full + usize::from(value == 10), bonus * factor, penalty)
                    } else {
                        (full, bonus, penalty * factor)
                    }
                });
        // Reboot truncates the remaining percentage after each bonus and
        // only counts bonuses after the last explicit +10 for this threshold.
        let remaining_percent = values
            .clone()
            .rev()
            .take_while(|&value| value != 10)
            .filter(|value| (1..10).contains(value))
            .fold(100, |remaining, value| remaining * (10 - value) / 10);
        let full_bonuses = full_bonuses + usize::from(remaining_percent == 0);
        if full_bonuses > 0 {
            let (product, divisor) = values
                .filter(|&value| value < 0)
                // Even 22 penalties of -1 leave less than one point.
                .take(22)
                .fold((10.0, 1.0), |(product, divisor), value| {
                    (product * f64::from(10 + value), divisor * 10.0)
                });
            (product / divisor).trunc() + (full_bonuses - 1) as f64 * 5.0
        } else {
            ((2.0 - bonus - penalty) * 10.0_f64).clamp(-10.0, 9.9)
        }
    }
}

fn combine_check_bonuses(values: impl IntoIterator<Item = i32>) -> i32 {
    let (bonus, penalty, full_bonuses) =
        values
            .into_iter()
            .fold((1.0, 1.0, 0), |(bonus, penalty, full), value| {
                let positive = f64::from(value.max(0)) / 10.0;
                let negative = f64::from(value.min(0)) / 10.0;
                (
                    bonus * (1.0 - positive),
                    penalty * (1.0 + negative),
                    full + i32::from(value == 10),
                )
            });
    ((penalty - bonus) * 10.0_f64).mul_add(1000.0, 0.0).round() as i32 / 1000
        + 5 * (full_bonuses - 1).max(0)
}

#[derive(Clone, Copy)]
pub(super) struct EffectCheck {
    pub(super) resistance: bool,
    pub(super) level: i32,
    pub(super) success_rate: i32,
    pub(super) aptitude: i32,
}

pub(super) enum EffectOutcome {
    Applied,
    Avoided,
    Resisted,
}

pub(super) fn checked_effect(
    check: Option<EffectCheck>,
    profile: BattleProfile,
    status: &MemberStatus,
    cards: &[[i32; 3]],
) -> EffectOutcome {
    let Some(check) = check else {
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("effect_check",json!({"reason":"no_check","allowed":true}));}
        return EffectOutcome::Applied;
    };
    let (can_defend, bonus, aptitude, defended) = if check.resistance {
        (
            status.matches_life_status(LifeStatus::Alive)
                && !status.matches_life_status(LifeStatus::Mentality(Mentality::Sleep)),
            combine_check_bonuses(
                [
                    profile.resistance,
                    status.enhancement(Enhancement::Resistance),
                ]
                .into_iter()
                .chain(cards.iter().map(|bonuses| bonuses[1])),
            ),
            profile.mind + profile.brave,
            EffectOutcome::Resisted,
        )
    } else {
        (
            active(status),
            profile.avoidance(status, cards),
            profile.agility + profile.cautious,
            EffectOutcome::Avoided,
        )
    };
    if !can_defend || check.success_rate >= 5 || bonus <= -10 {
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("effect_check",json!({"reason":if !can_defend{"cannot_defend"}else{"automatic_hit"},"allowed":true,"bonus":bonus,"success_rate":check.success_rate,"resistance":check.resistance}));}
        return EffectOutcome::Applied;
    }
    let level = check.level.clamp(-65536, 65536);
    let defense_won=check.success_rate <= -5
        || bonus >= 10
        || wins_check(
            i32::from(status.level) + half_aptitude(aptitude + bonus),
            level + half_aptitude(check.aptitude) + check.success_rate,
        );
    if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("effect_check",json!({"reason":if check.success_rate<=-5||bonus>=10{"automatic_defense"}else{"rolled"},"allowed":!defense_won,"bonus":bonus,"success_rate":check.success_rate,"resistance":check.resistance,"defender_total":i32::from(status.level)+half_aptitude(aptitude+bonus),"attacker_total":level+half_aptitude(check.aptitude)+check.success_rate}));}
    if defense_won {defended} else {EffectOutcome::Applied}
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Order {
    hand_index: usize,
    target: Option<Selected>,
}

impl Order {
    fn view(&self) -> Value {
        let mut view = json!({"hand_index": self.hand_index, "enemy_id": null});
        match self.target {
            Some(Selected::Enemy(index)) => view["enemy_id"] = json!(index),
            Some(Selected::Party(slot)) => view["target_member_slot"] = json!(slot),
            Some(Selected::Companion(_)) | None => {}
        }
        view
    }
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub(super) struct BattleRound {
    pub(super) number: i32,
    // The last automatic spread, including the one before the start event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) wsn_spread_count: Option<usize>,
    pub(super) resolving: bool,
    pub(super) result: Option<bool>,
    pub(super) result_battle_id: Option<u32>,
    pub(super) ending_defeat: bool,
    pub(super) previous_music: Option<PreviousMusic>,
    orders: Vec<Option<Order>>,
    companions: Vec<u32>,
    recruited_this_round: Vec<u32>,
    actions: Vec<Value>,
    escape: Option<bool>,
    escape_event_running: bool,
    queue: Option<std::collections::VecDeque<QueuedAction>>,
    time_elapsed: bool,
    end_event_started: bool,
    #[serde(with = "fighter_enhancements")]
    enhancements: HashMap<Selected, [i32; 3]>,
    pub(super) dead_enemies: std::collections::HashSet<usize>,
    cancelled: std::collections::HashSet<Selected>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority_history: Option<Vec<PriorityEntry>>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(super) enum PreviousMusic {
    Legacy(String),
    Wsn(crate::wsn_audio::Playback),
}

mod fighter_enhancements {
    use super::*;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        items: &HashMap<Selected, [i32; 3]>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(items)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<HashMap<Selected, [i32; 3]>, D::Error> {
        Ok(Vec::<(Selected, [i32; 3])>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}

impl BattleRound {
    pub(super) fn has_priority_history(&self) -> bool { self.priority_history.is_some() }

    pub(super) fn valid_checkpoint(
        &self,
        decks: &[BattleDeck],
        party: usize,
        enemies: usize,
        companion_exists: impl Fn(u32) -> bool,
    ) -> bool {
        let fighter = |selected: Selected| match selected {
            Selected::Party(slot) => usize::from(slot) < party,
            Selected::Enemy(index) => index < enemies,
            Selected::Companion(id) => companion_exists(id),
        };
        self.number >= 0
            && self.wsn_spread_count.is_none_or(|count| count <= enemies)
            && decks.len() == party
            && decks.iter().all(BattleDeck::valid_checkpoint)
            && (self.orders.len() == party || self.number == 0 && self.orders.is_empty())
            && self.orders.iter().zip(decks).all(|(order, deck)| {
                order.as_ref().is_none_or(|order| {
                    order.hand_index < deck.hand.len() && order.target.is_none_or(fighter)
                })
            })
            && self.dead_enemies.iter().all(|&id| id < enemies)
            && self
                .companions
                .iter()
                .chain(&self.recruited_this_round)
                .copied()
                .all(&companion_exists)
            && self
                .enhancements
                .keys()
                .chain(&self.cancelled)
                .copied()
                .all(fighter)
            && self.priority_history.as_ref().is_none_or(|entries| entries.len() <= 32768 &&
                entries.iter().all(|entry| fighter(entry.actor) && fighter(entry.target)))
            && self.queue.as_ref().is_none_or(|queue| {
                queue.iter().all(|action| {
                    fighter(action.actor)
                        && action.target.is_none_or(fighter)
                        && action.card.valid_checkpoint()
                })
            })
    }

    pub(super) fn clear_result_context(&mut self) {
        self.ending_defeat = false;
        self.result_battle_id = None;
        self.priority_history = None;
    }

    pub(super) fn remove_companion(&mut self, id: u32) {
        self.companions.retain(|&member| member != id);
        self.recruited_this_round.retain(|&member| member != id);
        let actor = Selected::Companion(id);
        self.enhancements.remove(&actor);
        if let Some(history) = &mut self.priority_history {
            history.retain(|row| row.actor != actor && row.target != actor);
        }
        if let Some(queue) = &mut self.queue {
            queue.retain(|action| action.actor != actor);
        }
    }

    pub(super) fn remove_vanished_orders(&mut self, fighter: Selected) {
        self.enhancements.remove(&fighter);
        if let Some(history) = &mut self.priority_history { history.retain(|row| row.actor != fighter && row.target != fighter); }
        for (slot, order) in self.orders.iter_mut().enumerate() {
            if fighter == Selected::Party(slot as u8)
                || order
                    .as_ref()
                    .is_some_and(|order| order.target == Some(fighter))
            {
                *order = None;
            }
        }
    }

    pub(super) fn cancel_action(&mut self, target: Selected) {
        if self.resolving {
            self.cancelled.insert(target);
            self.enhancements.remove(&target);
            // Character.clear_action removes the normal priority list for this
            // actor; late-recruit beast priorities remain separate in Py.
            if let Some(history) = &mut self.priority_history { history.retain(|row| row.actor != target || row.beast); }
        }
    }
    pub(super) fn push_action(&mut self, log: Value) {
        self.actions.push(log);
    }
    pub(super) fn remove_party_pocket_card(
        &mut self,
        deck: &mut BattleDeck,
        member: usize,
        removal: PocketRemoval,
    ) {
        let removed = deck.remove_pocket_card(removal);
        if let Some(order @ Some(_)) = self.orders.get_mut(member) {
            let action = order.as_mut().unwrap();
            match removed.binary_search(&action.hand_index) {
                Ok(_) => {
                    *order = None;
                    self.enhancements.remove(&Selected::Party(member as u8));
                }
                Err(before) => action.hand_index -= before,
            }
        }
    }

    pub(super) fn remove_cast_pocket_card(
        &mut self,
        cast: &mut CastState,
        actor: Selected,
        removal: PocketRemoval,
    ) {
        removal.remove_from_cast(cast);
        let removed = cast.deck.remove_pocket_card(removal);
        if let Some(queue) = &mut self.queue {
            queue.retain_mut(|action| {
                if action.actor != actor || matches!(action.card, BattleCard::Beast { .. }) {
                    return true;
                }
                if !action.card.keep_after_pocket_removal(removal) {
                    self.enhancements.remove(&actor);
                    return false;
                }
                action.index -= removed.partition_point(|&position| position < action.index);
                true
            });
        }
    }

    pub(super) fn write_updates(&mut self, view: &mut Value) {
        if !self.actions.is_empty() {
            view["battle_actions"] = Value::Array(std::mem::take(&mut self.actions));
        }
        if let Some(won) = self.result.take() {
            view["battle_result"] = json!(if won { "victory" } else { "defeat" });
        }
        if let Some(escaped) = self.escape.take() {
            view["battle_escape"] = json!(if escaped { "success" } else { "failure" });
        }
    }
}

impl Battle {
    fn event(&self, ignition: i32) -> Option<Roots> {
        numeric_event(&self.events, ignition)
    }

    fn round_event(&self, round: i32) -> Roots {
        self.events
            .iter()
            .find(|event| event.triggers.contains(&4) || event.triggers.contains(&-round))
            .map_or_else(Roots::default, |event| event.roots.clone())
    }

    pub(super) fn result_event(&self, won: bool) -> Option<Roots> {
        let id = if won { 1 } else { 3 };
        self.event(id)
    }
}

impl Session {
    fn battle_input(&self) -> Result<EventState, String> {
        if self.pending.is_some()
            || self.finished
            || self.state.battle.is_none()
            || self.state.battle_round.number == 0
            || self.state.battle_round.resolving
        {
            return Err("battle is not ready for input".into());
        }
        Ok(self.state.clone())
    }

    pub(crate) fn diagnostic_battle_options(&self)->Result<Value,String>{
        let mut state=self.battle_input()?;
        let battle=state.battle.clone().ok_or("debug diagnostics: no battle")?;
        let mut rows=Vec::new();
        let actors=state.living_enemies(&battle)?.into_iter().map(Selected::Enemy)
            .chain(state.battle_round.companions.iter().copied().map(Selected::Companion)).collect::<Vec<_>>();
        for actor in actors {
            // Only actual dealt hands. Never draw for the diagnostic UI.
            let cast=match actor {
                Selected::Enemy(id)=>state.enemy_states.get(&id),
                Selected::Companion(id)=>state.classic_companions.get(id).map(|c|&c.state),
                _=>None
            };
            let Some(cast)=cast.filter(|c|active(&c.status)) else{continue;};
            let cards=cast.deck.hand.clone();
            for (index,card) in cards.iter().enumerate(){
                let targets=state.diagnostic_cast_targets(actor,card,&battle)?;
                if !targets.is_empty(){rows.push(json!({"actor":crate::debug_trace::target_id(Some(actor)),"hand_index":index,"card":card.view(),"targets":targets}));}
                if rows.len()>=128{return Ok(json!({"options":rows,"truncated":true}));}
            }
        }
        Ok(json!({"options":rows,"truncated":false}))
    }
    pub(crate) fn set_battle_action(
        &mut self,
        slot: usize,
        hand_index: usize,
        target: Option<Selected>,
    ) -> Result<Value, String> {
        let mut state = self.battle_input()?;
        let battle = state.battle.clone().unwrap();
        let card = state
            .battle_decks
            .get(slot)
            .and_then(|deck| deck.hand.get(hand_index))
            .ok_or("unknown battle card")?
            .clone();
        if !active(&state.status[slot]) || state.fighter_reversed(Selected::Party(slot as u8)) {
            return Err("member cannot act".into());
        }
        if matches!(card, BattleCard::Action(7)) { return Err("runaway action is not available to party members".into()); }
        if let BattleCard::Action(id) = card {
            if let Some(selection) = wsn_content::skin_action_selection(id,state.status[slot].level)? {
                state.card_targets(Selected::Party(slot as u8),&selection.effect,target)?;
            } else { match (state.battle_card_target(slot, &card)?, target) {
                ("enemy", Some(Selected::Enemy(id)))
                    if state.living_enemies(&battle)?.contains(&id) => {}
                ("none", None) => {}
                _ => return Err("invalid battle target".into()),
            } }
        } else {
            let selection = state.party_battle_card(slot, &card)?;
            state
                .card_targets(Selected::Party(slot as u8), &selection.effect, target)
                .map_err(|error| {
                    if error == "invalid card target" {
                        "invalid battle target".into()
                    } else {
                        error
                    }
                })?;
        }
        state.battle_round.orders[slot] = Some(Order { hand_index, target });
        self.advance(state, Vec::new())
    }

    pub(crate) fn start_battle_round(&mut self) -> Result<Value, String> {
        let mut state = self.battle_input()?;
        let battle = state.battle.clone().unwrap();
        state.battle_round.resolving = true;
        state.battle_round.queue = None;
        state.battle_round.time_elapsed = false;
        state.battle_round.end_event_started = false;
        state.selected = None;
        let roots = if state.battle_result(&battle)?.is_none() {
            battle.round_event(state.battle_round.number)
        } else {
            Roots::default()
        };
        self.advance(state, vec![Frame::entry(roots)])
    }

    pub(crate) fn escape_battle(&mut self) -> Result<Value, String> {
        let mut state = self.battle_input()?;
        let battle = state.battle.clone().unwrap();
        if !state.can_escape(&battle) {
            return Err("battle escape is disabled".into());
        }
        state.selected = None;
        state.battle_round.orders.fill(None);
        if let Some(roots) = battle.event(2) {
            state.battle_round.escape_event_running = true;
            if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("escape",json!({"event":true}));}
            return self.advance(state, vec![Frame::entry(roots)]);
        }
        let mut levels = Vec::new();
        for enemy in state.living_enemies(&battle)? {
            let status = &state.enemy_state(enemy)?.status;
            if active(status) {
                levels.push(i32::from(status.level));
            }
        }
        let count = levels.len() as i32;
        let level = levels.into_iter().sum::<i32>() / count.max(1);
        let party = state
            .status
            .iter()
            .enumerate()
            .filter(|(_, status)| active(status));
        let eligible = party.clone().count();
        let successes = party
            .filter(|(slot, status)| {
                let profile = state.fighter_profile(Selected::Party(*slot as u8));
                wins_check(
                    i32::from(status.level) + half_aptitude(profile.aptitude(1, 5)),
                    level + half_aptitude(count + 3),
                )
            })
            .count();
        let escaped = successes > eligible / 2;
        state.battle_round.escape = Some(escaped);
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("escape",json!({"escaped":escaped,"eligible":eligible,"successes":successes}));}
        if escaped {
            crate::debug_diagnostics::battle_end("escape");
            state.leave_battle();
            return self.advance(state, Vec::new());
        }
        state.battle_round.resolving = true;
        state.battle_round.queue = None;
        state.battle_round.time_elapsed = false;
        state.battle_round.end_event_started = false;
        let roots = battle.round_event(state.battle_round.number);
        self.advance(state, vec![Frame::entry(roots)])
    }
}

fn item_bonus(profile: BattleProfile, effect: &CardEffect, values: [i32; 3]) -> [i32; 3] {
    let aptitude = profile.aptitude(effect.physical, effect.mental);
    values.map(|value| match value {
        1..=9 if aptitude < 3 => (value / 2).max(1),
        1..=9 if aptitude < 9 => (value * 4 / 5).max(1),
        -9..=-1 if aptitude < 3 => (value * 6 / 5).max(-9),
        -9..=-1 if aptitude >= 15 => (value * 4 / 5).min(-1),
        _ => value,
    })
}

pub(super) fn equipped_item_bonus(profile: BattleProfile, item: &EquippedItem) -> Option<[i32; 3]> {
    let item = ItemUse::for_equipped(item).ok()?;
    Some(item_bonus(profile, &item.effect, item.owner_enhancements))
}

impl EventState {
    pub(super) fn defense_cards(&mut self, target: Selected) -> Result<Vec<[i32; 3]>, String> {
        let profile = self.fighter_profile(target);
        let mut bonuses = Vec::new();
        if let Some(used) = self.battle_round.enhancements.get(&target) {
            bonuses.push(*used);
        }
        bonuses.extend(
            self.beasts_mut(target)?
                .iter()
                .filter(|beast| beast.uses != Some(0))
                .map(|beast| beast.owner_enhancements),
        );
        match target {
            Selected::Party(slot) => {
                if let Some(members) = &self.inn_state.party.members {
                    bonuses.extend(
                        members[usize::from(slot)]
                            .items
                            .iter()
                            .filter_map(|item| equipped_item_bonus(profile, item)),
                    );
                }
            }
            Selected::Enemy(_) | Selected::Companion(_) => {
                for item in &self.cast_state(target)?.item_cards {
                    if item.uses != Some(0)
                        || item
                            .selection
                            .effect
                            .keycodes
                            .iter()
                            .any(|key| key == RECYCLE_KEYCODE)
                    {
                        bonuses.push(item_bonus(
                            profile,
                            &item.selection.effect,
                            item.owner_enhancements,
                        ));
                    }
                }
            }
        }
        Ok(bonuses)
    }

    pub(super) fn enter_battle(&mut self, battle: Rc<Battle>) -> Result<(), String> {
        // Chained battles still restore the area track when the last battle ends.
        let previous_music = self.battle_round.previous_music.take();
        self.leave_battle();
        self.begin_battle_music(&battle, previous_music);
        self.battle_decks = vec![BattleDeck::default(); self.status.len()];
        self.battle_round.clear_result_context();
        self.battle_round.dead_enemies = battle
            .enemies
            .iter()
            .enumerate()
            .filter_map(|(index, enemy)| {
                enemy
                    .initial_status
                    .matches_life_status(LifeStatus::Dead)
                    .then_some(index)
            })
            .collect();
        if self.wsn_files.is_some() {
            let saved = &mut self.wsn_card_layout.saved;
            saved.clear_enemy_moves();
            saved.retain_groups(battle.enemies.iter().map(|e| e.group.as_str()));
            let mut indices = HashMap::<&str, usize>::new();
            for (id, enemy) in battle.enemies.iter().enumerate() {
                let index = indices.entry(&enemy.group).or_default();
                if let Some(pos) = saved.group_position(&enemy.group, *index) {
                    saved.enemies.insert(id, pos);
                }
                *index += 1;
            }
        }
        self.battle_round.wsn_spread_count = if self.wsn_files.is_some() && battle.auto_arrange {
            Some(self.wsn_visible_enemies(&battle)?.count())
        } else { None };
        crate::debug_diagnostics::battle_start(battle.id);
        self.battle = Some(battle);
        Ok(())
    }

    pub(super) fn finish_battle(&mut self, won: bool, result_event_battle_id: Option<u32>) {
        crate::debug_diagnostics::battle_end(if won{"victory"}else{"defeat"});
        self.leave_battle();
        if self.wsn_files.is_some() { self.wsn_card_layout.restore_area_groups(); }
        if won && !self.classic {
            self.elapse_party_time();
        }
        self.selected = None;
        self.battle_round.result = Some(won);
        self.battle_round.ending_defeat = !won;
        self.battle_round.result_battle_id = result_event_battle_id;
    }

    pub(super) fn enemy_death_event(&mut self, suppress: bool) -> Result<Option<Roots>, String> {
        let Some(battle) = self.battle.clone() else {
            return Ok(None);
        };
        for (index, enemy) in battle.enemies.iter().enumerate() {
            let status = self
                .enemy_states
                .get(&index)
                .map_or(&enemy.initial_status, |state| &state.status);
            if !status.matches_life_status(LifeStatus::Dead) {
                self.battle_round.dead_enemies.remove(&index);
                continue;
            }
            if self.enemy_visible(index, enemy)? && self.battle_round.dead_enemies.insert(index) {
                let roots=if suppress{None}else{numeric_event(&enemy.events,1)};
                if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("death_event",json!({"actor":crate::debug_trace::target_id(Some(Selected::Enemy(index))),"adopted":roots.is_some(),"suppressed":suppress}));}
                if let Some(roots)=roots {
                    self.selected = Some(Selected::Enemy(index));
                    return Ok(Some(roots));
                }
            }
        }
        Ok(None)
    }

    pub(super) fn resume_after_escape_event(&mut self, battle: &Battle) -> Option<Roots> {
        if !std::mem::take(&mut self.battle_round.escape_event_running) {
            return None;
        }
        self.battle_round.resolving = true;
        self.battle_round.queue = None;
        self.battle_round.time_elapsed = false;
        self.battle_round.end_event_started = false;
        Some(battle.round_event(self.battle_round.number))
    }

    pub(super) fn leave_battle(&mut self) {
        if self.battle.take().is_none() {
            return;
        }
        crate::debug_diagnostics::battle_end("left_battle");
        self.wsn_selected_card = None;
        if let Some(track) = self.battle_round.previous_music.take() {
            self.restore_battle_music(&track);
        }
        if let Some(members) = &mut self.inn_state.party.members {
            for member in members {
                member.coupons.retain(|name, _| !name.starts_with('；'));
            }
        }
        for companion in &mut self.classic_companions.0 {
            companion.state.deck = BattleDeck::default();
            companion
                .state
                .coupons
                .retain(|name, _| !name.starts_with('；'));
        }
        self.enemy_states.clear();
        self.wsn_card_layout.saved.clear_enemy_moves();
        self.battle_round.wsn_spread_count = None;
        self.battle_decks.clear();
        self.battle_round.number = 0;
        self.battle_round.resolving = false;
        self.battle_round.orders.clear();
        self.battle_round.companions.clear();
        self.battle_round.queue = None;
        self.battle_round.enhancements.clear();
        self.battle_round.escape_event_running = false;
        self.battle_round.dead_enemies.clear();
        if matches!(
            self.selected,
            Some(Selected::Enemy(_) | Selected::Companion(_))
        ) {
            self.selected = None;
        }
    }

    fn begin_battle_music(&mut self, battle: &Battle, previous: Option<PreviousMusic>) {
        self.battle_round.previous_music = match &battle.music {
            BattleMusic::Legacy(track) => {
                let previous =
                    previous.unwrap_or_else(|| PreviousMusic::Legacy(self.music.clone()));
                self.play_music(track);
                Some(previous)
            }
            BattleMusic::Wsn {
                playback,
                continues,
            } => {
                if let Some(previous) = &previous {
                    self.restore_battle_music(previous);
                }
                let Some(channel) = playback.index() else {
                    self.battle_round.previous_music = previous;
                    return;
                };
                let previous = previous
                    .unwrap_or_else(|| PreviousMusic::Wsn(self.wsn_music.on_channel(channel)));
                if !continues {
                    self.emit_wsn_audio(&crate::wsn_audio::Audio::bgm(playback.clone()));
                }
                Some(previous)
            }
        };
    }

    fn restore_battle_music(&mut self, previous: &PreviousMusic) {
        match previous {
            PreviousMusic::Legacy(track) => self.play_music(track),
            PreviousMusic::Wsn(playback) => {
                let channel = playback.index().unwrap();
                if self.wsn_music.on_channel(channel) != *playback {
                    self.emit_wsn_audio(&crate::wsn_audio::Audio::bgm(playback.clone()));
                }
            }
        }
    }

    pub(super) fn emit_wsn_audio(&mut self, audio: &crate::wsn_audio::Audio) {
        audio.emit(
            &mut self.wsn_music,
            &mut self.bgm,
            &mut self.sounds,
            &mut self.audio,
        );
    }

    pub(super) fn play_wsn_event_audio(&mut self, audio: &crate::wsn_audio::Audio) {
        let owned = if let Some(materials) = self.owned_event_materials() {
            let Some(resolved) = audio.with_material(materials) else { return };
            Some(resolved)
        } else { None };
        let audio = owned.as_ref().unwrap_or(audio);
        self.emit_wsn_audio(audio);
        if let (Some(channel), Some(PreviousMusic::Wsn(previous))) =
            (audio.bgm_channel(), &mut self.battle_round.previous_music)
        {
            if previous.index() == Some(channel) {
                // An explicit BGM command updates the track to keep after battle.
                *previous = self.wsn_music.on_channel(channel);
            }
        }
    }

    pub(super) fn play_sound(&mut self, path: &str) {
        if let Some(materials) = self.owned_event_materials() {
            let bytes = materials.get(path).map(<[u8]>::to_vec).or_else(||
                crate::material::read_shared(path, crate::material::MaterialKind::Sound, 8 * 1024 * 1024).ok().flatten());
            if let Some(bytes) = bytes {
                self.embedded_sounds.push(json!({
                    "before_sound_index": self.sounds.len(), "sound_bytes": bytes,
                }));
            }
        } else if self.wsn_files.is_some() {
            self.emit_wsn_audio(&crate::wsn_audio::Audio::sound(path));
        } else {
            self.sounds.push(path.to_owned());
            if !self.audio.is_empty() {
                self.audio.push(crate::wsn_audio::Audio::sound(path));
            }
        }
    }

    pub(super) fn play_music(&mut self, track: &str) {
        let audio = crate::wsn_audio::Audio::bgm(crate::wsn_audio::Playback::bgm(track, 0));
        if let Some(materials) = self.owned_event_materials() {
            if let Some(resolved) = audio.with_material(materials) {
                if self.audio.is_empty() {
                    self.audio.extend(self.bgm.iter().map(|track| crate::wsn_audio::Audio::bgm(crate::wsn_audio::Playback::bgm(track, 0))));
                    self.audio.extend(self.sounds.iter().map(|path| crate::wsn_audio::Audio::sound(path)));
                }
                self.music = track.to_owned();
                self.emit_wsn_audio(&resolved);
            }
        } else {
            self.music = track.to_owned();
            if !self.audio.is_empty() || self.wsn_music.on_channel(0).has_material() {
                self.emit_wsn_audio(&audio);
            } else {
                self.bgm.push(track.to_owned());
            }
        }
    }

    pub(super) fn elapse_party_time(&mut self) {
        let before = crate::numeric_display().then(|| self.status.iter().map(MemberStatus::hp).collect::<Vec<_>>());
        let beasts = self.classic.then_some(&mut self.party_beasts);
        self.inn_state.party.elapse_time(&mut self.status, beasts);
        if let Some(before) = before {
            for (slot, hp) in before.into_iter().enumerate() {
                let after = self.status[slot].hp();
                if !self.fighter_reversed(Selected::Party(slot as u8)) {
                    self.record_life_change(Selected::Party(slot as u8), hp, after);
                }
            }
        }
    }

    fn party_battle_card(&self, slot: usize, card: &BattleCard) -> Result<CardSelection, String> {
        match card {
            BattleCard::Item { slot: index, .. } => self.item_card(slot, *index as usize),
            BattleCard::Skill { slot: index, .. } => self.skill_card(slot, *index as usize),
            _ => Err("not an equipped card".into()),
        }
    }

    fn battle_card_target(&self, slot: usize, card: &BattleCard) -> Result<&'static str, String> {
        if matches!(card, BattleCard::Action(7)) { return Err("runaway action is not available to party members".into()); }
        if let BattleCard::Action(id)=card {if let Some(selection)=wsn_content::skin_action_selection(*id,self.status[slot].level)? {return selection.effect.target(true);}}
        match card {
            BattleCard::Action(1..=4) => Ok("enemy"),
            BattleCard::Action(-1 | 0 | 5 | 6) => Ok("none"),
            BattleCard::Item { .. } | BattleCard::Skill { .. } => {
                self.party_battle_card(slot, card)?.effect.target(true)
            }
            _ => Err("unsupported NEXT battle card".into()),
        }
    }

    fn battle_item(&self, member: usize, index: u32) -> Option<&EquippedItem> {
        self.inn_state
            .party
            .members
            .as_ref()?
            .get(member)?
            .items
            .get(index as usize)
    }

    fn battle_card_view(&self, member: usize, card: &BattleCard) -> Value {
        let mut view = card.view();
        if let BattleCard::Action(id)=card {
            if let Some(action)=crate::material::skin_action(*id){
                view["skin_action"]=json!(true);
                view["name"]=json!(action.name);
                view["description"]=json!(action.description);
                if let Some((image,_))=crate::material::read_shared_action_card_variants(*id).filter(|(bytes,_)|bytes.len()<=256*1024){
                    view["skin_image_base64"]=json!(crate::material::encode_base64(&image));
                }
                if let Ok(Some(selection))=wsn_content::skin_action_selection(*id,self.status[member].level){
                    if *id != 7 { if let Ok(target)=selection.effect.target(true){view["target"]=json!(target);} }
                    if crate::numeric_display(){view["numeric_details"]=selection.effect.numeric_view();}
                }
                return view;
            }
        }
        if crate::numeric_display() {
            let numeric = match card {
                BattleCard::Action(id @ 1..=4) => {
                    let (physical, mental, accuracy, ratio) = BattleProfile::offensive_parameters(*id);
                    let motion = if ratio > 0 {
                        json!({"kind":"damage","mode":"level_ratio","amount":ratio,"element":"all"})
                    } else { json!({"kind":"deal_card","element":"mind"}) };
                    Some(json!({"physical":physical,"mental":mental,"accuracy_modifier":accuracy,
                        "target":3,"all":false,"attribute":"physical","check":0,"motions":[motion]}))
                }
                BattleCard::Action(id @ 5..=6) => Some(json!({
                    "owner_enhancements": BattleCard::action_bonus(*id)
                })),
                BattleCard::Action(0) => Some(json!({"motions":[{"kind":"discard_hand"}]})),
                BattleCard::Beast { slot, .. } => self.party_beasts.get(&(member as u8))
                    .and_then(|beasts| beasts.get(*slot as usize)).map(CombatCard::numeric_view),
                _ => None,
            };
            if let Some(numeric) = numeric {
                view["numeric_details"] = numeric;
            }
        }
        if let BattleCard::Item { slot, .. } = card {
            if let Some((definition, item)) = self.battle_item(member, *slot).and_then(|item| {
                ItemUse::for_equipped(item)
                    .ok()
                    .map(|definition| (definition, item))
            }) {
                view["remaining_uses"] = json!(definition.remaining(item.remaining_uses()));
                if crate::numeric_display() {
                    let mut numeric = definition.effect.numeric_view();
                    numeric["owner_enhancements"] = json!(definition.owner_enhancements);
                    numeric["price"] = json!(definition.price);
                    numeric["max_uses"] = json!(definition.max_uses);
                    view["numeric_details"] = numeric;
                }
                if definition.recycle {
                    view["recycle"] = json!(true);
                }
                match item {
                    EquippedItem::Next(item) => {
                        inventory::write_hand_details(&mut view, "item", &item.next_wid, None, None)
                    }
                    EquippedItem::Classic(item) => {
                        let wsn_description =
                            item.wsn.as_ref().and_then(|_| read_stored_item(item).ok());
                        inventory::write_hand_details(
                            &mut view,
                            "item",
                            &item.classic_wid,
                            item.wsn.as_ref(),
                            wsn_description
                                .as_ref()
                                .map(|card| card.description.as_str()),
                        );
                    }
                }
            }
        }
        if let BattleCard::Skill { slot, .. } = card {
            if let Some(skill) = self
                .inn_state
                .party
                .members
                .as_ref()
                .and_then(|party| party.get(member))
                .and_then(|member| member.skills.get(*slot as usize))
            {
                let definition = read_owned_skill(skill).ok();
                if let Some(skill) = &definition {
                    view["max_uses"] = json!(skill_use_limit(self.status[member].level, skill.level));
                    if crate::numeric_display() {
                        view["numeric_details"] = skill.effect.numeric_view();
                    }
                }
                let wsn_description = skill.wsn.as_ref().and(definition);
                inventory::write_hand_details(
                    &mut view,
                    "skill",
                    &skill.wid,
                    skill.wsn.as_ref(),
                    wsn_description
                        .as_ref()
                        .map(|definition| definition.description.as_str()),
                );
            }
        }
        if let Ok(target) = self.battle_card_target(member, card) {
            view["target"] = json!(target);
        }
        view
    }

    fn living_enemies(&mut self, battle: &Battle) -> Result<Vec<usize>, String> {
        let mut enemies = Vec::new();
        for (index, enemy) in battle.enemies.iter().enumerate() {
            let status = self
                .enemy_states
                .get(&index)
                .map_or(&enemy.initial_status, |state| &state.status);
            if status.matches_life_status(LifeStatus::Alive)
                && !self.fighter_reversed(Selected::Enemy(index))
                && self.enemy_visible(index, enemy)?
            {
                enemies.push(index);
            }
        }
        Ok(enemies)
    }

    pub(super) fn party_can_fight(&self) -> bool {
        self.status.iter().enumerate().any(|(slot, status)| {
            !self.fighter_reversed(Selected::Party(slot as u8))
                && status.matches_life_status(LifeStatus::Alive)
        })
    }

    fn can_escape(&self, battle: &Battle) -> bool {
        battle.can_escape && !self.party_environment.disable_run_away
    }

    pub(super) fn party_defeated(&self) -> bool {
        self.party_environment.can_game_over(&self.status) && !self.party_can_fight()
    }

    pub(super) fn battle_result(&mut self, battle: &Battle) -> Result<Option<bool>, String> {
        if self.party_defeated() {
            if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("battle_result",json!({"won":false,"reason":"party_defeated"}));}
            return Ok(Some(false));
        }
        let enemies=self.living_enemies(battle)?;
        let result=enemies.is_empty().then_some(true);
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("battle_result",json!({"won":result,"living_enemy_slots":enemies,"party_can_fight":self.party_can_fight()}));}
        Ok(result)
    }

    pub(super) fn planned_keycode_card(&self, owner: Selected) -> Option<BattleCard> {
        if self.battle_round.cancelled.contains(&owner) {
            return None;
        }
        if let Selected::Party(slot) = owner {
            let slot = usize::from(slot);
            let order = self.battle_round.orders.get(slot)?.as_ref()?;
            return self
                .battle_decks
                .get(slot)?
                .hand
                .get(order.hand_index)
                .cloned();
        }
        self.battle_round
            .queue
            .as_ref()?
            .iter()
            .find(|action| {
                action.actor == owner && !matches!(action.card, BattleCard::Beast { .. })
            })
            .map(|action| action.card.clone())
    }

    pub(super) fn ready_battle_round(&mut self, battle: &Battle) -> Result<(), String> {
        self.battle_round.enhancements.clear();
        self.battle_round.cancelled.clear();
        self.battle_round.priority_history = None;
        for deck in &mut self.battle_decks {
            deck.used = None;
        }
        for enemy in self.enemy_states.values_mut() {
            enemy.deck.used = None;
        }
        for beasts in self.party_beasts.values_mut() {
            beasts.retain(|card| !card.exhausted_beast());
        }
        for enemy in self.enemy_states.values_mut() {
            enemy.beasts.retain(|card| !card.exhausted_beast());
        }
        // Classic recruits can appear in event branches immediately. Their first
        // action is in the next round prepared after the recruitment.
        self.battle_round.companions.clear();
        self.battle_round.recruited_this_round.clear();
        for companion in &mut self.classic_companions.0 {
            let state = &mut companion.state;
            state.deck.used = None;
            state.beasts.retain(|card| !card.exhausted_beast());
            let reversed = state.coupons.contains_key("：Ｒ");
            if !state.withdrawn
                && !reversed
                && (state.status.matches_life_status(LifeStatus::Alive)
                    || state
                        .beasts
                        .iter()
                        .any(|beast| beast.beast_invokes(&state.status)))
            {
                self.battle_round.companions.push(companion.id);
            }
            if !reversed && active(&state.status) {
                state.draw(false, self.wsn_files.is_some() && crate::reboot_auto_selection(), PLAYER_AUTO_ACTIONS);
            } else {
                state.deck.discard_hand = true;
            }
        }
        if self.battle_round.number == 0 {
            self.prepare_battle_hands()?;
        } else {
            for (slot, (deck, status)) in self.battle_decks.iter_mut().zip(&self.status).enumerate()
            {
                if active(status) {
                    let member = self
                        .inn_state
                        .party
                        .members
                        .as_ref()
                        .map(|members| &members[slot]);
                    let items = equipped_battle_items(member);
                    let previous_count = deck
                        .hand
                        .iter()
                        .filter(|card| matches!(card, BattleCard::Item { .. }))
                        .count();
                    // An event can give a new item during the round. It enters play on the redraw.
                    deck.discard_hand |= items.len() > previous_count;
                    let added = deck.sync_skills(
                        member
                            .into_iter()
                            .flat_map(|member| &member.skills)
                            .enumerate()
                            .map(|(index, card)| {
                                (
                                    index,
                                    card.name.as_str(),
                                    u32::from(card.remaining_uses.unwrap_or(0)),
                                )
                            }),
                    );
                    if added && self.wsn_files.is_some() && crate::reboot_auto_selection() { deck.shuffle(); }
                    if crate::material::skin_definition_revision().is_some() || (self.wsn_files.is_some() && crate::reboot_auto_selection()) { deck.remove_runaway(); }
                    deck.draw_with_policy(status.level, &items, DrawPolicy::for_status(status, PLAYER_AUTO_ACTIONS, self.wsn_files.is_some() && crate::reboot_auto_selection()));
                } else {
                    deck.discard_hand = true;
                }
            }
            for index in self.living_enemies(battle)? {
                if let Some(enemy) = self.enemy_states.get_mut(&index) {
                    if active(&enemy.status) {
                        enemy.draw(true, self.wsn_files.is_some() && crate::reboot_auto_selection(), battle.enemies[index].auto_actions);
                    } else {
                        enemy.deck.discard_hand = true;
                    }
                }
            }
        }
        let enemies = self.living_enemies(battle)?;
        if self.wsn_files.is_some() && crate::reboot_auto_selection() {
            let mut plans = SelectionPlans::default();
            let mut orders = Vec::with_capacity(self.battle_decks.len());
            for slot in 0..self.battle_decks.len() {
                let actor = Selected::Party(slot as u8);
                let order = if active(&self.status[slot]) && !self.fighter_reversed(actor) {
                    let hand = self.battle_decks[slot].hand.clone();
                    self.experimental_order(actor, &hand, &mut plans)?
                } else { None };
                orders.push(order);
            }
            self.battle_round.orders = orders;
        } else {
            self.battle_round.orders = self
                .battle_decks
                .iter()
                .zip(&self.status)
                .enumerate()
                .map(|(slot, (deck, status))| {
                    (active(status)
                        && !(self.classic && self.inn_state.party.member_reversed(slot as u8)))
                    .then(|| auto_order(deck, &enemies, Selected::Enemy, Selected::Party(slot as u8)))
                    .flatten()
                })
                .collect();
        }
        // Reboot checks the number of flag-true enemies after drawing hands.
        if self.wsn_files.is_some() && battle.auto_arrange {
            let count = self.wsn_visible_enemies(battle)?.count();
            if self.battle_round.wsn_spread_count.is_some_and(|old| old != count) {
                self.wsn_card_layout.saved.reset_enemy_spread();
            }
            self.battle_round.wsn_spread_count = Some(count);
        }
        self.battle_round.number = self.battle_round.number % 999999 + 1;
        self.battle_round.resolving = false;
        if crate::debug_diagnostics::active(){
            crate::debug_diagnostics::round(self.battle_round.number,json!({"selection":if self.wsn_files.is_some()&&crate::reboot_auto_selection(){"reboot"}else{"legacy"}}));
            for (slot,deck) in self.battle_decks.iter().enumerate(){
                crate::debug_diagnostics::record("hand",json!({"actor":crate::debug_trace::target_id(Some(Selected::Party(slot as u8))),"cards":deck.hand.iter().map(BattleCard::view).collect::<Vec<_>>(),"order":self.battle_round.orders.get(slot).and_then(Option::as_ref).map(Order::view)}));
            }
        }
        Ok(())
    }

    pub(super) fn round_view(&self) -> Value {
        let hands: Vec<Vec<Value>> = self
            .battle_decks
            .iter()
            .zip(&self.status)
            .enumerate()
            .map(|(slot, (deck, status))| {
                if !active(status) || self.fighter_reversed(Selected::Party(slot as u8)) {
                    return Vec::new();
                }
                deck.hand
                    .iter()
                    .map(|card| self.battle_card_view(slot, card))
                    .collect()
            })
            .collect();
        let orders: Vec<_> = self
            .battle_round
            .orders
            .iter()
            .enumerate()
            .map(|(slot, order)| {
                order
                    .as_ref()
                    .filter(|_| !self.fighter_reversed(Selected::Party(slot as u8)))
                    .map(Order::view)
            })
            .collect();
        json!({
            "phase": "battle", "finished": false,
            "bgm": self.bgm, "sounds": self.sounds,
            "battle_hands": hands, "battle_orders": orders, "battle_round": self.battle_round.number,
            "can_escape": self.can_escape(self.battle.as_ref().unwrap()),
        })
    }

    pub(super) fn activate_wsn_companion(
        &mut self,
        battle: &Battle,
        id: u32,
        timing: CompanionStart,
    ) -> Result<(), String> {
        let actor = Selected::Companion(id);
        if matches!(timing, CompanionStart::NextRound)
            || (matches!(timing, CompanionStart::CurrentRound) && self.battle_round.queue.is_some())
            || self.battle_round.end_event_started
            || !self.fighter_matches(actor, battle, LifeStatus::Alive)?
        {
            return Ok(());
        }
        self.battle_round.companions.push(id);
        self.battle_round.recruited_this_round.push(id);
        if self.battle_round.queue.is_some() {
            // Reboot appends a recruit to the fighters that still get to act.
            let enemies = self.living_enemies(battle)?;
            let experimental = self.wsn_files.is_some() && crate::reboot_auto_selection();
            let mut plans = SelectionPlans::default();
            if experimental {
                // Py BattleEngine.set_action merges the initial three groups
                // (including their beasts) into priorityacts. Executed orders
                // remain until clear_action or the round ends. Legacy saves
                // cannot reconstruct executed orders: retain their queue-only fallback.
                if let Some(history) = &self.battle_round.priority_history {
                    plans = SelectionPlans::from_history(history);
                } else {
                    let queue = self.battle_round.queue.as_ref().unwrap().clone();
                    let history = queue.iter().filter(|action| !self.battle_round.cancelled.contains(&action.actor))
                        .cloned().collect::<Vec<_>>().iter().flat_map(|action| self.action_priority_entries(action, true)).collect::<Vec<_>>();
                    plans = SelectionPlans::from_history(&history);
                    self.battle_round.priority_history = Some(history);
                }
            }
            let mut actions = self.beast_round_actions(actor, &mut plans)?;
            if let Some(action) = self.cast_round_action(actor, &[], &enemies, &mut plans)? {
                self.apply_action_bonuses(&action)?;
                actions.push(action);
            }
            if experimental {
                let entries = actions.iter().flat_map(|action| self.action_priority_entries(action, false)).collect::<Vec<_>>();
                self.battle_round.priority_history.as_mut().unwrap().extend(entries);
            }
            self.battle_round.queue.as_mut().unwrap().extend(actions);
        }
        Ok(())
    }

    fn diagnostic_cast_targets(&mut self,actor:Selected,card:&BattleCard,battle:&Battle)->Result<Vec<Value>,String>{
        let to_value=|target:Option<Selected>|crate::debug_trace::target_id(target);
        match card{
            BattleCard::Item{..}|BattleCard::Skill{..}=>{
                let selection=self.cast_state(actor)?.card(card).filter(|c|c.available()).map(|c|c.selection.clone());
                let Some(selection)=selection else{return Ok(vec![]);};
                if self.card_targets(actor,&selection.effect,None).is_ok(){return Ok(vec![Value::Null]);}
                let candidates=self.card_candidates(actor,selection.effect.target)?;
                Ok(candidates.into_iter().filter(|target|self.card_targets(actor,&selection.effect,Some(*target)).is_ok()).map(|t|to_value(Some(t))).collect())
            }
            // Custom skin actions may have a different target definition.
            // They are intentionally not offered without a cached definition.
            BattleCard::Action(id) if crate::material::skin_definition_revision().is_none()=>{
                match id{
                    0|5|6=>Ok(vec![Value::Null]),
                    1..=4 if matches!(actor,Selected::Enemy(_))=>Ok(self.status.iter().enumerate().filter(|(slot,status)|status.matches_life_status(LifeStatus::Alive)&&!self.fighter_reversed(Selected::Party(*slot as u8))).map(|(slot,_)|to_value(Some(Selected::Party(slot as u8)))).collect()),
                    1..=4=>Ok(self.living_enemies(battle)?.into_iter().map(|id|to_value(Some(Selected::Enemy(id)))).collect()),
                    _=>Ok(vec![])
                }
            }
            _=>Ok(vec![])
        }
    }
    fn diagnostic_override(&mut self,actor:Selected,battle:&Battle,plans:&mut SelectionPlans)->Result<Option<Option<QueuedAction>>,String>{
        let actor_value=crate::debug_trace::target_id(Some(actor));
        let Some(order)=crate::debug_diagnostics::take_override(&actor_value) else{return Ok(None);};
        let Some(index)=order["hand_index"].as_u64().and_then(|n|usize::try_from(n).ok()) else{return Ok(Some(None));};
        let card=self.cast_state(actor)?.deck.hand.get(index).cloned();
        let target=match order["target"]["kind"].as_str(){
            Some("party")=>order["target"]["slot"].as_u64().and_then(|n|u8::try_from(n).ok()).map(Selected::Party),
            Some("enemy")=>order["target"]["slot"].as_u64().and_then(|n|usize::try_from(n).ok()).map(Selected::Enemy),
            Some("companion")=>order["target"]["id"].as_u64().and_then(|n|u32::try_from(n).ok()).map(Selected::Companion),
            _=>None
        };
        let Some(card)=card.filter(|c|c.view()==order["card"]) else {
            crate::debug_diagnostics::record("action_cancel",json!({"actor":actor_value,"reason":"override_card_changed"}));return Ok(Some(None));
        };
        let valid=active(self.card_status(actor)?)&&self.diagnostic_cast_targets(actor,&card,battle)?.contains(&order["target"]);
        if !valid {crate::debug_diagnostics::record("action_cancel",json!({"actor":actor_value,"reason":"override_target_or_actor_changed"}));return Ok(Some(None));}
        let action=QueuedAction{actor,target,index,card};
        if self.wsn_files.is_some()&&crate::reboot_auto_selection(){self.register_experimental_action(&action,plans)?;}
        crate::debug_diagnostics::record("override_applied",json!({"actor":actor_value,"target":order["target"],"card":order["card"],"hand_index":index}));
        Ok(Some(Some(action)))
    }
    fn cast_round_action(
        &mut self,
        actor: Selected,
        living_party: &[usize],
        enemies: &[usize],
        plans: &mut SelectionPlans,
    ) -> Result<Option<QueuedAction>, String> {
        let experimental = self.wsn_files.is_some() && crate::reboot_auto_selection();
        let allowed = self.experimental_actions(actor);
        let cast = self.cast_state(actor)?;
        if !active(&cast.status) {
            return Ok(None);
        }
        if cast.deck.hand.is_empty() {
            cast.draw(matches!(actor, Selected::Enemy(_)), experimental, allowed);
        }
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("hand",json!({"actor":crate::debug_trace::target_id(Some(actor)),"cards":cast.deck.hand.iter().map(BattleCard::view).collect::<Vec<_>>()}));}
        if experimental {
            let hand = cast.deck.hand.clone();
            return Ok(self.experimental_order(actor, &hand, plans)?.map(|order| QueuedAction {
                actor, target: order.target, index: order.hand_index, card: hand[order.hand_index].clone(),
            }));
        }
        let fallback = if matches!(actor, Selected::Enemy(_)) {
            auto_order(&cast.deck, living_party, |slot| Selected::Party(slot as u8), actor)
        } else {
            auto_order(&cast.deck, enemies, Selected::Enemy, actor)
        };
        let equipped: Vec<_> = cast
            .deck
            .hand
            .iter()
            .enumerate()
            .filter_map(|(index, card)| {
                cast.card(card)
                    .filter(|card| card.available())
                    .map(|card| (index, card.selection.clone()))
            })
            .collect();
        let mut order = None;
        for (hand_index, card) in equipped {
            if let Some(target) = self.auto_card_target(actor, &card)? {
                order = Some(Order { hand_index, target });
                break;
            }
        }
        let Some(order) = order.or(fallback) else {
            return Ok(None);
        };
        Ok(Some(QueuedAction {
            actor,
            target: order.target,
            index: order.hand_index,
            card: self.cast_state(actor)?.deck.hand[order.hand_index].clone(),
        }))
    }

    fn beast_round_actions(&mut self, actor: Selected, plans: &mut SelectionPlans) -> Result<Vec<QueuedAction>, String> {
        let status = self.card_status(actor)?.clone();
        let beasts = self.beasts_mut(actor)?.clone();
        let mut actions = Vec::new();
        for (index, beast) in beasts.into_iter().enumerate() {
            if !beast.beast_invokes(&status) {
                continue;
            }
            let target = if self.wsn_files.is_some() && crate::reboot_auto_selection() {
                self.experimental_beast_target(actor, &beast.selection, plans)?
            } else { self.auto_card_target(actor, &beast.selection)? };
            if let Some(target) = target {
                actions.push(QueuedAction {
                    actor,
                    target,
                    index,
                    card: BattleCard::Beast {
                        slot: index as u32,
                        name: beast.selection.name.into(),
                    },
                });
            }
        }
        Ok(actions)
    }

    fn apply_action_bonuses(&mut self, action: &QueuedAction) -> Result<(), String> {
        if matches!(action.card, BattleCard::Action(7)) && !matches!(action.actor, Selected::Enemy(_)) { return Ok(()); }
        let bonuses = match action.card {
            BattleCard::Action(id) => {
                let level=self.card_status(action.actor)?.level;
                if let Some(card)=wsn_content::skin_action_selection(id,level)? {
                    Some(card.effect.enhancements)
                } else if id == 7 && self.wsn_files.is_some() && matches!(action.actor, Selected::Enemy(_)) {
                    Some([-5, -5, 0])
                } else { BattleCard::action_bonus(id) }
            },
            BattleCard::Item { .. } | BattleCard::Skill { .. } => match action.actor {
                Selected::Party(slot) => self
                    .party_battle_card(usize::from(slot), &action.card)
                    .ok()
                    .map(|card| card.effect.enhancements),
                Selected::Enemy(_) | Selected::Companion(_) => self
                    .cast_state(action.actor)?
                    .card(&action.card)
                    .map(|card| card.selection.effect.enhancements),
            },
            _ => None,
        };
        if let Some(bonuses) = bonuses {
            self.battle_round.enhancements.insert(action.actor, bonuses);
        }
        Ok(())
    }

    fn queue_battle_round(&mut self, battle: &Battle) -> Result<(), String> {
        let enemies = self.living_enemies(battle)?;
        let living_party: Vec<_> = self
            .status
            .iter()
            .enumerate()
            .filter_map(|(index, status)| {
                (status.matches_life_status(LifeStatus::Alive)
                    && !self.fighter_reversed(Selected::Party(index as u8)))
                .then_some(index)
            })
            .collect();
        let mut actions = Vec::new();
        let mut initiatives = HashMap::new();
        let mut plans = SelectionPlans::default();
        let mut friend_plans = SelectionPlans::default();
        let mut enemy_plans = SelectionPlans::default();
        let experimental = self.wsn_files.is_some() && crate::reboot_auto_selection();
        for &slot in &living_party {
            let actor = Selected::Party(slot as u8);
            let initiative = self.fighter_profile(actor).initiative();
            initiatives.insert(actor, initiative);
            if !active(&self.status[slot]) {
                continue;
            }
            if let Some(order) = &self.battle_round.orders[slot] {
                let card = self.battle_decks[slot].hand[order.hand_index].clone();
                actions.push((
                    initiative,
                    QueuedAction {
                        actor: Selected::Party(slot as u8),
                        target: order.target,
                        index: order.hand_index,
                        card,
                    },
                ));
            }
        }
        if experimental {
            for (_, action) in &actions { self.register_experimental_action(action, &mut plans)?; }
        }
        let companions = self.battle_round.companions.clone();
        let mut cast_members: Vec<_> = enemies.iter().copied().map(Selected::Enemy)
            .chain(companions.iter().copied().map(Selected::Companion)).collect();
        if experimental { cast_members.sort_by_key(|actor| matches!(actor, Selected::Enemy(_))); }
        for actor in cast_members {
            let initiative = self.fighter_profile(actor).initiative();
            initiatives.insert(actor, initiative);
            let group = if !experimental { &mut plans } else if matches!(actor, Selected::Enemy(_)) { &mut enemy_plans } else { &mut friend_plans };
            let selection=if let Some(order)=self.diagnostic_override(actor,battle,group)?{order}else{self.cast_round_action(actor,&living_party,&enemies,group)?};
            if let Some(action)=selection{actions.push((initiative,action));}

        }
        if self.wsn_files.is_some() {
            // Reboot lets visible fighters use beasts even when they cannot act.
            let actors = (0..self.party_size)
                .map(Selected::Party)
                .chain((0..battle.enemies.len()).map(Selected::Enemy));
            for actor in actors {
                if !initiatives.contains_key(&actor) && self.fighter_present(actor, battle)? {
                    initiatives.insert(actor, self.fighter_profile(actor).initiative());
                }
            }
        }
        crate::debug_diagnostics::clear_overrides();
        let mut fighters: Vec<_> = initiatives.into_iter().collect();
        if self.wsn_files.is_some() && crate::reboot_auto_selection() {
            // Keep selection deterministic in party/enemy/companion order,
            // independently of the later initiative sort.
            fighters.sort_by_key(|(actor, _)| match actor {
                Selected::Party(slot) => (0, usize::from(*slot)),
                Selected::Enemy(index) => (2, *index),
                Selected::Companion(id) => (1, companions.iter().position(|member| member == id).unwrap_or(usize::MAX)),
            });
        }
        for (actor, initiative) in fighters {
            let group = if !experimental { &mut plans } else { match actor {
                Selected::Party(_) => &mut plans,
                Selected::Enemy(_) => &mut enemy_plans,
                Selected::Companion(_) => &mut friend_plans,
            }};
            actions.extend(
                self.beast_round_actions(actor, group)?
                    .into_iter()
                    .map(|action| (initiative, action)),
            );
        }
        // On equal initiative Reboot takes the later fighter first and uses their beasts first.
        actions.sort_by_key(|(initiative, action)| {
            let fighter_order = match action.actor {
                Selected::Party(slot) => usize::from(slot),
                Selected::Enemy(index) => usize::from(self.party_size) + index,
                Selected::Companion(id) => {
                    usize::from(self.party_size)
                        + battle.enemies.len()
                        + companions.iter().position(|&member| member == id).unwrap()
                }
            };
            let late_order = match action.actor {
                Selected::Companion(id) => self
                    .battle_round
                    .recruited_this_round
                    .iter()
                    .position(|&member| member == id),
                _ => None,
            };
            // Reboot appends recruits after the fighters already ordered for this round.
            let order = late_order.map_or(
                (
                    false,
                    std::cmp::Reverse(*initiative),
                    std::cmp::Reverse(fighter_order),
                ),
                |index| {
                    (
                        true,
                        std::cmp::Reverse(0),
                        std::cmp::Reverse(usize::MAX - index),
                    )
                },
            );
            (
                order,
                !matches!(action.card, BattleCard::Beast { .. }),
                action.index,
            )
        });
        self.battle_round.enhancements.clear();
        for (_, action) in &actions {
            self.apply_action_bonuses(action)?;
        }
        if experimental {
            self.battle_round.priority_history = Some(actions.iter().flat_map(|(_, action)| self.action_priority_entries(action, true)).collect());
        }
        if crate::debug_diagnostics::active(){for (index,(initiative,act)) in actions.iter().enumerate(){
            crate::debug_diagnostics::record("queued_action",json!({"order":index,"initiative":initiative,"actor":crate::debug_trace::target_id(Some(act.actor)),"target":crate::debug_trace::target_id(act.target),"card":act.card.view(),"hand_index":act.index}));
        }}
        self.battle_round.queue = Some(actions.into_iter().map(|(_, action)| action).collect());
        Ok(())
    }

    pub(super) fn resolve_battle_round(
        &mut self,
        battle: &Battle,
    ) -> Result<(Option<bool>, Option<Roots>), String> {
        let wsn = self.wsn_files.is_some();
        if !wsn || self.battle_round.queue.is_none() || self.battle_round.end_event_started {
            if let Some(won) = self.battle_result(battle)? {
                return Ok((Some(won), None));
            }
        } else if self.living_enemies(battle)?.is_empty() {
            // A card event can suspend the round before its action finishes.
            if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("battle_result",json!({"won":true,"reason":"no_living_enemies"}));}
            return Ok((Some(true), None));
        }
        if self.battle_round.queue.is_none() {
            self.queue_battle_round(battle)?;
        }
        while let Some(mut action) = self.battle_round.queue.as_mut().unwrap().pop_front() {
            let beast = matches!(action.card, BattleCard::Beast { .. });
            if crate::debug_diagnostics::active(){crate::debug_diagnostics::action(json!({"actor":crate::debug_trace::target_id(Some(action.actor)),"target":crate::debug_trace::target_id(action.target),"card":action.card.view(),"hand_index":action.index}));}
            if !beast && self.battle_round.cancelled.contains(&action.actor) {
                if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("action_cancel",json!({"actor":crate::debug_trace::target_id(Some(action.actor)),"reason":"cancelled"}));}
                continue;
            }
            let can_act = if beast {
                self.fighter_present(action.actor, battle)?
            } else {
                self.fighter_matches(action.actor, battle, LifeStatus::Active)?
            };
            if !can_act {
                if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("action_cancel",json!({"actor":crate::debug_trace::target_id(Some(action.actor)),"reason":"cannot_act"}));}
                continue;
            }
            if let (Selected::Party(slot), false) = (action.actor, beast) {
                let slot = usize::from(slot);
                let Some(order) = &self.battle_round.orders[slot] else {
                    if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("action_cancel",json!({"actor":crate::debug_trace::target_id(Some(action.actor)),"reason":"order_removed"}));}
                    continue;
                };
                action.index = order.hand_index;
                action.card = self.battle_decks[slot].hand[action.index].clone();
            }
            if let Some(event) = self.execute_battle_action(action, battle)? {
                return Ok((None, Some(event)));
            }
            if let Some(event) = self.enemy_death_event(false)? {
                return Ok((None, Some(event)));
            }
            if wsn {
                if self.living_enemies(battle)?.is_empty() {
                    if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("battle_result",json!({"won":true,"reason":"no_living_enemies"}));}
                    return Ok((Some(true), None));
                }
            } else if let Some(won) = self.battle_result(battle)? {
                return Ok((Some(won), None));
            }
        }
        if wsn && !std::mem::replace(&mut self.battle_round.end_event_started, true) {
            self.selected = None;
            if let Some(event) = battle.event(6) {
                return Ok((None, Some(event)));
            }
        }
        if !std::mem::replace(&mut self.battle_round.time_elapsed, true) {
            if wsn {
                if let Some(won) = self.battle_result(battle)? {
                    return Ok((Some(won), None));
                }
                self.battle_round.orders.fill(None);
                self.battle_round.priority_history = None;
                self.battle_round.enhancements.clear();
                for deck in &mut self.battle_decks {
                    deck.used = None;
                }
                for cast in self.enemy_states.values_mut() {
                    cast.deck.used = None;
                }
                for companion in &mut self.classic_companions.0 {
                    companion.state.deck.used = None;
                }
            }
            self.elapse_party_time();
            let mut companion_changes = Vec::new();
            for companion in &mut self.classic_companions.0 {
                if !companion.state.status.vanished && !companion.state.withdrawn {
                    let before = companion.state.status.hp();
                    companion.state.elapse_time(Some(companion.profile));
                    if crate::numeric_display() {
                        companion_changes.push((companion.id, before, companion.state.status.hp()));
                    }
                }
            }
            for (id, before, after) in companion_changes {
                let target = Selected::Companion(id);
                if !self.fighter_reversed(target) {
                    self.record_life_change(target, before, after);
                }
            }
            for (index, enemy) in battle.enemies.iter().enumerate() {
                if self.enemy_visible(index, enemy)? {
                    let profile = self.classic.then_some(enemy.profile);
                    let status = self.enemy_state(index)?;
                    let before = status.status.hp();
                    status.elapse_time(profile);
                    let after = status.status.hp();
                    let target = Selected::Enemy(index);
                    if !self.fighter_reversed(target) {
                        self.record_life_change(target, before, after);
                    }
                }
            }
        }
        if let Some(event) = self.enemy_death_event(false)? {
            return Ok((None, Some(event)));
        }
        Ok((self.battle_result(battle)?, None))
    }

    fn fighter_matches(
        &mut self,
        fighter: Selected,
        battle: &Battle,
        condition: LifeStatus,
    ) -> Result<bool, String> {
        Ok(self.fighter_present(fighter, battle)?
            && self.card_status(fighter)?.matches_life_status(condition))
    }

    fn fighter_present(&mut self, fighter: Selected, battle: &Battle) -> Result<bool, String> {
        if self.fighter_reversed(fighter) || self.fighter_vanished(fighter) {
            return Ok(false);
        }
        Ok(match fighter {
            Selected::Party(_) => true,
            Selected::Enemy(index) => self.enemy_visible(index, &battle.enemies[index])?,
            Selected::Companion(id) => self
                .classic_companions
                .get(id)
                .is_some_and(|cast| !cast.state.withdrawn),
        })
    }

    pub(super) fn fighter_mut(
        &mut self,
        fighter: Selected,
    ) -> Result<(&mut MemberStatus, &mut BattleDeck), String> {
        Ok(match fighter {
            Selected::Party(slot) => {
                let slot = usize::from(slot);
                (&mut self.status[slot], &mut self.battle_decks[slot])
            }
            Selected::Enemy(_) | Selected::Companion(_) => {
                let cast = self.cast_state(fighter)?;
                (&mut cast.status, &mut cast.deck)
            }
        })
    }

    fn execute_battle_action(
        &mut self,
        action: QueuedAction,
        battle: &Battle,
    ) -> Result<Option<Roots>, String> {
        let card = &action.card;
        // An old checkpoint may still contain an order for the previously
        // exposed runaway action. Never apply its VanishTarget to a PC/friend.
        if matches!(card, BattleCard::Action(7)) && !matches!(action.actor, Selected::Enemy(_)) {
            if let Selected::Party(slot) = action.actor { self.battle_round.orders[usize::from(slot)] = None; }
            return Ok(None);
        }
        let mut log = json!({"actor": fighter_view(action.actor), "card": card.view()});
        if let Selected::Companion(id) = action.actor {
            if let Some(companion) = self.classic_companions.get(id) {
                log["actor"]["name"] = json!(companion.name);
            }
        }
        if let BattleCard::Beast { slot, .. } = card {
            let index = *slot as usize;
            let status = self.card_status(action.actor)?.clone();
            let Some(selection) = self
                .beasts_mut(action.actor)?
                .get(index)
                .filter(|beast| beast.beast_invokes(&status))
                .map(|beast| beast.selection.clone())
            else {
                return Ok(None);
            };
            let Ok(targets) = self.card_targets(action.actor, &selection.effect, action.target)
            else {
                return Ok(None);
            };
            // Py consumes the card after its event, including EffectBreak's
            // consumecard attribute. Keep native-format prepayment unchanged.
            let deferred = self.wsn_files.is_some();
            let stored = &mut self.beasts_mut(action.actor)?[index];
            let charge = deferred.then(|| card_play::RuntimeCharge::new(card_play::RuntimePocket::Beast, stored));
            if !deferred {
                stored.spend();
            }
            let roots = self.begin_card(action.actor, selection, targets, log, None, Some(card))?;
            self.card_activation.as_mut().unwrap().runtime_charge = charge;
            return Ok(Some(roots));
        }
        if let Selected::Party(slot) = action.actor {
            let slot = usize::from(slot);
            if let BattleCard::Item { slot: index, .. } | BattleCard::Skill { slot: index, .. } =
                card
            {
                let item = matches!(card, BattleCard::Item { .. });
                let Ok(selection) = self.party_battle_card(slot, card) else {
                    return Ok(None);
                };
                let Ok(targets) = self.card_targets(action.actor, &selection.effect, action.target)
                else {
                    return Ok(None);
                };
                self.battle_round.orders[slot] = None;
                if !item {
                    self.battle_decks[slot].hand.remove(action.index);
                }
                let roots =
                    self.begin_card(action.actor, selection, targets, log, None, Some(card))?;
                self.card_activation
                    .as_mut()
                    .unwrap()
                    .charge_to(slot, *index as usize, item);
                return Ok(Some(roots));
            }
        }
        if matches!(action.actor, Selected::Enemy(_) | Selected::Companion(_)) {
            if let BattleCard::Item { .. } | BattleCard::Skill { .. } = card {
                let Some(selection) = self
                    .cast_state(action.actor)?
                    .card(card)
                    .filter(|card| card.available())
                    .map(|card| card.selection.clone())
                else {
                    return Ok(None);
                };
                let Ok(targets) = self.card_targets(action.actor, &selection.effect, action.target)
                else {
                    return Ok(None);
                };
                let deferred = self.wsn_files.is_some();
                let cast = self.cast_state(action.actor)?;
                let stored = match card {
                    BattleCard::Item { slot, .. } => &mut cast.item_cards[*slot as usize],
                    BattleCard::Skill { slot, .. } => &mut cast.skill_cards[*slot as usize],
                    _ => unreachable!(),
                };
                let pocket = if matches!(card, BattleCard::Skill { .. }) {
                    card_play::RuntimePocket::Skill
                } else { card_play::RuntimePocket::Item };
                let charge = deferred.then(|| card_play::RuntimeCharge::new(pocket, stored));
                if !deferred {
                    stored.spend();
                }
                if matches!(card, BattleCard::Skill { .. }) || stored.uses == Some(0) {
                    cast.deck.hand.remove(action.index);
                }
                let roots =
                    self.begin_card(action.actor, selection, targets, log, None, Some(card))?;
                self.card_activation.as_mut().unwrap().runtime_charge = charge;
                return Ok(Some(roots));
            }
        } else if let Selected::Party(slot) = action.actor {
            self.battle_round.orders[usize::from(slot)] = None;
        }
        if let BattleCard::Action(id)=card {
            let actor_level=self.card_status(action.actor)?.level;
            let mut selection = wsn_content::skin_action_selection(*id,actor_level)?;
            if selection.is_none() && *id == 7 && self.wsn_files.is_some() && self.experimental_action_allowed(action.actor, *id) {
                selection = Some(wsn_content::default_runaway_selection(actor_level)?);
            }
            if let Some(selection)=selection {
                let Ok(targets)=self.card_targets(action.actor,&selection.effect,action.target) else{return Ok(None);};
                let (_, deck)=self.fighter_mut(action.actor)?;
                if *id != 0 {
                    let used=deck.hand.remove(action.index);
                    if *id>0{deck.talon.insert(0,used);}
                }
                return self.begin_card(action.actor,selection,targets,log,None,Some(card)).map(Some);
            }
        }
        let used = if let BattleCard::Action(id) = card {
            Some(WsnSelectedCard::action(*id).held(action.actor, Some(card)))
        } else {
            None
        };
        if self.card_cue_visible(action.actor) {
            if let (Some(header), Some(name)) = (used.as_ref(), log["card"]["name"].as_str()) {
                let art = self.card_portrait(header);
                self.record_card_use(action.actor, name, "action", art.as_ref());
            }
        }
        let (actor_status, deck) = self.fighter_mut(action.actor)?;
        deck.used = used;
        let actor_level = i32::from(actor_status.level);
        let action_bonus = actor_status.enhancement(Enhancement::Action);
        if !matches!(card, BattleCard::Action(0) | BattleCard::Item { .. }) {
            let used = deck.hand.remove(action.index);
            if matches!(used, BattleCard::Action(1..)) {
                deck.talon.insert(0, used);
            }
        }
        if matches!(card, BattleCard::Action(0)) {
            deck.discard_hand = true;
            self.record_card_effect(event_effect::EffectVisual::Reverse, action.actor, "applied");
        }
        if let (BattleCard::Action(id @ 1..=4), Some(target)) = (card, action.target) {
            log["target"] = fighter_view(target);
            if self.fighter_matches(target, battle, LifeStatus::Alive)? {
                let visible = self.card_cue_visible(target);
                let cue_before = if visible { self.cue_status(target) } else { None };
                let actor = self.fighter_profile(action.actor);
                let defender = self.fighter_profile(target);
                let bonuses = self.defense_cards(target)?;
                let (status, deck) = self.fighter_mut(target)?;
                let (aptitude, accuracy, power) = actor.attack(*id);
                let aptitude = aptitude + action_bonus;
                let avoid = defender.avoidance(status, &bonuses);
                let immune = defender.blocks_effect(EffectAttribute::Physical, status)
                    || (power == 0 && defender.blocks_element(MotionElement::Mind));
                let defended = active(status)
                    && match avoid {
                        10.. => true,
                        ..=-10 => false,
                        _ => wins_check(
                            i32::from(status.level)
                                + half_aptitude(defender.agility + defender.cautious + avoid),
                            actor_level + half_aptitude(aptitude) + accuracy,
                        ),
                    };
                let before = status.hp();
                if immune {
                    log["effect"] = json!("immune");
                } else if defended {
                    log["effect"] = json!("avoided");
                } else if power == 0 {
                    deck.next_cards.push_back(NextDraw::Action(-1));
                    log["effect"] = json!("confusion");
                } else {
                    let bonus = (aptitude + 1).div_euclid(2);
                    let amount = ((power * (actor_level + bonus) + 1) / 2).max(1);
                    log["damage"] = json!(status.damage_with_defense(
                        amount as u32,
                        defender.defense(status, &bonuses),
                        false,
                    ));
                }
                let after = status.hp();
                if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("target_effect",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":before,"after_hp":after,"immune":immune,"avoided":defended,"avoidance":avoid,"attacker_total":actor_level+half_aptitude(aptitude)+accuracy,"defender_total":i32::from(status.level)+half_aptitude(defender.agility+defender.cautious+avoid)}));}
                if !immune && !defended {
                    // The default action cards specify horizontal for the three
                    // attacks, and vertical for the fourth action (feint).
                    let visual = if *id == 4 {
                        event_effect::EffectVisual::Vertical
                    } else {
                        event_effect::EffectVisual::Horizontal
                    };
                    self.record_card_effect(visual, target, "applied");
                }
                self.record_card_result(target, visible,
                    if immune { "no_effect" } else if defended { "avoided" } else if power == 0 || before != after { "applied" } else { "no_effect" },
                    if after < before { Some("damage") } else { None },
                    immune.then_some("immune"), Some(if *id == 4 { event_effect::EffectVisual::Vertical } else { event_effect::EffectVisual::Horizontal }), cue_before);
                self.record_life_change(target, before, after);
            } else {
                log["effect"] = json!("target_inactive");
            }
        }
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("action_result",log.clone());}
        self.battle_round.actions.push(log);
        Ok(None)
    }

    pub(super) fn beasts_mut(&mut self, actor: Selected) -> Result<&mut Vec<CombatCard>, String> {
        Ok(match actor {
            Selected::Party(slot) => self.party_beasts.entry(slot).or_default(),
            Selected::Enemy(_) | Selected::Companion(_) => &mut self.cast_state(actor)?.beasts,
        })
    }

    pub(super) fn fighter_profile(&self, fighter: Selected) -> BattleProfile {
        match fighter {
            Selected::Party(slot) if self.classic => BattleProfile::for_member(
                self.inn_state
                    .party
                    .members
                    .as_ref()
                    .and_then(|members| members.get(usize::from(slot))),
            ),
            Selected::Party(_) => BattleProfile::default(),
            Selected::Enemy(index) => self
                .battle
                .as_ref()
                .map_or_else(BattleProfile::default, |battle| {
                    battle.enemies[index].profile
                }),
            Selected::Companion(id) => self
                .classic_companions
                .get(id)
                .map_or_else(BattleProfile::default, |cast| cast.profile),
        }
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct QueuedAction {
    actor: Selected,
    target: Option<Selected>,
    index: usize,
    card: BattleCard,
}

impl CastState {
    fn elapse_time(&mut self, classic_profile: Option<BattleProfile>) {
        if classic_profile.is_some() && self.coupons.contains_key("：Ｒ") {
            return;
        }
        self.status
            .elapse_turn(classic_profile.map_or(6, |profile| profile.aptitude(4, 1)));
        event::elapse_timed_coupons(&mut self.coupons);
        if classic_profile.is_some() {
            dismiss_unconscious_summons(&mut self.beasts, &self.status);
        }
    }

    pub(super) fn card(&self, card: &BattleCard) -> Option<&CombatCard> {
        match card {
            BattleCard::Item { slot, .. } => self.item_cards.get(*slot as usize),
            BattleCard::Skill { slot, .. } => self.skill_cards.get(*slot as usize),
            _ => None,
        }
    }

    pub(super) fn deck_skills(&self) -> Vec<BattleCard> {
        self.skill_cards
            .iter()
            .enumerate()
            .flat_map(|(slot, card)| {
                std::iter::repeat_n(
                    BattleCard::Skill {
                        slot: slot as u32,
                        name: card.selection.name.as_str().into(),
                    },
                    card.uses.unwrap_or(0) as usize,
                )
            })
            .collect()
    }

    fn draw(&mut self, enemy: bool, experimental: bool, allowed: [bool; 9]) {
        let items: Vec<_> = self
            .items
            .iter()
            .filter(|card| self.card(card).is_some_and(|card| card.uses != Some(0)))
            .cloned()
            .collect();
        if self.deck.talon.is_empty() && self.deck.hand.is_empty() {
            self.deck
                .prepare(&self.status, &items, self.deck_skills(), enemy, DrawPolicy::for_status(&self.status, allowed, experimental));
        } else {
            let added = self.deck.sync_skills(
                self.skill_cards.iter().enumerate().map(|(slot, card)| {
                    (slot, card.selection.name.as_str(), card.uses.unwrap_or(0))
                }),
            );
            if added && experimental { self.deck.shuffle(); }
            if !enemy && (crate::material::skin_definition_revision().is_some() || experimental) { self.deck.remove_runaway(); }
            self.deck.draw_with_policy(self.status.level, &items, DrawPolicy::for_status(&self.status, allowed, experimental));
        }
    }
}

fn active(status: &MemberStatus) -> bool {
    status.matches_life_status(LifeStatus::Active)
}

fn auto_order(
    deck: &BattleDeck,
    targets: &[usize],
    fighter: impl Fn(usize) -> Selected,
    actor: Selected,
) -> Option<Order> {
    if crate::material::has_skin_actions() {
        // Preserve the old automatic-order preference for offensive cards,
        // but honor a skin card's actual target when selecting an action.
        for range in [1i8..=3,4..=6,0..=0,-1..=-1,7..=7]{
            for (index,card) in deck.hand.iter().enumerate(){
                let BattleCard::Action(id)=card else{continue;};
                if !range.contains(id) || (*id==7 && !matches!(actor,Selected::Enemy(_))){continue;}
                let target = if let Ok(Some(card))=wsn_content::skin_action_selection(*id,1){
                    card.effect.target(true).ok()
                } else if crate::material::skin_action(*id).is_some(){None}
                else if (1..=4).contains(id){Some("enemy")} else if *id!=7 {Some("none")} else {None};
                let chosen=match target {
                    Some("none")=>None,
                    Some("ally")=>Some(actor),
                    Some("enemy"|"either") if !targets.is_empty()=>Some(fighter(targets[random_below(targets.len() as u32) as usize])),
                    _=>continue,
                };
                return Some(Order{hand_index:index,target:chosen});
            }
        }
        return None;
    }
    if !targets.is_empty() {
        if let Some(hand_index) = deck
            .hand
            .iter()
            .position(|card| matches!(card, BattleCard::Action(1..=3)))
        {
            let enemy = targets[random_below(targets.len() as u32) as usize];
            return Some(Order {
                hand_index,
                target: Some(fighter(enemy)),
            });
        }
    }
    deck.hand
        .iter()
        .position(|card| matches!(card, BattleCard::Action(0)))
        .map(|hand_index| Order {
            hand_index,
            target: None,
        })
}

pub(super) fn fighter_view(fighter: Selected) -> Value {
    match fighter {
        Selected::Party(slot) => json!({"side": "party", "id": slot}),
        Selected::Enemy(index) => json!({"side": "enemy", "id": index}),
        Selected::Companion(id) => json!({"side": "companion", "id": id}),
    }
}

fn roll_2d6() -> i32 {
    (random_below(6) + random_below(6) + 2) as i32
}

fn wins_check(defender: i32, attacker: i32) -> bool {
    let roll = roll_2d6();
    let attacker_roll=if roll!=2&&roll!=12{Some(roll_2d6())}else{None};
    let won=roll==12||attacker_roll.is_some_and(|r|defender+roll>=attacker+r);
    if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("check_roll",json!({"roll":roll,"attacker_roll":attacker_roll,"defender_total":defender,"attacker_total":attacker,"defended":won}));}
    won
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) enum BattleCard {
    Action(i8),
    Item { slot: u32, name: Rc<str> },
    Skill { slot: u32, name: Rc<str> },
    Beast { slot: u32, name: Rc<str> },
}

impl BattleCard {
    fn action_bonus(id: i8) -> Option<[i32; 3]> {
        match id { 5 => Some([0, 0, 5]), 6 => Some([5, 0, 0]), _ => None }
    }

    fn valid_checkpoint(&self) -> bool {
        !matches!(self, Self::Action(id) if !(-1..=7).contains(id))
    }

    fn keep_after_pocket_removal(&mut self, removal: PocketRemoval) -> bool {
        let (slot, kind) = match self {
            Self::Item { slot, .. } => (slot, PocketKind::Item),
            Self::Skill { slot, .. } => (slot, PocketKind::Skill),
            _ => return true,
        };
        let Some(index) = removal.rebase(kind, *slot as usize) else {
            return false;
        };
        *slot = index as u32;
        true
    }

    pub(super) fn action_name(id: i8) -> &'static str {
        [
            "混乱",
            "カード交換",
            "攻撃",
            "渾身の一撃",
            "会心の一撃",
            "フェイント",
            "防御",
            "見切り",
            "逃走",
        ][(id + 1) as usize]
    }

    fn view(&self) -> Value {
        match self {
            Self::Action(id) => json!({"kind": "action", "id": id, "name": crate::material::skin_action(*id).map_or_else(|| Self::action_name(*id).to_owned(),|card|card.name)}),
            Self::Item { slot, name } => {
                json!({"kind": "item", "slot": slot, "name": name.as_ref()})
            }
            Self::Skill { slot, name } => {
                json!({"kind": "skill", "slot": slot, "name": name.as_ref()})
            }
            Self::Beast { slot, name } => {
                json!({"kind": "beast", "slot": slot, "name": name.as_ref()})
            }
        }
    }
}

fn equipped_battle_items(member: Option<&Member>) -> Vec<BattleCard> {
    member
        .into_iter()
        .flat_map(|member| &member.items)
        .enumerate()
        .map(|(slot, item)| BattleCard::Item {
            slot: slot as u32,
            name: item.name().into(),
        })
        .collect()
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) enum NextDraw {
    Action(i8),
    Skill,
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub(super) struct BattleDeck {
    next_cards: std::collections::VecDeque<NextDraw>,
    pub(super) discard_hand: bool,
    pub(super) used: Option<WsnSelectedCard>,
    pub(super) hand: Vec<BattleCard>,
    talon: Vec<BattleCard>,
}

impl BattleDeck {
    pub(super) fn valid_checkpoint(&self) -> bool {
        self.hand
            .iter()
            .chain(&self.talon)
            .all(BattleCard::valid_checkpoint)
            && self
                .next_cards
                .iter()
                .all(|card| !matches!(card, NextDraw::Action(id) if !(-1..=7).contains(id)))
            && self
                .used
                .as_ref()
                .and_then(|card| card.source.as_ref())
                .is_none_or(BattleCard::valid_checkpoint)
    }

    fn remove_pocket_card(&mut self, removal: PocketRemoval) -> Vec<usize> {
        let mut removed = Vec::new();
        let mut hand_index = 0;
        self.hand.retain_mut(|card| {
            let keep = card.keep_after_pocket_removal(removal);
            if !keep {
                removed.push(hand_index);
            }
            hand_index += 1;
            keep
        });
        self.talon
            .retain_mut(|card| card.keep_after_pocket_removal(removal));
        removed
    }

    fn sync_skills<'a>(&mut self, skills: impl Iterator<Item = (usize, &'a str, u32)>) -> bool {
        let mut remaining: Vec<_> = skills
            .map(|(slot, name, uses)| (slot, name, uses))
            .collect();
        let mut keep = |card: &BattleCard| {
            let BattleCard::Skill { slot, .. } = card else {
                return true;
            };
            let Some((_, _, uses)) = remaining.get_mut(*slot as usize) else {
                return false;
            };
            if *uses == 0 {
                return false;
            }
            *uses -= 1;
            true
        };
        self.hand.retain(&mut keep);
        self.talon.retain(&mut keep);
        let added = remaining.iter().any(|(_, _, uses)| *uses > 0);
        for (slot, name, uses) in remaining {
            let card = BattleCard::Skill {
                slot: slot as u32,
                name: name.into(),
            };
            self.talon.extend(std::iter::repeat_n(card, uses as usize));
        }
        added
    }

    pub(super) fn return_unspent_skill(&mut self, card: BattleCard) {
        debug_assert!(matches!(card, BattleCard::Skill { .. }));
        self.talon.insert(0, card);
    }

    // Py Character.adjust_action: inactivity requests a redraw, but Bind
    // alone does not clear explicit card-deal reservations.
    pub(super) fn adjust_reboot_status(&mut self, status: &MemberStatus) {
        if !active(status) { self.discard_hand = true; }
        if status.matches_life_status(LifeStatus::Unconscious) ||
            status.matches_life_status(LifeStatus::Paralyzed) ||
            status.matches_life_status(LifeStatus::Mentality(Mentality::Sleep)) {
            self.next_cards.clear();
        }
    }

    pub(super) fn apply(&mut self, motion: CharacterMotion) {
        match motion {
            CharacterMotion::DealCard(card) => self.next_cards.push_back(card),
            CharacterMotion::DiscardHand => self.discard_hand = true,
            _ => unreachable!("not a battle deck effect"),
        }
    }

    fn prepare(&mut self, status: &MemberStatus, items: &[BattleCard], skills: Vec<BattleCard>, enemy: bool, policy: Option<DrawPolicy>) {
        // SkinBase action-card distribution. Exchange is always available in the hand.
        self.talon = skills;
        for (index, count) in [40, 15, 5, 10, 15, 15, 5].into_iter().enumerate() {
            let id=(index+1) as i8;
            if id == 7 && !enemy && crate::material::skin_definition_revision().is_some() || policy.is_some_and(|policy| !policy.allows(id)) { continue; }
            let count=crate::material::skin_action(id).map_or(count,|card|card.copies);
            self.talon.extend(std::iter::repeat_n(BattleCard::Action(id),count));
        }
        self.draw_with_policy(status.level, items, policy);
    }

    fn remove_runaway(&mut self) {
        self.hand.retain(|card| !matches!(card, BattleCard::Action(7)));
        self.talon.retain(|card| !matches!(card, BattleCard::Action(7)));
        self.next_cards.retain(|draw| !matches!(draw, NextDraw::Action(7)));
    }

    fn take_reboot_draw(&mut self, draw: NextDraw, policy: DrawPolicy) -> Option<BattleCard> {
        match draw {
            NextDraw::Skill => self.talon.iter().position(|card| matches!(card, BattleCard::Skill { .. }))
                .map(|index| self.talon.remove(index)),
            NextDraw::Action(id) if !policy.allows(id) => None,
            NextDraw::Action(id) => {
                let card = BattleCard::Action(id);
                if let Some(index) = self.talon.iter().position(|entry| *entry == card) { self.talon.remove(index); }
                Some(card)
            }
        }
    }

    fn shuffle(&mut self) {
        for index in (1..self.talon.len()).rev() {
            let other = random_below(index as u32 + 1) as usize;
            self.talon.swap(index, other);
        }
    }

    #[cfg(test)]
    fn draw(&mut self, level: u8, items: &[BattleCard]) {
        self.draw_with_policy(level, items, None);
    }

    fn draw_with_policy(&mut self, level: u8, items: &[BattleCard], policy: Option<DrawPolicy>) {
        if let Some(policy) = policy {
            let allowed = |card: &BattleCard| !matches!(card, BattleCard::Action(id) if !policy.allows(*id));
            self.hand.retain(allowed);
            self.talon.retain(allowed);
        }
        if self.discard_hand || self.hand.is_empty() {
            self.talon.extend(
                self.hand.drain(..).filter(|card| {
                    matches!(card, BattleCard::Action(1..) | BattleCard::Skill { .. })
                }),
            );
            self.shuffle();
            if policy.is_none_or(|policy| policy.allows(0)) { self.hand.push(BattleCard::Action(0)); }
            self.hand.extend_from_slice(items);
            self.discard_hand = false;
        }
        let max = (usize::from(level).div_ceil(2) + 4).clamp(5, 12);
        if policy.is_some() && self.hand.len() > max {
            self.talon.extend(self.hand.split_off(max).into_iter().filter(|card|
                matches!(card, BattleCard::Action(1..) | BattleCard::Skill { .. })));
        } else { self.hand.truncate(max); }
        while self.hand.len() < max && !self.talon.is_empty() {
            let reserved = self.next_cards.pop_front();
            if let Some(policy) = policy {
                // Explicit Deal* motions outrank mental-state draws. If an
                // unavailable skill/action was reserved, fall back to the mind.
                let next = reserved.and_then(|draw| self.take_reboot_draw(draw, policy))
                    .or_else(|| policy.next(self).and_then(|draw| self.take_reboot_draw(draw, policy)))
                    .unwrap_or_else(|| self.talon.pop().unwrap());
                self.hand.push(next);
                continue;
            }
            let next = match reserved {
                Some(NextDraw::Action(id)) => {
                    let card = BattleCard::Action(id);
                    if let Some(index) = self.talon.iter().position(|entry| *entry == card) {
                        self.talon.remove(index);
                    }
                    card
                }
                Some(NextDraw::Skill) => {
                    match self
                        .talon
                        .iter()
                        .position(|card| matches!(card, BattleCard::Skill { .. }))
                    {
                        Some(index) => self.talon.remove(index),
                        None => self.talon.pop().unwrap(),
                    }
                }
                None => self.talon.pop().unwrap(),
            };
            self.hand.push(next);
        }
    }
}

const PLAYER_AUTO_ACTIONS: [bool; 9] = [true, true, true, true, true, true, true, true, false];

#[derive(Clone, Copy)]
struct DrawPolicy {
    mentality: Option<Mentality>,
    actions: [bool; 9],
}

impl DrawPolicy {
    fn for_status(status: &MemberStatus, actions: [bool; 9], experimental: bool) -> Option<Self> {
        experimental.then(|| Self {
            mentality: [Mentality::Panic, Mentality::Brave, Mentality::Overheat, Mentality::Confuse]
                .into_iter().find(|&mind| status.matches_life_status(LifeStatus::Mentality(mind))),
            actions,
        })
    }

    fn allows(self, id: i8) -> bool {
        (-1..=7).contains(&id) && self.actions[(id + 1) as usize]
    }

    fn random_action(self, ids: &[i8]) -> Option<NextDraw> {
        let available: Vec<_> = ids.iter().copied().filter(|&id| self.allows(id)).collect();
        (!available.is_empty()).then(|| NextDraw::Action(available[random_below(available.len() as u32) as usize]))
    }

    fn next(self, deck: &BattleDeck) -> Option<NextDraw> {
        match self.mentality? {
            Mentality::Panic => self.random_action(&[5, 6, 7]),
            Mentality::Overheat => self.random_action(&[2]),
            Mentality::Brave => {
                let skills = deck.talon.iter().filter(|card| matches!(card, BattleCard::Skill { .. })).count();
                if random_below(deck.talon.len() as u32) < skills as u32 { Some(NextDraw::Skill) }
                else { self.random_action(&[1, 2, 3]) }
            }
            Mentality::Confuse if random_below(3) > 0 => self.random_action(&[-1]),
            _ => None,
        }
    }
}

impl EventState {
    fn experimental_actions(&self, actor: Selected) -> [bool; 9] {
        match actor {
            Selected::Enemy(id) => self.battle.as_ref().and_then(|battle| battle.enemies.get(id)).map_or(PLAYER_AUTO_ACTIONS, |enemy| enemy.auto_actions),
            _ => PLAYER_AUTO_ACTIONS,
        }
    }

    pub(super) fn experimental_action_allowed(&self, actor: Selected, id: i8) -> bool {
        (-1..=7).contains(&id) && self.experimental_actions(actor)[(id + 1) as usize]
    }

    fn prepare_battle_hands(&mut self) -> Result<(), String> {
        let battle = self.battle.clone().ok_or("no NEXT battle")?;
        for (slot, (deck, status)) in self.battle_decks.iter_mut().zip(&self.status).enumerate() {
            let mut skills = Vec::new();
            let member = self
                .inn_state
                .party
                .members
                .as_ref()
                .map(|members| &members[slot]);
            if let Some(member) = member {
                for (index, skill) in member.skills.iter().enumerate() {
                    let card = BattleCard::Skill {
                        slot: index as u32,
                        name: skill.name.as_str().into(),
                    };
                    skills.extend(std::iter::repeat_n(
                        card,
                        usize::from(skill.remaining_uses.unwrap_or(0)),
                    ));
                }
            }
            deck.prepare(status, &equipped_battle_items(member), skills, false, DrawPolicy::for_status(status, PLAYER_AUTO_ACTIONS, self.wsn_files.is_some() && crate::reboot_auto_selection()));
            if !status.matches_life_status(LifeStatus::Active) {
                deck.discard_hand = true;
            }
        }
        for (index, enemy) in battle.enemies.iter().enumerate() {
            if self.enemy_visible(index, enemy)? {
                // Other enemies are loaded when their first round starts.
                if let Some(state) = self.enemy_states.get_mut(&index) {
                    if state.status.matches_life_status(LifeStatus::Active) {
                        state
                            .deck
                            .prepare(&state.status, &state.items, state.deck_skills(), true, DrawPolicy::for_status(&state.status, enemy.auto_actions, self.wsn_files.is_some() && crate::reboot_auto_selection()));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn battle_view(&mut self, battle: &Battle) -> Result<Value, String> {
        let mut enemies = Vec::new();
        let wsn_fixed = self.wsn_files.is_some() && !self.wsn_card_layout.saved.enemies.is_empty();
        let positions = if self.wsn_files.is_some() && (wsn_fixed || battle.auto_arrange) {
            let visible = self.wsn_visible_enemies(battle)?;
            self.wsn_enemy_positions(battle, &visible)
        } else { Vec::new() };
        for (id, enemy) in battle.enemies.iter().enumerate() {
            if !self.enemy_visible(id, enemy)? {
                continue;
            }
            let name = if enemy.name.contains(['%', '$']) {
                self.variables()?.expand_text(&enemy.name, true)
            } else {
                enemy.name.clone()
            };
            let mut view = json!({
                "id": id, "cast_id": enemy.cast_id, "name": name,
                "x": enemy.x, "y": enemy.y, "scale": enemy.scale,
                "portrait_slot": enemy.portrait_slot,
                "layer": self.classic_compatibility.card_layer(enemy.layer),
            });
            if let Some(pos) = positions.get(id) {
                view["x"] = json!(pos.x); view["y"] = json!(pos.y);
                view["scale"] = json!(pos.scale); view["layer"] = json!(pos.layer);
            }
            if !enemy.image.is_empty() {
                view["image"] = json!(enemy.image);
            }
            if !enemy.image_layers.is_empty() {
                view["image_layers"] = json!(crate::event::talk_portraits::expand_pc_layers(&enemy.image_layers, &self.inn_state.party));
            }
            let cast = self.enemy_states.get(&id).or(enemy.classic_state.as_ref());
            // NEXT can show the battle before it initializes the deck. Read an exposed
            // enemy's initial pocket without seeding the live state or dealing cards.
            let preview = if cast.is_none()
                && enemy.initial_status.condition_turns(TimedCondition::FaceUp) > 0
            {
                find_wid(&self.directory, enemy.cast_id, Header::Cast)
                    .ok()
                    .and_then(|wid| read_next_cast_state(&wid.bytes[wid.offset..]).ok())
                    .map(|(_, cast)| cast)
            } else {
                None
            };
            let cast = cast.or(preview.as_ref());
            let status = cast.map_or(&enemy.initial_status, |state| &state.status);
            let turns = status.condition_turns(TimedCondition::FaceUp);
            let reversed = cast.is_some_and(|state| state.coupons.contains_key("：Ｒ"));
            if reversed {
                view["reversed"] = json!(true);
            }
            if self.battle_round.number > 0 {
                view["active"] = json!(!reversed && status.matches_life_status(LifeStatus::Active));
                view["targetable"] =
                    json!(!reversed && status.matches_life_status(LifeStatus::Alive));
            }
            view["injury"] = json!(if status.matches_life_status(LifeStatus::Unconscious) {
                "unconscious"
            } else if status.matches_life_status(LifeStatus::HeavyInjured) {
                "heavy"
            } else if status.matches_life_status(LifeStatus::Injured) {
                "injured"
            } else {
                "healthy"
            });
            status.write_status_icons(&mut view);
            if turns > 0 {
                status.write_life_view(&mut view);
                if !reversed {
                    if crate::numeric_display() {
                        view["numeric_details"] = enemy.profile.numeric_view(status);
                    }
                    if let Some(cast) = cast {
                        view["owned_cards"] = json!(inventory::enemy_owned_cards(cast));
                    }
                }
            }
            if crate::numeric_debug() {
                // An additional read must not initialize a live deck, or
                // accidentally change the public fields of the normal view.
                let preview = if cast.is_none() {
                    find_wid(&self.directory, enemy.cast_id, Header::Cast)
                        .ok()
                        .and_then(|wid| read_next_cast_state(&wid.bytes[wid.offset..]).ok())
                        .map(|(_, cast)| cast)
                } else { None };
                let cast = cast.or(preview.as_ref());
                let status = cast.map_or(status, |cast| &cast.status);
                // Reversal does not alter HP presentation. It still excludes
                // detailed abilities and owned cards, even in debug mode.
                let mut debug = json!({"hp": status.hp(), "max_hp": status.max_hp()});
                if !reversed && !cast.is_some_and(|cast| cast.coupons.contains_key("：Ｒ")) {
                    debug["numeric_details"] = enemy.profile.numeric_view(status);
                    status.write_life_view(&mut debug);
                    if let Some(cast) = cast {
                        debug["owned_cards"] = json!(inventory::enemy_owned_cards(cast));
                    }
                }
                view["debug_details"] = debug;
            }
            enemies.push(view);
        }
        Ok(json!({
            "id": battle.id, "name": battle.name, "auto_arrange": battle.auto_arrange && !wsn_fixed,
            "enemies": enemies,
        }))
    }

    pub(super) fn enemy_visible(&mut self, index: usize, enemy: &Enemy) -> Result<bool, String> {
        Ok(!self.fighter_vanished(Selected::Enemy(index))
            && (enemy.flag.is_empty()
                || self
                    .variables()?
                    .flags
                    .get(&enemy.flag)
                    .is_some_and(|flag| flag.value)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::next_binary::read_card_effect;
    use super::*;

    #[test]
    fn defense_full_bonus_threshold_and_penalties() {
        let profile = BattleProfile::default();
        let cases: &[(&[i32], f64, u32)] = &[
            (&[5; 6], 9.84375, 198),
            (&[5; 7], 10.0, 200),
            (&[10], 10.0, 200),
            (&[10, 10], 15.0, 200),
            (&[10, -1], 9.0, 180),
            (&[10, 10, -10], 5.0, 100),
            (&[10, 10, -1], 14.0, 200),
            (&[5, 5, 5, 5, 5, 5, 5, -1], 9.0, 180),
            (&[5, 5, 5, 5, 5, 5, 5, 10, -1], 9.0, 180),
            (&[10, 5, 5, 5, 5, 5, 5, 5, -1], 14.0, 200),
        ];
        for &(values, expected_defense, expected_hp) in cases {
            let mut status = MemberStatus::for_cast(1, 200, 200, 0);
            let bonuses: Vec<_> = values.iter().map(|&value| [0, 0, value]).collect();
            let defense = profile.defense(&status, &bonuses);
            assert_eq!(defense, expected_defense, "{values:?}");
            status.damage_fixed_with_defense(200, defense, false);
            assert_eq!(status.hp(), expected_hp, "{values:?}");
        }
    }

    #[test]
    fn discarding_a_hand_preserves_items_and_pending_draws() {
        let item = BattleCard::Item {
            slot: 0,
            name: "試験用".into(),
        };
        let mut deck = BattleDeck {
            hand: vec![
                BattleCard::Action(0),
                item.clone(),
                BattleCard::Action(-1),
                BattleCard::Action(1),
                BattleCard::Action(3),
            ],
            ..BattleDeck::default()
        };
        deck.apply(CharacterMotion::DealCard(NextDraw::Action(2)));
        deck.apply(CharacterMotion::DiscardHand);
        deck.apply(CharacterMotion::DealCard(NextDraw::Action(4)));
        deck.draw(1, &[item.clone()]);
        assert!(
            deck.hand[..4]
                == [
                    BattleCard::Action(0),
                    item,
                    BattleCard::Action(2),
                    BattleCard::Action(4)
                ]
        );
        assert!(!deck.hand.contains(&BattleCard::Action(-1)));
        assert!(!deck.discard_hand && deck.next_cards.is_empty());
    }

    #[test]
    fn wsn_keycode_search_sees_hand_then_used_then_planned_action() {
        let area = Area {
            id: 1,
            path: PathBuf::new(),
            cards: Ok(Vec::new()),
            field_menu_events: Default::default(),
            auto_arrange: true,
            backgrounds: Vec::new(),
            events: Vec::new(),
        };
        let mut state = EventState::next_area(
            Path::new(""),
            "",
            &area,
            InnState::new(0),
            vec![MemberStatus::new(1)],
            None,
        );
        state.battle = Some(Rc::new(Battle {
            id: 1,
            name: String::new(),
            path: PathBuf::new(),
            music: BattleMusic::Legacy(String::new()),
            can_escape: true,
            auto_arrange: true,
            enemies: Vec::new(),
            events: Vec::new(),
        }));
        let owner = Selected::Party(0);
        state.selected = Some(owner);
        state.battle_decks = vec![BattleDeck {
            hand: vec![BattleCard::Action(0), BattleCard::Action(5)],
            used: Some(WsnSelectedCard::action(6).held(owner, Some(&BattleCard::Action(6)))),
            ..BattleDeck::default()
        }];
        state.battle_round.orders = vec![Some(Order {
            hand_index: 1,
            target: None,
        })];
        let branch = WsnKeycodeBranch {
            scope: WsnKeycodeScope::Selected,
            keycode: "該当なし".into(),
            skill: false,
            item: false,
            beast: false,
            hand: true,
            select_card: true,
            invert: false,
            has_not: true,
        };

        for expected in ["カード交換", "見切り", "防御"] {
            assert!(state.wsn_keycode_branch(&branch).unwrap());
            assert_eq!(state.wsn_selected_card.as_ref().unwrap().name, expected);
            if expected == "カード交換" {
                state.battle_decks[0].discard_hand = true;
            } else {
                state.battle_decks[0].used = None;
            }
        }
    }

    #[test]
    fn classic_member_profile_uses_saved_combat_aptitudes() {
        let member: event::Member = serde_json::from_value(json!({
            "name": "冒険者",
            "coupons": {},
            "aptitudes": {
                "physical": [3, 22, 5, 10, 8, 7],
                "mental": [-2, 1, 4, -3, 5],
                "innate": {"flags": 68, "weaknesses": 2, "avoidance": 2, "resistance": -3, "defense": 4},
            },
        }))
        .unwrap();
        let profile = BattleProfile::for_member(Some(&member));
        assert!(profile.blocks_element(MotionElement::Health));
        assert!(profile.blocks_element(MotionElement::Fire));
        assert!(!profile.blocks_element(MotionElement::Ice));
        assert!(profile.weak_to(MotionElement::Ice));
        assert_eq!(
            (profile.avoidance, profile.resistance, profile.defense),
            (2, -3, 4)
        );
        assert_eq!(profile.attack(1).0, 14);
        assert_eq!(profile.aptitude(1, 5), 27);
        assert!(profile.initiative() > BattleProfile::default().initiative());
    }

    #[test]
    fn reboot_reserved_deals_survive_bind_but_not_sleep() {
        let mut status = MemberStatus::new(3);
        let skill = BattleCard::Skill { slot: 0, name: "Test".into() };
        let mut deck = BattleDeck { hand: vec![BattleCard::Action(0), skill.clone()],
            talon: vec![skill.clone(), skill.clone()], ..BattleDeck::default() };
        deck.apply(CharacterMotion::DealCard(NextDraw::Skill));
        deck.apply(CharacterMotion::DealCard(NextDraw::Action(1)));
        status.set_condition(TimedCondition::Bind, 3);
        deck.adjust_reboot_status(&status);
        assert!(deck.discard_hand && deck.next_cards.len() == 2);
        status.set_mentality(Some(Mentality::Sleep), 3);
        deck.adjust_reboot_status(&status);
        assert!(deck.discard_hand && deck.next_cards.is_empty());
        assert!(!deck.sync_skills(std::iter::once((0, "Test", 3))));
        deck.hand.pop();
        deck.return_unspent_skill(skill.clone());
        assert!(!deck.sync_skills(std::iter::once((0, "Test", 3))));
        assert_eq!(deck.talon.len(),3);
        assert!(deck.sync_skills(std::iter::once((0, "Test", 4))));
        assert_eq!(deck.talon.len(),4);
    }

    #[test]
    fn skill_distribution_respects_remaining_uses_and_existing_hand() {
        let skill = BattleCard::Skill { slot: 0, name: "Test".into() };
        let mut deck = BattleDeck {
            hand: vec![skill.clone(), BattleCard::Action(0)],
            ..BattleDeck::default()
        };
        deck.sync_skills(std::iter::once((0, "Test", 3)));
        assert!(deck.hand == [skill.clone(), BattleCard::Action(0)]);
        assert!(deck.talon == [skill.clone(), skill.clone()]);
        deck.sync_skills(std::iter::once((0, "Test", 1)));
        assert!(deck.hand == [skill.clone(), BattleCard::Action(0)]);
        assert!(deck.talon.is_empty());
        deck.sync_skills(std::iter::once((0, "Test", 0)));
        assert!(deck.hand == [BattleCard::Action(0)]);
    }

    #[test]
    fn legacy_party_auto_order_prefers_action_over_equipped_skill() {
        // Issue #17: RE's current party preselection isn't Py's scoring rule.
        // Keep the existing preference until a distinct compatibility change.
        let deck = BattleDeck {
            hand: vec![BattleCard::Action(0), BattleCard::Skill { slot: 0, name: "Test".into() },
                       BattleCard::Action(2)],
            ..BattleDeck::default()
        };
        let order = auto_order(&deck, &[1], Selected::Enemy, Selected::Party(0)).unwrap();
        assert_eq!(order.hand_index, 2);
        assert_eq!(order.target, Some(Selected::Enemy(1)));
        let no_targets = auto_order(&deck, &[], Selected::Enemy, Selected::Party(0)).unwrap();
        assert_eq!(no_targets.hand_index, 0);
        assert!(no_targets.target.is_none());
    }

    #[test]
    fn removing_skill_clears_all_draws_and_reindexes_a_different_order() {
        let skill = |slot| BattleCard::Skill {
            slot,
            name: "技能".into(),
        };
        let mut deck = BattleDeck {
            hand: vec![skill(0), BattleCard::Action(1), skill(0), skill(1)],
            talon: vec![skill(1), skill(0), skill(0)],
            ..BattleDeck::default()
        };
        let mut round = BattleRound {
            orders: vec![Some(Order {
                target: None,
                hand_index: 3,
            })],
            ..BattleRound::default()
        };
        round.remove_party_pocket_card(&mut deck, 0, PocketRemoval::skill(0));
        assert_eq!(round.orders[0].as_ref().unwrap().hand_index, 1);
        assert!(deck.hand == [BattleCard::Action(1), skill(0)]);
        assert!(deck.talon == [skill(0)]);
        round.remove_party_pocket_card(&mut deck, 0, PocketRemoval::skill(0));
        assert!(round.orders[0].is_none());
        assert!(deck.hand == [BattleCard::Action(1)]);
        assert!(deck.talon.is_empty());
    }

    #[test]
    fn removing_cast_items_updates_pending_action_and_hand() {
        let effect = read_card_effect(&mut [0; 16].as_slice(), 0).unwrap();
        let cards: Vec<_> = ["木札", "傷薬"]
            .into_iter()
            .enumerate()
            .map(|(slot, name)| BattleCard::Item {
                slot: slot as u32,
                name: name.into(),
            })
            .collect();
        let mut cast = CastState {
            coupons: BTreeMap::new(),
            coupon_order: Vec::new(),
            status: MemberStatus::for_cast(1, 10, 10, 0),
            withdrawn: false,
            auto_hold_pockets: Default::default(),
            deck: BattleDeck {
                hand: cards.clone(),
                ..BattleDeck::default()
            },
            items: cards.clone(),
            item_cards: ["木札", "傷薬"]
                .map(|name| CombatCard {
                    identity: Rc::new(()),
                    authored_by: None,
                    selection: CardSelection {
                        materials: None,
                        wsn: None,
                        effect: effect.clone(),
                        events: Vec::new(),
                        level: 0,
                        skill: false,
                        name: name.into(),
                    },
                    description: String::new(),
                    uses: None,
                    limit: None,
                    price: 0,
                    attached: false,
                    saved_attachment: None,
                    checkpoint_source: None,
                    premium: false,
                    rarity: None,
                    owner_enhancements: [0; 3],
                })
                .into(),
            skill_cards: Vec::new(),
            beasts: Vec::new(),
        };
        let actor = Selected::Enemy(0);
        let mut round = BattleRound {
            queue: Some(
                [QueuedAction {
                    actor,
                    target: None,
                    index: 1,
                    card: cards[1].clone(),
                }]
                .into(),
            ),
            ..BattleRound::default()
        };
        round.remove_cast_pocket_card(&mut cast, actor, PocketRemoval::item(0));
        let queued = &round.queue.as_ref().unwrap()[0];
        assert_eq!(queued.index, 0);
        assert!(
            matches!(&queued.card, BattleCard::Item { slot: 0, name } if name.as_ref() == "傷薬")
        );
        assert!(queued.card == cast.deck.hand[0]);
        assert_eq!(cast.card(&queued.card).unwrap().selection.name, "傷薬");

        round.remove_cast_pocket_card(&mut cast, actor, PocketRemoval::item(0));
        assert!(round.queue.unwrap().is_empty());
        assert!(cast.deck.hand.is_empty());
        assert!(cast.item_cards.is_empty());
    }
}
