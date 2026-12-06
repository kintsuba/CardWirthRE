use super::*;

#[derive(Clone, Copy)]
enum Scope {
    Selected,
    Random,
    Party,
}

#[derive(Clone)]
pub(crate) struct ClassicEffect {
    scope: Scope,
    motions: Vec<AttributedMotion>,
    sound: Option<String>,
    check: Option<EffectCheck>,
    attribute: EffectAttribute,
}

pub(crate) fn read_classic_effect(
    input: &mut &[u8],
    tree_depth: usize,
    embedded_depth: u8,
) -> Result<Option<ClassicEffect>, String> {
    let level = read_i32(input, "classic effect level")?.clamp(-65536, 65536);
    let scope = byte(input, "classic effect target")?;
    let attribute = byte(input, "classic effect attribute")?;
    let resist = byte(input, "classic effect check")?;
    let success_rate = read_i32(input, "classic effect success rate")?;
    let sound = classic_battle::classic_sound(input)?;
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
    Ok(Some(ClassicEffect {
        scope,
        motions,
        sound,
        check,
        attribute,
    }))
}

// WSN event effects with an unconditional, untyped effect and party targets.
pub(crate) fn read_wsn_effect(
    effect: roxmltree::Node<'_, '_>,
) -> Result<Option<ClassicEffect>, String> {
    if effect.attribute("resisttype") != Some("Unfail")
        || effect.attribute("effecttype") != Some("None")
        || effect
            .attribute("ignite")
            .is_some_and(|value| value != "False")
    {
        return Ok(None);
    }
    let scope = match effect.attribute("targetm") {
        Some("Selected") => Scope::Selected,
        Some("Random") => Scope::Random,
        Some("Party") => Scope::Party,
        _ => return Ok(None),
    };
    let mut motions = Vec::new();
    if let Some(list) = effect.children().find(|node| node.has_tag_name("Motions")) {
        for node in list.children().filter(roxmltree::Node::is_element) {
            if !node.has_tag_name("Motion") || node.attribute("element") != Some("All") {
                return Ok(None);
            }
            let number = |attribute, default: i32| {
                node.attribute(attribute).map_or(Ok(default), |value| {
                    value
                        .parse::<i32>()
                        .map_err(|_| format!("invalid WSN motion {attribute}: {value}"))
                })
            };
            let timed =
                |condition, turns| CharacterMotion::Status(StatusMotion::Timed(condition, turns));
            let motion_type = node.attribute("type").unwrap_or_default();
            let motion = match motion_type {
                "NoEffect" => continue,
                "Heal" if node.attribute("damagetype") == Some("Max") => CharacterMotion::FullHeal,
                "GetSkillPower" if node.attribute("damagetype") == Some("Max") => {
                    CharacterMotion::RestoreSkills
                }
                "DisPoison" if node.attribute("damagetype") == Some("Max") => {
                    CharacterMotion::Status(StatusMotion::Poison(-40))
                }
                "Normal" => CharacterMotion::Status(StatusMotion::Mentality(None, 0)),
                "DisBind" => timed(TimedCondition::Bind, 0),
                "DisSilence" => timed(TimedCondition::Silence, 0),
                "FaceUp" => timed(
                    TimedCondition::FaceUp,
                    number("duration", 10)?.clamp(1, 999) as u16,
                ),
                "FaceDown" => timed(TimedCondition::FaceUp, 0),
                "DisAntiMagic" => timed(TimedCondition::AntiMagic, 0),
                "VanishBeast" => CharacterMotion::DismissSummons,
                "EnhanceAction" | "EnhanceAvoid" | "EnhanceResist" | "EnhanceDefense" => {
                    let kind = match motion_type {
                        "EnhanceAction" => Enhancement::ALL[0],
                        "EnhanceAvoid" => Enhancement::ALL[1],
                        "EnhanceResist" => Enhancement::ALL[2],
                        _ => Enhancement::ALL[3],
                    };
                    CharacterMotion::Enhance(
                        kind,
                        number("value", 0)?,
                        number("duration", 10)?.clamp(0, 999) as u32,
                    )
                }
                _ => return Ok(None),
            };
            motions.push(AttributedMotion {
                element: MotionElement::All,
                motion,
            });
        }
    }
    Ok(Some(ClassicEffect {
        scope,
        motions,
        sound: effect
            .attribute("sound")
            .filter(|sound| !sound.is_empty())
            .map(|sound| sound.replace('\\', "/")),
        check: None,
        attribute: EffectAttribute::None,
    }))
}

pub(super) fn can_apply_motion(motion: &CharacterMotion, status: &MemberStatus) -> bool {
    !status.matches_life_status(LifeStatus::Unconscious)
        || matches!(
            motion,
            CharacterMotion::Heal(_)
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

impl ClassicEffect {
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
    pub(super) fn apply_classic_effect(&mut self, effect: &ClassicEffect) -> Result<(), String> {
        if matches!(effect.scope, Scope::Selected) {
            if let Some(target @ Selected::Companion(id)) = self.selected {
                if effect.allows_target(&self.classic_companions.state_mut(id)?.status) {
                    self.apply_classic_effect_to(effect, target)?;
                }
                return Ok(());
            }
        }
        if let Some(Selected::Enemy(index)) = self.selected {
            let battle = self.battle.clone().ok_or("no classic battle")?;
            if !self.enemy_visible(index, &battle.enemies[index])? {
                self.selected = None;
                if matches!(effect.scope, Scope::Selected) {
                    return Ok(());
                }
            } else if matches!(effect.scope, Scope::Selected) {
                let target = Selected::Enemy(index);
                if effect.allows_target(&self.enemy_state(index)?.status) {
                    self.apply_classic_effect_to(effect, target)?;
                }
                return Ok(());
            }
        }
        let mut selected = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let slots = effect.party_targets(
            &mut selected,
            &self.status,
            self.inn_state.party.members.as_deref(),
        );
        if matches!(effect.scope, Scope::Selected) {
            self.selected = selected.map(Selected::Party);
        }
        for slot in slots {
            if effect.allows_target(&self.status[usize::from(slot)]) {
                self.apply_classic_effect_to(effect, Selected::Party(slot))?;
            }
        }
        Ok(())
    }

    fn apply_classic_effect_to(
        &mut self,
        effect: &ClassicEffect,
        target: Selected,
    ) -> Result<(), String> {
        if self
            .apply_target_effect(
                target,
                &effect.motions,
                effect.check,
                effect.attribute,
                0,
                6,
            )?
            .is_some()
        {
            self.sounds.extend(effect.sound.iter().cloned());
        }
        if let Selected::Party(slot) = target {
            let status = &self.status[usize::from(slot)];
            if status.vanished {
                self.recover_vanished_card_owner(slot, status.vanish_pending)?;
            }
        }
        Ok(())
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
