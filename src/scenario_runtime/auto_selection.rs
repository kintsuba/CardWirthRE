//! Opt-in Reboot-style automatic orders. Never used by the legacy selector.
use super::super::event_effect::StatusMotion;
use super::*;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum BonusKind {
    Heal,
    Runaway,
}

#[derive(Default)]
pub(super) struct SelectionPlans {
    normal: HashMap<(Selected, BonusKind), u32>,
    beasts: HashMap<(Selected, BonusKind), u32>,
}

// Py keeps priorityacts after the actor has executed. Store the actual
// target of each bonused motion instead of re-reading a spent card.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct PriorityEntry {
    pub(super) actor: Selected,
    pub(super) target: Selected,
    kind: BonusKind,
    pub(super) beast: bool,
}

impl SelectionPlans {
    pub(super) fn from_history(entries: &[PriorityEntry]) -> Self {
        let mut plans = Self::default();
        for row in entries {
            let group = if row.beast { &mut plans.beasts } else { &mut plans.normal };
            let count = group.entry((row.target, row.kind)).or_default();
            *count = count.saturating_add(1);
        }
        plans
    }

    fn count(&self, target: Selected, kind: BonusKind, beast: bool) -> u32 {
        let plans = if beast { &self.beasts } else { &self.normal };
        plans.get(&(target, kind)).copied().unwrap_or(0)
    }

    fn register(
        &mut self,
        targets: &[Selected],
        motions: &[AttributedMotion],
        runaway: bool,
        beast: bool,
    ) {
        let plans = if beast {
            &mut self.beasts
        } else {
            &mut self.normal
        };
        for motion in motions {
            let Some(kind) = bonus_kind(&motion.motion, runaway) else {
                continue;
            };
            for target in targets {
                let count = plans.entry((*target, kind)).or_default();
                *count = count.saturating_add(1);
            }
        }
    }
}

fn bonus_kind(motion: &CharacterMotion, runaway: bool) -> Option<BonusKind> {
    use CharacterMotion::*;
    match motion {
        Heal(_)
        | FullHeal
        | WsnLifeRoll { action: 0, .. }
        | WsnResolvedLife { action: 0, .. }
        | LevelRatio { action: 0, .. } => Some(BonusKind::Heal),
        VanishTarget if runaway => Some(BonusKind::Runaway),
        _ => None,
    }
}

fn life_bonus(kind: BonusKind, hp: u32, max: u32, already: u32) -> i32 {
    let per = ((u64::from(hp) * 100) / u64::from(max.max(1))).min(100) as i32;
    let heal = match per {
        50.. => -1,
        33..=49 => 0,
        25..=32 => 1,
        20..=24 => 2,
        16..=19 => 3,
        14..=15 => 4,
        12..=13 => 5,
        1..=11 => 17 - per,
        _ => max.min(i32::MAX as u32).max(17) as i32,
    };
    let mut bonus = match kind {
        BonusKind::Heal => heal,
        BonusKind::Runaway if per >= 12 => heal + 4,
        BonusKind::Runaway => 21 - per,
    };
    if already > 0 {
        bonus = bonus.min(0);
        if kind == BonusKind::Heal {
            bonus = bonus.saturating_sub(already.min(i32::MAX as u32) as i32);
        }
    }
    bonus
}

fn score(aptitude: i32, exchange: bool, roll: i32, target_bonus: i32) -> i64 {
    let aptitude = if exchange {
        aptitude - 6
    } else {
        aptitude.max(0)
    };
    i64::from((1 + aptitude).div_euclid(2)) + i64::from(roll) + i64::from(target_bonus)
}

// Preserve the hand order among ordinary cards, and evaluate exchange last.
// The random function is injected for fixed-dice regression tests.
fn choose_index(candidates: &[(i32, bool, i32)], mut die: impl FnMut() -> i32) -> Option<usize> {
    let mut best = None;
    for exchange in [false, true] {
        for (index, &(aptitude, is_exchange, bonus)) in candidates.iter().enumerate() {
            if exchange != is_exchange {
                continue;
            }
            let value = score(aptitude, exchange, die(), bonus);
            if best.is_none_or(|(_, previous)| value > previous) {
                best = Some((index, value));
            }
        }
    }
    best.map(|(index, _)| index)
}

struct TargetPlan {
    bonus: i32,
    options: Vec<Selected>,
    all_or_self: bool,
}

impl TargetPlan {
    fn choose(self) -> (Option<Selected>, Vec<Selected>) {
        if self.all_or_self || self.options.is_empty() {
            (None, self.options)
        } else {
            let target = if self.options.len() == 1 {
                self.options[0]
            } else {
                self.options[random_below(self.options.len() as u32) as usize]
            };
            (Some(target), vec![target])
        }
    }
}

fn is_effective_motion(motion: &CharacterMotion, status: &MemberStatus) -> bool {
    use CharacterMotion::*;
    let conscious = !status.matches_life_status(LifeStatus::Unconscious);
    match motion {
        Heal(_)
        | FullHeal
        | WsnLifeRoll { action: 0, .. }
        | WsnResolvedLife { action: 0, .. }
        | LevelRatio { action: 0, .. } => status.hp() < status.max_hp(),
        Status(StatusMotion::Poison(value)) if *value < 0 => {
            status.matches_life_status(LifeStatus::Poisoned)
        }
        Status(StatusMotion::Paralysis(value)) if *value < 0 => {
            status.matches_life_status(LifeStatus::Paralyzed)
        }
        Status(StatusMotion::Mentality(kind, _)) => {
            conscious
                && !status
                    .matches_life_status(kind.map_or(LifeStatus::Normal, LifeStatus::Mentality))
        }
        Status(StatusMotion::Timed(kind, turns)) => {
            let present = status.condition_turns(*kind) > 0;
            if *turns == 0 {
                present && (!matches!(kind, TimedCondition::AntiMagic) || conscious)
            } else {
                conscious && !present
            }
        }
        LevelRatioCondition { action: 1, .. } => status.matches_life_status(LifeStatus::Paralyzed),
        LevelRatioCondition { action: 3, .. } => status.matches_life_status(LifeStatus::Poisoned),
        DealCard(_) | DiscardHand | CancelAction => status.matches_life_status(LifeStatus::Active),
        Enhance(kind, value, _) => {
            let current = status.enhancement(*kind);
            conscious
                && if *value == 0 {
                    current != 0
                } else if *value < 0 {
                    (*value).clamp(-10, 10) < current
                } else {
                    current < (*value).clamp(-10, 10)
                }
        }
        Summon(_) | DismissSummons | VanishTarget => event_effect::can_apply_motion(motion, status),
        _ => conscious,
    }
}

// Standard action definitions used only for selection when no skin action XML
// is loaded. Execution still uses the existing engine's action implementation.
// The enemy escape action has an independent WSN fallback definition.
fn standard_action(id: i8) -> Option<CardSelection> {
    use CharacterMotion::*;
    let (physical, mental, target, motion, element, enhancements) = match id {
        -1 => (2, -5, 0, None, MotionElement::All, [-10, -10, 0]),
        0 => (2, 4, 1, Some(DiscardHand), MotionElement::All, [0; 3]),
        1 => (3, 3, 3, Some(Damage(2)), MotionElement::All, [0; 3]),
        2 => (3, 1, 3, Some(Damage(4)), MotionElement::All, [0; 3]),
        3 => (0, 3, 3, Some(Damage(3)), MotionElement::All, [0; 3]),
        4 => (
            0,
            5,
            3,
            Some(DealCard(NextDraw::Action(-1))),
            MotionElement::Mind,
            [0; 3],
        ),
        5 => (5, 4, 0, None, MotionElement::All, [0, 5, 5]),
        6 => (1, 4, 0, None, MotionElement::All, [5, 0, 0]),
        _ => return None,
    };
    Some(CardSelection {
        materials: None,
        wsn: None,
        events: Vec::new(),
        level: 0,
        skill: false,
        name: BattleCard::action_name(id).into(),
        effect: CardEffect {
            auto_hold: false,
            target,
            all: false,
            spell: false,
            attribute: Some(if id == 0 {
                EffectAttribute::None
            } else {
                EffectAttribute::Physical
            }),
            check: 2,
            success_rate: 0,
            physical,
            mental,
            enhancements,
            motions: Some(
                motion
                    .into_iter()
                    .map(|motion| AttributedMotion { element, motion })
                    .collect(),
            ),
            sound: None,
            effect_sound: None,
            keycodes: Vec::new(),
            self_heal: None,
            visual: None,
        },
    })
}

impl EventState {
    fn experimental_selection(
        &mut self,
        actor: Selected,
        card: &BattleCard,
    ) -> Result<Option<CardSelection>, String> {
        match card {
            BattleCard::Action(id) => {
                if !self.experimental_action_allowed(actor, *id) {
                    return Ok(None);
                }
                let level = self.card_status(actor)?.level;
                match wsn_content::skin_action_selection(*id, level) {
                    Ok(Some(selection)) => Ok(Some(selection)),
                    Ok(None) if *id == 7 => Ok(Some(wsn_content::default_runaway_selection(level)?)),
                    Ok(None) => Ok(standard_action(*id)),
                    Err(_) => Ok(None), // An unavailable skin action must not abort the round.
                }
            }
            BattleCard::Beast { slot, .. } => Ok(self
                .beasts_mut(actor)?
                .get(*slot as usize)
                .filter(|card| card.available())
                .map(|card| card.selection.clone())),
            BattleCard::Item { .. } | BattleCard::Skill { .. } => match actor {
                Selected::Party(slot) => Ok(self.party_battle_card(usize::from(slot), card).ok()),
                _ => Ok(self
                    .cast_state(actor)?
                    .card(card)
                    .filter(|card| card.available())
                    .map(|card| card.selection.clone())),
            },
        }
    }

    fn experimental_target_plan(
        &mut self,
        actor: Selected,
        selection: &CardSelection,
        runaway: bool,
        beast: bool,
        plans: &SelectionPlans,
    ) -> Result<Option<TargetPlan>, String> {
        let effect = &selection.effect;
        if effect.check_supported().is_err() {
            return Ok(None);
        }
        let penalty = effect.keycodes.iter().any(|key| crate::material::is_skin_penalty_keycode(key))
            || crate::material::is_skin_penalty_keycode(&selection.name);
        if !beast && !penalty && selection.effect.auto_hold {
            return Ok(None);
        }
        let actor_status = self.card_status(actor)?;
        let silence = effect.spell
            && (actor_status.condition_turns(TimedCondition::Silence) > 0
                || !actor_status.matches_life_status(LifeStatus::Active));
        let antimagic = !beast
            && actor_status.condition_turns(TimedCondition::AntiMagic) > 0
            && matches!(
                effect.attribute,
                Some(EffectAttribute::Magic | EffectAttribute::PhysicalMagic)
            );
        if silence || antimagic {
            return Ok(None);
        }
        let motions = effect.motions.as_deref().unwrap_or_default();
        let no_effect_motions = selection.wsn.as_ref().map(|scope| scope.auto_noeffect.as_slice()).unwrap_or_default();
        let no_effect = effect.target == 0 || (motions.is_empty() && no_effect_motions.is_empty());
        if no_effect && effect.enhancements.iter().all(|&value| value == 0) {
            return Ok(None);
        }
        if effect.target == 0 {
            if beast {
                return Ok(None);
            }
            return Ok(Some(TargetPlan {
                bonus: 0,
                options: Vec::new(),
                all_or_self: true,
            }));
        }
        let candidates = if effect.target == 1 {
            vec![actor]
        } else {
            self.card_candidates(actor, effect.target)?
        };
        let mut ranked = Vec::new();
        let mut actual_motions = motions.iter();
        let mut noops = no_effect_motions.iter().peekable();
        for motion_index in 0..motions.len() + no_effect_motions.len() {
            let (element, motion) = if noops.peek().is_some_and(|(index, _)| *index == motion_index) {
                (noops.next().unwrap().1, None)
            } else {
                let motion = actual_motions.next().expect("authored motion order");
                (motion.element, Some(&motion.motion))
            };
            for target in &candidates {
                let profile = self.fighter_profile(*target);
                let status = self.card_status(*target)?;
                // Py ignores temporary anti-magic in the target filter when
                // selecting for a summon, penalty card or enemy/friend.
                let mut filter_status = status.clone();
                if beast || penalty || !matches!(actor, Selected::Party(_)) {
                    filter_status.set_condition(TimedCondition::AntiMagic, 0);
                }
                let immune = profile.blocks_effect(effect.attribute.unwrap(), &filter_status);
                if profile.blocks_element(element)
                    || !motion.map_or_else(|| !status.matches_life_status(LifeStatus::Unconscious),
                        |motion| is_effective_motion(motion, status))
                {
                    continue;
                }
                let (hp, max, level) = (status.hp(), status.max_hp(), status.level);
                let effective = match motion {
                    Some(CharacterMotion::Summon(cards)) => {
                        let beasts = self.beasts_mut(*target)?;
                        let capacity = (usize::from(level) + 2).div_ceil(4).clamp(1, 10);
                        beasts.iter().filter(|card| !card.exhausted_beast()).count() < capacity
                            && cards.iter().any(|card| !card.beast_removes(&filter_status))
                    }
                    Some(CharacterMotion::DismissSummons) => {
                        self.beasts_mut(*target)?.iter().any(|card| {
                            !card.attached && !card.exhausted_beast() && card.limit.is_some()
                        })
                    }
                    _ => true,
                };
                if !effective {
                    continue;
                }
                let bonus = motion.and_then(|motion| bonus_kind(motion, runaway)).map_or(0, |kind| {
                    life_bonus(kind, hp, max, plans.count(*target, kind, beast))
                });
                ranked.push((bonus, motion_index, *target, immune));
            }
        }
        // The first filter checks card-wide immunity. When an all-range card
        // has at least one effective target, Reboot's bonus pass considers
        // all original targets and only the motion/element filter.
        if !ranked.iter().any(|row| !row.3) { return Ok(None); }
        if !effect.all { ranked.retain(|row| !row.3); }
        let Some(max_bonus) = ranked.iter().map(|row| row.0).max() else {
            return Ok(None);
        };
        let all_or_self = effect.all || effect.target == 1;
        let options = if all_or_self {
            candidates
        } else {
            // Reboot first selects targets of the highest-bonus motion; for
            // equal bonuses use the first authored motion and randomize only
            // among those targets, after deciding which card to play.
            let first = ranked
                .iter()
                .filter(|row| row.0 == max_bonus)
                .map(|row| row.1)
                .min()
                .unwrap();
            let best_targets = ranked.iter().filter(|row| row.0 == max_bonus)
                .map(|row| row.2).collect::<HashSet<_>>();
            ranked.into_iter().filter_map(|(_, motion, target, _)| {
                (motion == first && best_targets.contains(&target)).then_some(target)
            }).collect()
        };
        Ok(Some(TargetPlan {
            bonus: max_bonus,
            options,
            all_or_self,
        }))
    }

    pub(super) fn experimental_order(
        &mut self,
        actor: Selected,
        hand: &[BattleCard],
        plans: &mut SelectionPlans,
    ) -> Result<Option<Order>, String> {
        let mut candidates = Vec::new();
        let mut scores = Vec::new();
        for (index, card) in hand.iter().enumerate() {
            let Some(selection) = self.experimental_selection(actor, card)? else {
                continue;
            };
            let pocket = match card {
                BattleCard::Skill { .. } => Some(0),
                BattleCard::Item { .. } => Some(1),
                _ => None,
            };
            let penalty = selection.effect.keycodes.iter().any(|key| crate::material::is_skin_penalty_keycode(key))
                || crate::material::is_skin_penalty_keycode(&selection.name);
            if let Some(pocket) = pocket.filter(|_| !penalty) {
                let holds = match actor {
                    Selected::Party(slot) => self.inn_state.party.members.as_ref()
                        .and_then(|members| members.get(usize::from(slot)))
                        .map_or([false; 2], |member| member.auto_hold_pockets),
                    _ => self.cast_state(actor)?.auto_hold_pockets,
                };
                if holds[pocket] { continue; }
            }
            let runaway = matches!(card, BattleCard::Action(7));
            let Some(targets) =
                self.experimental_target_plan(actor, &selection, runaway, false, plans)?
            else {
                continue;
            };
            let mut targets = targets;
            if matches!(card, BattleCard::Action(1..=4)) && selection.wsn.is_none() {
                let mut executable = Vec::new();
                for fighter in targets.options {
                    if self.card_status(fighter)?.matches_life_status(LifeStatus::Alive) { executable.push(fighter); }
                }
                if executable.is_empty() { continue; }
                targets.options = executable;
            }
            let aptitude = self
                .fighter_profile(actor)
                .aptitude(selection.effect.physical, selection.effect.mental);
            scores.push((
                aptitude,
                matches!(card, BattleCard::Action(0)),
                targets.bonus,
            ));
            candidates.push((index, selection, targets, runaway));
        }
        let Some(chosen) = choose_index(&scores, || 1 + random_below(6) as i32) else {
            return Ok(None);
        };
        let (index, selection, targets, runaway) = candidates.swap_remove(chosen);
        let (target, actual) = targets.choose();
        plans.register(
            &actual,
            selection.effect.motions.as_deref().unwrap_or_default(),
            runaway,
            false,
        );
        Ok(Some(Order {
            hand_index: index,
            target,
        }))
    }

    pub(super) fn experimental_beast_target(
        &mut self,
        actor: Selected,
        selection: &CardSelection,
        plans: &mut SelectionPlans,
    ) -> Result<Option<Option<Selected>>, String> {
        let Some(targets) = self.experimental_target_plan(actor, selection, false, true, plans)?
        else {
            return Ok(None);
        };
        let (target, actual) = targets.choose();
        plans.register(
            &actual,
            selection.effect.motions.as_deref().unwrap_or_default(),
            false,
            true,
        );
        Ok(Some(target))
    }

    pub(super) fn action_priority_entries(&mut self, action: &QueuedAction, initial: bool) -> Vec<PriorityEntry> {
        let Ok(Some(selection)) = self.experimental_selection(action.actor, &action.card) else { return Vec::new(); };
        let Ok(targets) = self.card_targets(action.actor, &selection.effect, action.target) else { return Vec::new(); };
        let beast = !initial && matches!(action.card, BattleCard::Beast { .. });
        let runaway = matches!(action.card, BattleCard::Action(7));
        selection.effect.motions.as_deref().unwrap_or_default().iter().filter_map(|motion| bonus_kind(&motion.motion, runaway))
            .flat_map(|kind| targets.iter().map(move |&target| PriorityEntry { actor: action.actor, target, kind, beast }))
            .collect()
    }

    pub(super) fn register_experimental_action(
        &mut self,
        action: &QueuedAction,
        plans: &mut SelectionPlans,
    ) -> Result<(), String> {
        let Ok(Some(selection)) = self.experimental_selection(action.actor, &action.card) else {
            return Ok(());
        };
        let effect = &selection.effect;
        let Ok(targets) = self.card_targets(action.actor, effect, action.target) else {
            return Ok(());
        };
        plans.register(
            &targets,
            effect.motions.as_deref().unwrap_or_default(),
            matches!(action.card, BattleCard::Action(7)),
            matches!(action.card, BattleCard::Beast { .. }),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_priority_history_is_preserved_and_late_beast_is_separate() {
        let target = Selected::Party(0);
        let rows = vec![
            PriorityEntry { actor: Selected::Party(1), target, kind: BonusKind::Heal, beast: false },
            PriorityEntry { actor: Selected::Enemy(0), target, kind: BonusKind::Heal, beast: false },
            PriorityEntry { actor: Selected::Companion(1), target, kind: BonusKind::Heal, beast: true },
        ];
        let saved = serde_json::to_string(&rows).unwrap();
        let restored: Vec<PriorityEntry> = serde_json::from_str(&saved).unwrap();
        let plans = SelectionPlans::from_history(&restored);
        assert_eq!(plans.count(target, BonusKind::Heal, false), 2);
        assert_eq!(plans.count(target, BonusKind::Heal, true), 1);
        assert_eq!(life_bonus(BonusKind::Heal, 5, 100, plans.count(target, BonusKind::Heal, false)), -2);
    }

    #[test]
    fn fixed_dice_ties_and_exchange_follow_reboot() {
        let cards = [(6, true, 0), (-8, false, 0), (8, false, 0)];
        let mut rolls = [5, 1, 5].into_iter();
        assert_eq!(choose_index(&cards, || rolls.next().unwrap()), Some(1));
        assert_eq!(choose_index(&cards, || 1), Some(2));
        assert_eq!(score(1, true, 1, 0), -1);
    }

    #[test]
    fn crisis_healing_and_duplicate_plans_match_reboot() {
        for (hp, expected) in [
            (100, -1),
            (50, -1),
            (49, 0),
            (33, 0),
            (32, 1),
            (25, 1),
            (24, 2),
            (20, 2),
            (19, 3),
            (16, 3),
            (15, 4),
            (14, 4),
            (13, 5),
            (12, 5),
            (11, 6),
            (10, 7),
            (1, 16),
            (0, 100),
        ] {
            assert_eq!(life_bonus(BonusKind::Heal, hp, 100, 0), expected);
        }
        assert_eq!(life_bonus(BonusKind::Heal, 10, 100, 2), -2);
        assert_eq!(life_bonus(BonusKind::Runaway, 60, 100, 0), 3);
        assert_eq!(life_bonus(BonusKind::Runaway, 10, 100, 0), 11);
        let mut plans = SelectionPlans::default();
        let target = Selected::Party(0);
        let motion = AttributedMotion {
            element: MotionElement::All,
            motion: CharacterMotion::Heal(1),
        };
        plans.register(&[target], &[motion], false, false);
        assert_eq!(plans.count(target, BonusKind::Heal, false), 1);
        assert_eq!(plans.count(target, BonusKind::Heal, true), 0);
    }
}
