//! NEXT session entry points, scene transitions, and state commits.

use super::*;

pub fn open_next(
    summary: &Path,
    scenario: &crate::scenario::Summary,
    party_size: Option<u8>,
    member_coupons: Option<&[Vec<String>]>,
    member_names: Option<Vec<String>>,
    member_levels: Option<Vec<u8>>,
    (inn, mut inn_state): (Option<Inn>, InnState),
    visual_playback: bool,
    yield_waits: bool,
    capture_stage: bool,
    effect_booster_playback: bool,
    effect_booster_blend_capture: bool,
    effect_booster_checkpoint: bool,
    effect_booster_screen: bool,
) -> Result<(Session, Value), String> {
    let party = &mut inn_state.party;
    let saved_size = party.members.as_ref().map(|members| members.len() as u8);
    let party_size = party_size
        .or(saved_size)
        .ok_or("NEXTでは --party-size または --members で1～6人を指定してください")?;
    if !(1..=6).contains(&party_size) {
        return Err("NEXT requires a party size from 1 to 6".into());
    }
    if saved_size.is_some_and(|size| size != party_size) {
        return Err("NEXT party size must match the saved inn party".into());
    }
    if member_coupons.is_some_and(|members| members.len() != usize::from(party_size)) {
        return Err("NEXT member_coupons must have one list per party member".into());
    }
    if member_coupons.is_some_and(|members| members.iter().flatten().any(String::is_empty)) {
        return Err("NEXT member_coupons must not contain empty names".into());
    }
    if member_names.as_ref().is_some_and(|names| {
        names.len() != usize::from(party_size) || names.iter().any(|name| name.trim().is_empty())
    }) {
        return Err("NEXT member_names must have one nonempty name per party member".into());
    }
    if let Some(levels) = &member_levels {
        if levels.len() != usize::from(party_size) || levels.contains(&0) {
            return Err("NEXT member_levels must have one positive level per party member".into());
        }
        if party.members.as_ref().is_some_and(|members| {
            members
                .iter()
                .map(|member| member.level)
                .ne(levels.iter().copied())
        }) {
            return Err("NEXT member levels must match the saved inn party".into());
        }
    }
    if party.members.is_none() && (member_coupons.is_some() || member_levels.is_some()) {
        party.members = Some(
            (0..usize::from(party_size))
                .map(|slot| Member {
                    source_profile: None,
                    coupon_order: Vec::new(),
                    classic_slot_coupons: Default::default(),
                    auto_hold_pockets: Default::default(),
                    level_card_memories: Vec::new(),
                    first_slot_coupon: None,
                    binary_attachment_materials: Default::default(),
                    classic_attachments: Vec::new(),
                    wsn_attachments: Vec::new(),
                    next_attachments: Vec::new(),
                    name: member_names.as_ref().map(|names| names[slot].clone()),
                    coupons: member_coupons
                        .map(|coupons| {
                            coupons[slot]
                                .iter()
                                .cloned()
                                .map(|name| (name, 0))
                                .collect()
                        })
                        .unwrap_or_default(),
                    level: member_levels
                        .as_ref()
                        .map_or_else(default_member_level, |levels| levels[slot]),
                    registration: None,
                    aptitudes: None,
                    skills: Vec::new(),
                    items: Vec::new(),
                })
                .collect(),
        );
    }
    let directory = summary
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let id = u32::try_from(scenario.start_area).map_err(|_| "invalid NEXT area ID")?;
    let (area, nodes) = Area::load(directory, id)?;
    let status = match &mut party.members {
        Some(members) => members
            .iter_mut()
            .map(MemberStatus::for_member)
            .collect::<Result<_, _>>()?,
        None => vec![MemberStatus::new(default_member_level()); usize::from(party_size)],
    };
    let party_beasts = load_party_beasts(&inn_state.party)?;
    let mut state = EventState::next_area(
        summary,
        &scenario.title,
        &area,
        inn_state,
        status,
        member_names,
    );
    state.party_beasts = party_beasts;
    state.visual_playback = visual_playback.then(Vec::new);
    state.yield_waits = yield_waits;
    state.capture_stage = capture_stage;
    state.captures.playback = effect_booster_playback;
    state.captures.blend_capture = effect_booster_blend_capture;
    state.captures.checkpoint_playback = effect_booster_checkpoint;
    state.captures.screen_overlay = effect_booster_screen && effect_booster_playback;
    let next_source = inn
        .as_ref()
        .and_then(|_| next_checkpoint::source_revision(summary).ok());
    let mut session = Session {
        archive: None,
        state,
        next_source,
        area,
        pending: None,
        inn,
        finished: false,
        camp_open: false,
        party_wiped: false,
    };
    let mut state = session.state.clone();
    let mut capture = None;
    if session.area.backgrounds.iter().any(|cell| cell.effect_recipe_path().is_some()) {
        // The logical game stage is empty before the first area is loaded.
        state.backgrounds.clear();
        capture = state.prepare_entry_background(&session.area.backgrounds)?;
    }
    let frame = Frame::initial_area_entry(nodes, session.area.id);
    let view = session.advance_with_work_and_outcome(state, vec![frame], Default::default(), capture.map(Outcome::Capture))?;
    Ok((session, view))
}

impl Session {
    pub(crate) fn archive(&self) -> Option<&crate::scenario_archive::Work> { self.archive.as_deref() }
    pub(crate) fn set_archive(&mut self, work: Option<Rc<crate::scenario_archive::Work>>) { self.archive = work; }
    pub(crate) fn summary_path(&self) -> &Path {
        &self.state.summary
    }

    pub(crate) fn numeric_snapshot(&self) -> Result<Value, String> {
        if self.finished {
            return Err("no active adventure".into());
        }
        let mut state = self.state.clone();
        let mut party = json!({});
        if state.party_visible {
            state.inn_state.party.write_classic_view(&mut party, &state.status);
            state.inn_state.party.write_card_statuses(&mut party, &state.status, true);
        }
        let mut result = json!({"members": party.get("members").cloned().unwrap_or_else(|| json!([]))});
        if let Some(battle) = state.battle.clone() {
            result["battle"] = state.battle_view(&battle)?;
            if state.party_visible && state.battle_round.number > 0 && !state.battle_round.resolving {
                result["battle_hands"] = state.round_view()["battle_hands"].clone();
            }
        }
        Ok(result)
    }

    // Render from live state on every public response, including restored
    // interactions and EffectBooster frames. Never persist a display mode.
    pub(crate) fn write_party_card_statuses(&self, view: &mut Value) {
        if !self.finished {
            let party = &self.state.inn_state.party;
            // Classic/Py battle bridges have no separate inn handle. Expose
            // the real party slots even when the old inventory view was absent.
            if view.get("members").is_none() && party.members.is_some() {
                let mut rows = json!({});
                party.write_classic_view(&mut rows, &self.state.status);
                if !self.state.party_visible {
                    Party::hide_inspector_profiles(&mut rows);
                }
                view["members"] = rows["members"].take();
            }
            party.write_card_statuses(view, &self.state.status, self.state.party_visible);
        }
    }

    pub(crate) fn inspect_member(&self, slot: usize) -> Result<Value, String> {
        if self.finished || !self.state.party_visible {
            return Err("adventurer is not visible".into());
        }
        let status = self
            .state
            .status
            .get(slot)
            .filter(|status| !status.vanished)
            .ok_or("adventurer is not visible")?;
        let member = self
            .state
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members.get(slot))
            .ok_or("unknown party member")?;
        Ok(crate::inn::inspect_member_view(member, Some(status)))
    }

    pub(crate) fn camp_inventory_party(&self) -> Result<&Party, String> {
        if !self.camp_open || self.pending.is_some() || self.finished || self.state.battle.is_some()
        {
            return Err("camp is not open".into());
        }
        if self.state.restrictions.backpack() {
            return Err("the scenario has disabled backpack access".into());
        }
        self.state.party_environment.check_backpack()?;
        Ok(&self.state.inn_state.party)
    }

    pub(crate) fn rename_party(&mut self, name: &str) -> Result<Value, String> {
        if !self.camp_open || self.pending.is_some() || self.finished || self.state.battle.is_some() || self.state.restrictions.camp() {
            return Err("not in area".into());
        }
        let mut state = self.state.clone();
        state.inn_state.party.rename(name)?;
        let mut result = self.advance(state, Vec::new())?;
        for key in ["bgm", "sounds", "audio", "embedded_sounds", "visual_events", "waits_ms"] {
            result.as_object_mut().unwrap().remove(key);
        }
        Ok(result)
    }

    pub(crate) fn finish_skill_moves(&mut self) -> Result<Value, String> {
        self.camp_inventory_party()?;
        let mut state = self.state.clone();
        state.inn_state.party.finish_skill_moves();
        self.advance(state, Vec::new())
    }

    pub(crate) fn set_camp(&mut self, open: bool) -> Result<Value, String> {
        if self.pending.is_some() || self.finished || self.state.battle.is_some() {
            return Err("not in area".into());
        }
        if open && self.state.restrictions.camp() {
            return Err("the scenario has disabled camp access".into());
        }
        let mut state = self.state.clone();
        if !open { state.inn_state.party.finish_skill_moves(); }
        let mut view = self.advance(state, Vec::new())?;
        self.camp_open = open;
        view["camp_open"] = json!(open);
        Ok(view)
    }

    pub(crate) fn wiped_inn_state(&self) -> Option<Result<InnState, String>> {
        self.party_wiped.then(|| {
            let state = &self.state;
            let mut inn = state.inn_state.clone();
            if let (Some(path), Some(identity)) = (&state.wsn_files, &state.wsn_identity) {
                crate::wsn_variables::save_scenario(
                    path,
                    identity,
                    false,
                    &state
                        .variables
                        .as_ref()
                        .ok_or("missing scenario flags")?
                        .flags,
                    state.classic_steps.as_ref().map_err(Clone::clone)?,
                    &state.wsn_variables,
                    &mut inn,
                )?;
            }
            inn.lose_party();
            Ok(inn)
        })
    }

    pub(crate) fn accept_defeat(&self) -> Result<(), String> {
        let inn = self
            .inn
            .as_ref()
            .filter(|inn| inn.can_accept_defeat())
            .ok_or("no saved inn party in this adventure")?;
        let wiped = self
            .wiped_inn_state()
            .ok_or("no terminal party wipe to accept")??;
        inn.save(&wiped)
    }

    pub(crate) fn diagnostic_observe(&self){if self.finished {self.state.inn_state.diagnostic_observe("operation",None);}else{self.state.inn_state.diagnostic_observe_live("operation",None,&self.state.party_beasts);}}
    pub(crate) fn debug_area_id(&self) -> u32 { self.area.id }
    pub(crate) fn debug_case_members(&self) -> Value { crate::debug_cases::party_snapshot(&self.state.inn_state.party,&self.state.status) }
    pub(crate) fn debug_case_selected(&self) -> Value { crate::debug_trace::target_id(self.state.selected) }
    pub(crate) fn uses_active_inn(&self, path: &Path) -> bool {
        !self.finished && self.inn.as_ref().is_some_and(|inn| inn.matches_path(path))
    }

    pub(crate) fn selected_skin(&self) -> Option<&crate::skin::Selection> {
        self.state.inn_state.skin.as_ref()
    }

    pub(crate) fn skin_revision(&self) -> Option<&str> {
        self.state.inn_state.skin_revision.as_deref()
    }

    pub fn inn_name(&self) -> Option<&str> {
        self.state.inn_state.name.as_deref()
    }

    pub(crate) fn selected_card_name(&self) -> Option<&str> {
        self.state
            .wsn_selected_card
            .as_ref()
            .map(|card| card.name.as_str())
    }

    pub(crate) fn dialogue_directory(&self) -> &Path {
        &self.state.directory
    }

    pub(crate) fn dialogue_wsn_files(&self) -> Option<&crate::wsn::Files> {
        self.state.wsn_files.as_deref()
    }

    pub(crate) fn dialogue_uses_wsn(&self) -> bool {
        self.state.wsn_files.is_some() || self.state.foreign_card()
    }

    pub(crate) fn dialogue_party_name(&self) -> Option<std::borrow::Cow<'_, str>> {
        self.state.inn_state.party.display_name(self.member_name(0))
    }

    pub(crate) fn dialogue_random_name(&self, unselected: bool) -> Option<&str> {
        let except = if unselected {
            self.state.selected
        } else {
            None
        };
        match self.state.random_party_member(except)? {
            Selected::Party(slot) => self.member_name(usize::from(slot)),
            _ => None,
        }
    }

    pub(crate) fn dialogue_old_palette(&self) -> bool {
        self.state.classic_compatibility.old_dialogue_palette
    }

    pub fn selected_name(&self) -> Option<&str> {
        let selected = self.state.selected?;
        if self.state.classic && self.state.fighter_vanished(selected) {
            return None;
        }
        match selected {
            Selected::Party(slot) => self.member_name(usize::from(slot)),
            Selected::Enemy(index) => self.enemy_name(index),
            Selected::Companion(id) => self.companion_name(id),
        }
    }

    pub(crate) fn uses_classic_rules(&self) -> bool {
        self.state.classic
    }

    pub fn companion_name(&self, id: u32) -> Option<&str> {
        self.state
            .classic_companions
            .get(id)
            .map(|cast| cast.name.as_str())
    }

    pub fn member_name(&self, slot: usize) -> Option<&str> {
        if let Some(members) = &self.state.inn_state.party.members {
            members.get(slot)?.name.as_deref()
        } else {
            self.state
                .member_names
                .as_ref()?
                .get(slot)
                .map(String::as_str)
        }
    }

    pub fn enemy_name(&self, index: usize) -> Option<&str> {
        Some(&self.state.battle.as_ref()?.enemies.get(index)?.name)
    }

    pub fn click(&mut self, id: usize) -> Result<Value, String> {
        if self.camp_open {
            return Err("close camp before selecting an area card".into());
        }
        if self.pending.is_some() || self.finished || self.state.battle.is_some() {
            return Err("not in area".into());
        }
        let card = self.area.cards()?.get(id).ok_or("unknown or hidden card")?;
        let mut state = self.state.clone();
        if !state
            .card_visible(card)
            .map_err(|error| at(&self.area.path, error))?
        {
            return Err("unknown or hidden card".into());
        }
        state.selected = None;
        self.advance(state, vec![Frame::entry(card.click.clone())])
    }

    pub(crate) fn scene_frame_required(&self) -> bool {
        self.state.scene_frame_required(&self.area)
    }

    pub(crate) fn set_yield_waits(&mut self, enabled: bool) {
        self.state.yield_waits = enabled;
    }

    pub(crate) fn set_capture_stage(&mut self, enabled: bool) {
        self.state.capture_stage = enabled;
    }

    pub(crate) fn set_effect_booster_playback(&mut self, enabled: bool) {
        self.state.captures.playback = enabled;
    }

    pub(crate) fn set_effect_booster_blend_capture(&mut self, enabled: bool) {
        self.state.captures.blend_capture = enabled;
    }

    pub(crate) fn set_effect_booster_checkpoint(&mut self, enabled: bool) {
        self.state.captures.checkpoint_playback = enabled;
    }

    pub(crate) fn set_effect_booster_screen(&mut self, enabled: bool) {
        self.state.captures.screen_overlay = enabled;
    }

    pub(crate) fn captures(&self) -> &crate::jpdc::Captures {
        &self.state.captures
    }

    pub(crate) fn acknowledge_capture(
        &mut self,
        frame: (u64, u64, u64, &str, bool),
    ) -> Result<Value, String> {
        let mut pending = self.pending.clone().ok_or("no pending JPDC capture")?;
        let PendingInput::Capture(capture, work) = &mut pending.input else {
            return Err("no pending JPDC capture".into());
        };
        let was_backdrop = capture.plan.awaits_backdrop();
        if was_backdrop
            && capture.plan.acknowledge_backdrop(
                frame,
                &self.state.directory,
                self.state.wsn_files.as_deref(),
                &mut self.state.captures,
            )?
        {
            let mut view = pending
                .checkpoint_view
                .clone()
                .ok_or("no EffectBooster stage snapshot")?;
            self.state.captures.write_epoch(&mut view);
            pending.checkpoint_view = Some(view.clone());
            view.as_object_mut()
                .unwrap()
                .extend(capture.plan.view().as_object().unwrap().clone());
            if self.state.captures.checkpoint_playback && !self.state.classic {
                view["can_save"] = json!(Self::can_save_next(&self.state, &self.area, Some(&pending),
                    self.finished, self.inn.is_some(), self.next_source.is_some()));
            }
            self.pending = Some(pending);
            return Ok(view);
        }
        let mut state = self.state.clone();
        let (id, w, h, pixels, _) = frame;
        if !was_backdrop {
            capture
                .plan
                .acknowledge(id, w, h, pixels, &mut state.captures)?;
        }
        state.backgrounds = capture.backgrounds.clone();
        if capture.redisplay {
            state.redisplay_classic()?;
        }
        self.advance_with_work(state, pending.frames, work.clone())
    }

    pub(crate) fn acknowledge_effect_booster(
        &mut self,
        id: u64,
        clicked: bool,
    ) -> Result<Value, String> {
        let mut pending = self
            .pending
            .clone()
            .ok_or("no pending EffectBooster frame")?;
        let PendingInput::Capture(capture, work) = &mut pending.input else {
            return Err("no pending EffectBooster frame".into());
        };
        if !capture.plan.acknowledge_playback(id, clicked)? {
            let mut view = pending
                .checkpoint_view
                .clone()
                .ok_or("no EffectBooster stage snapshot")?;
            view.as_object_mut()
                .unwrap()
                .extend(capture.plan.view().as_object().unwrap().clone());
            if self.state.captures.checkpoint_playback && !self.state.classic {
                view["can_save"] = json!(Self::can_save_next(&self.state, &self.area, Some(&pending),
                    self.finished, self.inn.is_some(), self.next_source.is_some()));
            }
            self.pending = Some(pending);
            return Ok(view);
        }
        let mut state = self.state.clone();
        capture.plan.commit_ordered_images(&mut state.captures);
        state.backgrounds = capture.backgrounds.clone();
        if capture.redisplay {
            state.redisplay_classic()?;
        }
        self.advance_with_work(state, pending.frames, work.clone())
    }

    pub(crate) fn acknowledge_wait(&mut self, id: u64) -> Result<Value, String> {
        let pending = self.pending.as_ref().ok_or("no pending wait")?;
        let PendingInput::Wait(wait, work) = &pending.input else {
            return Err("no pending wait".into());
        };
        if wait.id != id {
            return Err("stale or unknown wait ID".into());
        }
        let mut work = work.clone();
        // An acknowledged authored delay begins a new slice for every format,
        // without resetting cumulative event or scene-change limits.
        work.start_slice();
        self.advance_with_work(self.state.clone(), pending.frames.clone(), work)
    }

    pub(crate) fn is_auto_advance_choice(&self, id: usize) -> bool {
        self.pending.as_ref().and_then(|pending| pending.checkpoint_view.as_ref())
            .and_then(|view| view.get("auto_advance_choice"))
            .and_then(Value::as_u64) == Some(id as u64)
    }

    pub fn choose(&mut self, id: usize) -> Result<Value, String> {
        let _trace_execution=crate::debug_trace::execution();
        let pending = self.pending.as_ref().ok_or("no pending choice")?;
        let mut state = self.state.clone();
        let mut frames = pending.frames.clone();
        match &pending.input {
            PendingInput::Wait(..) | PendingInput::Capture(..) => {
                return Err("scenario is waiting for acknowledgement".into())
            }
            PendingInput::Message(choices) => {
                let choice = choices
                    .iter()
                    .find(|choice| choice.id == id)
                    .ok_or("unknown choice")?;
                if crate::debug_trace::recording() {
                    crate::debug_trace::row(crate::debug_trace::last_node(),json!({"kind":"choice","choice":id}));
                }
                frames.last_mut().unwrap().next = choice.next.clone().map(Continuation::Node);
            }
            PendingInput::SkillLearning(learning) => {
                state.teach_skill(
                    u8::try_from(id).map_err(|_| "unknown party member")?,
                    &learning.card,
                    learning.level,
                    1,
                )?;
                if learning.remaining > 1 {
                    let frame = frames
                        .last_mut()
                        .expect("skill learning has an event frame");
                    let Some(Continuation::Children(node)) = &frame.next else {
                        unreachable!("skill learning resumes at the grant's children");
                    };
                    frame.next = Some(Continuation::Node(Rc::new(Node {
                        name: node.name.clone(),
                        children: node.children.clone(),
                        action: Action::GiveSkill {
                            id: learning.card.id,
                            quantity: learning.remaining - 1,
                            scope: if state.classic { 3 } else { 6 },
                        },
                    })));
                }
            }
            PendingInput::MemberSelection(candidates, node) => {
                let confirmed = id != usize::from(state.party_size);
                if confirmed {
                    let slot = u8::try_from(id).map_err(|_| "unknown party member")?;
                    if !candidates.contains(&slot) {
                        return Err("unknown party member".into());
                    }
                    let before=state.selected;
                    state.selected = Some(Selected::Party(slot));
                    if crate::debug_trace::recording() {
                        crate::debug_trace::selection(crate::debug_trace::last_node(),crate::debug_trace::selected(before,&state.inn_state.party),crate::debug_trace::selected(state.selected,&state.inn_state.party));
                    }
                }
                let next = state.boolean_branch(node, confirmed)?;
                if crate::debug_trace::recording() {
                    let child = match &next {
                        Some(Continuation::Node(target)) => node.children.iter().position(|c| Rc::ptr_eq(c, target)),
                        _ => None,
                    };
                    crate::debug_trace::row(crate::debug_trace::last_node(), json!({"kind":"route","child":child}));
                }
                frames.last_mut().unwrap().next = next;
            }
        }
        let work = crate::script_wait::Work {
            actions: pending.next_message_actions,
            last_wait_actions: pending.next_message_last_wait_actions,
            scene_changes: pending.message_scene_changes,
            ..Default::default()
        };
        self.advance_with_work(state, frames, work)
    }

    pub(super) fn advance(
        &mut self,
        state: EventState,
        frames: Vec<Frame>,
    ) -> Result<Value, String> {
        self.advance_with_work(state, frames, Default::default())
    }

    fn advance_with_work(
        &mut self, state: EventState, frames: Vec<Frame>, work: crate::script_wait::Work,
    ) -> Result<Value, String> {
        self.advance_with_work_and_outcome(state, frames, work, None)
    }

    fn advance_with_work_and_outcome(
        &mut self,
        mut state: EventState,
        mut frames: Vec<Frame>,
        mut work: crate::script_wait::Work,
        mut deferred: Option<Outcome>,
    ) -> Result<Value, String> {
        let mut area = self.area.clone();
        let (mut pending, mut view, finished) = loop {
            let outcome = if let Some(outcome) = deferred.take() { outcome } else {
                state.walk(&mut frames, &area, &mut work).map_err(|error| {
                let path = frames
                    .last()
                    .and_then(|frame| frame.package_path.as_deref())
                    .unwrap_or_else(|| {
                        state
                            .battle
                            .as_ref()
                            .map_or(&area.path, |battle| &battle.path)
                    });
                at(path, error)
            })? };
            let (outcome, zero_destination) = match outcome {
                Outcome::AreaChange(0) if !state.classic => {
                    // Standalone NEXT scenarios can use an undefined area 0 to return
                    // to the inn without a completion stamp (e.g. the riverside module).
                    let destination = Area::load_optional(&state.directory, 0)
                        .map_err(|error| at(&area.path, error))?;
                    if destination.is_some() {
                        (Outcome::AreaChange(0), destination)
                    } else {
                        (Outcome::ScenarioEnd { complete: false }, None)
                    }
                }
                outcome => (outcome, None),
            };
            match outcome {
                Outcome::AreaChange(id) => {
                    state.leave_card_event(true)?;
                    let (destination, entry) = match zero_destination {
                        Some(destination) => destination,
                        None => Area::load(&state.directory, id)
                            .map_err(|error| at(&area.path, error))?,
                    };
                    crate::record_area_entered(i64::from(id));
                    area = destination;
                    state.leave_battle();
                    state.battle_round.clear_result_context();
                    state.moved_menu_cards.clear();
                    state.selected = None;
                    // Area entry replaces the current event, including its callers.
                    frames = vec![Frame::initial_area_entry(entry, area.id)];
                    deferred = state.prepare_entry_background(&area.backgrounds)?.map(Outcome::Capture);
                }
                Outcome::ClassicAreaChange(id) => {
                    state.leave_card_event(true)?;
                    state.leave_battle();
                    break (
                        None,
                        json!({
                            "phase": "area",
                            "finished": false,
                            "classic_area_change": id,
                            "bgm": state.bgm,
                            "sounds": state.sounds,
                        }),
                        false,
                    );
                }
                Outcome::BattleStart(id) => {
                    state.leave_card_event(true)?;
                    let (battle, opening) = if state.classic {
                        let battle = Rc::new(if let Some(files) = &state.wsn_files {
                            wsn_content::read_battle(files, id)?
                        } else {
                            classic_binary::read_battle(&state.directory, id)?
                        });
                        let opening = numeric_event(&battle.events, 5).unwrap_or_default();
                        (battle, opening)
                    } else {
                        Battle::load(&state.directory, id)?
                    };
                    work.scene_changes += 1;
                    if work.scene_changes > crate::script_wait::SCENE_CHANGE_LIMIT {
                        return Err("too many event scene changes".into());
                    }
                    state.enter_battle(battle)?;
                    frames = vec![Frame::entry(opening)];
                }
                Outcome::Capture(capture) => {
                    let mut view = capture.plan.view();
                    view["bgm"] = json!(state.bgm);
                    view["sounds"] = json!(state.sounds);
                    if state.battle.is_none() && !state.classic {
                        view["scene_cards"] = json!(state.area_cards_view(&area)?);
                    }
                    break (
                        Some(Pending {
                            next_message_actions: 0,
                            next_message_last_wait_actions: 0,
                            message_scene_changes: 0,
                            input: PendingInput::Capture(capture, work),
                            frames,
                            checkpoint_view: None,
                        }),
                        view,
                        false,
                    );
                }
                Outcome::Wait(wait) => {
                    let mut view = wait.view();
                    view["bgm"] = json!(state.bgm);
                    view["sounds"] = json!(state.sounds);
                    if state.battle.is_none() && !state.classic {
                        view["scene_cards"] = json!(state.area_cards_view(&area)?);
                    }
                    break (
                        Some(Pending {
                            next_message_actions: 0,
                            next_message_last_wait_actions: 0,
                            message_scene_changes: 0,
                            input: PendingInput::Wait(wait, work),
                            frames,
                            checkpoint_view: None,
                        }),
                        view,
                        false,
                    );
                }
                Outcome::Message(choices, view) => {
                    let input = PendingInput::Message(choices);
                    // Synthesized Continue is a presentation boundary, not a new event.
                    let next_message_actions =
                        if view.get("auto_advance_choice").is_some() {
                            work.actions
                        } else {
                            0
                        };
                    break (
                        Some(Pending {
                            next_message_actions,
                            next_message_last_wait_actions: if next_message_actions == 0 {
                                0
                            } else {
                                work.last_wait_actions
                            },
                            message_scene_changes: if next_message_actions == 0 { 0 } else { work.scene_changes },
                            input,
                            frames,
                            checkpoint_view: None,
                        }),
                        view,
                        false,
                    );
                }
                Outcome::MemberSelection(candidates, node) => {
                    let mut choices = Vec::new();
                    for &slot in &candidates {
                        let label = self
                            .member_name(usize::from(slot))
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("冒険者 {}", slot + 1));
                        choices.push(json!({"id": slot, "label": label}));
                    }
                    choices.push(json!({"id": state.party_size, "label": "キャンセル"}));
                    let view = json!({
                        "phase": "member_selection",
                        "finished": false,
                        "message": "冒険者を選んでください。",
                        "choices": choices,
                        "bgm": state.bgm,
                        "sounds": state.sounds,
                    });
                    let input = PendingInput::MemberSelection(candidates, node);
                    break (
                        Some(Pending {
                            next_message_actions: 0,
                            next_message_last_wait_actions: 0,
                            message_scene_changes: 0,
                            input,
                            frames,
                            checkpoint_view: None,
                        }),
                        view,
                        false,
                    );
                }
                Outcome::SkillLearning(learning) => {
                    let mut view = learning.view(&state.status, |slot| self.member_name(slot));
                    view["bgm"] = json!(state.bgm);
                    view["sounds"] = json!(state.sounds);
                    let input = PendingInput::SkillLearning(learning);
                    break (
                        Some(Pending {
                            next_message_actions: 0,
                            next_message_last_wait_actions: 0,
                            message_scene_changes: 0,
                            input,
                            frames,
                            checkpoint_view: None,
                        }),
                        view,
                        false,
                    );
                }
                outcome @ (Outcome::Complete | Outcome::Defeat) => {
                    let forced_defeat = matches!(outcome, Outcome::Defeat);
                    if state.classic {
                        state.party_visible = true;
                    }
                    if forced_defeat {
                        state.leave_card_event(false)?;
                    } else {
                        if let Some(roots) = state.resume_card(&area)? {
                            // Keycode events belong to the current scenario, not
                            // the retained material set of the owned card.
                            let scenario_ignition = state.classic && state.battle.is_none()
                                && (area.events.iter().any(|event| Rc::ptr_eq(&event.roots, &roots))
                                    || area.field_menu_events.get().and_then(|cards| cards.as_ref().ok())
                                        .is_some_and(|cards| cards.iter().any(|card| card.events.iter()
                                            .any(|event| Rc::ptr_eq(&event.roots, &roots)))));
                            frames = vec![Frame { scenario_ignition, ..Frame::entry(roots) }];
                            continue;
                        }
                        if let Some(roots) = state.enemy_death_event(false)? {
                            frames = vec![Frame::entry(roots)];
                            continue;
                        }
                    }
                    if state.battle.is_none()
                        && !state.battle_round.ending_defeat
                        && state.status.iter().any(|status| status.vanished)
                        && state.party_defeated()
                    {
                        state.leave_card_event(false)?;
                        break (None, game_over_view(&state), true);
                    }
                    if state.classic {
                        commit_pending_vanish(&mut state.inn_state.party, &mut state.status)?;
                    }
                    if let Some(battle) = state.battle.clone() {
                        if !forced_defeat {
                            if let Some(roots) = state.resume_after_escape_event(&battle) {
                                frames = vec![Frame::entry(roots)];
                                continue;
                            }
                        }
                        let opening = state.battle_round.number == 0;
                        let vanished_at_opening = opening
                            && state.wsn_files.is_some()
                            && state.status.iter().all(|status| status.vanished);
                        if forced_defeat || vanished_at_opening || state.battle_round.resolving {
                            let (result, event) = if forced_defeat || vanished_at_opening {
                                (Some(false), None)
                            } else {
                                state.resolve_battle_round(&battle)?
                            };
                            if let Some(roots) = event {
                                frames = vec![Frame::entry(roots)];
                                continue;
                            }
                            if let Some(won) = result {
                                let event = if state.wsn_files.is_some() && !won && opening {
                                    None
                                } else {
                                    battle.result_event(won)
                                };
                                state.finish_battle(won, event.as_ref().map(|_| battle.id));
                                if let Some(roots) = event {
                                    let mut frame = Frame::entry(roots);
                                    if !state.classic {
                                        frame.checkpoint_source =
                                            next_checkpoint::FrameSource::battle_event(
                                                &battle,
                                                &frame.roots,
                                            );
                                    }
                                    frames = vec![frame];
                                    continue;
                                }
                            }
                        }
                        if state.battle.is_some() {
                            if state.battle_round.number == 0 || state.battle_round.resolving {
                                state.ready_battle_round(&battle)?;
                            }
                            break (None, state.round_view(), false);
                        }
                    }
                    if forced_defeat || (state.battle_round.ending_defeat && state.party_defeated())
                    {
                        break (
                            None,
                            json!({
                                "phase": "battle_defeat", "finished": true,
                                "message": "パーティーは敗北しました。",
                                "bgm": state.bgm, "sounds": state.sounds,
                            }),
                            true,
                        );
                    }
                    state.battle_round.clear_result_context();
                    let view = state
                        .area_view(&area)
                        .map_err(|error| at(&area.path, error))?;
                    break (None, view, false);
                }
                Outcome::GameOver => {
                    state.leave_card_event(false)?;
                    break (None, game_over_view(&state), true);
                }
                Outcome::ScenarioEnd { complete } => {
                    state.leave_card_event(false)?;
                    if state.classic {
                        for status in &mut state.status {
                            status.cancel_pending_vanish();
                        }
                    }
                    if !state.status.is_empty() && state.status.iter().all(|status| status.vanished)
                    {
                        break (None, game_over_view(&state), true);
                    }
                    if let (Some(path), Some(identity)) = (&state.wsn_files, &state.wsn_identity) {
                        crate::wsn_variables::save_scenario(
                            path,
                            identity,
                            complete,
                            &state.variables.as_ref().unwrap().flags,
                            state.classic_steps.as_ref().map_err(Clone::clone)?,
                            &state.wsn_variables,
                            &mut state.inn_state,
                        )?;
                    }
                    break (
                        None,
                        json!({
                            "finished": true, "bgm": state.bgm, "sounds": state.sounds,
                        }),
                        true,
                    );
                }
            }
            work.scene_changes += 1;
            if work.scene_changes > crate::script_wait::SCENE_CHANGE_LIMIT {
                return Err(at(&area.path, "NEXT scene changes exceed supported depth"));
            }
        };
        let party_wiped = finished
            && matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over"))
            && state.inn_state.party_wiped(&state.status);
        if party_wiped && self.inn.as_ref().is_some_and(Inn::can_accept_defeat) {
            view["can_accept_defeat"] = json!(true);
        }
        state.battle_round.write_updates(&mut view);
        if !state.audio.is_empty() {
            view["audio"] = json!(std::mem::take(&mut state.audio));
        }
        let camp_open = self.camp_open
            && view["phase"] == "area"
            && Rc::ptr_eq(&self.area, &area)
            && !state.restrictions.camp();
        if camp_open {
            view["camp_open"] = json!(true);
        }
        if !finished {
            view["restrictions"] = state.restrictions.view();
            if state.party_environment.disable_backpack {
                view["restrictions"]["backpack"] = json!(true);
            }
            if !state.classic && self.inn.is_some() {
                view["can_save"] = json!(Self::can_save_next(
                    &state,
                    &area,
                    pending.as_ref(),
                    finished,
                    true,
                    self.next_source.is_some()
                ));
            }
        }
        let initial_presentation = pending.as_ref().is_some_and(|pending|
            matches!(&pending.input, PendingInput::Capture(capture, _) if capture.initial));
        view["party_visible"] = json!(state.party_visible && !initial_presentation);
        if initial_presentation { view["scene_cards"] = json!([]); }
        state.captures.write_epoch(&mut view);
        view["scene_frame_required"] = json!(state.scene_frame_required(&area));
        state.write_background_view(&mut view);
        if let Some(battle) = state.battle.clone().filter(|_| !finished) {
            view["battle"] = state
                .battle_view(&battle)
                .map_err(|error| at(&battle.path, error))?;
        }
        if !state.waits_ms.is_empty() {
            view["waits_ms"] = json!(std::mem::take(&mut state.waits_ms));
        }
        if !state.movements.is_empty() {
            view["movements"] = Value::Array(std::mem::take(&mut state.movements));
        }
        if let Some(playback) = &mut state.visual_playback {
            view["visual_events"] = Value::Array(std::mem::take(playback));
            if !finished && state.battle.is_none() && view.get("cards").is_none() {
                view["scene_cards"] = json!(state.area_cards_view(&area)?);
            }
        }
        if !state.embedded_sounds.is_empty() {
            view["embedded_sounds"] = Value::Array(std::mem::take(&mut state.embedded_sounds));
        }
        if let Some((key, report)) = state.field_card_report.take() {
            view[key] = report;
        }
        let has_backpack_skill = state
            .inn_state
            .party
            .backpack
            .iter()
            .any(|card| matches!(card, BackpackCard::NextSkill(_)));
        let mut return_members = None;
        if finished {
            if !matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over")) {
                state.classic_companions.register_at_inn(&mut state.inn_state, &state.directory, state.wsn_files.as_deref(), state.classic)?;
            }
            if self.inn.is_some() && has_backpack_skill {
                state.register_members();
            }
            if (!state.classic || self.inn.is_some())
                && !matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over"))
            {
                return_members = Some(state.inn_state.finish_party_return(&mut state.status, &state.party_beasts)?);
            } else if matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over")) {
                state.inn_state.party.remove_timed_coupons();
            }
        }
        let show_inventory = [&self.state, &state].into_iter().any(|state| {
            let party = &state.inn_state.party;
            !party.backpack.is_empty()
                || party
                    .members
                    .iter()
                    .flatten()
                    .any(|member| !member.items.is_empty())
        });
        if self.inn.is_some() || state.wsn_files.is_some() || show_inventory {
            if state.classic {
                let mut party = state.inn_state.party.clone();
                if finished {
                    if return_members.is_none() { party.remove_vanished_members(&state.status); }
                    party.write_view(&mut view);
                } else {
                    party.write_classic_view(&mut view, &state.status);
                }
            } else {
                state.inn_state.party.write_view(&mut view);
                state
                    .inn_state
                    .party
                    .write_inspector_conditions(&mut view, &state.status);
            }
            if !state.party_visible {
                Party::hide_inspector_profiles(&mut view);
            }
        }
        if !finished
            && (state.classic || !state.info_cards.is_empty() || !self.state.info_cards.is_empty())
        {
            view["info_cards"] = json!(state.info_cards.iter().rev().collect::<Vec<_>>());
        }
        if !finished
            && (state.classic
                || !state.classic_companions.0.is_empty()
                || !self.state.classic_companions.0.is_empty())
        {
            view["companions"] = json!(state.classic_companions);
        }
        if !finished && pending.is_none() {
            view["skill_members"] = Value::Array(
                state
                    .status
                    .iter()
                    .enumerate()
                    .map(|(slot, status)| {
                        let member = state
                            .inn_state
                            .party
                            .members
                            .as_ref()
                            .map(|members| &members[slot]);
                        let mut view = skill_status_view(
                            status,
                            member,
                            state
                                .member_names
                                .as_ref()
                                .map(|names| names[slot].as_str()),
                        );
                        if state.fighter_reversed(Selected::Party(slot as u8)) {
                            view["reversed"] = json!(true);
                            view["active"] = json!(false);
                        }
                        write_summons(&mut view, &state.party_beasts, slot as u8);
                        view
                    })
                    .collect(),
            );
        }
        if let (true, Some(inn)) = (
            finished && !matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over")),
            &self.inn,
        ) {
            state.inn_state.record_adventure_return(&state.summary);
            inn.save(&state.inn_state)?;
            view["inn_saved"] = json!(true);
            if let Some(rows) = return_members { view["return_members"] = json!(rows); }
        }
        // A failed action leaves the previous interaction available for retry.
        // Audio effects in the response have already been delivered to the client.
        state.bgm.clear();
        state.sounds.clear();
        if state.classic || self.next_source.is_some() {
            if let Some(pending) = &mut pending {
                if !matches!(
                    pending.input,
                    PendingInput::Wait(..) | PendingInput::Capture(..)
                ) {
                    pending.checkpoint_view = Some(next_checkpoint::checkpoint_view(&view));
                }
            }
        }
        if let Some(pending) = &mut pending {
            if matches!(&pending.input, PendingInput::Capture(capture, _) if capture.plan.is_playback() || capture.plan.awaits_backdrop() || state.captures.checkpoint_playback)
            {
                let mut snapshot = view.clone();
                let object = snapshot.as_object_mut().unwrap();
                for key in [
                    "bgm",
                    "sounds",
                    "audio",
                    "embedded_sounds",
                    "visual_events",
                    "movements",
                    "waits_ms",
                    "effect_booster_overlay",
                    "effect_booster_sound",
                    "effect_booster_clear_overlay",
                    "effect_booster_resume_backdrop_png_b64",
                    "effect_booster_live_display",
                    "effect_booster_screen_display",
                    "effect_booster_frame_id",
                    "effect_booster_wait_ms",
                    "effect_booster_wait_requires_click",
                    "effect_booster_backdrop",
                    "capture_path",
                    "capture_kind",
                    "capture_id",
                    "capture_mode",
                    "capture_paths",
                ] {
                    object.remove(key);
                }
                crate::clear_numeric_view(&mut snapshot);
                pending.checkpoint_view = Some(snapshot);
            }
        }
        self.state = state;
        self.area = area;
        self.pending = pending;
        self.finished = finished;
        self.party_wiped = party_wiped;
        self.camp_open = camp_open;
        Ok(view)
    }
}

impl Restrictions {
    pub(super) fn backpack(self) -> bool {
        self.0 & 1 != 0
    }

    fn camp(self) -> bool {
        self.0 & 4 != 0
    }

    pub(super) fn save(self) -> bool {
        self.0 & 2 != 0
    }

    pub(super) fn check_pocket_action(self, action: PocketAction) -> Result<(), String> {
        if self.backpack() && action != PocketAction::Use {
            return Err("the scenario has disabled backpack access".into());
        }
        Ok(())
    }

    pub(super) fn view(self) -> Value {
        json!({
            "backpack": self.backpack(),
            "save": self.save(),
            "camp": self.camp(),
        })
    }
}

fn game_over_view(state: &EventState) -> Value {
    json!({
        "phase": "game_over", "finished": true,
        "message": "パーティーは全滅しました。",
        "bgm": state.bgm, "sounds": state.sounds,
    })
}

impl EventState {
    fn prepare_entry_background(&mut self, cells: &[Rc<BackgroundCell>]) -> Result<Option<event_loop::DeferredCapture>, String> {
        if cells.iter().any(|cell| cell.effect_recipe_path().is_some()) {
            if let Some(mut capture) = self.defer_background_capture(cells, false, false, None)? {
                capture.initial = true;
                return Ok(Some(capture));
            }
        }
        compose_background(&mut self.backgrounds, cells, true);
        Ok(None)
    }

    pub(super) fn next_area(
        summary: &Path,
        title: &str,
        area: &Area,
        inn_state: InnState,
        status: Vec<MemberStatus>,
        member_names: Option<Vec<String>>,
    ) -> Self {
        let mut backgrounds = Vec::new();
        compose_background(&mut backgrounds, &area.backgrounds, true);
        Self {
            wsn_files: None,
            wsn_identity: None,
            party_environment: Default::default(),
            scenario_ignition: false,
            wsn_variables: HashMap::new(),
            summary: summary.to_owned(),
            title: title.to_owned(),
            directory: summary
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_owned(),
            party_size: status.len() as u8,
            member_names,
            selected: None,
            battle: None,
            enemy_states: HashMap::new(),
            battle_decks: Vec::new(),
            battle_round: BattleRound::default(),
            card_activation: None,
            wsn_selected_card: None,
            wsn_card_layout: Default::default(),
            effect_targets: None,
            party_beasts: PartyBeasts::new(),
            field_card_report: None,
            music: String::new(),
            wsn_music: Default::default(),
            audio: Vec::new(),
            variables: None,
            classic: false,
            classic_steps: Ok(HashMap::new()),
            classic_compatibility: event::ClassicCompatibility::default(),
            classic_packages: Default::default(),
            classic_companions: Companions::default(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            yield_waits: false,
            capture_stage: false,
            captures: Default::default(),
            waits_ms: Vec::new(),
            backgrounds,
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state,
            status,
        }
    }

    pub(super) fn register_members(&mut self) -> &mut [Member] {
        self.inn_state.party.members.get_or_insert_with(|| {
            (0..usize::from(self.party_size))
                .map(|slot| Member {
                    source_profile: None,
                    coupon_order: Vec::new(),
                    classic_slot_coupons: Default::default(),
                    auto_hold_pockets: Default::default(),
                    level_card_memories: Vec::new(),
                    first_slot_coupon: None,
                    binary_attachment_materials: Default::default(),
                    classic_attachments: Vec::new(),
                    wsn_attachments: Vec::new(),
                    next_attachments: Vec::new(),
                    name: self.member_names.as_ref().map(|names| names[slot].clone()),
                    coupons: Default::default(),
                    level: self.status[slot].level,
                    registration: None,
                    aptitudes: None,
                    skills: Vec::new(),
                    items: Vec::new(),
                })
                .collect()
        })
    }
}
