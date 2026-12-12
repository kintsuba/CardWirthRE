//! Effect events used by Classic and WSN scenarios.

use super::*;
use std::collections::{HashSet, VecDeque};

pub(crate) const EFFECT_TARGET: &str = "＠効果対象";
const EXCLUDED_TARGET: &str = "＠効果対象外";
const EVENT_TARGET: &str = "＠イベント対象";
const CARD_USER: &str = "＠使用者";

#[derive(Clone, Copy)]
pub(crate) enum EffectTargetScope {
    Selected,
    Random,
    Party,
    Enemy,
    Field,
    Npc,
    CouponHolder,
}

impl EffectTargetScope {
    pub(crate) fn read(scope: &str) -> Option<Self> {
        Some(match scope {
            "Selected" => Self::Selected,
            "Random" => Self::Random,
            "Party" | "PartyAndBackpack" => Self::Party,
            "Enemy" => Self::Enemy,
            "Field" | "FieldCasts" => Self::Field,
            "Npc" => Self::Npc,
            "CouponHolder" => Self::CouponHolder,
            _ => return None,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct EffectTargets {
    pub(super) pending: VecDeque<Selected>,
    pub(super) excluded: HashSet<Selected>,
    pub(super) event_target: Option<Selected>,
    pub(super) applying: bool,
}

impl EffectTargets {
    pub(super) fn change(&mut self, target: Selected, add: bool) {
        if add {
            if !self.excluded.contains(&target) && !self.pending.contains(&target) {
                let order = |fighter| match fighter {
                    Selected::Party(slot) => (0, usize::from(slot)),
                    Selected::Enemy(index) => (1, index),
                    Selected::Companion(id) => (2, id as usize),
                };
                let index = self
                    .pending
                    .partition_point(|&old| order(old) < order(target));
                self.pending.insert(index, target);
            }
        } else {
            self.pending.retain(|&old| old != target);
            if self.applying {
                self.excluded.insert(target);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct EffectIgnition {
    effect: EventEffect,
    previous: Option<EffectTargets>,
    player_events: Rc<Vec<TriggeredEvent>>,
    phase: IgnitionPhase,
}

#[derive(Clone, Copy)]
enum IgnitionPhase {
    Area,
    NextTarget,
    Apply(Selected),
}

#[derive(Clone, Copy)]
enum Scope {
    Selected,
    Random,
    Party,
    CouponHolder,
    CardTarget,
}

#[derive(Clone)]
pub(crate) struct EventEffect {
    scope: Scope,
    motions: Vec<AttributedMotion>,
    sound: Option<String>,
    check: Option<EffectCheck>,
    attribute: EffectAttribute,
    coupon: String,
    ignition: Option<Vec<String>>,
}

pub(crate) fn read_classic_effect(
    input: &mut &[u8],
    tree_depth: usize,
    embedded_depth: u8,
) -> Result<Option<EventEffect>, String> {
    let level = read_i32(input, "classic effect level")?.clamp(-65536, 65536);
    let scope = byte(input, "classic effect target")?;
    let attribute = byte(input, "classic effect attribute")?;
    let resist = byte(input, "classic effect check")?;
    let success_rate = read_i32(input, "classic effect success rate")?;
    let sound = classic_binary::classic_sound(input)?;
    let visual = byte(input, "classic effect visual")?;
    let count = u32::try_from(read_i32(input, "classic effect motion count")?)
        .map_err(|_| "invalid classic effect motion count")?;
    let motions = read_motion_records(input, count, embedded_depth, Some(tree_depth), false)?;
    let Some(mut motions) = motions.into_iter().collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    let scope = match scope {
        0 => Scope::Selected,
        1 => Scope::Random,
        2 | 6 => Scope::Party,
        _ => return Ok(None),
    };
    let Some(attribute) = EffectAttribute::ALL.get(usize::from(attribute)).copied() else {
        return Ok(None);
    };
    let check = match resist {
        0 | 1 => Some(EffectCheck {
            resistance: resist == 1,
            level,
            success_rate,
            aptitude: 6,
        }),
        2 => None,
        _ => return Ok(None),
    };
    if visual > 3 {
        return Ok(None);
    }
    // The content level scales magnitude. Event duration uses aptitude rank 2.
    for motion in &mut motions {
        match &mut motion.motion {
            CharacterMotion::LevelRatio { action, amount } => {
                let scaled = i64::from(*amount as i32).max(0) * i64::from(level + 3);
                let scaled = scaled.div_euclid(2) + scaled.rem_euclid(2);
                motion.motion = life_motion(*action, scaled.clamp(1, i64::from(u32::MAX)) as u32);
            }
            CharacterMotion::LevelRatioCondition { action, amount } => {
                motion.motion = scaled_condition_motion(*action, level + 3, *amount);
            }
            CharacterMotion::Heal(amount)
            | CharacterMotion::Damage(amount)
            | CharacterMotion::Absorb(amount) => {
                *amount = (*amount as i32).max(1) as u32;
            }
            _ => {}
        }
    }
    Ok(Some(EventEffect {
        scope,
        motions,
        sound,
        check,
        attribute,
        coupon: String::new(),
        ignition: None,
    }))
}

pub(crate) fn read_wsn_effect(
    effect: roxmltree::Node<'_, '_>,
) -> Result<Option<EventEffect>, String> {
    use crate::wsn::{bool_value, child, display_text, number, text};

    if child(effect, "Motions").is_none() {
        return Ok(None);
    }

    let ignition = bool_value(
        effect.attribute("ignite").unwrap_or("False"),
        "effect ignite",
    )?
    .then(|| {
        let codes = text(effect, "KeyCodes");
        if codes.is_empty() {
            Vec::new()
        } else {
            display_text(codes).split('\n').map(str::to_owned).collect()
        }
    });
    let scope = match effect.attribute("targetm").unwrap_or("Selected") {
        "Selected" => Scope::Selected,
        "Random" => Scope::Random,
        "Party" => Scope::Party,
        "CouponHolder" => Scope::CouponHolder,
        "CardTarget" => Scope::CardTarget,
        _ => return Ok(None),
    };
    let Some(attribute) =
        wsn_content::effect_attribute(effect.attribute("effecttype").unwrap_or("Physic"))
    else {
        return Ok(None);
    };
    let check = match effect.attribute("resisttype") {
        Some(kind @ ("Avoid" | "Resist")) => Some(EffectCheck {
            level: number(effect.attribute("level").unwrap_or("0"), "effect level")?,
            success_rate: number(
                effect.attribute("successrate").unwrap_or("0"),
                "effect success rate",
            )?,
            aptitude: 6,
            resistance: kind == "Resist",
        }),
        Some("Unfail") | None => None,
        _ => return Ok(None),
    };
    let Some(motions) = wsn_content::motions(effect, None, 0)? else {
        return Ok(None);
    };
    Ok(Some(EventEffect {
        scope,
        motions,
        sound: effect
            .attribute("sound")
            .filter(|sound| !sound.is_empty())
            .map(|sound| sound.replace('\\', "/")),
        check,
        attribute,
        coupon: effect
            .attribute("holdingcoupon")
            .unwrap_or_default()
            .to_owned(),
        ignition,
    }))
}

pub(super) fn can_apply_motion(motion: &CharacterMotion, status: &MemberStatus) -> bool {
    !status.matches_life_status(LifeStatus::Unconscious)
        || matches!(motion, CharacterMotion::Summon(cards) if cards.iter().any(|card|
            card.selection.wsn.is_some() && !card.beast_removes(status)))
        || matches!(
            motion,
            CharacterMotion::WsnLifeRoll { action: 0, .. }
                | CharacterMotion::Heal(_)
                | CharacterMotion::FullHeal
                | CharacterMotion::LevelRatio { action: 0, .. }
                | CharacterMotion::RestoreSkills
                | CharacterMotion::LoseSkills
                | CharacterMotion::LevelRatioCondition { .. }
                | CharacterMotion::Status(StatusMotion::Poison(_) | StatusMotion::Paralysis(_))
                | CharacterMotion::DismissSummons
                | CharacterMotion::VanishTarget
        )
}

impl EventEffect {
    pub(crate) fn ignites(&self) -> bool {
        self.ignition.is_some()
    }

    fn party_targets(
        &self,
        selected: &mut Option<u8>,
        status: &[MemberStatus],
        members: Option<&[Member]>,
    ) -> Vec<u8> {
        let random = || event::classic_random_member(status, members);
        match self.scope {
            Scope::Selected => {
                *selected = selected.or_else(random);
                selected.iter().copied().collect()
            }
            Scope::Random => random().into_iter().collect(),
            Scope::Party => event::classic_member_candidates(status, members, true),
            Scope::CouponHolder => event::classic_member_candidates(status, members, true)
                .into_iter()
                .filter(|&slot| {
                    members
                        .and_then(|members| members.get(usize::from(slot)))
                        .is_some_and(|member| member.coupons.contains_key(&self.coupon))
                })
                .collect(),
            Scope::CardTarget => Vec::new(),
        }
    }

    fn allows_target(&self, status: &MemberStatus) -> bool {
        !status.vanished
            && (!status.matches_life_status(LifeStatus::Unconscious)
                || self
                    .motions
                    .iter()
                    .any(|motion| can_apply_motion(&motion.motion, status)))
    }

    pub(crate) fn apply_in_area(
        &self,
        selected: &mut Option<u8>,
        status: &mut [MemberStatus],
        mut members: Option<&mut [Member]>,
        party_beasts: &mut PartyBeasts,
        sounds: &mut Vec<String>,
        defer_removal: bool,
    ) -> Result<Vec<u8>, String> {
        let mut vanished = Vec::new();
        for slot in self.party_targets(selected, status, members.as_deref()) {
            let index = usize::from(slot);
            let Some(status) = status.get_mut(index) else {
                continue;
            };
            if !self.allows_target(status) {
                continue;
            }
            let mut member = members
                .as_deref_mut()
                .and_then(|members| members.get_mut(index));
            let profile = BattleProfile::for_member(member.as_deref());
            let bonuses: Vec<_> = member
                .iter()
                .flat_map(|member| member.items.iter())
                .filter_map(|item| battle_round::equipped_item_bonus(profile, item))
                .chain(
                    party_beasts
                        .get(&slot)
                        .into_iter()
                        .flatten()
                        .filter(|beast| beast.uses != Some(0))
                        .map(|beast| beast.owner_enhancements),
                )
                .collect();
            if profile.blocks_effect(self.attribute, status) {
                if !self.check.is_some_and(|check| !check.resistance) {
                    sounds.extend(self.sound.iter().cloned());
                }
                continue;
            }
            let resisted = match checked_effect(self.check, profile, status, &bonuses) {
                EffectOutcome::Avoided => continue,
                EffectOutcome::Resisted => true,
                EffectOutcome::Applied => false,
            };
            sounds.extend(self.sound.iter().cloned());
            for motion in &self.motions {
                if !can_apply_motion(&motion.motion, status) {
                    continue;
                }
                match motion.against(profile, resisted, 0, 6) {
                    Some(CharacterMotion::Summon(cards)) => {
                        add_summons(party_beasts.entry(slot).or_default(), cards, status, true);
                    }
                    Some(CharacterMotion::VanishTarget) => {
                        status.vanish(defer_removal);
                        if *selected == Some(slot) {
                            *selected = None;
                        }
                        vanished.push(slot);
                        break;
                    }
                    Some(CharacterMotion::DismissSummons) => {
                        if let Some(beasts) = party_beasts.get_mut(&slot) {
                            dismiss_summons(beasts);
                        }
                    }
                    Some(
                        motion @ (CharacterMotion::RestoreSkills | CharacterMotion::LoseSkills),
                    ) => {
                        if let Some(member) = member.as_deref_mut() {
                            update_skill_uses(
                                status,
                                member,
                                matches!(motion, CharacterMotion::RestoreSkills),
                            )?;
                        }
                    }
                    Some(
                        CharacterMotion::DealCard(_)
                        | CharacterMotion::DiscardHand
                        | CharacterMotion::CancelAction,
                    )
                    | None => {}
                    Some(motion) => {
                        motion.apply_status(status, profile.defense(status, &bonuses), resisted);
                        if let Some(beasts) = party_beasts.get_mut(&slot) {
                            dismiss_unconscious_summons(beasts, status);
                        }
                    }
                }
            }
        }
        Ok(vanished)
    }
}

impl EventState {
    fn current_effect_targets(&self) -> Option<&EffectTargets> {
        self.effect_targets
            .as_ref()
            .or_else(|| self.card_activation.as_ref().map(|card| &card.targets))
    }

    fn has_effect_coupon(&self, target: Selected, coupon: &str) -> Option<bool> {
        let targets = self.current_effect_targets();
        Some(match coupon {
            EFFECT_TARGET => targets.is_some_and(|targets| targets.pending.contains(&target)),
            EXCLUDED_TARGET => targets.is_some_and(|targets| targets.excluded.contains(&target)),
            EVENT_TARGET => targets.is_some_and(|targets| targets.event_target == Some(target)),
            CARD_USER => self
                .card_activation
                .as_ref()
                .is_some_and(|card| card.actor() == target),
            _ => return None,
        })
    }

    pub(super) fn fighter_has_coupon(
        &mut self,
        target: Selected,
        name: &str,
    ) -> Result<bool, String> {
        if self.wsn_path.is_some() {
            if let Some(found) = self.has_effect_coupon(target, name) {
                return Ok(found);
            }
        }
        Ok(match target {
            Selected::Party(slot) => event::has_party_coupon(
                self.inn_state.party.members.as_deref().unwrap_or(&[]),
                slot,
                name,
            ),
            cast => self.cast_state(cast)?.coupons.contains_key(name),
        })
    }

    pub(super) fn change_wsn_effect_targets(
        &mut self,
        scope: EffectTargetScope,
        holding: &str,
        add: bool,
    ) -> Result<(), String> {
        use EffectTargetScope::*;
        if self.current_effect_targets().is_none() {
            return Ok(());
        }
        let mut candidates = match scope {
            Selected => {
                self.selected = self.selected.or_else(|| self.random_party_member(None));
                self.selected.into_iter().collect()
            }
            Random => self.random_party_member(None).into_iter().collect(),
            Party | Field | CouponHolder => self
                .status
                .iter()
                .enumerate()
                .filter(|(_, status)| !status.vanished)
                .map(|(slot, _)| super::Selected::Party(slot as u8))
                .collect(),
            Enemy | Npc => Vec::new(),
        };
        if matches!(scope, Enemy | Field | CouponHolder) {
            if let Some(battle) = self.battle.clone() {
                for (index, enemy) in battle.enemies.iter().enumerate() {
                    if self.enemy_visible(index, enemy)? {
                        candidates.push(super::Selected::Enemy(index));
                    }
                }
            }
        }
        if matches!(scope, Npc) {
            candidates.extend(
                self.classic_companions
                    .0
                    .iter()
                    .filter(|cast| !cast.state.status.vanished)
                    .map(|cast| super::Selected::Companion(cast.id)),
            );
        }
        for target in candidates {
            if matches!(scope, CouponHolder)
                && (holding.is_empty()
                    || self.fighter_reversed(target)
                    || !self.fighter_has_coupon(target, holding)?)
            {
                continue;
            }
            let targets = self
                .effect_targets
                .as_mut()
                .or_else(|| self.card_activation.as_mut().map(|card| &mut card.targets))
                .expect("effect targets");
            targets.change(target, add);
        }
        Ok(())
    }

    fn event_effect_targets(&mut self, effect: &EventEffect) -> Result<Vec<Selected>, String> {
        if let Some(Selected::Enemy(index)) = self.selected {
            let battle = self.battle.clone().ok_or("no classic battle")?;
            if !self.enemy_visible(index, &battle.enemies[index])? {
                self.selected = None;
                if matches!(effect.scope, Scope::Selected) {
                    return Ok(Vec::new());
                }
            }
        }
        if matches!(effect.scope, Scope::CardTarget) {
            return Ok(match (&self.card_activation, &self.effect_targets) {
                (Some(_), Some(targets)) => targets.pending.iter().copied().collect(),
                (Some(card), None) => card.targets().collect(),
                _ => Vec::new(),
            });
        }
        if matches!(effect.scope, Scope::Selected) {
            if let Some(target @ (Selected::Enemy(_) | Selected::Companion(_))) = self.selected {
                return Ok(vec![target]);
            }
        }
        let mut selected = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let mut targets: Vec<_> = effect
            .party_targets(
                &mut selected,
                &self.status,
                self.inn_state.party.members.as_deref(),
            )
            .into_iter()
            .map(Selected::Party)
            .collect();
        if matches!(effect.scope, Scope::Selected) {
            self.selected = selected.map(Selected::Party);
        }
        if matches!(effect.scope, Scope::CouponHolder) {
            let mut casts = Vec::new();
            if let Some(battle) = self.battle.clone() {
                for (index, enemy) in battle.enemies.iter().enumerate() {
                    let target = Selected::Enemy(index);
                    if self.enemy_visible(index, enemy)?
                        && (!effect.ignites() || !self.fighter_reversed(target))
                        && self.fighter_has_coupon(target, &effect.coupon)?
                    {
                        casts.push(target);
                    }
                }
            }
            if effect.ignites() {
                targets.extend(casts);
            } else {
                casts.extend(
                    self.classic_companions
                        .0
                        .iter()
                        .filter(|cast| cast.state.coupons.contains_key(&effect.coupon))
                        .map(|cast| Selected::Companion(cast.id)),
                );
                casts.append(&mut targets);
                targets = casts;
            }
        }
        Ok(targets)
    }

    fn effect_target_enabled(
        &mut self,
        effect: &EventEffect,
        target: Selected,
    ) -> Result<bool, String> {
        match target {
            Selected::Enemy(index) => {
                let Some(battle) = self.battle.clone() else {
                    return Ok(false);
                };
                if !self.enemy_visible(index, &battle.enemies[index])? {
                    return Ok(false);
                }
            }
            Selected::Companion(id) if self.classic_companions.get(id).is_none() => {
                return Ok(false)
            }
            _ => {}
        }
        if effect.ignites() && self.fighter_reversed(target) {
            return Ok(false);
        }
        Ok(effect.allows_target(self.card_status(target)?))
    }

    pub(super) fn apply_event_effect(&mut self, effect: &EventEffect) -> Result<(), String> {
        for target in self.event_effect_targets(effect)? {
            if self.effect_target_enabled(effect, target)? {
                self.apply_event_effect_to(effect, target)?;
            }
        }
        Ok(())
    }

    pub(super) fn start_effect_ignition(
        &mut self,
        effect: &EventEffect,
        area: &Area,
    ) -> Result<EffectIgnition, String> {
        let pending = self.event_effect_targets(effect)?.into();
        let path = self.wsn_path.as_deref().ok_or("no WSN scenario path")?;
        let player_events = match &self.battle {
            Some(battle) => wsn_content::read_player_events(path, "Battle", battle.id as i32)?,
            None => wsn_content::read_player_events(path, "Area", area.id as i32)?,
        };
        let previous = self.effect_targets.replace(EffectTargets {
            pending,
            ..EffectTargets::default()
        });
        Ok(EffectIgnition {
            effect: effect.clone(),
            previous,
            player_events: Rc::new(player_events),
            phase: IgnitionPhase::Area,
        })
    }

    pub(super) fn resume_effect_ignition(
        &mut self,
        ignition: &mut EffectIgnition,
        area: &Area,
    ) -> Result<Option<Roots>, String> {
        let effect = &ignition.effect;
        let keys = effect.ignition.as_deref().expect("igniting effect");
        let battle = self.battle.clone();
        if matches!(ignition.phase, IgnitionPhase::Area) {
            ignition.phase = IgnitionPhase::NextTarget;
            let events = battle
                .as_ref()
                .map_or(area.events.as_slice(), |battle| &battle.events);
            if let Some(roots) = keycode_event(events, keys, false) {
                return Ok(Some(roots));
            }
        }
        loop {
            let target = match ignition.phase {
                IgnitionPhase::NextTarget => {
                    let targets = self.effect_targets.as_mut().expect("effect targets");
                    targets.applying = true;
                    targets.event_target = None;
                    let Some(&target) = targets.pending.front() else {
                        self.effect_targets = ignition.previous.take();
                        return Ok(None);
                    };
                    target
                }
                IgnitionPhase::Apply(target) => target,
                IgnitionPhase::Area => unreachable!(),
            };
            let events = match target {
                Selected::Party(_) => ignition.player_events.as_slice(),
                Selected::Enemy(index) => battle
                    .as_ref()
                    .map_or(&[][..], |b| &b.enemies[index].events),
                Selected::Companion(_) => &[],
            };
            let still_targeted = self
                .effect_targets
                .as_ref()
                .unwrap()
                .pending
                .contains(&target);
            if !still_targeted || !self.effect_target_enabled(effect, target)? {
                let targets = self.effect_targets.as_mut().unwrap();
                targets.pending.retain(|&pending| pending != target);
                ignition.phase = IgnitionPhase::NextTarget;
                continue;
            }
            if matches!(ignition.phase, IgnitionPhase::NextTarget) {
                self.effect_targets.as_mut().unwrap().event_target = Some(target);
                ignition.phase = IgnitionPhase::Apply(target);
                if let Some(roots) = keycode_event(events, keys, false) {
                    return Ok(Some(roots));
                }
            }
            let was_alive = self
                .card_status(target)?
                .matches_life_status(LifeStatus::Alive);
            let success = self.apply_event_effect_to(effect, target)?;
            let targets = self.effect_targets.as_mut().unwrap();
            targets.pending.retain(|&pending| pending != target);
            ignition.phase = IgnitionPhase::NextTarget;

            let vanished = self.fighter_vanished(target);
            let dead = self
                .card_status(target)?
                .matches_life_status(LifeStatus::Dead);
            if let Selected::Enemy(index) = target {
                if dead {
                    self.battle_round.dead_enemies.insert(index);
                } else {
                    self.battle_round.dead_enemies.remove(&index);
                }
            }
            if was_alive && (vanished || dead) && !keys.iter().any(|key| key == "逃走") {
                if let Some(roots) = numeric_event(events, 1) {
                    return Ok(Some(roots));
                }
            }
            let suffix = if success { '○' } else { '×' };
            let outcome_keys: Vec<_> = keys.iter().map(|key| format!("{key}{suffix}")).collect();
            if let Some(roots) = keycode_event(events, &outcome_keys, true) {
                return Ok(Some(roots));
            }
        }
    }

    fn apply_event_effect_to(
        &mut self,
        effect: &EventEffect,
        target: Selected,
    ) -> Result<bool, String> {
        let result = self.apply_target_effect(
            target,
            &effect.motions,
            effect.check,
            effect.attribute,
            0,
            6,
        )?;
        if let (Some(_), Some(sound)) = (&result, &effect.sound) {
            self.play_sound(sound);
        }
        if let Selected::Party(slot) = target {
            let status = &self.status[usize::from(slot)];
            if status.vanished {
                self.recover_vanished_card_owner(slot, status.vanish_pending)?;
            }
        }
        Ok(result.is_some_and(|result| result.passed))
    }

    pub(super) fn vanish_fighter(&mut self, fighter: Selected) -> Result<(), String> {
        if let Selected::Companion(id) = fighter {
            self.battle_round.remove_companion(id);
            if self.classic_compatibility.keep_companions {
                self.classic_companions.state_mut(id)?.withdrawn = true;
                return Ok(());
            }
        }
        if self.selected == Some(fighter) {
            self.selected = None;
        }
        if let Some(card) = &mut self.card_activation {
            card.fighter_left(fighter);
        }
        self.battle_round.remove_vanished_orders(fighter);
        if let Some(battle) = self.battle.clone() {
            // NEXT still opens the first round if the opening event removes its enemies.
            if !self.classic
                && self.battle_round.number == 0
                && matches!(fighter, Selected::Enemy(_))
                && self.party_can_fight()
            {
                return Ok(());
            }
            if self.battle_result(&battle)?.is_some() {
                self.battle_round.resolving = true;
            }
        }
        Ok(())
    }
}
