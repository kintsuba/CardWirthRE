//! Event triggers, branch conditions, and member selection.

use super::*;

pub(super) fn numeric_event(events: &[TriggeredEvent], ignition: i32) -> Option<Roots> {
    events
        .iter()
        .find(|event| event.triggers.contains(&ignition))
        .map(|event| event.roots.clone())
}

pub(super) fn keycode_event(
    events: &[TriggeredEvent],
    keycodes: &[String],
    outcome: bool,
    context: impl FnOnce() -> Value,
) -> Option<Roots> {
    let recording=crate::debug_trace::recording();
    let mut candidates=Vec::new();
    let mut adopted=None;
    let result=events.iter().enumerate().find(|(index,event)| {
        if event.keycodes.is_empty() {
            if recording && *index<6 {candidates.push(json!({"index":index,"status":"no_condition","conditions":[]}));}
            return false;
        }
        let mut evaluated=0usize;
        let mut conditions=Vec::new();
        let mut matches=|code:&String| {
            let passed=match code.strip_prefix('！') {
                Some(code)=>!outcome && !keycodes.iter().any(|key|key==code),
                None=>keycodes.contains(code),
            };
            if recording {
                // Keep early observations AND the short-circuiting condition.
                let decisive=if event.all {!passed} else {passed};
                if evaluated<4 || decisive {
                    let condition=json!({"index":evaluated,"code":crate::debug_trace::short(code),"matched":passed,"negated":code.starts_with('！')});
                    if conditions.len()==4 {conditions.pop();}
                    conditions.push(condition);
                }
                evaluated+=1;
            }
            passed
        };
        let matched=if event.all {event.keycodes.iter().all(&mut matches)} else {event.keycodes.iter().any(&mut matches)};
        if recording {
            let row=json!({"index":index,"mode":if event.all {"all"} else {"any"},"status":if matched {"adopted"} else {"rejected"},"conditions":conditions,
                "evaluated":evaluated,"condition_count":event.keycodes.len(),"unevaluated":event.keycodes.len()-evaluated,
                "conditions_omitted":evaluated.saturating_sub(conditions.len()),"conditions_truncated":evaluated>conditions.len()});
            if matched {adopted=Some(row.clone());}
            if *index<6 {candidates.push(row);}
        }
        matched
    });
    if recording || crate::debug_step::watches("keycode") {
        let target=context();
        if let Some((index,event))=result.as_ref(){
            crate::debug_step::observe(json!({"kind":"keycode","target":target,"index":index,"keycodes":keycodes,"conditions":event.keycodes,"all":event.all,"outcome":outcome}));
        }
        let evaluated=result.as_ref().map_or(events.len(),|(i,_)|i+1);
        crate::debug_trace::detail(json!({"kind":"keycode_ignition","target":target,"outcome":outcome,
            "keycodes":keycodes.iter().take(8).map(|k|crate::debug_trace::short(k)).collect::<Vec<_>>(),
            "keycodes_truncated":keycodes.len()>8,"candidate_count":events.len(),"evaluated":evaluated,
            "unevaluated":events.len()-evaluated,"candidates":candidates,
            "candidates_truncated":evaluated>6,"adopted":adopted}),true);
    }
    result.map(|(_,event)|event.roots.clone())
}

impl EventState {
    pub(super) fn change_classic_coupon(
        &mut self,
        name: &str,
        value: Option<i32>,
        scope: u8,
    ) -> Result<(), String> {
        if !event::classic_coupon_change_allowed(name, scope)? {
            return Ok(());
        }
        if scope <= 1 {
            let random = || {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            };
            let target = if scope == 0 {
                self.selected = self.selected.or_else(random);
                self.selected
            } else {
                random()
            };
            match target {
                Some(Selected::Party(slot)) => {
                    self.register_members()[usize::from(slot)].change_coupon(name, value);
                }
                Some(Selected::Enemy(index)) => {
                    self.enemy_state(index)?.change_coupon(name, value);
                }
                Some(Selected::Companion(id)) => {
                    let cast = self.classic_companions.state_mut(id)?;
                    cast.change_coupon(name, value);
                }
                None => (),
            }
        } else if scope != 3 {
            let slots = self.member_candidates(true);
            for slot in slots {
                self.register_members()[usize::from(slot)].change_coupon(name, value);
            }
            if scope == 5 {
                if let Some(battle) = self.battle.clone() {
                    for (index, enemy) in battle.enemies.iter().enumerate() {
                        if self.enemy_visible(index, enemy)? {
                            self.enemy_state(index)?.change_coupon(name, value);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn change_coupon(
        &mut self,
        name: &str,
        scope: u8,
        invert: bool,
        value: Option<i32>,
    ) -> Result<(), String> {
        if scope > 7 {
            let operation = if value.is_some() { "grant" } else { "removal" };
            return Err(format!("unsupported NEXT coupon {operation} for {name:?}"));
        }
        if name.is_empty() || name.starts_with('＠') {
            return Ok(());
        }
        let targets: Vec<_> = match scope {
            0 => self.card_search_selection().into_iter().collect(),
            1 => self.random_party_member(None).into_iter().collect(),
            2 | 4 => self
                .member_candidates(true)
                .into_iter()
                .map(Selected::Party)
                .collect(),
            // NEXT 1.60-15 ignores field-wide coupon grants and removals.
            _ => Vec::new(),
        };
        for target in targets {
            match target {
                Selected::Party(slot) => {
                    let members = self.register_members();
                    if !invert || !event::has_party_coupon(members, slot, name) {
                        members[usize::from(slot)].change_coupon(name, value);
                    }
                }
                _ => {
                    let cast = self.cast_state(target)?;
                    if !invert || !cast.coupons.contains_key(name) {
                        cast.change_coupon(name, value);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn branch_coupon(
        &mut self,
        name: &str,
        scope: u8,
        invert: bool,
    ) -> Result<bool, String> {
        self.branch_coupon_in_format(name, scope, invert, false)
    }

    pub(super) fn branch_coupon_in_format(
        &mut self,
        name: &str,
        scope: u8,
        invert: bool,
        classic: bool,
    ) -> Result<bool, String> {
        if classic && name.is_empty() {
            return Ok(false);
        }
        let has_party_coupon = |state: &mut Self, slot| {
            if classic {
                state.fighter_has_coupon(Selected::Party(slot), name)
            } else {
                state.has_coupon(slot, name)
            }
        };
        match scope {
            0 => {
                if classic {
                    self.selected = self.selected.or_else(|| {
                        event::classic_random_member(
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                        )
                        .map(Selected::Party)
                    });
                    return match self.selected {
                        Some(_) if name == event::CLASSIC_MP3_COUPON => Ok(true),
                        Some(cast) => self.fighter_has_coupon(cast, name),
                        None => Ok(false),
                    };
                }
                if let Some(cast @ (Selected::Enemy(_) | Selected::Companion(_))) = self.selected {
                    return Ok(self.cast_state(cast)?.coupons.contains_key(name) != invert);
                }
                let slot = self.selected_slot()?;
                Ok(has_party_coupon(self, slot)? != invert)
            }
            1..=3 => {
                // Any/field selects the first match, party selects the first failure.
                let any = scope != 2;
                let mut has_targets = false;
                let slots = if classic && !any {
                    event::classic_member_candidates(
                        &self.status,
                        self.inn_state.party.members.as_deref(),
                        true,
                    )
                } else if classic {
                    self.member_candidates(true)
                } else {
                    self.member_candidates(true)
                };
                if classic && name == event::CLASSIC_MP3_COUPON && !slots.is_empty() {
                    return Ok(true);
                }
                for slot in slots {
                    has_targets = true;
                    let matches = has_party_coupon(self, slot)? != invert;
                    if matches == any {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(any);
                    }
                }
                if scope == 3 {
                    if let Some(battle) = self.battle.clone() {
                        for (index, enemy) in battle.enemies.iter().enumerate() {
                            if self.enemy_visible(index, enemy)? {
                                if classic && name == event::CLASSIC_MP3_COUPON {
                                    return Ok(true);
                                }
                                has_targets = true;
                                if self.fighter_has_coupon(Selected::Enemy(index), name)? != invert
                                {
                                    self.selected = Some(Selected::Enemy(index));
                                    return Ok(true);
                                }
                            }
                        }
                    }
                }
                self.selected = None;
                Ok(!any || (classic && !has_targets))
            }
            _ => Err(format!(
                "unsupported {} coupon scope {scope} for {name:?}",
                if classic { "classic" } else { "NEXT" }
            )),
        }
    }

    pub(super) fn branch_status(&mut self, status: u8, scope: u8) -> Result<bool, String> {
        let condition = LifeStatus::read(status)?;
        let matches = |member: &MemberStatus| member.matches_life_status(condition);
        let remaining = || {
            self.status
                .iter()
                .enumerate()
                .filter(|(_, member)| !member.vanished)
        };
        match scope {
            0 | 3 => {
                if let Some(cast @ (Selected::Enemy(_) | Selected::Companion(_))) = self.selected {
                    return Ok(matches(&self.cast_state(cast)?.status));
                }
                Ok(self
                    .selected_or_random()?
                    .is_some_and(|slot| matches(&self.status[usize::from(slot)])))
            }
            1 | 4 => {
                if let Some((slot, _)) = remaining().find(|(_, member)| matches(member)) {
                    self.selected = Some(Selected::Party(slot as u8));
                    return Ok(true);
                }
                Ok(false)
            }
            2 | 5 | 6 => {
                if let Some((slot, _)) = remaining().find(|(_, member)| !matches(member)) {
                    self.selected = Some(Selected::Party(slot as u8));
                    return Ok(false);
                }
                Ok(remaining().next().is_some())
            }
            _ => Err(format!("unsupported NEXT status scope {scope}")),
        }
    }

    pub(super) fn classic_selected_member(&mut self) -> Option<Selected> {
        self.selected = self.resolve_classic_member(self.selected);
        self.selected
    }

    pub(super) fn resolve_classic_member(&self, selected: Option<Selected>) -> Option<Selected> {
        selected
            .filter(|&fighter| !self.fighter_vanished(fighter))
            .or_else(|| {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            })
    }

    pub(super) fn selected_or_random(&mut self) -> Result<Option<u8>, String> {
        if self.selected.is_none() {
            self.selected = self.random_party_member(None);
        }
        match self.selected {
            Some(Selected::Party(slot)) => Ok(Some(slot)),
            Some(Selected::Enemy(_) | Selected::Companion(_)) => {
                Err("NEXT event requires a selected party member".into())
            }
            None => Ok(None),
        }
    }

    pub(super) fn random_party_member(&self, except: Option<Selected>) -> Option<Selected> {
        let candidate = |all| {
            let mut slots = self.member_candidates(all);
            if let Some(Selected::Party(except)) = except {
                slots.retain(|slot| *slot != except);
            }
            random_slot(&slots)
        };
        candidate(false)
            .or_else(|| candidate(true))
            .map(Selected::Party)
    }

    pub(super) fn select_random_cast(
        &mut self,
        ranges: u8,
        levels: Option<(u32, u32)>,
        status: Option<u8>,
    ) -> Result<bool, String> {
        let condition = status.map(LifeStatus::read).transpose()?;
        let eligible = |member: &MemberStatus| {
            let level = u32::from(member.level);
            !member.vanished
                && levels.is_none_or(|(min, max)| level >= min && (max == 0 || level <= max))
                && condition.is_none_or(|test| member.matches_life_status(test))
        };
        let mut candidates = Vec::new();
        if ranges & 1 != 0 {
            candidates.extend(
                self.status
                    .iter()
                    .enumerate()
                    .filter(|(_, member)| eligible(member))
                    .map(|(slot, _)| Selected::Party(slot as u8)),
            );
        }
        if ranges & 2 != 0 {
            if let Some(battle) = self.battle.clone() {
                for (index, enemy) in battle.enemies.iter().enumerate() {
                    if self.enemy_visible(index, enemy)? {
                        let status = self
                            .enemy_states
                            .get(&index)
                            .map_or(&enemy.initial_status, |state| &state.status);
                        if eligible(status) {
                            candidates.push(Selected::Enemy(index));
                        }
                    }
                }
            }
        }
        if ranges & 4 != 0 {
            candidates.extend(
                self.classic_companions
                    .0
                    .iter()
                    .filter(|cast| eligible(&cast.state.status))
                    .map(|cast| Selected::Companion(cast.id)),
            );
        }
        if candidates.is_empty() {
            return Ok(false);
        }
        self.selected = Some(candidates[random_below(candidates.len() as u32) as usize]);
        Ok(true)
    }

    pub(super) fn member_candidates(&self, all: bool) -> Vec<u8> {
        event::member_candidates(&self.status, all)
    }

    fn selected_slot(&mut self) -> Result<u8, String> {
        match self.selected {
            Some(Selected::Party(slot)) => Ok(slot),
            Some(Selected::Enemy(_) | Selected::Companion(_)) => {
                Err("NEXT event requires a selected party member".into())
            }
            None if self.party_size == 1 => {
                self.selected = Some(Selected::Party(0));
                Ok(0)
            }
            None => self
                .selected_or_random()?
                .ok_or_else(|| "NEXT event requires an eligible party member".into()),
        }
    }

    pub(super) fn fighter_vanished(&self, fighter: Selected) -> bool {
        match fighter {
            Selected::Party(slot) => self.status.get(usize::from(slot)),
            Selected::Enemy(index) => self.enemy_states.get(&index).map(|state| &state.status),
            Selected::Companion(id) => self
                .classic_companions
                .0
                .iter()
                .find(|companion| companion.id == id)
                .map(|companion| &companion.state.status),
        }
        .is_some_and(|status| status.vanished)
    }

    pub(super) fn fighter_reversed(&self, fighter: Selected) -> bool {
        match fighter {
            Selected::Party(slot) => self.inn_state.party.member_reversed(slot),
            Selected::Enemy(index) => self
                .enemy_states
                .get(&index)
                .or_else(|| {
                    self.battle
                        .as_ref()?
                        .enemies
                        .get(index)?
                        .classic_state
                        .as_ref()
                })
                .is_some_and(|cast| cast.coupons.contains_key("：Ｒ")),
            Selected::Companion(id) => self
                .classic_companions
                .get(id)
                .is_some_and(|cast| cast.state.coupons.contains_key("：Ｒ")),
        }
    }

    pub(super) fn enemy_state(&mut self, index: usize) -> Result<&mut CastState, String> {
        use std::collections::hash_map::Entry;
        match self.enemy_states.entry(index) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let enemy = self
                    .battle
                    .as_ref()
                    .and_then(|battle| battle.enemies.get(index))
                    .ok_or("unknown NEXT enemy")?;
                if let Some(state) = &enemy.classic_state {
                    return Ok(entry.insert(state.clone()));
                }
                let wid = find_wid(&self.directory, enemy.cast_id, Header::Cast)?;
                let (_, state) = read_next_cast_state(&wid.bytes[wid.offset..])
                    .map_err(|error| at(&wid.path, error))?;
                Ok(entry.insert(state))
            }
        }
    }

    pub(super) fn cast_state(&mut self, fighter: Selected) -> Result<&mut CastState, String> {
        match fighter {
            Selected::Enemy(index) => self.enemy_state(index),
            Selected::Companion(id) => self.classic_companions.state_mut(id),
            Selected::Party(_) => unreachable!("adventurers have separate storage"),
        }
    }

    pub(super) fn has_coupon(&self, slot: u8, name: &str) -> Result<bool, String> {
        if SLOT_COUPONS.contains(&name) ||
            self.inn_state.party.members.as_ref().and_then(|m|m.get(usize::from(slot)))
                .is_some_and(|m|m.slot_coupon_index(name).is_some()) {
            return Ok(event::has_party_coupon(
                self.inn_state.party.members.as_deref().unwrap_or(&[]),
                slot,
                name,
            ));
        }
        let members = self.inn_state.party.members.as_ref().ok_or_else(|| {
            format!(
                "NEXT coupon branch {name:?} requires member_coupons for party slot {}",
                slot + 1
            )
        })?;
        Ok(members[usize::from(slot)].coupons.contains_key(name))
    }
}
