use super::*;

#[derive(Clone)]
pub(super) struct CardSelection {
    pub(super) effect: CardEffect,
    pub(super) wsn: Option<WsnCardScope>,
    pub(super) events: Vec<Roots>,
    pub(super) level: i32,
    pub(super) skill: bool,
    pub(super) name: String,
}

#[derive(Clone)]
pub(super) struct WsnCardScope {
    pub(super) scenario: Option<[String; 2]>,
    pub(super) origin: Option<PathBuf>,
    pub(super) local: Option<crate::wsn_variables::Local>,
    pub(super) invocation: Option<Rc<[LifeStatus]>>,
    pub(super) remove_unconscious: bool,
}

#[derive(Clone)]
pub(crate) struct CombatCard {
    pub(super) selection: CardSelection,
    pub(super) description: String,
    pub(super) uses: Option<u32>,
    pub(super) limit: Option<u32>,
    pub(super) price: i64,
    pub(super) attached: bool,
    pub(super) saved_attachment: Option<SavedAttachment>,
    pub(super) checkpoint_source: Option<CardSource>,
    pub(super) premium: bool,
    pub(super) rarity: Option<u8>,
    pub(super) owner_enhancements: [i32; 3],
}

#[derive(Clone)]
pub(super) enum SavedAttachment {
    Classic(Rc<[u8]>),
    Next(Rc<[u8]>),
    Wsn(BackpackItem),
}

impl CombatCard {
    pub(super) fn new_instance(&self) -> Self {
        let mut card = self.clone();
        if let Some(local) = card
            .selection
            .wsn
            .as_mut()
            .and_then(|scope| scope.local.as_mut())
        {
            local.identity = Rc::new(());
        }
        card
    }

    pub(super) fn matches_identity(&self, name: &str, description: &str) -> bool {
        self.selection.name == name && self.description == description
    }

    pub(super) fn has_keycode(&self, keycode: &str) -> bool {
        self.selection.name == keycode
            || self
                .selection
                .effect
                .keycodes
                .iter()
                .any(|code| code == keycode)
    }

    pub(super) fn available(&self) -> bool {
        self.uses != Some(0) && self.selection.effect.check_supported().is_ok()
    }

    pub(super) fn exhausted_beast(&self) -> bool {
        self.uses == Some(0)
            && !(self.attached
                && self
                    .selection
                    .effect
                    .keycodes
                    .iter()
                    .any(|keycode| keycode == RECYCLE_KEYCODE))
    }

    pub(super) fn beast_invokes(&self, status: &MemberStatus) -> bool {
        self.available()
            && self
                .selection
                .wsn
                .as_ref()
                .and_then(|wsn| wsn.invocation.as_deref())
                .map_or_else(
                    || status.matches_life_status(LifeStatus::Alive),
                    |conditions| {
                        conditions
                            .iter()
                            .any(|&condition| status.matches_life_status(condition))
                    },
                )
    }

    pub(super) fn beast_removes(&self, status: &MemberStatus) -> bool {
        self.selection
            .wsn
            .as_ref()
            .map_or(true, |wsn| wsn.remove_unconscious)
            && status.matches_life_status(LifeStatus::Unconscious)
    }

    pub(super) fn spend(&mut self) {
        if let Some(uses) = &mut self.uses {
            *uses = uses.saturating_sub(1);
        }
    }
}

#[derive(Clone)]
pub(super) struct CardActivation {
    actor: Selected,
    pub(super) targets: event_effect::EffectTargets,
    effect: CardEffect,
    prior_selection: Option<Selected>,
    log: Value,
    field: Option<(&'static str, usize, usize)>,
    pub(super) interrupted: bool,
    misfire: bool,
    skill: bool,
    global_checked: bool,
    target_checked: Option<Selected>,
    keycodes: Vec<String>,
    outcomes: Vec<Value>,
    healed: u32,
    damage: u32,
    charge: Option<(usize, usize, bool)>,
    pub(super) wsn_scope: Option<WsnCardScope>,
    pub(super) foreign_wsn: bool,
}

impl CardActivation {
    fn finish_target(&mut self, target: Selected) {
        self.targets.pending.retain(|&pending| pending != target);
        self.target_checked = None;
    }

    pub(super) fn targets(&self) -> impl Iterator<Item = Selected> + '_ {
        self.targets.pending.iter().copied()
    }

    pub(super) fn actor(&self) -> Selected {
        self.actor
    }

    pub(super) fn name(&self) -> Option<&str> {
        self.keycodes.last().map(String::as_str)
    }

    pub(super) fn fighter_left(&mut self, fighter: Selected) {
        self.interrupted |= self.actor == fighter;
        if self.prior_selection == Some(fighter) {
            self.prior_selection = None;
        }
    }

    pub(super) fn actor_is(&self, fighter: Selected) -> bool {
        self.actor == fighter
    }

    pub(super) fn charge_to(&mut self, slot: usize, index: usize, item: bool) {
        self.charge = Some((slot, index, item));
    }

    pub(super) fn item_removed(&mut self, member: usize, index: usize) {
        self.pocket_card_removed(member, index, true);
    }

    pub(super) fn pocket_card_removed(&mut self, member: usize, index: usize, item: bool) {
        if let Some((slot, card_index, charged_item)) = self.charge {
            if slot == member && charged_item == item {
                self.charge = match card_index.cmp(&index) {
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some((slot, card_index - 1, item)),
                    std::cmp::Ordering::Less => self.charge,
                };
            }
        }
    }
}

impl Session {
    pub(super) fn play_field_card(
        &mut self,
        mut state: EventState,
        slot: usize,
        index: usize,
        item: bool,
        target: Option<Selected>,
    ) -> Result<Value, String> {
        let actor = Selected::Party(slot as u8);
        if !state.status[slot].matches_life_status(LifeStatus::Active)
            || state.fighter_reversed(actor)
        {
            return Err("member cannot act".into());
        }
        let card = if item {
            state.item_card(slot, index)?
        } else {
            state.skill_card(slot, index)?
        };
        let targets = state.card_targets(actor, &card.effect, target)?;
        let field = if item { "item_used" } else { "skill_used" };
        let roots = state.begin_card(
            actor,
            card,
            targets,
            json!({}),
            Some((field, slot, index)),
            None,
        )?;
        state
            .card_activation
            .as_mut()
            .unwrap()
            .charge_to(slot, index, item);
        self.advance(state, vec![Frame::entry(roots)])
    }
}

impl EventState {
    pub(super) fn item_card(&self, member: usize, index: usize) -> Result<CardSelection, String> {
        let item = self
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members[member].items.get(index))
            .ok_or("unknown equipped NEXT item")?;
        if let EquippedItem::Classic(item) = item {
            if item.wsn.is_some() {
                let mut card = read_stored_item(item)?;
                card.uses = item.remaining_uses.or(card.uses);
                if !card.available() {
                    card.selection.effect.check_supported()?;
                    return Err("the item has no uses left".into());
                }
                return Ok(card.selection);
            }
        }
        let definition = ItemUse::for_equipped(item)?;
        definition.check_available(item.remaining_uses())?;
        Ok(CardSelection {
            wsn: None,
            effect: definition.effect,
            events: definition.events,
            level: 0,
            skill: false,
            name: item.name().to_owned(),
        })
    }

    pub(super) fn skill_card(&self, member: usize, index: usize) -> Result<CardSelection, String> {
        let skill = self
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members[member].skills.get(index))
            .ok_or("unknown equipped NEXT skill")?;
        if skill.remaining_uses.unwrap_or(0) == 0 {
            return Err("the skill has no uses left".into());
        }
        if let Some(wsn) = &skill.wsn {
            let card = wsn_content::read_owned_card(
                wsn,
                &skill.origin,
                "SkillCard",
                self.status[member].level,
            )?;
            card.selection.effect.check_supported()?;
            return Ok(card.selection);
        }
        let definition = read_skill(&skill.wid)?;
        definition.effect.check_supported()?;
        Ok(CardSelection {
            wsn: None,
            effect: definition.effect,
            events: definition.events,
            level: definition.level,
            skill: true,
            name: definition.name,
        })
    }

    fn spend_party_card(&mut self, slot: usize, index: usize, item: bool) -> Result<(), String> {
        if item {
            return self.spend_item(slot, index);
        }
        let skill = &mut self.inn_state.party.members.as_mut().unwrap()[slot].skills[index];
        if let Some(uses) = &mut skill.remaining_uses {
            *uses = uses.saturating_sub(1);
        }
        Ok(())
    }

    pub(super) fn card_targets(
        &mut self,
        actor: Selected,
        effect: &CardEffect,
        target: Option<Selected>,
    ) -> Result<Vec<Selected>, String> {
        let kind = effect.target(self.battle.is_some())?;
        match (effect.target, kind, target) {
            (0, _, None) => return Ok(Vec::new()),
            (1, _, None) => return Ok(vec![actor]),
            (_, "none", Some(_)) | (_, "ally" | "enemy" | "either", None) => {
                return Err("invalid card target".into())
            }
            _ => {}
        }
        let mut targets = self.card_candidates(actor, effect.target)?;
        if let Some(target) = target {
            if !targets.contains(&target) {
                return Err("invalid card target".into());
            }
            targets = vec![target];
        }
        Ok(targets)
    }

    fn card_candidates(&mut self, actor: Selected, target: u8) -> Result<Vec<Selected>, String> {
        let same_side =
            |fighter| matches!(actor, Selected::Enemy(_)) == matches!(fighter, Selected::Enemy(_));
        let in_scope = |fighter| match target {
            2 => same_side(fighter),
            3 => !same_side(fighter),
            4 => true,
            _ => false,
        };
        let mut targets: Vec<_> = (0..self.party_size).map(Selected::Party).collect();
        if let Some(battle) = self.battle.clone() {
            for (index, enemy) in battle.enemies.iter().enumerate() {
                if self.enemy_visible(index, enemy)? {
                    targets.push(Selected::Enemy(index));
                }
            }
        }
        targets.retain(|&fighter| {
            in_scope(fighter) && !self.fighter_vanished(fighter) && !self.fighter_reversed(fighter)
        });
        Ok(targets)
    }

    pub(super) fn auto_card_target(
        &mut self,
        actor: Selected,
        card: &CardSelection,
    ) -> Result<Option<Option<Selected>>, String> {
        let effect = &card.effect;
        if effect.target == 0 {
            return Ok((!card.events.is_empty()).then_some(None));
        }
        let candidates = if effect.target == 1 {
            vec![actor]
        } else {
            self.card_candidates(actor, effect.target)?
        };
        let mut targets = Vec::new();
        let motions = effect.motions.as_deref().unwrap_or_default();
        for target in candidates {
            let status = self.card_status(target)?;
            let effective = motions.iter().any(|motion| match motion.motion {
                CharacterMotion::Heal(_)
                | CharacterMotion::FullHeal
                | CharacterMotion::WsnLifeRoll { action: 0, .. }
                | CharacterMotion::LevelRatio { action: 0, .. } => status.hp() < status.max_hp(),
                CharacterMotion::Summon(_) if card.wsn.is_some() => {
                    event_effect::can_apply_motion(&motion.motion, status)
                }
                _ => status.matches_life_status(LifeStatus::Alive),
            });
            if effective {
                targets.push(target);
            }
        }
        if targets.is_empty() {
            return Ok(None);
        }
        if effect.all || effect.target == 1 {
            return Ok(Some(None));
        }
        Ok(Some(Some(
            targets[random_below(targets.len() as u32) as usize],
        )))
    }

    pub(super) fn card_status(&mut self, fighter: Selected) -> Result<&MemberStatus, String> {
        Ok(match fighter {
            Selected::Party(slot) => &self.status[usize::from(slot)],
            Selected::Enemy(_) | Selected::Companion(_) => &self.cast_state(fighter)?.status,
        })
    }

    pub(super) fn begin_card(
        &mut self,
        actor: Selected,
        card: CardSelection,
        targets: Vec<Selected>,
        log: Value,
        field: Option<(&'static str, usize, usize)>,
        battle_card: Option<&BattleCard>,
    ) -> Result<Roots, String> {
        let status = self.card_status(actor)?;
        let dice = 2 + random_below(6) + random_below(6);
        let misfire = (card.effect.spell && status.condition_turns(TimedCondition::Silence) > 0)
            || (matches!(
                card.effect.attribute,
                Some(EffectAttribute::Magic | EffectAttribute::PhysicalMagic)
            ) && status.condition_turns(TimedCondition::AntiMagic) > 0)
            || (card.level > 0
                && dice != 12
                && (dice as i32) < card.level - i32::from(status.level) - 1);
        if let Some(sound) = &card.effect.sound {
            self.play_effect_sound(sound);
        }
        use wsn_keycode::Kind;

        let kind = if matches!(battle_card, Some(BattleCard::Beast { .. })) {
            Kind::Beast
        } else if card.skill {
            Kind::Skill
        } else {
            Kind::Item
        };
        let field_card = field.map(|(_, _, index)| {
            let slot = index as u32;
            let name = card.name.as_str().into();
            if card.skill {
                BattleCard::Skill { slot, name }
            } else {
                BattleCard::Item { slot, name }
            }
        });
        let selected_card = WsnSelectedCard::from_selection(&card, kind)
            .held(actor, battle_card.or(field_card.as_ref()));
        if battle_card.is_some() && kind != Kind::Beast {
            self.fighter_mut(actor)?.1.used = Some(selected_card.clone());
        }
        self.wsn_selected_card = Some(selected_card);
        let roots = if misfire {
            None
        } else {
            card.events.into_iter().next()
        };
        let mut keycodes = card.effect.keycodes.clone();
        keycodes.push(card.name);
        let foreign_wsn = card.wsn.as_ref().is_some_and(|scope| {
            scope.scenario.as_ref().map_or_else(
                || {
                    scope
                        .origin
                        .as_ref()
                        .is_some_and(|path| self.wsn_path.as_ref() != Some(path))
                },
                |identity| self.wsn_identity.as_ref() != Some(identity),
            )
        });
        self.card_activation = Some(CardActivation {
            wsn_scope: card.wsn,
            foreign_wsn,
            actor,
            targets: event_effect::EffectTargets {
                pending: targets.into(),
                ..event_effect::EffectTargets::default()
            },
            effect: card.effect,
            prior_selection: self.selected.replace(actor),
            log,
            field,
            interrupted: false,
            misfire,
            skill: card.skill,
            global_checked: false,
            target_checked: None,
            keycodes,
            outcomes: Vec::new(),
            healed: 0,
            damage: 0,
            charge: None,
        });
        Ok(roots.unwrap_or_default())
    }

    pub(super) fn resume_card(&mut self, area: &Area) -> Result<Option<Roots>, String> {
        let Some(mut card) = self.card_activation.take() else {
            return Ok(None);
        };
        self.finish_card_variables(&mut card);
        if card.interrupted || card.misfire {
            card.log["effect"] = json!(if card.misfire {
                "misfire"
            } else {
                "interrupted"
            });
        } else {
            if !std::mem::replace(&mut card.global_checked, true) {
                let events = self
                    .battle
                    .as_ref()
                    .map_or(area.events.as_slice(), |battle| &battle.events);
                if matches!(card.actor, Selected::Party(_)) {
                    if let Some(roots) = keycode_event(events, &card.keycodes, false) {
                        self.selected = Some(card.actor);
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
            }
            let actor = self.card_status(card.actor)?;
            let level = i32::from(actor.level);
            let action_bonus = if card.skill {
                actor.enhancement(Enhancement::Action)
            } else {
                0
            };
            let profile = self.fighter_profile(card.actor);
            let aptitude =
                profile.aptitude(card.effect.physical, card.effect.mental) + action_bonus;
            let check = (card.effect.check != 2).then_some(EffectCheck {
                resistance: card.effect.check == 1,
                level,
                success_rate: card.effect.success_rate,
                aptitude,
            });
            if let Some(sound) = card.effect.effect_sound.take() {
                self.play_effect_sound(&sound);
            }
            card.targets.applying = true;
            while let Some(target) = card
                .target_checked
                .filter(|target| card.targets.pending.contains(target))
                .or_else(|| card.targets.pending.front().copied())
            {
                card.targets.event_target = Some(target);
                if self.fighter_vanished(target) || self.fighter_reversed(target) {
                    card.finish_target(target);
                    continue;
                }
                self.selected = Some(target);
                let battle = self.battle.clone();
                let mut enemy_events = None;
                if let (Some(battle), Selected::Enemy(index)) = (&battle, target) {
                    if !self.enemy_visible(index, &battle.enemies[index])? {
                        card.finish_target(target);
                        continue;
                    }
                    enemy_events = Some(&battle.enemies[index].events);
                }
                if card.target_checked.replace(target) != Some(target) {
                    if let Some(roots) =
                        enemy_events.and_then(|events| keycode_event(events, &card.keycodes, false))
                    {
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
                let status = self.card_status(target)?;
                let hp = status.hp();
                let was_alive = status.matches_life_status(LifeStatus::Alive);
                let AppliedEffect {
                    changed: success,
                    absorbed,
                    ..
                } = self
                    .apply_target_effect(
                        target,
                        card.effect.motions.as_deref().unwrap(),
                        check,
                        card.effect.attribute.unwrap(),
                        level,
                        aptitude,
                    )?
                    .unwrap_or_default();
                let vanished = self.fighter_vanished(target);
                if vanished {
                    if card.prior_selection == Some(target) {
                        card.prior_selection = None;
                    }
                    if let Selected::Party(slot) = target {
                        if card.actor == target {
                            self.charge_card(&card, true)?;
                            card.charge = None;
                        }
                        if !self.status[usize::from(slot)].vanish_pending {
                            recover_vanished_items(&mut self.inn_state.party, usize::from(slot))?;
                        }
                    }
                }
                let after = self.card_status(target)?.hp();
                let target_healed = after.saturating_sub(hp);
                let target_damage = hp.saturating_sub(after);
                card.healed += target_healed;
                if absorbed > 0 {
                    let actor = match card.actor {
                        Selected::Party(slot) => &mut self.status[usize::from(slot)],
                        Selected::Enemy(_) | Selected::Companion(_) => {
                            &mut self.cast_state(card.actor)?.status
                        }
                    };
                    if actor.matches_life_status(LifeStatus::Alive) {
                        card.healed += actor.heal_fixed(absorbed);
                    }
                }
                card.damage += target_damage;
                card.outcomes.push(json!({"target": battle_round::fighter_view(target), "hp_recovered": target_healed, "damage": target_damage}));
                card.finish_target(target);
                let suppress_death = card.effect.keycodes.iter().any(|code| code == "逃走");
                let vanished_event = if vanished && was_alive && !suppress_death {
                    enemy_events.and_then(|events| numeric_event(events, 1))
                } else {
                    None
                };
                if let Some(roots) = vanished_event {
                    self.card_activation = Some(card);
                    return Ok(Some(roots));
                }
                if let Some(roots) = self.enemy_death_event(suppress_death)? {
                    self.card_activation = Some(card);
                    return Ok(Some(roots));
                }
                if let Some(events) = enemy_events {
                    let suffix = if success { '○' } else { '×' };
                    let keys: Vec<_> = card
                        .keycodes
                        .iter()
                        .map(|key| format!("{key}{suffix}"))
                        .collect();
                    if let Some(roots) = keycode_event(events, &keys, true) {
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
            }
        }
        self.charge_card(&card, true)?;
        self.report_card(card);
        Ok(None)
    }

    pub(super) fn recover_vanished_card_owner(
        &mut self,
        slot: u8,
        pending: bool,
    ) -> Result<(), String> {
        let fighter = Selected::Party(slot);
        if let Some(mut card) = self.card_activation.take() {
            if card.actor_is(fighter) {
                self.finish_card_variables(&mut card);
                self.charge_card(&card, true)?;
                card.charge = None;
            }
            card.fighter_left(fighter);
            self.card_activation = Some(card);
        }
        if !pending {
            recover_vanished_items(&mut self.inn_state.party, usize::from(slot))?;
        }
        Ok(())
    }

    pub(super) fn leave_card_event(&mut self, spend_skill: bool) -> Result<(), String> {
        if let Some(mut card) = self.card_activation.take() {
            self.wsn_selected_card = None;
            self.finish_card_variables(&mut card);
            self.charge_card(&card, spend_skill)?;
        }
        Ok(())
    }

    fn finish_card_variables(&mut self, card: &mut CardActivation) {
        let Some(mut local) = card.wsn_scope.take().and_then(|scope| scope.local) else {
            return;
        };
        local.event_exit();
        if let Some((slot, index, item)) = card.charge {
            let member = &mut self.inn_state.party.members.as_mut().unwrap()[slot];
            let stored = if item {
                match member.items.get_mut(index) {
                    Some(EquippedItem::Classic(item)) => item.wsn.as_mut(),
                    _ => None,
                }
            } else {
                member
                    .skills
                    .get_mut(index)
                    .and_then(|skill| skill.wsn.as_mut())
            };
            if let Some(stored) = stored {
                stored.variables = local.values();
            }
        } else {
            let cards = match card.actor {
                Selected::Party(slot) => self
                    .party_beasts
                    .entry(slot)
                    .or_default()
                    .iter_mut()
                    .find(|candidate| same_local_card(candidate, &local)),
                actor => self.cast_state(actor).ok().and_then(|cast| {
                    cast.item_cards
                        .iter_mut()
                        .chain(&mut cast.skill_cards)
                        .chain(&mut cast.beasts)
                        .find(|candidate| same_local_card(candidate, &local))
                }),
            };
            if let Some(stored) = cards {
                stored.selection.wsn.as_mut().unwrap().local = Some(local);
            }
        }
    }

    fn charge_card(&mut self, card: &CardActivation, spend_skill: bool) -> Result<(), String> {
        if let Some((slot, index, item)) = card.charge {
            if item || spend_skill {
                self.spend_party_card(slot, index, item)?;
            }
        }
        Ok(())
    }

    fn report_card(&mut self, mut card: CardActivation) {
        self.wsn_selected_card = None;
        self.selected = card.prior_selection;
        card.log["hp_recovered"] = json!(card.healed);
        if card.damage > 0 {
            card.log["damage"] = json!(card.damage);
        }
        if card.outcomes.len() == 1 {
            card.log["target"] = card.outcomes[0]["target"].clone();
        }
        card.log["targets"] = json!(card.outcomes);
        if let Some((key, slot, index)) = card.field {
            card.log["member_slot"] = json!(slot);
            card.log[if key == "item_used" {
                "item_index"
            } else {
                "skill_index"
            }] = json!(index);
            self.field_card_report = Some((key, card.log));
        } else {
            self.battle_round.push_action(card.log);
        }
    }
}

fn same_local_card(card: &CombatCard, local: &crate::wsn_variables::Local) -> bool {
    card.selection
        .wsn
        .as_ref()
        .and_then(|scope| scope.local.as_ref())
        .is_some_and(|stored| Rc::ptr_eq(&stored.identity, &local.identity))
}
