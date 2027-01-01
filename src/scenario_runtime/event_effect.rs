//! Effect events used by Classic and WSN scenarios.

use super::companions::Companion;

#[derive(Clone, Copy)]
pub(super) enum EffectVisual {
    Reverse,
    Horizontal,
    Vertical,
}

impl EffectVisual {
    // Classic and NEXT share this encoding (CWXEditor cwl.d, toCardVisual).
    pub(super) fn from_binary(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Reverse),
            2 => Some(Self::Horizontal),
            3 => Some(Self::Vertical),
            _ => None,
        }
    }

    pub(super) fn from_wsn(value: &str) -> Option<Self> {
        match value {
            "Reverse" => Some(Self::Reverse),
            "Horizontal" => Some(Self::Horizontal),
            "Vertical" => Some(Self::Vertical),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Reverse => "reverse",
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

use super::*;
use std::collections::{HashSet, VecDeque};

pub(crate) const EFFECT_TARGET: &str = "＠効果対象";
const EXCLUDED_TARGET: &str = "＠効果対象外";
const EVENT_TARGET: &str = "＠イベント対象";
const CARD_USER: &str = "＠使用者";

pub(super) fn is_effect_coupon(name: &str) -> bool {
    matches!(
        name,
        EFFECT_TARGET | EXCLUDED_TARGET | EVENT_TARGET | CARD_USER
    )
}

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

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub(super) struct EffectTargets {
    pub(super) pending: VecDeque<Selected>,
    pub(super) excluded: HashSet<Selected>,
    pub(super) event_target: Option<Selected>,
    pub(super) applying: bool,
}

impl EffectTargets {
    fn change(&mut self, target: Selected, add: bool) -> bool {
        if add {
            if self.excluded.contains(&target) || self.pending.contains(&target) {
                return false;
            }
            self.pending.push_back(target);
            true
        } else {
            let before = self.pending.len();
            self.pending.retain(|&old| old != target);
            if self.applying {
                self.excluded.insert(target);
            }
            self.pending.len() != before
        }
    }

    pub(super) fn valid_checkpoint(&self, state: &EventState) -> bool {
        let valid = |target: Selected| match target {
            Selected::Party(slot) => usize::from(slot) < state.status.len(),
            Selected::Enemy(index) => state
                .battle
                .as_ref()
                .is_some_and(|battle| index < battle.enemies.len()),
            Selected::Companion(id) => state.classic_companions.get(id).is_some(),
        };
        let unique: HashSet<_> = self.pending.iter().copied().collect();
        unique.len() == self.pending.len()
            && self.pending.iter().all(|&target| valid(target) && !self.excluded.contains(&target))
            && self.excluded.iter().copied().all(valid)
            && self.event_target.is_none_or(valid)
    }

    fn sort_in_field_order(&mut self, companions: &[Companion]) {
        self.pending
            .make_contiguous()
            .sort_by_key(|fighter| match *fighter {
                Selected::Party(slot) => (0, usize::from(slot)),
                Selected::Enemy(index) => (1, index),
                Selected::Companion(id) => (
                    2,
                    companions
                        .iter()
                        .position(|companion| companion.id == id)
                        .unwrap_or(usize::MAX),
                ),
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocation_levels_use_selected_compatibility_thresholds() {
        for (value, modern, legacy) in [(2,0,0),(3,1,1),(6,1,1),(7,1,2),(8,1,2),(9,2,2),(11,2,3),(14,2,3),(15,3,4),(20,3,4),(21,4,4)] {
            assert_eq!(vocation_rank(value,false),modern);
            assert_eq!(vocation_rank(value,true),legacy);
        }
    }
    #[test]
    fn maximum_damage_bypasses_defense_except_in_legacy_mode() {
        let mut status = MemberStatus::for_cast(1, 200, 200, 0);
        let motion = CharacterMotion::FullDamage { absorb: true };
        let mut compatibility = event::ClassicCompatibility::default();
        compatibility.engine_1_20_or_earlier = true;
        assert_eq!(
            motion
                .clone()
                .apply_status(&mut status, 10.0, true, compatibility),
            (false, 0)
        );
        assert_eq!(status.hp(), 200);

        compatibility.engine_1_20_or_earlier = false;
        assert_eq!(
            motion.apply_status(&mut status, 10.0, true, compatibility),
            (true, 100)
        );
        assert_eq!(status.hp(), 100);
    }

    #[test]
    fn retargeted_effects_follow_party_field_and_companion_join_order() {
        let companions = [9, 2].map(|id| Companion {
            id,
            name: id.to_string(),
            profile: BattleProfile::for_member(None),
            state: CastState {
                coupons: BTreeMap::new(),
                coupon_order: Vec::new(),
                status: MemberStatus::for_cast(1, 10, 10, 0),
                withdrawn: false,
                auto_hold_pockets: Default::default(),
                deck: BattleDeck::default(),
                items: Vec::new(),
                item_cards: Vec::new(),
                skill_cards: Vec::new(),
                beasts: Vec::new(),
            },
        });
        let ordered = [
            Selected::Party(0),
            Selected::Party(1),
            Selected::Enemy(0),
            Selected::Enemy(2),
            Selected::Companion(9),
            Selected::Companion(2),
        ];
        let mut targets = EffectTargets::default();
        for target in ordered.into_iter().rev() {
            assert!(targets.change(target, true));
        }
        targets.sort_in_field_order(&companions);
        assert_eq!(targets.pending, VecDeque::from(ordered));
    }
}

#[derive(Clone)]
pub(super) struct EffectIgnition {
    effect: EventEffect,
    previous: Option<EffectTargets>,
    player_events: Rc<Vec<TriggeredEvent>>,
    phase: IgnitionPhase,
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
enum IgnitionPhase {
    Area,
    NextTarget,
    Apply(Selected),
}

/// Only execution progress is saved. The effect itself and all callbacks
/// are loaded from the original scenario/card event records on resume.
#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct SavedIgnition {
    previous: Option<EffectTargets>,
    phase: IgnitionPhase,
}

impl SavedIgnition {
    pub(super) fn has_previous(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) fn previous(&self) -> Option<&EffectTargets> {
        self.previous.as_ref()
    }

    pub(super) fn matches_targets(&self, targets: &EffectTargets) -> bool {
        match self.phase {
            IgnitionPhase::Area => false,
            IgnitionPhase::NextTarget => targets.applying == targets.event_target.is_some(),
            IgnitionPhase::Apply(target) => targets.applying && targets.event_target == Some(target),
        }
    }

    fn valid(&self, state: &EventState) -> bool {
        !matches!(self.phase, IgnitionPhase::Area)
            && self.previous.as_ref().is_none_or(|targets| targets.valid_checkpoint(state))
            && match self.phase {
                IgnitionPhase::Apply(target) => match target {
                    Selected::Party(slot) => usize::from(slot) < state.status.len(),
                    Selected::Enemy(index) => state.battle.as_ref()
                        .is_some_and(|battle| index < battle.enemies.len()),
                    Selected::Companion(id) => state.classic_companions.get(id).is_some(),
                },
                _ => true,
            }
    }

    pub(super) fn restore(
        self, state: &EventState, area: &Area, effect: &EventEffect,
    ) -> Result<EffectIgnition, String> {
        if !effect.ignites() || !self.valid(state) {
            return Err("invalid saved effect continuation".into());
        }
        let player_events = effect_player_events(state, area)?;
        Ok(EffectIgnition {
            effect: effect.clone(),
            previous: self.previous,
            player_events: Rc::new(player_events),
            phase: self.phase,
        })
    }
}

impl EffectIgnition {
    pub(super) fn checkpoint(&self, state: &EventState) -> Result<SavedIgnition, String> {
        let saved = SavedIgnition { previous: self.previous.clone(), phase: self.phase };
        if !saved.valid(state) {
            return Err("invalid effect continuation".into());
        }
        Ok(saved)
    }

    pub(super) fn player_event_source(
        &self, roots: &Roots, state: &EventState, area: &Area,
    ) -> Option<next_checkpoint::FrameSource> {
        let index = self.player_events.iter().position(|event| Rc::ptr_eq(&event.roots, roots))?;
        Some(match &state.battle {
            Some(battle) => next_checkpoint::FrameSource::WsnPlayerBattle(battle.id, index),
            None => next_checkpoint::FrameSource::WsnPlayerArea(area.id as i32, index),
        })
    }
}

fn effect_player_events(state: &EventState, area: &Area) -> Result<Vec<TriggeredEvent>, String> {
    let path = state.wsn_files.as_deref().ok_or("no WSN scenario path")?;
    match &state.battle {
        Some(battle) => wsn_content::read_player_events(path, "Battle", battle.id as i32),
        None => wsn_content::read_player_events(path, "Area", area.id as i32),
    }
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
    visual: Option<EffectVisual>,
    motions: Vec<AttributedMotion>,
    sound: Option<String>,
    check: Option<EffectCheck>,
    attribute: EffectAttribute,
    coupon: String,
    ignition: Option<Vec<String>>,
}

pub(crate) fn read_classic_effect(
    input: &mut &[u8],
    budget: &mut event::ClassicBudget,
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
    let motions = read_motion_records(input, count, embedded_depth, Some(budget), false)?;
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
        visual: EffectVisual::from_binary(visual),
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
        visual: EffectVisual::from_wsn(effect.attribute("visual").unwrap_or_default()),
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
                | CharacterMotion::WsnResolvedLife { action: 0, .. }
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
    pub(crate) fn targets_selected(&self) -> bool {
        matches!(self.scope, Scope::Selected)
    }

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
        compatibility: event::ClassicCompatibility,
        party_visible: bool,
        mut visual_events: Option<&mut Vec<Value>>,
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
            let bonuses: Vec<_> = party_beasts
                .get(&slot)
                .into_iter()
                .flatten()
                .filter(|beast| beast.uses != Some(0))
                .map(|beast| beast.owner_enhancements)
                .chain(
                    member
                        .iter()
                        .flat_map(|member| member.items.iter())
                        .filter_map(|item| battle_round::equipped_item_bonus(profile, item)),
                )
                .collect();
            if profile.blocks_effect(self.attribute, status) {
                if !self.check.is_some_and(|check| !check.resistance) {
                    sounds.extend(self.sound.iter().cloned());
                    if let (Some(events), Some(visual)) = (&mut visual_events, self.visual) {
                        events.push(effect_visual_view(
                            visual,
                            Selected::Party(slot),
                            "no_effect",
                        ));
                    }
                }
                continue;
            }
            let resisted = match checked_effect(self.check, profile, status, &bonuses) {
                EffectOutcome::Avoided => continue,
                EffectOutcome::Resisted => true,
                EffectOutcome::Applied => false,
            };
            sounds.extend(self.sound.iter().cloned());
            let before = status.hp();
            let mut changed = false;
            for motion in &self.motions {
                if !can_apply_motion(&motion.motion, status) {
                    continue;
                }
                match motion.against(profile, resisted, 0, 6) {
                    Some(CharacterMotion::Summon(cards)) => {
                        let beasts = party_beasts.entry(slot).or_default();
                        let before = beasts.len();
                        add_summons(beasts, cards, status, true);
                        changed |= before != beasts.len();
                    }
                    Some(CharacterMotion::VanishTarget) => {
                        status.vanish(compatibility.cancel_before_redisposition);
                        if *selected == Some(slot) {
                            *selected = None;
                        }
                        vanished.push(slot);
                        changed = true;
                        break;
                    }
                    Some(CharacterMotion::DismissSummons) => {
                        if let Some(beasts) = party_beasts.get_mut(&slot) {
                            changed |= dismiss_summons(beasts);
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
                            changed = true;
                        }
                    }
                    Some(
                        CharacterMotion::DealCard(_)
                        | CharacterMotion::DiscardHand
                        | CharacterMotion::CancelAction,
                    )
                    | None => {}
                    Some(motion) => {
                        let (applied, _) = motion.apply_status(
                            status,
                            profile.defense(status, &bonuses),
                            resisted,
                            compatibility,
                        );
                        changed |= applied;
                        if let Some(beasts) = party_beasts.get_mut(&slot) {
                            dismiss_unconscious_summons(beasts, status);
                        }
                    }
                }
            }
            if let (Some(events), Some(visual)) = (&mut visual_events, self.visual) {
                let outcome = if resisted {
                    "resisted"
                } else if changed {
                    "applied"
                } else {
                    "no_effect"
                };
                events.push(effect_visual_view(visual, Selected::Party(slot), outcome));
            }
            if party_visible {
                if let Some(events) = &mut visual_events {
                    if let Some(event) = life_change_view(Selected::Party(slot), before, status.hp()) {
                        events.push(event);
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
        if self.wsn_files.is_some() {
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
        let mut changed = false;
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
            changed |= targets.change(target, add);
        }
        if changed {
            self.effect_targets
                .as_mut()
                .or_else(|| self.card_activation.as_mut().map(|card| &mut card.targets))
                .expect("effect targets")
                .sort_in_field_order(&self.classic_companions.0);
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
        let player_events = effect_player_events(self, area)?;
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
            if let Some(roots) = keycode_event(events, keys, false, || json!({"source":"effect","stage":"global","area_id":area.id,"battle_id":battle.as_ref().map(|b|b.id)})) {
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
                if let Some(roots) = keycode_event(events, keys, false, || json!({"source":"effect","stage":"target","target":battle_round::fighter_view(target),"area_id":area.id,"battle_id":battle.as_ref().map(|b|b.id)})) {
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

            let died=self.update_effect_death(target,was_alive)?;
            if died {
                let suppressed=keys.iter().any(|key|key=="逃走");
                let roots=if suppressed{None}else{numeric_event(events,1)};
                if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("death_event",json!({"actor":crate::debug_trace::target_id(Some(target)),"adopted":roots.is_some(),"suppressed":suppressed}));}
                if let Some(roots)=roots{return Ok(Some(roots));}
            }
            let suffix = if success { '○' } else { '×' };
            let outcome_keys: Vec<_> = keys.iter().map(|key| format!("{key}{suffix}")).collect();
            if let Some(roots) = keycode_event(events, &outcome_keys, true, || json!({"source":"effect","stage":"outcome","target":battle_round::fighter_view(target),"area_id":area.id,"battle_id":battle.as_ref().map(|b|b.id)})) {
                return Ok(Some(roots));
            }
        }
    }

    pub(super) fn update_effect_death(
        &mut self,
        target: Selected,
        was_alive: bool,
    ) -> Result<bool, String> {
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
        Ok(was_alive && (dead || self.fighter_vanished(target)))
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
        self.record_effect_visual(effect.visual, target, &result);
        if let Some((before, after)) = result.life_change() {
            self.record_life_change(target, before, after);
        }
        if let Some(sound) = effect.sound.as_ref().filter(|_| result.plays_event_sound()) {
            self.play_sound(sound);
        }
        if let Selected::Party(slot) = target {
            let status = &self.status[usize::from(slot)];
            if status.vanished {
                self.recover_vanished_card_owner(slot, status.vanish_pending)?;
            }
        }
        Ok(result.passed())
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

#[derive(Clone)]
pub(super) enum EffectSound {
    Path(String),
    Shared(String),
    Embedded(Rc<[u8]>),
}

#[derive(Clone, Copy)]
pub(super) enum EffectTarget {
    Selected,
    Random,
    Party,
    CardTarget,
}

#[derive(Default)]
pub(super) struct AppliedEffect {
    pub(super) changed: bool,
    pub(super) absorbed: u32,
    pub(super) passed: bool,
    resisted: bool,
    immune: bool,
    life_change: Option<(u32, u32)>,
}

pub(super) enum TargetEffect {
    Avoided,
    Ineffective { plays_event_sound: bool },
    Resolved(AppliedEffect),
}

impl TargetEffect {
    pub(super) fn display_outcome(&self) -> &'static str {
        match self {
            Self::Avoided
            | Self::Ineffective {
                plays_event_sound: false,
            } => "avoided",
            Self::Ineffective { .. } => "no_effect",
            Self::Resolved(effect) if effect.resisted => "resisted",
            Self::Resolved(effect) if effect.changed => "applied",
            Self::Resolved(_) => "no_effect",
        }
    }

    pub(super) fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Ineffective { .. } => Some("immune"),
            Self::Resolved(effect) if effect.immune && !effect.changed && !effect.resisted => Some("immune"),
            _ => None,
        }
    }

    fn life_change(&self) -> Option<(u32, u32)> {
        match self {
            Self::Resolved(effect) => effect.life_change,
            _ => None,
        }
    }

    pub(super) fn applied(self) -> AppliedEffect {
        match self {
            Self::Resolved(effect) => effect,
            _ => AppliedEffect::default(),
        }
    }

    fn plays_event_sound(&self) -> bool {
        match self {
            Self::Avoided => false,
            Self::Ineffective { plays_event_sound } => *plays_event_sound,
            Self::Resolved(_) => true,
        }
    }

    fn passed(&self) -> bool {
        matches!(self, Self::Resolved(effect) if effect.passed)
    }
}

#[cfg(test)]
mod display_outcome_tests {
    use super::{AppliedEffect, TargetEffect};

    #[test]
    fn labels_follow_resolution_without_changing_sound_or_success() {
        let cases = [
            (TargetEffect::Avoided, "avoided", false, false),
            (
                TargetEffect::Ineffective {
                    plays_event_sound: false,
                },
                "avoided",
                false,
                false,
            ),
            (
                TargetEffect::Ineffective {
                    plays_event_sound: true,
                },
                "no_effect",
                true,
                false,
            ),
            (
                TargetEffect::Resolved(AppliedEffect {
                    changed: true,
                    passed: true,
                    resisted: true,
                    absorbed: 0,
                    immune: false,
                    life_change: None,
                }),
                "resisted",
                true,
                true,
            ),
            (
                TargetEffect::Resolved(AppliedEffect {
                    changed: false,
                    passed: true,
                    resisted: false,
                    absorbed: 0,
                    immune: false,
                    life_change: None,
                }),
                "no_effect",
                true,
                true,
            ),
        ];
        for (effect, outcome, sound, passed) in cases {
            assert_eq!(effect.display_outcome(), outcome);
            assert_eq!(effect.plays_event_sound(), sound);
            assert_eq!(effect.passed(), passed);
        }
    }
}

impl EffectTarget {
    pub(super) const ALL: [Self; 4] = [Self::Selected, Self::Random, Self::Party, Self::CardTarget];
}

#[derive(Clone, Copy)]
pub(super) enum EffectAttribute {
    Physical,
    Magic,
    MagicalPhysical,
    PhysicalMagic,
    None,
}

impl EffectAttribute {
    pub(super) const ALL: [Self; 5] = [
        Self::Physical,
        Self::Magic,
        Self::MagicalPhysical,
        Self::PhysicalMagic,
        Self::None,
    ];
}

#[derive(Clone, Copy)]
pub(super) enum MotionElement {
    All,
    Health,
    Mind,
    Miracle,
    Arcane,
    Fire,
    Ice,
}

impl MotionElement {
    pub(super) const ALL: [Self; 7] = [
        Self::All,
        Self::Health,
        Self::Mind,
        Self::Miracle,
        Self::Arcane,
        Self::Fire,
        Self::Ice,
    ];
}

#[derive(Clone)]
pub(super) struct AttributedMotion {
    pub(super) element: MotionElement,
    pub(super) motion: CharacterMotion,
}

impl AttributedMotion {
    pub(super) fn numeric_view(&self) -> Value {
        use CharacterMotion::*;
        let life_action = |action| match action { 0 => "heal", 1 => "damage", 2 => "absorb", _ => "unknown" };
        let mut view = match &self.motion {
            Heal(amount) => json!({"kind":"heal","mode":"normal","amount":amount}),
            Damage(amount) => json!({"kind":"damage","mode":"normal","amount":amount}),
            Absorb(amount) => json!({"kind":"absorb","mode":"normal","amount":amount}),
            FullHeal => json!({"kind":"heal","mode":"full"}),
            FullDamage { absorb } => json!({"kind":if *absorb {"absorb"} else {"damage"}, "mode":"full"}),
            LevelRatio { action, amount } => json!({"kind":life_action(*action),"mode":"level_ratio","amount":amount}),
            WsnResolvedLife { action, amount, .. } => json!({"kind":life_action(*action),"mode":"fixed","amount":amount}),
            WsnLifeRoll { action, amount, scale_by_level } => json!({"kind":life_action(*action),"mode":if *scale_by_level {"level_ratio"} else {"fixed_roll"},"amount":amount}),
            LevelRatioCondition { action, amount } => json!({"kind":"condition","mode":"level_ratio","action":action,"amount":amount}),
            Enhance(kind, value, turns) => json!({"kind":"enhance","enhancement": (["action","avoidance","resistance","defense"][*kind as usize]),"value":value,"turns":turns}),
            Status(StatusMotion::Poison(value)) => json!({"kind":"poison","value":value}),
            Status(StatusMotion::Paralysis(value)) => json!({"kind":"paralysis","value":value}),
            Status(StatusMotion::Mentality(kind, turns)) => json!({"kind":"mentality","mentality":kind.map(Mentality::key),"turns":turns}),
            Status(StatusMotion::Timed(kind, turns)) => json!({"kind": (["bind","silence","face_up","antimagic"][*kind as usize]),"turns":turns}),
            DealCard(_) => json!({"kind":"deal_card"}),
            DiscardHand => json!({"kind":"discard_hand"}),
            RestoreSkills => json!({"kind":"restore_skills"}),
            LoseSkills => json!({"kind":"lose_skills"}),
            Summon(cards) => json!({"kind":"summon","count":cards.len()}),
            DismissSummons => json!({"kind":"dismiss_summons"}),
            VanishTarget => json!({"kind":"vanish_target"}),
            CancelAction => json!({"kind":"cancel_action"}),
        };
        view["element"] = json!(match self.element {
            MotionElement::All => "all", MotionElement::Health => "health",
            MotionElement::Mind => "mind", MotionElement::Miracle => "miracle",
            MotionElement::Arcane => "arcane", MotionElement::Fire => "fire", MotionElement::Ice => "ice",
        });
        view
    }

    fn against(
        &self,
        profile: BattleProfile,
        resisted: bool,
        level: i32,
        aptitude: i32,
    ) -> Option<CharacterMotion> {
        use CharacterMotion::{Absorb, Damage, Enhance, FullDamage, Heal, LevelRatio, Status};

        if let CharacterMotion::WsnResolvedLife { action, .. } = self.motion {
            return (!profile.blocks_element(self.element) && !(resisted && action == 0))
                .then(|| self.motion.clone());
        }
        if let CharacterMotion::WsnLifeRoll {
            action,
            amount,
            scale_by_level,
        } = self.motion
        {
            if profile.blocks_element(self.element) || (resisted && action == 0) {
                return None;
            }
            let scale = i64::from((level.max(1) + (aptitude + 1).div_euclid(2)).max(0));
            let amount = if scale_by_level {
                (i64::from(amount) * scale + 1) / 2
            } else {
                i64::from(amount)
            };
            let amount = (amount + if profile.weak_to(self.element) { 10 } else { 0 })
                .clamp(0, 1_000_000) as u32;
            let dice = (0..amount / 5).map(|_| random_below(10) + 1).sum::<u32>();
            let sides = amount % 5 * 2;
            let remainder = if sides == 0 {
                0
            } else {
                random_below(sides) + 1
            };
            return Some(CharacterMotion::WsnResolvedLife {
                action, amount: (dice + remainder).max(1), ignore_defense: false,
            });
        }
        let motion = match self.motion.clone() {
            LevelRatio { action, amount } => {
                let scale = i64::from((level.max(1) + (aptitude + 1).div_euclid(2)).max(0));
                let amount =
                    ((i64::from(amount) * scale + 1) / 2).clamp(1, i64::from(u32::MAX)) as u32;
                life_motion(action, amount)
            }
            CharacterMotion::LevelRatioCondition { action, amount } => {
                scaled_condition_motion(action, level.max(1) + (aptitude + 1).div_euclid(2), amount)
            }
            motion => motion,
        };
        if profile.blocks_element(self.element)
            || (resisted && !matches!(motion, Damage(_) | Absorb(_) | FullDamage { .. }))
        {
            return None;
        }
        let weak = profile.weak_to(self.element);
        let duration_rank = if level == 0 { 2 } else { vocation_rank(aptitude, crate::material::skin_vocation120()) };
        let duration_scale = [50, 80, 100, 120, 150][(duration_rank + usize::from(weak)).min(4)];
        let longer =
            |turns: u32| (turns.min(999) * duration_scale / 100).clamp(u32::from(turns > 0), 999);
        let stronger = |amount: u32| {
            if weak && amount > 0 {
                amount.saturating_add(10)
            } else {
                amount
            }
        };
        let stronger_delta =
            |delta: i32| delta.signum() * stronger(delta.unsigned_abs()).min(40) as i32;
        Some(match motion {
            Heal(amount) => Heal(stronger(amount)),
            Damage(amount) => Damage(stronger(amount)),
            Absorb(amount) => Absorb(stronger(amount)),
            Enhance(kind, value, turns) => Enhance(kind, value, longer(turns)),
            Status(StatusMotion::Poison(delta)) => {
                Status(StatusMotion::Poison(stronger_delta(delta)))
            }
            Status(StatusMotion::Paralysis(delta)) => {
                Status(StatusMotion::Paralysis(stronger_delta(delta)))
            }
            Status(StatusMotion::Mentality(kind, turns)) => Status(StatusMotion::Mentality(
                kind,
                longer(u32::from(turns)) as u16,
            )),
            Status(StatusMotion::Timed(kind, turns)) => {
                Status(StatusMotion::Timed(kind, longer(u32::from(turns)) as u16))
            }
            CharacterMotion::Summon(cards) if duration_scale != 100 => CharacterMotion::Summon(
                cards
                    .iter()
                    .cloned()
                    .map(|mut card| {
                        card.uses = card.uses.map(longer);
                        card
                    })
                    .collect(),
            ),
            motion => motion,
        })
    }
}

/// Reboot get_vocation_level: the selected skin may use 1.20 thresholds.
fn vocation_rank(aptitude: i32, vocation120: bool) -> usize {
    let limits = if vocation120 { [3, 7, 11, 15] } else { [3, 9, 15, 21] };
    limits.iter().filter(|&&threshold| aptitude >= threshold).count()
}

#[derive(Clone)]
pub(super) enum CharacterMotion {
    Heal(u32),
    FullHeal,
    Damage(u32),
    Absorb(u32),
    FullDamage {
        absorb: bool,
    },
    LevelRatio {
        action: u8,
        amount: u32,
    },
    WsnResolvedLife {
        action: u8,
        amount: u32,
        ignore_defense: bool,
    },
    WsnLifeRoll {
        action: u8,
        amount: u32,
        scale_by_level: bool,
    },
    LevelRatioCondition {
        action: u8,
        amount: i32,
    },
    Enhance(Enhancement, i32, u32),
    Status(StatusMotion),
    DealCard(NextDraw),
    DiscardHand,
    RestoreSkills,
    LoseSkills,
    Summon(Rc<[CombatCard]>),
    DismissSummons,
    VanishTarget,
    CancelAction,
}

impl CharacterMotion {
    fn apply_status(
        self,
        status: &mut MemberStatus,
        defense: f64,
        resisted: bool,
        compatibility: event::ClassicCompatibility,
    ) -> (bool, u32) {
        let changed = match self {
            Self::Heal(amount) => status.heal(amount) > 0,
            Self::WsnResolvedLife { action, amount, ignore_defense } => {
                if action == 0 {
                    status.heal_fixed(amount) > 0
                } else {
                    let damage = status.damage_fixed_with_defense(
                        amount, if ignore_defense { 0.0 } else { defense }, resisted,
                    );
                    return (damage > 0, if action == 2 { damage } else { 0 });
                }
            }
            Self::FullHeal => {
                let changed = status.hp() < status.max_hp();
                status.full_heal();
                changed
            }
            Self::Damage(amount) => status.damage_with_defense(amount, defense, resisted) > 0,
            Self::Absorb(amount) => {
                let damage = status.damage_with_defense(amount, defense, resisted);
                return (damage > 0, damage);
            }
            Self::FullDamage { absorb } => {
                let defense = if compatibility.engine_1_20_or_earlier {
                    crate::debug_diagnostics::warning("compatibility","full_damage_defense","legacy_rule");
                    defense
                } else {
                    0.0
                };
                let damage = status.damage_fixed_with_defense(status.max_hp(), defense, resisted);
                return (damage > 0, if absorb { damage } else { 0 });
            }
            Self::Enhance(kind, value, turns) => {
                status.set_enhancement(kind, value, turns);
                true
            }
            Self::Status(motion) => {
                motion.apply(status);
                true
            }
            _ => unreachable!("expected a status motion"),
        };
        (changed, 0)
    }
}

fn update_skill_uses(
    status: &MemberStatus,
    member: &mut Member,
    restore: bool,
) -> Result<(), String> {
    if restore {
        status.restore_skill_uses(member)?;
    } else {
        for card in &mut member.skills {
            card.remaining_uses = Some(0);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum StatusMotion {
    Poison(i32),
    Paralysis(i32),
    Mentality(Option<Mentality>, u16),
    Timed(TimedCondition, u16),
}

impl StatusMotion {
    pub(super) fn apply(self, status: &mut MemberStatus) {
        match self {
            Self::Poison(delta) => status.change_poison(delta),
            Self::Paralysis(delta) => status.change_paralysis(delta),
            Self::Mentality(mentality, turns) => status.set_mentality(mentality, turns),
            Self::Timed(condition, turns) => status.set_condition(condition, turns),
        }
    }
}

pub(super) fn read_mentality(kind: u8) -> Option<Mentality> {
    Some(match kind {
        0 => Mentality::Sleep,
        1 => Mentality::Confuse,
        2 => Mentality::Overheat,
        3 => Mentality::Brave,
        4 => Mentality::Panic,
        _ => return None,
    })
}

pub(super) fn life_motion(action: u8, amount: u32) -> CharacterMotion {
    match action {
        0 => CharacterMotion::Heal(amount),
        1 => CharacterMotion::Damage(amount),
        2 => CharacterMotion::Absorb(amount),
        _ => unreachable!("only life motions can be scaled"),
    }
}

fn scaled_condition_motion(action: u8, scale: i32, amount: i32) -> CharacterMotion {
    let scaled = i64::from(amount.max(0)) * i64::from(scale.max(0));
    condition_motion(action, ((scaled + 1) / 2).min(40) as i32)
}

pub(super) fn condition_motion(action: u8, amount: i32) -> CharacterMotion {
    let delta = if action % 2 == 0 { amount } else { -amount };
    CharacterMotion::Status(if action < 2 {
        StatusMotion::Paralysis(delta)
    } else {
        StatusMotion::Poison(delta)
    })
}

fn effect_visual_view(visual: EffectVisual, target: Selected, outcome: &'static str) -> Value {
    json!({
        "kind": "card_effect",
        "style": visual.as_str(),
        "outcome": outcome,
        "target": battle_round::fighter_view(target),
    })
}

pub(crate) fn life_change_view(target: Selected, before: u32, after: u32) -> Option<Value> {
    (crate::numeric_display() && before != after).then(|| json!({
        "kind": "life_change", "target": battle_round::fighter_view(target),
        "damage": before.saturating_sub(after), "hp_recovered": after.saturating_sub(before),
    }))
}

impl EventState {
    // Presentation only. Unlike the historical action report, these cues are
    // emitted at the point of use/result, including across dialogue boundaries.
    pub(super) fn card_cue_visible(&mut self, fighter: Selected) -> bool {
        if self.visual_playback.is_none() || self.fighter_reversed(fighter) || self.fighter_vanished(fighter) {
            return false;
        }
        match fighter {
            Selected::Party(_) => self.party_visible,
            Selected::Enemy(id) => self.battle.clone().and_then(|battle| {
                battle.enemies.get(id).and_then(|enemy| self.enemy_visible(id, enemy).ok())
            }).unwrap_or(false),
            Selected::Companion(id) => self.classic_companions.get(id)
                .is_some_and(|companion| !companion.state.withdrawn),
        }
    }

    fn cue_name(&self, fighter: Selected) -> Option<&str> {
        match fighter {
            Selected::Party(slot) => self.inn_state.party.member_name(slot).or_else(|| {
                self.member_names.as_ref()?.get(usize::from(slot)).map(String::as_str)
            }),
            Selected::Enemy(index) => Some(&self.battle.as_ref()?.enemies.get(index)?.name),
            Selected::Companion(id) => Some(&self.classic_companions.get(id)?.name),
        }
    }

    // Same disclosure as the corresponding battle/field card. An unexposed
    // enemy reveals only injury/condition icons, never a new life gauge.
    pub(super) fn cue_status(&self, target: Selected) -> Option<Value> {
        let status = match target {
            Selected::Party(slot) => self.status.get(usize::from(slot))?,
            Selected::Enemy(index) => {
                let enemy = self.battle.as_ref()?.enemies.get(index)?;
                self.enemy_states.get(&index).or(enemy.classic_state.as_ref())
                    .map_or(&enemy.initial_status, |state| &state.status)
            }
            Selected::Companion(id) => &self.classic_companions.get(id)?.state.status,
        };
        let exposed = !matches!(target, Selected::Enemy(_)) || crate::numeric_debug()
            || status.condition_turns(TimedCondition::FaceUp) > 0;
        let mut view = status.card_status(self.fighter_reversed(target));
        if !exposed {
            if let Some(fields) = view.as_object_mut() {
                for key in ["hp", "max_hp", "hp_segments"] { fields.remove(key); }
            }
        }
        Some(view)
    }

    pub(super) fn record_card_use(&mut self, actor: Selected, name: &str, kind: &str,
        art: Option<&wsn_keycode::PortraitArt>) {
        if !self.card_cue_visible(actor) { return; }
        let battle_id = self.battle.as_ref().map(|battle| battle.id);
        let name_of_actor = self.cue_name(actor).map(str::to_owned);
        let round = self.battle_round.number;
        if let Some(playback) = &mut self.visual_playback {
            let mut event = json!({"kind":"card_use", "battle_id":battle_id, "round":round, "name":name_of_actor,
                "actor":battle_round::fighter_view(actor), "card":{"name":name,"kind":kind}});
            // The exact selected header may have a small embedded image. Do not
            // substitute a different card or flatten a multi-layer composition.
            // Bound both a single cue and the whole reply, independently of card count.
            let image = art.filter(|art| art.layers.len() <= 1 && art.layers.iter().all(|layer| layer.pc_number.is_none()))
                .and_then(|art| art.image.as_ref()).filter(|image| !image.is_empty() && image.len() <= 48 * 1024);
            if let Some(image) = image {
                let used: usize = playback.iter().filter_map(|e| e["card"]["image_base64"].as_str()).map(str::len).sum();
                if used + image.len().div_ceil(3) * 4 <= 512 * 1024 {
                    event["card"]["image_base64"] = json!(crate::material::encode_base64(image));
                }
            }
            playback.push(event);
        }
    }

    // The caller checks visibility before applying the motion, so a card that
    // disappears as a consequence can still react on the preceding visible table.
    pub(super) fn record_card_result(&mut self, target: Selected, visible: bool,
        outcome: &str, change: Option<&str>, reason: Option<&str>, visual: Option<EffectVisual>,
        before: Option<Value>) {
        if !visible { return; }
        let battle_id = self.battle.as_ref().map(|battle| battle.id);
        let round = self.battle_round.number;
        let name = self.cue_name(target).map(str::to_owned);
        let status = self.cue_status(target);
        if let Some(playback) = &mut self.visual_playback {
            let mut event = json!({"kind":"card_result", "battle_id":battle_id,
                "target":battle_round::fighter_view(target), "outcome":outcome,
                "round":round, "name": name, "visual":visual.map_or("none", EffectVisual::as_str)});
            if let Some(reason) = reason { event["reason"] = json!(reason); }
            if let Some(status) = status { event["card_status"] = status; }
            if let Some(before) = before { event["status_before"] = before["status_effects"].clone(); }
            if let Some(change) = change { event["life"] = json!(change); }
            playback.push(event);
        }
    }

    pub(super) fn record_life_change(&mut self, target: Selected, before: u32, after: u32) {
        if self.visual_playback.is_none() { return; }
        let Some(event) = life_change_view(target, before, after) else { return; };
        if self.fighter_reversed(target) { return; }
        let visible = match target {
            Selected::Party(_) => self.party_visible,
            Selected::Enemy(id) => self.battle.clone().and_then(|battle| {
                battle.enemies.get(id).and_then(|enemy| self.enemy_visible(id, enemy).ok())
            }).unwrap_or(false),
            Selected::Companion(id) => self.classic_companions.get(id)
                .is_some_and(|companion| !companion.state.withdrawn),
        };
        if visible {
            self.visual_playback.as_mut().unwrap().push(event);
        }
    }

    pub(super) fn record_effect_visual(
        &mut self,
        visual: Option<EffectVisual>,
        target: Selected,
        result: &TargetEffect,
    ) {
        if let Some(visual) = visual.filter(|_| result.plays_event_sound()) {
            self.record_card_effect(visual, target, result.display_outcome());
        }
    }

    pub(super) fn record_card_effect(
        &mut self,
        visual: EffectVisual,
        target: Selected,
        outcome: &'static str,
    ) {
        if let Some(playback) = &mut self.visual_playback {
            playback.push(effect_visual_view(visual, target, outcome));
        }
    }

    pub(super) fn apply_character_effect(
        &mut self,
        target: EffectTarget,
        motions: &[AttributedMotion],
        check: Option<EffectCheck>,
        attribute: EffectAttribute,
        visual: Option<EffectVisual>,
    ) -> Result<bool, String> {
        let selected_enemy = if let Some(Selected::Enemy(index)) = self.selected {
            let battle = self.battle.clone().ok_or("no NEXT battle")?;
            let visible = self.enemy_visible(index, &battle.enemies[index])?;
            if !visible {
                self.selected = None;
            }
            Some(visible.then_some(Selected::Enemy(index)))
        } else {
            None
        };
        let targets: Vec<_> = match target {
            EffectTarget::Selected => {
                if let Some(enemy) = selected_enemy {
                    enemy.into_iter().collect()
                } else if let Some(companion @ Selected::Companion(_)) = self.selected {
                    vec![companion]
                } else {
                    self.selected_or_random()?
                        .map(Selected::Party)
                        .into_iter()
                        .collect()
                }
            }
            EffectTarget::Random => self.random_party_member(None).into_iter().collect(),
            EffectTarget::Party => (0..self.party_size).map(Selected::Party).collect(),
            EffectTarget::CardTarget => self
                .card_activation
                .as_ref()
                .into_iter()
                .flat_map(CardActivation::targets)
                .collect(),
        };
        let mut play_sound = !matches!(target, EffectTarget::CardTarget);
        for fighter in targets {
            if self.fighter_vanished(fighter) || self.fighter_reversed(fighter) {
                continue;
            }
            if matches!(target, EffectTarget::CardTarget) {
                if let Selected::Enemy(index) = fighter {
                    let Some(battle) = self.battle.clone() else {
                        continue;
                    };
                    if !self.enemy_visible(index, &battle.enemies[index])? {
                        continue;
                    }
                }
                play_sound = true;
            }
            let result = self.apply_target_effect(fighter, motions, check, attribute, 0, 6)?;
            self.record_effect_visual(visual, fighter, &result);
            if let Some((before, after)) = result.life_change() {
                self.record_life_change(fighter, before, after);
            }
            if let Selected::Party(slot) = fighter {
                if self.status[usize::from(slot)].vanished {
                    self.recover_vanished_card_owner(slot, false)?;
                }
            }
        }
        Ok(play_sound)
    }

    pub(super) fn play_effect_sound(&mut self, sound: &EffectSound) {
        match sound {
            EffectSound::Path(path) => self.play_sound(path),
            EffectSound::Shared(path) => {
                if let Ok(Some(data)) = crate::material::read_shared(path, crate::material::MaterialKind::Sound, 8 * 1024 * 1024) {
                    self.embedded_sounds.push(json!({
                        "before_sound_index": self.sounds.len(), "sound_bytes": data,
                    }));
                }
            }
            EffectSound::Embedded(data) => self.embedded_sounds.push(json!({
                "before_sound_index": self.sounds.len(), "sound_bytes": data,
            })),
        }
    }

    pub(super) fn apply_target_effect(
        &mut self,
        target: Selected,
        motions: &[AttributedMotion],
        check: Option<EffectCheck>,
        attribute: EffectAttribute,
        caster_level: i32,
        aptitude: i32,
    ) -> Result<TargetEffect, String> {
        let bonuses = self.defense_cards(target)?;
        let report_life = crate::numeric_display() && self.visual_playback.is_some();
        let classic = self.classic;
        let compatibility = self.classic_compatibility;
        // In Classic 1.50 an area erase leaves the NPC selectable, even in later battles.
        let keep_area_companion = classic
            && self.wsn_files.is_none()
            && self.battle.is_none()
            && matches!(target, Selected::Companion(_));
        let reboot = self.wsn_files.is_some() && crate::reboot_auto_selection() && self.battle.is_some();
        let reversed = self.fighter_reversed(target);
        let profile = self.fighter_profile(target);
        let (status, deck, party_member, enemy_skills, beasts) = match target {
            Selected::Party(slot) => {
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_mut()
                    .and_then(|members| members.get_mut(usize::from(slot)));
                (
                    &mut self.status[usize::from(slot)],
                    self.battle_decks.get_mut(usize::from(slot)),
                    member,
                    None,
                    self.party_beasts.entry(slot).or_default(),
                )
            }
            Selected::Enemy(_) | Selected::Companion(_) => {
                let cast = self.cast_state(target)?;
                (
                    &mut cast.status,
                    Some(&mut cast.deck),
                    None,
                    Some(&mut cast.skill_cards),
                    &mut cast.beasts,
                )
            }
        };
        let diagnostic=crate::debug_diagnostics::active();
        let diagnostic_before=diagnostic.then(||status.numeric_view());
        let diagnostic_hp=status.hp();
        if diagnostic {crate::debug_diagnostics::record("target_start",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":diagnostic_hp,"status":diagnostic_before}));}
        if profile.blocks_effect(attribute, status) {
            if diagnostic {crate::debug_diagnostics::record("target_effect",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":diagnostic_hp,"after_hp":diagnostic_hp,"immune":true}));}
            // Preserve the same outward signal as the original avoidance branch.
            return Ok(TargetEffect::Ineffective {
                plays_event_sound: !check.is_some_and(|check| !check.resistance),
            });
        }
        let resisted = match checked_effect(check, profile, status, &bonuses) {
            EffectOutcome::Avoided => {if diagnostic {crate::debug_diagnostics::record("target_effect",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":diagnostic_hp,"after_hp":diagnostic_hp,"avoided":true}));}return Ok(TargetEffect::Avoided);},
            EffectOutcome::Resisted => true,
            EffectOutcome::Applied => false,
        };
        let before = report_life.then(|| status.hp());
        let mut party_member = party_member;
        let mut enemy_skills = enemy_skills;
        let mut deck = deck;
        let mut changed = false;
        let mut absorbed: u32 = 0;
        let mut cancelled = false;
        let mut vanished = false;
        let mut blocked = false;
        let mut eligible = false;
        for motion in motions {
            if classic && !event_effect::can_apply_motion(&motion.motion, status) {
                continue;
            }
            if profile.blocks_element(motion.element) { blocked = true; }
            else { eligible = true; }
            let Some(motion) = motion.against(profile, resisted, caster_level, aptitude) else {
                continue;
            };
            let defense = profile.defense(status, &bonuses);
            match motion {
                CharacterMotion::DealCard(_) | CharacterMotion::DiscardHand => {
                    if let Some(deck) = &mut deck {
                        if !reversed && status.matches_life_status(LifeStatus::Active) {
                            deck.apply(motion);
                            changed = true;
                        }
                    }
                }
                CharacterMotion::CancelAction => {
                    if deck.is_some() && !reversed && status.matches_life_status(LifeStatus::Active)
                    {
                        cancelled = true;
                        changed = true;
                    }
                }
                CharacterMotion::Summon(cards) => {
                    let previous = beasts.len();
                    add_summons(beasts, cards, status, classic);
                    changed |= previous != beasts.len();
                }
                CharacterMotion::DismissSummons => {
                    changed |= dismiss_summons(beasts);
                }
                CharacterMotion::VanishTarget => {
                    changed = true;
                    if keep_area_companion {
                        continue;
                    }
                    vanished = true;
                    if matches!(target, Selected::Companion(_)) && compatibility.keep_companions {
                        crate::debug_diagnostics::warning("compatibility","keep_companions","legacy_rule");
                        continue;
                    }
                    let pending = matches!(target, Selected::Party(_))
                        && compatibility.cancel_before_redisposition;
                    if pending {
                        crate::debug_diagnostics::warning("compatibility","cancel_before_redisposition","legacy_rule");
                    }
                    status.vanish(pending);
                    break;
                }
                CharacterMotion::RestoreSkills | CharacterMotion::LoseSkills => {
                    let restore = matches!(motion, CharacterMotion::RestoreSkills);
                    if let Some(member) = &mut party_member {
                        update_skill_uses(status, member, restore)?;
                        changed = true;
                    }
                    if let Some(cards) = &mut enemy_skills {
                        for card in cards.iter_mut() {
                            let uses = if restore { card.limit } else { Some(0) };
                            changed |= card.uses != uses;
                            card.uses = uses;
                        }
                    }
                }
                motion => {
                    let calculation=diagnostic.then(||match &motion{
                        CharacterMotion::Heal(v)=>json!({"motion":"heal","amount":v}),
                        CharacterMotion::Damage(v)=>json!({"motion":"damage","amount":v}),
                        CharacterMotion::Absorb(v)=>json!({"motion":"absorb","amount":v}),
                        CharacterMotion::WsnResolvedLife{action,amount,ignore_defense}=>json!({"motion":"resolved_life","action":action,"amount":amount,"ignore_defense":ignore_defense}),
                        CharacterMotion::FullHeal=>json!({"motion":"full_heal"}),
                        CharacterMotion::FullDamage{absorb}=>json!({"motion":"full_damage","absorb":absorb}),
                        _=>json!({"motion":"status"})
                    });
                    let motion_before=status.hp();
                    let (applied, drain) =
                        motion.apply_status(status, defense, resisted, compatibility);
                    if let Some(calculation)=calculation{crate::debug_diagnostics::record("motion",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":motion_before,"after_hp":status.hp(),"defense":defense,"resisted":resisted,"applied":applied,"calculation":calculation,"absorbed":drain}));}
                    changed |= applied;
                    absorbed = absorbed.saturating_add(drain);
                    if reboot && applied {
                        if let Some(deck) = &mut deck { deck.adjust_reboot_status(status); }
                        if !status.matches_life_status(LifeStatus::Active) { cancelled = true; }
                    }
                    if classic {
                        changed |= dismiss_unconscious_summons(beasts, status);
                    }
                }
            }
        }
        // Capture the value while we still hold the status. A vanishing
        // companion can leave the cast list during the following operation.
        let life_change = before.map(|hp| (hp, status.hp()));
        if diagnostic {crate::debug_diagnostics::record("target_effect",json!({"target":crate::debug_trace::target_id(Some(target)),"before_hp":diagnostic_hp,"after_hp":status.hp(),"before_status":diagnostic_before,"after_status":status.numeric_view(),"resisted":resisted,"immune":blocked&&!eligible,"absorbed":absorbed,"changed":changed,"cancelled":cancelled,"vanished":vanished}));}
        if cancelled {
            self.battle_round.cancel_action(target);
        }
        if vanished {
            self.vanish_fighter(target)?;
        }
        let passed = !resisted
            || motions.iter().any(|motion| {
                matches!(
                    motion.motion,
                    CharacterMotion::Damage(_)
                        | CharacterMotion::Absorb(_)
                        | CharacterMotion::FullDamage { .. }
                        | CharacterMotion::WsnLifeRoll { action: 1 | 2, .. }
                        | CharacterMotion::WsnResolvedLife { action: 1 | 2, .. }
                        | CharacterMotion::LevelRatio { action: 1 | 2, .. }
                )
            });
        Ok(TargetEffect::Resolved(AppliedEffect {
            changed,
            absorbed,
            passed,
            resisted,
            immune: blocked && !eligible,
            life_change,
        }))
    }
}
