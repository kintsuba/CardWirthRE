mod debug_location;
mod debug_trace;
mod debug_checkpoints;
mod debug_rng;
mod debug_step;
mod debug_diagnostics;
mod debug_cases;
mod protocol;
mod card_layout;
mod cards;
mod dialogue_glyphs;
mod dialogue_text;
mod eb_retouch;
mod eb_timeline;
mod eb_wav;
mod effect_booster;
mod error_code;
mod event;
mod event_commands;
mod inn;
mod jpdc;
mod material;
mod jptx;
mod scenario;
mod scenario_archive;
mod scenario_import;
mod scenario_catalog;
mod sevenz;
mod scenario_runtime;
mod script_wait;
mod skill;
mod skin;
mod skin_variables;
mod wsn;
mod wsn_art;
mod wsn_audio;
mod wsn_checkpoint;
mod wsn_card_move;
mod wsn_expression;
mod wsn_variables;

use scenario::Format;
use serde_json::{json, Value};
use skill::PocketAction;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn scan(directory: Option<&Path>, mut summaries: Vec<PathBuf>, inn: Option<&inn::InnState>) -> Result<Value, String> {
    let mut pending = directory.map(|directory| fs::read_dir(directory).map_err(|e| e.to_string()))
        .transpose()?.into_iter().collect::<Vec<_>>();
    while let Some(entries) = pending.pop() {
        for item in entries {
            let item = item.map_err(|e| e.to_string())?;
            let kind = item.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                if !scenario_import::is_stage_name(&item.file_name()) {
                    pending.push(fs::read_dir(item.path()).map_err(|e| e.to_string())?);
                }
            } else if kind.is_file()
                && (item.file_name().eq_ignore_ascii_case("summary.wsm")
                    || wsn::is_path(&item.path()))
            {
                summaries.push(item.path());
            }
        }
    }
    summaries.retain(|path| path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("summary.wsm")) || wsn::is_path(path));
    summaries.sort();
    summaries.dedup();
    let scenarios: Vec<_> = summaries
        .into_iter()
        .map(|path| match scenario::inspect(&path) {
            Ok(summary) => {
                let format = summary.format.label();
                let (level_min, level_max) = summary.level_range.unzip();
                let mut item = json!({"path":path,"title":summary.title, "start_area":summary.start_area, "format":format,
                    "description":summary.description, "author":summary.author,
                    "level_min":level_min, "level_max":level_max, "has_image":summary.has_image});
                if let Some(kind) = &summary.skin_type { item["skin_type"] = json!(kind); }
                if let Some(name) = &summary.skin_name { item["skin_name"] = json!(name); }
                if let Some(inn) = inn {
                    let party = &inn.party;
                    let type_matches = summary.skin_matches(inn.skin.as_ref());
                    if summary.skin_type.is_some() { item["skin_type_matches"] = json!(type_matches); }
                    item["requires_coupons"] = json!(!summary.required_coupons.is_empty() && summary.required_coupon_count > 0);
                    item["requirements_met"] = json!(type_matches && summary.requirements_met(party.members.iter().flatten()
                        .flat_map(|member| member.coupons.keys().map(String::as_str))));
                }
                item
            }
            Err(reason) => {
                let mut item = json!({"path":path});
                error_code::attach(&mut item, &reason);
                item
            }
        })
        .collect();
    Ok(json!({"scenarios":scenarios}))
}

enum Session {
    Area(AreaSession),
    Next {
        title: String,
        session: scenario_runtime::Session,
    },
}

#[derive(Clone)]
struct AreaSession {
    archive: Option<std::rc::Rc<scenario_archive::Work>>,
    title: String,
    conversation: event::Conversation,
    cards: Result<Vec<cards::Card>, String>,
    scene: event::Scene,
    directory: PathBuf,
    area_path: PathBuf,
    summary_path: PathBuf,
    inn_state: inn::InnState,
    status: Vec<skill::MemberStatus>,
    inn: Option<inn::Inn>,
    battle: Option<scenario_runtime::Session>,
    terminal: bool,
    wiped_inn: Option<Result<inn::InnState, String>>,
    wait_area_budget: usize,
    music: String,
    pending_start: Option<Value>,
    system_variables: Option<skin_variables::SkinVariables>,
}

impl AreaSession {
    fn is_skin_system(&self) -> bool {
        self.scene.wsn_files.as_ref().is_some_and(|files| files.is_skin())
    }

    fn close_skin_system(&mut self) -> Result<Value, String> {
        if !self.is_skin_system() { return Err("no active skin system area".into()); }
        if self.terminal || self.conversation.game_over || self.battle.is_some() || self.conversation.awaits_choice() || self.conversation.pending_wait().is_some() || self.conversation.pending_capture().is_some() {
            return Err("finish the skin system event before closing".into());
        }
        if self.pending_start.is_some() { return Err("cannot save an unfinished departure".into()); }
        self.store_skin_variables()?;
        self.inn.as_ref().ok_or("skin system requires an inn")?.save(&self.inn_state)?;
        Ok(json!({"phase":"skin_system_closed","finished":true,"inn_saved":true}))
    }

    fn store_skin_variables(&mut self) -> Result<(), String> {
        if let Some(variables) = &mut self.system_variables {
            variables.local.flags = self.scene.flags.as_ref().map_err(Clone::clone)?.clone();
            variables.local.steps = self.scene.steps.as_ref().map_err(Clone::clone)?.clone();
            variables.local.variants = self.scene.wsn_variables.clone();
            self.inn_state.skin_variables_xml = Some(variables.save(self.inn_state.skin_variables_xml.as_deref())?);
        }
        Ok(())
    }

    fn apply_runtime_state(&mut self, state: scenario_runtime::AreaState) {
        let visual_events = std::mem::take(&mut self.scene.visual_events);
        self.scene = state.scene;
        self.scene.visual_events = visual_events;
        self.inn_state = state.inn_state;
        self.status = state.status;
        self.conversation.set_selection(state.selected);
        self.battle = None;
    }

    fn resume_effect(&mut self) -> Result<(), String> {
        self.conversation.resume_effect(
            &mut self.inn_state,
            &mut self.status,
            &self.directory,
            &mut self.scene,
        )
    }
}

fn effect_booster_checkpoint_requested(req: &Value) -> bool {
    ["capture_stage", "effect_booster_playback", "effect_booster_blend_capture", "effect_booster_checkpoint"]
        .into_iter().all(|key| req[key] == true)
}

fn open_event(
    summary_path: &Path,
    summary: scenario::Summary,
    wsn_files: Option<wsn::Files>,
    mut inn_state: inn::InnState,
    inn: Option<inn::Inn>,
    visual_playback: bool,
    yield_waits: bool,
    capture_stage: bool,
    effect_booster_playback: bool,
    effect_booster_blend_capture: bool,
    effect_booster_checkpoint: bool,
    effect_booster_screen: bool,
) -> Result<AreaSession, String> {
    let directory = summary_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let directory = directory
        .canonicalize()
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut scene = event::Scene::new(summary.flags);
    scene.visual_playback = visual_playback;
    scene.yield_waits = yield_waits;
    scene.capture_stage = capture_stage;
    scene.captures.playback = effect_booster_playback;
    scene.captures.blend_capture = effect_booster_blend_capture;
    scene.captures.checkpoint_playback = effect_booster_checkpoint;
    scene.captures.screen_overlay = effect_booster_screen && effect_booster_playback;
    let mut system_variables = None;
    scene.steps = summary.steps;
    if let Some(mut files) = wsn_files {
        files.canonicalize_path()?;
        if files.is_skin() {
            let selection = inn_state.skin.as_ref().ok_or("missing selected skin")?;
            system_variables = skin_variables::SkinVariables::load(selection, inn_state.skin_variables_xml.as_deref())?;
            if let Some(variables) = &system_variables {
                scene.flags = Ok(variables.local.flags.clone());
                scene.steps = Ok(variables.local.steps.clone());
                scene.wsn_variables = variables.local.variants.clone();
            }
        } else {
            scene.wsn_variables = wsn::read_variables(&files)?;
            scene.party_environment = wsn::PartyEnvironment::read(&files)?;
            scene.wsn_identity = Some([summary.title.clone(), summary.author]);
        }
        scene.wsn_files = Some(std::rc::Rc::new(files));
    }
    wsn_variables::restore_scenario(&mut scene, &inn_state)?;
    scene.compatibility = event::ClassicCompatibility::load(&directory);
    scene.party_beasts = scenario_runtime::load_party_beasts(&inn_state.party)?;
    let (path, (mut conversation, cards)) = open_area(&directory, summary.start_area, &mut scene)?
        .ok_or_else(|| format!("no readable area with ID {}", summary.start_area))?;
    let mut status = inn_state
        .party
        .members
        .iter_mut()
        .flatten()
        .map(skill::MemberStatus::for_member)
        .collect::<Result<Vec<_>, _>>()?;
    scene.redisplay(&inn_state, &status, None);
    conversation.start(&mut inn_state, &mut status, &directory, &mut scene)?;
    Ok(AreaSession {
        archive: None,
        title: summary.title,
        conversation,
        cards,
        scene,
        summary_path: directory.join(
            summary_path
                .file_name()
                .ok_or("missing summary file name")?,
        ),
        directory,
        area_path: path,
        inn_state,
        status,
        inn,
        battle: None,
        terminal: false,
        wiped_inn: None,
        wait_area_budget: script_wait::SCENE_CHANGE_LIMIT,
        music: String::new(),
        pending_start: None,
        system_variables,
    })
}

type AreaContent = (event::Conversation, Result<Vec<cards::Card>, String>);

fn open_area(
    directory: &Path,
    id: i32,
    scene: &mut event::Scene,
) -> Result<Option<(PathBuf, AreaContent)>, String> {
    if let Some(files) = scene.wsn_files.clone() {
        return Ok(wsn::open_area(&files, id, scene)?.map(|area| (files.path().to_owned(), area)));
    }
    find_classic_area(directory, id)?
        .map(|path| {
            let area = event::open_area(&path, id, scene)?;
            Ok((path, area))
        })
        .transpose()
}

fn find_classic_area(directory: &Path, id: i32) -> Result<Option<PathBuf>, String> {
    if !(0..10_000).contains(&id) {
        return Ok(None);
    }
    let mut found = None;
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            && event::area_id(&path).ok() == Some(id)
            && found.replace(path).is_some()
        {
            return Err(format!("duplicate area ID {id}"));
        }
    }
    Ok(found)
}

fn visible_cards(session: &AreaSession) -> Result<Vec<(usize, &cards::Card)>, String> {
    let mut visible = Vec::new();
    for (id, card) in session
        .cards
        .as_ref()
        .map_err(Clone::clone)?
        .iter()
        .enumerate()
    {
        if card.flag.is_empty()
            || session
                .scene
                .flags
                .as_ref()
                .map_err(Clone::clone)?
                .get(&card.flag)
                .is_none_or(|flag| flag.value)
        {
            visible.push((id, card));
        }
    }
    Ok(visible)
}

fn write_area_framing(session: &AreaSession, result: &mut Value) {
    // Classic and WSN auto-layout cards do not use the authored coordinate plane.
    // Look at every definition, but do not send hidden card data to the client.
    if result["battle"].is_null()
        && (session.scene.wsn_card_layout.has_menu_moves() || session
            .cards
            .as_ref()
            .is_ok_and(|cards| cards.iter().any(|card| card.placement.is_some())))
    {
        result["scene_frame_required"] = json!(true);
    }
}

fn view(session: &AreaSession) -> Result<Value, String> {
    let mut result = area_view(session)?;
    result["party_name"] = json!(session.inn_state.party.display_name(session.inn_state.party.member_name(0)));
    if session.is_skin_system() {
        result["skin_system"] = json!(true);
        result["system_area_id"] = json!(session.scene.area_id);
        // Only advertise actions which are actually defined; a custom area
        // without BackgroundAction does not open the camp on a right click.
        if result["phase"] == "area" && session.conversation.skin_command.is_none() && !session.terminal {
            result["finished"] = json!(false);
            let party = session.inn_state.party.members.as_ref().is_some_and(|m| !m.is_empty());
            if session.scene.wsn_files.as_ref().is_some_and(|files|
                wsn::skin_background(files, session.scene.area_id, party).is_ok()) {
                result["skin_background"] = json!(true);
            }
        }
        if let Some(command) = &session.conversation.skin_command { result["skin_command"] = json!(command); }
    }
    if result["finished"] != true
        && (session.scene.wsn_files.is_some() || session.scene.party_environment.disable_backpack)
    {
        result["restrictions"] = json!({
            "backpack": session.scene.party_environment.disable_backpack,
            "camp": false,
            "save": false,
        });
    }
    write_area_framing(session, &mut result);
    session.scene.captures.write_epoch(&mut result);
    if !session.conversation.ends_scenario() {
        result["companions"] = json!(session.scene.companions);
        if !session.conversation.game_over {
            result["info_cards"] = json!(session.scene.info_cards.iter().rev().collect::<Vec<_>>());
        }
    }
    let initial_presentation = session.conversation.initial_background_pending();
    result["party_visible"] = json!(session.scene.party_visible && !initial_presentation);
    if initial_presentation {
        result["scene_cards"] = json!([]);
    }
    scenario_runtime::write_background_view(
        &mut result,
        &session.scene.backgrounds,
        |_| true,
        &scenario_runtime::BackgroundVariables {
            flags: session.scene.flags.as_ref().ok(),
            steps: session.scene.steps.as_ref().ok(),
            common: session
                .scene
                .wsn_files
                .as_ref()
                .map(|_| &session.scene.wsn_variables),
        },
        None,
    );
    if session.conversation.ends_scenario() {
        session.inn_state.party.write_view(&mut result);
    } else {
        session
            .inn_state
            .party
            .write_classic_view(&mut result, &session.status);
        session.inn_state.party.write_card_statuses(
            &mut result, &session.status, session.scene.party_visible,
        );
    }
    result["sounds"] = json!(session.conversation.sounds);
    if !session.scene.party_visible {
        event::Party::hide_inspector_profiles(&mut result);
    }
    if !session.conversation.audio.is_empty() {
        result["audio"] = json!(session.conversation.audio);
    }
    if result["finished"] != true && wsn_checkpoint::can_save(session) {
        result["can_save"] = json!(true);
    }
    if result["phase"] == "area" && !session.status.is_empty() {
        let members = session.inn_state.party.members.as_ref().unwrap();
        result["skill_members"] = Value::Array(
            session
                .status
                .iter()
                .zip(members)
                .enumerate()
                .map(|(slot, (status, member))| {
                    let mut view = scenario_runtime::skill_status_view(status, Some(member), None);
                    if member.reversed() {
                        view["reversed"] = json!(true);
                    }
                    scenario_runtime::write_summons(
                        &mut view,
                        &session.scene.party_beasts,
                        slot as u8,
                    );
                    view
                })
                .collect(),
        );
    }
    Ok(result)
}

fn advance_area(session: &mut AreaSession) -> Result<Value, String> {
    let mut budget = script_wait::SCENE_CHANGE_LIMIT;
    advance_area_with_budget(session, &mut budget)
}

fn advance_area_with_budget(
    session: &mut AreaSession,
    area_budget: &mut usize,
) -> Result<Value, String> {
    advance_area_inner(session, area_budget, 0)
}

// Unlike logical event calls, these two bridge functions still call each other
// on the native stack. Bound that implementation detail separately from the
// (iterative) scenario area-transition limit.
const AREA_BRIDGE_DEPTH_LIMIT: usize = 64;

fn check_area_bridge_depth(depth: usize) -> Result<(), String> {
    if depth >= AREA_BRIDGE_DEPTH_LIMIT {
        return Err("area effect continuation exceeds supported native depth".into());
    }
    Ok(())
}

fn advance_area_inner(
    session: &mut AreaSession,
    area_budget: &mut usize,
    native_depth: usize,
) -> Result<Value, String> {
    check_area_bridge_depth(native_depth)?;
    let mut bgm = Vec::new();
    let mut sounds = Vec::new();
    let mut audio = Vec::new();
    let mut waits = Vec::new();
    while let Some(id) = session.conversation.area_change.take() {
        *area_budget = area_budget
            .checked_sub(1)
            .ok_or("too many consecutive classic area changes")?;
        let Some((path, (mut conversation, cards))) =
            open_area(&session.directory, id, &mut session.scene)?
        else {
            if session.scene.wsn_files.is_some() {
                return Err(format!("no WSN area with ID {id}"));
            }
            session.conversation.end_without_completion();
            break;
        };
        record_area_entered(i64::from(id));
        bgm.append(&mut session.conversation.bgm);
        sounds.append(&mut session.conversation.sounds);
        audio.extend(
            session
                .conversation
                .audio
                .drain(..)
                .map(|signal| json!(signal)),
        );
        waits.append(&mut session.conversation.waits_ms);
        conversation.set_selection(session.conversation.selection());
        session.scene.party_visible = true;
        session.scene.redisplay(
            &session.inn_state,
            &session.status,
            conversation.selected_slot(),
        );
        let work = session.conversation.execution_work();
        conversation.start_continuing(
            &mut session.inn_state,
            &mut session.status,
            &session.directory,
            &mut session.scene,
            work,
        )?;
        session.conversation = conversation;
        session.cards = cards;
        session.area_path = path;
    }
    while let Some(effect) = session.conversation.pending_effect() {
        let music = session
            .conversation
            .bgm
            .last()
            .or_else(|| bgm.last())
            .unwrap_or(&session.music);
        let mut runtime = scenario_runtime::Session::area_card_session(
            &session.area_path,
            &session.title,
            &session.scene,
            music,
            session.inn_state.clone(),
            session.status.clone(),
        )?;
        let result = runtime.area_event_effect(effect, session.conversation.selection())?;
        bgm.append(&mut session.conversation.bgm);
        sounds.append(&mut session.conversation.sounds);
        audio.extend(
            session
                .conversation
                .audio
                .drain(..)
                .map(|signal| json!(signal)),
        );
        waits.append(&mut session.conversation.waits_ms);
        if result["phase"] == "area" && result["classic_area_change"].is_null() {
            audio.extend(result["audio"].as_array().into_iter().flatten().cloned());
            for (key, signals) in [("bgm", &mut bgm), ("sounds", &mut sounds)] {
                signals.extend(
                    result[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
            waits.extend(
                result["waits_ms"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64),
            );
            session.scene.visual_events.extend(
                result["visual_events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
            session.apply_runtime_state(runtime.into_area_state());
            session.resume_effect()?;
            if session.conversation.area_change.is_some() {
                let mut result = advance_area_inner(session, area_budget, native_depth + 1)?;
                prepend_classic_signals(&mut result, "bgm", &json!(bgm));
                prepend_classic_signals(&mut result, "sounds", &json!(sounds));
                prepend_classic_signals(&mut result, "audio", &Value::Array(audio));
                prepend_classic_signals(&mut result, "waits_ms", &json!(waits));
                return Ok(result);
            }
            continue;
        }
        let mut result =
            finish_area_action_inner(session, runtime, result, true, area_budget, native_depth + 1)?;
        prepend_classic_signals(&mut result, "bgm", &json!(bgm));
        prepend_classic_signals(&mut result, "sounds", &json!(sounds));
        prepend_classic_signals(&mut result, "audio", &Value::Array(audio));
        prepend_classic_signals(&mut result, "waits_ms", &json!(waits));
        return Ok(result);
    }
    bgm.append(&mut session.conversation.bgm);
    session.conversation.bgm = bgm;
    sounds.append(&mut session.conversation.sounds);
    session.conversation.sounds = sounds;
    waits.append(&mut session.conversation.waits_ms);
    if let Some(id) = session.conversation.battle() {
        if session.is_skin_system() { return Err("battle cannot start in a skin system area".into()); }
        let previous_music = session
            .conversation
            .bgm
            .last()
            .map_or(session.music.as_str(), String::as_str);
        let (battle, result) = scenario_runtime::Session::area_battle(
            &session.area_path,
            &session.title,
            id,
            &session.scene,
            previous_music,
            session.inn_state.clone(),
            session.status.clone(),
            session.conversation.selection(),
        )?;
        let bgm = std::mem::take(&mut session.conversation.bgm);
        let sounds = std::mem::take(&mut session.conversation.sounds);
        audio.extend(
            session
                .conversation
                .audio
                .drain(..)
                .map(|signal| json!(signal)),
        );
        let mut result =
            finish_area_action_inner(session, battle, result, false, area_budget, native_depth + 1)?;
        for (key, signals) in [
            ("bgm", json!(bgm)),
            ("sounds", json!(sounds)),
            ("audio", Value::Array(audio)),
            ("waits_ms", json!(waits)),
        ] {
            prepend_classic_signals(&mut result, key, &signals);
        }
        return Ok(result);
    }
    let mut return_members = None;
    if session.conversation.ends_scenario() {
        if session.is_skin_system() { return Err("scenario end cannot run in a skin system area".into()); }
        session.scene.companions.register_at_inn(
            &mut session.inn_state,
            session.area_path.parent().unwrap_or_else(|| std::path::Path::new(".")),
            session.scene.wsn_files.as_deref(),
            true,
        )?;
        let rows = session.inn_state.finish_party_return(&mut session.status, &session.scene.party_beasts)?;
        return_members = Some(rows);
        if let (Some(path), Some(identity)) =
            (&session.scene.wsn_files, &session.scene.wsn_identity)
        {
            wsn_variables::save_scenario(
                path,
                identity,
                session.conversation.completes_scenario(),
                session.scene.flags.as_ref().map_err(Clone::clone)?,
                session.scene.steps.as_ref().map_err(Clone::clone)?,
                &session.scene.wsn_variables,
                &mut session.inn_state,
            )?;
        }
    } else if !session.conversation.awaits_choice() && !session.conversation.game_over {
        scenario_runtime::commit_pending_vanish(&mut session.inn_state.party, &mut session.status)?;
    }
    let mut result = view(session)?;
    session.wait_area_budget = if matches!(
        result["phase"].as_str(),
        Some("wait" | "capture_stage" | "effect_booster_playback")
    ) || result.get("auto_advance_choice").is_some() {
        *area_budget
    } else {
        script_wait::SCENE_CHANGE_LIMIT
    };
    if session.scene.visual_playback {
        result["visual_events"] = json!(std::mem::take(&mut session.scene.visual_events));
    }
    session.conversation.audio.clear();
    prepend_classic_signals(&mut result, "audio", &Value::Array(audio));
    if !waits.is_empty() {
        result["waits_ms"] = json!(waits);
    }
    if session.conversation.game_over {
        session.terminal = true;
        if session
            .inn
            .as_ref()
            .is_some_and(inn::Inn::can_accept_defeat)
            && session.inn_state.party_wiped(&session.status)
        {
            session.wiped_inn = Some((|| {
                let mut wiped = session.inn_state.clone();
                if let (Some(path), Some(identity)) =
                    (&session.scene.wsn_files, &session.scene.wsn_identity)
                {
                    wsn_variables::save_scenario(
                        path,
                        identity,
                        false,
                        session.scene.flags.as_ref().map_err(Clone::clone)?,
                        session.scene.steps.as_ref().map_err(Clone::clone)?,
                        &session.scene.wsn_variables,
                        &mut wiped,
                    )?;
                }
                wiped.lose_party();
                Ok(wiped)
            })());
            result["can_accept_defeat"] = json!(true);
        }
    }
    if session.conversation.ends_scenario() {
        if session.conversation.completes_scenario() {
            session
                .inn_state
                .change_completion_stamp(&session.title, true);
        }
        if let Some(inn) = &session.inn {
            session.inn_state.record_adventure_return(&session.summary_path);
            inn.save(&session.inn_state)?;
            result["inn_saved"] = json!(true);
            if let Some(rows) = return_members { result["return_members"] = json!(rows); }
        }
    }
    if let Some(track) = session.conversation.bgm.last() {
        session.music.clone_from(track);
    }
    Ok(result)
}

fn finish_area_action(
    session: &mut AreaSession,
    battle: scenario_runtime::Session,
    result: Value,
    resume: bool,
) -> Result<Value, String> {
    let mut budget = script_wait::SCENE_CHANGE_LIMIT;
    finish_area_action_with_budget(session, battle, result, resume, &mut budget)
}

fn finish_area_action_with_budget(
    session: &mut AreaSession,
    battle: scenario_runtime::Session,
    result: Value,
    resume: bool,
    area_budget: &mut usize,
) -> Result<Value, String> {
    finish_area_action_inner(session, battle, result, resume, area_budget, 0)
}

fn finish_area_action_inner(
    session: &mut AreaSession,
    battle: scenario_runtime::Session,
    result: Value,
    resume: bool,
    area_budget: &mut usize,
    native_depth: usize,
) -> Result<Value, String> {
    check_area_bridge_depth(native_depth)?;
    let mut result = next_view(&session.title, result, &battle);
    write_area_framing(session, &mut result);
    prepend_classic_signals(
        &mut result,
        "visual_events",
        &json!(std::mem::take(&mut session.scene.visual_events)),
    );
    if result["finished"] == true {
        if session
            .inn
            .as_ref()
            .is_some_and(inn::Inn::can_accept_defeat)
        {
            session.wiped_inn = battle.wiped_inn_state();
            if session.wiped_inn.is_some() {
                result["can_accept_defeat"] = json!(true);
            }
        }
        let (mut inn_state, status, rows) = battle.into_finished_area_party(!matches!(
            result["phase"].as_str(),
            Some("battle_defeat" | "game_over")
        ))?;
        if !matches!(
            result["phase"].as_str(),
            Some("battle_defeat" | "game_over")
        ) {
            inn_state.party.write_view(&mut result);
            inn_state.party.write_inspector_conditions(&mut result, &status);
            if let Some(inn) = &session.inn {
                inn_state.record_adventure_return(&session.summary_path);
                inn.save(&inn_state)?;
                result["inn_saved"] = json!(true);
                result["return_members"] = json!(rows);
            }
        }
        session.inn_state = inn_state;
        session.status = status;
        session.battle = None;
        session.terminal = true;
        return Ok(result);
    }
    if result["phase"] != "area" {
        if result["phase"] == "message" && result["battle"].is_null() && wsn_grouped_table(session) {
            let state = battle.area_snapshot();
            result["scene_cards"] = json!(wsn_visible_cards_view(&state.scene, &state.inn_state.party)?);
            if state.scene.wsn_card_layout.has_menu_moves() {
                result["scene_frame_required"] = json!(true);
            }
        }
        session.wait_area_budget = if matches!(
            result["phase"].as_str(),
            Some("wait" | "capture_stage" | "effect_booster_playback")
        ) || result.get("auto_advance_choice").is_some() {
            *area_budget
        } else {
            script_wait::SCENE_CHANGE_LIMIT
        };
        if matches!(
            result["phase"].as_str(),
            Some("wait" | "capture_stage" | "effect_booster_playback")
        ) {
            if result["battle"].is_null() {
                result["scene_cards"] = json!(visible_cards_view(session)?);
            }
        }
        session.battle = Some(battle);
        result["can_save"] = json!(wsn_checkpoint::can_save(session));
        return Ok(result);
    }
    let mut state = battle.into_area_state();
    if state.inn_state.party.members.is_none() {
        state.status.clear();
    }
    let area_change = result["classic_area_change"].as_i64().map(|id| id as i32);
    let mut updated = session.clone();
    let effect_pending = updated.conversation.pending_effect().is_some();
    if !effect_pending || area_change.is_some() {
        updated.conversation.finish_battle();
    }
    // Ordinary battle return keeps the area's selection. A destination or a
    // suspended effect receives the runtime selection instead.
    if area_change.is_none() && !effect_pending {
        state.selected = updated.conversation.selection();
    }
    state.selected = state.scene.valid_selection(state.selected, &state.status);
    updated.apply_runtime_state(state);
    updated.conversation.area_change = area_change;
    if effect_pending && area_change.is_none() {
        updated.resume_effect()?;
    }
    // Keep the previous session and its pending input until area entry succeeds.
    let mut next = advance_area_inner(&mut updated, area_budget, native_depth + 1)?;
    *session = updated;
    for key in [
        "battle_actions",
        "battle_escape",
        "battle_result",
        "item_used",
        "skill_used",
    ] {
        if let Some(value) = result.get(key) {
            next[key] = value.clone();
        }
    }
    if resume || area_change.is_some() || session.scene.wsn_files.is_some() {
        let offset = result["sounds"].as_array().map_or(0, Vec::len);
        if let Some(embedded) = next["embedded_sounds"].as_array_mut() {
            for sound in embedded {
                if let Some(index) = sound["before_sound_index"].as_u64() {
                    sound["before_sound_index"] = json!(index.saturating_add(offset as u64));
                }
            }
        }
        for key in ["bgm", "sounds", "audio", "embedded_sounds"] {
            prepend_classic_signals(&mut next, key, &result[key]);
        }
    }
    prepend_classic_signals(&mut next, "waits_ms", &result["waits_ms"]);
    prepend_classic_signals(&mut next, "visual_events", &result["visual_events"]);
    Ok(next)
}

fn prepend_classic_signals(result: &mut Value, key: &str, signals: &Value) {
    if let Some(signals) = signals.as_array().filter(|signals| !signals.is_empty()) {
        let mut combined = signals.clone();
        if let Some(more) = result[key].as_array() {
            combined.extend(more.iter().cloned());
        }
        result[key] = json!(combined);
    }
}

fn area_skill_action(
    session: &mut AreaSession,
    slot: usize,
    index: usize,
    action: PocketAction,
    camp_transfer: bool,
) -> Result<Value, String> {
    if session.battle.is_some() || session.terminal {
        return Err("not in area".into());
    }
    let mut result = view(session)?;
    if result["phase"] != "area" || result["finished"] == true {
        return Err("not in area".into());
    }
    session.scene.party_environment.check_pocket_action(action)?;
    let status = session
        .status
        .get_mut(slot)
        .filter(|status| !status.vanished)
        .ok_or("unknown party member")?;
    let healed =
        status.apply_skill_action(&mut session.inn_state.party, slot, index, action, true, camp_transfer)?;
    session
        .inn_state
        .party
        .write_classic_view(&mut result, &session.status);
    session.inn_state.party.write_card_statuses(
        &mut result, &session.status, session.scene.party_visible,
    );
    if !session.scene.party_visible {
        event::Party::hide_inspector_profiles(&mut result);
    }
    let member = &session.inn_state.party.members.as_ref().unwrap()[slot];
    result["skill_members"][slot] =
        scenario_runtime::skill_status_view(&session.status[slot], Some(member), None);
    result["bgm"] = json!([]);
    result["sounds"] = json!([]);
    if let Some(healed) = healed {
        session.inn_state.party.finish_skill_moves();
        result["skill_used"] =
            json!({"member_slot": slot, "skill_index": index, "hp_recovered": healed});
    } else {
        result["skill_moves_open"] = json!(true);
    }
    Ok(result)
}

fn area_card_action(
    session: &mut AreaSession,
    slot: usize,
    index: usize,
    action: PocketAction,
    item: bool,
    target: Option<scenario_runtime::Selected>,
    menu_target: Option<usize>,
    spend_noeffect: bool,
) -> Result<Value, String> {
    if session.battle.is_some()
        || session.terminal
        || session.conversation.awaits_choice()
        || session.conversation.ends_scenario()
    {
        return Err("not in area".into());
    }
    let mut inn = session.inn_state.clone();
    if action == PocketAction::Use {
        inn.party.finish_skill_moves();
    }
    let mut zone = scenario_runtime::Session::area_card_session(
        &session.area_path,
        &session.title,
        &session.scene,
        &session.music,
        inn,
        session.status.clone(),
    )?;
    let result = if item {
        zone.item_action(slot, index, action, target, menu_target, spend_noeffect)?
    } else {
        zone.skill_action(slot, index, action, target, menu_target, spend_noeffect, false)?
    };
    finish_area_action(session, zone, result, true)
}

fn wsn_grouped_table(session: &AreaSession) -> bool {
    session.scene.wsn_files.is_some()
        && (session.scene.wsn_card_layout.has_menu_moves()
            || session.cards.as_ref().is_ok_and(|cards| cards.iter().any(|card| !card.group.is_empty())))
}

fn wsn_visible_cards_view(scene: &event::Scene, party: &event::Party) -> Result<Vec<Value>, String> {
    let flags = scene.flags.as_ref().map_err(Clone::clone)?;
    Ok(scene.wsn_card_layout.menu_view(
        |flag| flags.get(flag).is_none_or(|f| f.value),
        scene.compatibility.card_layer(None),
        party,
        |name| scene.expand_wsn_text(name),
    ))
}

fn visible_cards_view(session: &AreaSession) -> Result<Vec<Value>, String> {
    if session.scene.wsn_files.is_some() {
        session.cards.as_ref().map_err(Clone::clone)?;
        return wsn_visible_cards_view(&session.scene, &session.inn_state.party);
    }
    Ok(visible_cards(session)?
            .into_iter()
            .map(|(id, card)| {
                let label = if card.expand_variables {
                    session.scene.expand_wsn_text(&card.name).into()
                } else {
                    std::borrow::Cow::Borrowed(card.name.as_str())
                };
                let mut view = json!({"id":id,"label":label,"description":card.description,"image_path":card.image_path});
                view["layer"] = json!(session.scene.compatibility.card_layer(card.layer));
                if !card.image.is_empty() {
                    view["image"] = json!(card.image);
                }
                if !card.image_layers.is_empty() {
                    view["image_layers"] = json!(event::talk_portraits::expand_pc_layers(&card.image_layers, &session.inn_state.party));
                }
                if let Some(placement) = card.placement {
                    view["x"] = json!(placement.x);
                    view["y"] = json!(placement.y);
                    view["scale"] = json!(if placement.scale > 0 { placement.scale.min(1000) } else { 100 });
                }
                view
            })
            .collect())
}

fn clear_effect_booster_after_playback(mut view: Value) -> Value {
    if view["phase"] != "effect_booster_playback" {
        view["effect_booster_clear_overlay"] = true.into();
    }
    view
}

fn area_view(session: &AreaSession) -> Result<Value, String> {
    let title = &session.title;
    let conversation = &session.conversation;
    if let Some(plan) = conversation.pending_capture() {
        let mut view = plan.view();
        view["title"] = json!(title);
        view["bgm"] = json!(conversation.bgm);
        view["scene_cards"] = if conversation.initial_background_pending() { json!([]) } else { json!(visible_cards_view(session)?) };
        return Ok(view);
    }
    if let Some(wait) = conversation.pending_wait() {
        let mut view = wait.view();
        view["title"] = json!(title);
        view["bgm"] = json!(conversation.bgm);
        view["scene_cards"] = json!(visible_cards_view(session)?);
        return Ok(view);
    }
    if conversation.game_over {
        return Ok(json!({
            "title": title, "phase": "game_over", "finished": true,
            "message": "パーティーは全滅しました。", "bgm": conversation.bgm,
        }));
    }
    let member_name = |slot: u8| {
        session
            .inn_state
            .party
            .members
            .as_ref()?
            .get(usize::from(slot))?
            .name
            .as_deref()
    };
    if let Some(learning) = conversation.skill_learning() {
        let mut result = learning.view(&session.status, |slot| member_name(slot as u8));
        result["title"] = json!(title);
        result["bgm"] = json!(conversation.bgm);
        return Ok(result);
    }
    if let Some(candidates) = conversation.member_selection() {
        let mut choices: Vec<_> = candidates
            .iter()
            .map(|&slot| {
                let label = member_name(slot)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("冒険者 {}", slot + 1));
                json!({"id":slot,"label":label})
            })
            .collect();
        choices.push(json!({"id":session.status.len(),"label":"キャンセル"}));
        return Ok(
            json!({"title":title,"phase":"member_selection","finished":false,
            "message":"冒険者を選んでください。","bgm":conversation.bgm,"choices":choices}),
        );
    }
    let Some((message, portrait)) = conversation.message() else {
        if conversation.ends_scenario() {
            return Ok(json!({"title":title,"finished":true,"bgm":conversation.bgm}));
        }
        let cards = visible_cards_view(session)?;
        let has_skill = session
            .inn_state
            .party
            .members
            .as_ref()
            .is_some_and(|members| {
                members.iter().any(|member| !member.skills.is_empty())
                    || session
                        .inn_state
                        .party
                        .backpack
                        .iter()
                        .any(|card| matches!(card, event::BackpackCard::NextSkill(_)))
            });
        return Ok(
            json!({"title":title,"finished":cards.is_empty() && !has_skill,"phase":"area","cards":cards,"bgm":conversation.bgm}),
        );
    };
    let replies = conversation.choices(&session.scene, (&session.inn_state, &session.status))?;
    let speaker = conversation.speaker_slot();
    let selected_name = conversation
        .selected_slot()
        .filter(|&slot| {
            session
                .status
                .get(usize::from(slot))
                .is_some_and(|member| !member.vanished)
        })
        .and_then(member_name)
        .or_else(|| {
            session
                .scene
                .companions
                .name(conversation.selected_companion()?)
        });
    let wsn_path = session.scene.wsn_files.as_deref();
    let first_talker = conversation.message_first_talker();
    let speaker_card = wsn_path.is_some()
        && (portrait.ends_with("??Card") || matches!(first_talker, Some(event::talk_portraits::Source::Card)));
    let speaker_name = if speaker_card {
        session.scene.wsn_selected_card.as_ref().map(|card| card.name.as_str())
    } else if let Some(event::talk_portraits::Source::Character(scenario_runtime::Selected::Companion(id))) = first_talker {
        session.scene.companions.name(id)
    } else {
        speaker.and_then(member_name)
    };
    let wsn = wsn_path.is_some();
    let old_palette = session.scene.compatibility.old_dialogue_palette && !wsn;
    let random = std::cell::OnceCell::new();
    let unselected = std::cell::OnceCell::new();
    let selected_slot = conversation.selected_slot();
    let roster = session.inn_state.party.members.as_deref();
    let random_name = |excluded| {
        [false, true]
            .into_iter()
            .find_map(|all| {
                let mut candidates = event::classic_member_candidates(&session.status, roster, all);
                candidates.retain(|slot| Some(*slot) != excluded);
                scenario_runtime::random_slot(&candidates)
            })
            .and_then(member_name)
    };
    let party_name = session.inn_state.party.display_name(member_name(0));
    let name = |key| match key {
        'm' => Some(selected_name.unwrap_or_default()),
        'i' => speaker_name,
        'y' => Some(session.inn_state.name.as_deref().unwrap_or("宿")),
        't' => party_name.as_deref(),
        'c' => session
            .scene
            .wsn_selected_card
            .as_ref()
            .map(|card| card.name.as_str()),
        'r' => *random.get_or_init(|| random_name(None)),
        'u' => *unselected.get_or_init(|| random_name(selected_slot)),
        _ => None,
    };
    let glyph = |key| dialogue_glyphs::resolve(&session.directory, wsn_path, key);
    let lookup = |mark, key: &str| {
        session.scene.dialogue_variable(mark, key).or_else(|| {
            if !wsn || mark != '$' {
                return None;
            }
            scenario_runtime::virtual_dialogue_step(key, selected_slot, |index| {
                u8::try_from(index).ok().and_then(member_name)
            })
        })
    };
    let spans = dialogue_text::render(
        message,
        dialogue_text::Options {
            choice: false,
            old_palette,
            wsn,
        },
        name,
        lookup,
        glyph,
    );
    let choices: Vec<_> = replies
        .entries
        .into_iter()
        .map(|(id, label, _)| {
            let label = dialogue_text::plain(&dialogue_text::render(
                &label,
                dialogue_text::Options {
                    choice: true,
                    old_palette,
                    wsn,
                },
                name,
                lookup,
                |_| None,
            ));
            json!({"id": id, "label": label})
        })
        .collect();
    let steps = session.scene.steps.as_ref().ok();
    let message = if wsn_path.is_some() && message.contains(['%', '$', '@']) {
        std::borrow::Cow::Owned(session.scene.expand_wsn_text(message))
    } else {
        scenario::expand_classic_steps(message, steps)
    };
    let selected_name = selected_name.unwrap_or_default();
    let mut result = json!({"title":title,"phase":"message","finished":false,
        "message":expand_selected_member(&message, selected_name),
        "spans":spans,
        "bgm":conversation.bgm,"portrait":portrait,"choices":choices});
    if let Some(choice) = replies.auto_advance {
        result["auto_advance_choice"] = json!(choice);
    }
    // A grouped WSN table can intentionally illustrate the dialogue itself
    // (e.g. animals represented by moving menu cards). Keep it display-only.
    if wsn_grouped_table(session) {
        result["scene_cards"] = json!(visible_cards_view(session)?);
    }
    if wsn_path.is_some() {
        result["selection_columns"] = json!(conversation.selection_columns());
        conversation.message_layout().add_to(&mut result);
    }
    let layers = conversation.message_layer_view(&session.scene, &session.inn_state.party)?;
    if !layers.is_empty() {
        result["portrait_layers"] = json!(layers);
    } else if wsn && portrait.ends_with("??Card") {
        result["portrait"] = json!("");
        if let Some(art) = session
            .scene
            .wsn_selected_card
            .as_ref()
            .and_then(|card| card.area_portrait(&session.scene, &session.inn_state.party))
        {
            event::talk_portraits::add_dynamic_art(&mut result, portrait,
                event::talk_portraits::Source::Card, art)?;
        }
    } else if let (Some(files), Some(event::talk_portraits::Source::Character(scenario_runtime::Selected::Companion(id)))) = (wsn_path, first_talker) {
        let art = event::talk_portraits::cast_art(files, id)?;
        event::talk_portraits::add_dynamic_art(&mut result, "??Selected",
            event::talk_portraits::Source::Character(scenario_runtime::Selected::Companion(id)), art)?;
        result["speaker_companion_id"] = json!(id);
    } else if let Some(path) = wsn_path.filter(|_| !portrait.is_empty()) {
        let (image, variants) = wsn::portrait_variants(path, portrait, path.scaled_images()?)?;
        if !image.is_empty() || !variants.is_empty() {
            if !variants.is_empty() {
                let spec = event::talk_portraits::Spec { path: portrait.to_owned(), position: wsn_art::Position::Default };
                result["portrait_layers"] = json!([spec.view_variants(event::talk_portraits::Source::Static, image, None, 1, variants)]);
            } else {
                result["portrait_image"] = json!(image);
            }
        }
    }
    if let Some(speaker) = speaker {
        result["speaker_slot"] = json!(speaker);
        if wsn && result["portrait_layers"].is_null() && result["portrait_image"].is_null() {
            let art = event::talk_portraits::party_art(&session.inn_state.party, speaker);
            event::talk_portraits::add_dynamic_art(&mut result, "??Selected",
                event::talk_portraits::Source::Character(scenario_runtime::Selected::Party(speaker)), art)?;
        }
    }
    if speaker_card {
        result["speaker_card_name"] = json!(speaker_name);
    }
    Ok(result)
}

fn expand_selected_member<'a>(text: &'a str, name: &str) -> std::borrow::Cow<'a, str> {
    let mut expanded = String::new();
    let mut start = 0;
    for (index, _) in text.match_indices('#') {
        if matches!(text.as_bytes().get(index + 1), Some(b'm' | b'M')) {
            expanded.push_str(&text[start..index]);
            expanded.push_str(name);
            start = index + 2;
        }
    }
    if start == 0 {
        return std::borrow::Cow::Borrowed(text);
    }
    expanded.push_str(&text[start..]);
    std::borrow::Cow::Owned(expanded)
}
fn next_view(title: &str, mut result: Value, session: &scenario_runtime::Session) -> Value {
    result["title"] = json!(title);
    result["party_name"] = json!(session.dialogue_party_name());
    session.write_party_card_statuses(&mut result);
    // Recompute from the current area on resume, including checkpoints created
    // before framing metadata was added.
    result["scene_frame_required"] = json!(session.scene_frame_required());
    let authored = result
        .as_object_mut()
        .and_then(|fields| fields.remove("_dialogue_source"));
    if let Some(text) = result["message"]
        .as_str()
        .filter(|_| result["phase"] == "message")
    {
        let speaker_name = result["speaker_card_name"].as_str().or_else(|| result["speaker_slot"]
            .as_u64()
            .and_then(|slot| session.member_name(slot as usize)))
            .or_else(|| {
                result["speaker_enemy_id"]
                    .as_u64()
                    .and_then(|id| session.enemy_name(id as usize))
            })
            .or_else(|| {
                result["speaker_companion_id"]
                    .as_u64()
                    .and_then(|id| session.companion_name(id as u32))
            });
        let selected = session
            .selected_name()
            .or_else(|| session.uses_classic_rules().then_some(""));
        let wsn = session.dialogue_uses_wsn();
        let old_palette = session.dialogue_old_palette() && !wsn;
        let random = std::cell::OnceCell::new();
        let unselected = std::cell::OnceCell::new();
        let party_name = session.dialogue_party_name();
        let named = |key| match key {
            'm' => selected,
            'i' => speaker_name,
            'y' => Some(session.inn_name().unwrap_or("宿")),
            't' => party_name.as_deref(),
            'c' => session.selected_card_name(),
            'r' => *random.get_or_init(|| session.dialogue_random_name(false)),
            'u' => *unselected.get_or_init(|| session.dialogue_random_name(true)),
            _ => None,
        };
        let lookup = |mark, key: &str| session.dialogue_variable(mark, key);
        let glyph = |key| {
            dialogue_glyphs::resolve(
                session.dialogue_directory(),
                session.dialogue_wsn_files(),
                key,
            )
        };
        let spans = dialogue_text::render(
            authored.as_ref().and_then(Value::as_str).unwrap_or(text),
            dialogue_text::Options {
                choice: false,
                old_palette,
                wsn,
            },
            named,
            lookup,
            glyph,
        );
        let labels: Vec<_> = result["choices"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|choice| {
                choice["label"].as_str().map(|label| {
                    dialogue_text::plain(&dialogue_text::render(
                        label,
                        dialogue_text::Options {
                            choice: true,
                            old_palette,
                            wsn,
                        },
                        named,
                        lookup,
                        |_| None,
                    ))
                })
            })
            .collect();
        if session.uses_classic_rules() {
            result["message"] = json!(expand_selected_member(text, selected.unwrap_or_default()));
        }
        result["spans"] = json!(spans);
        if let Some(choices) = result["choices"].as_array_mut() {
            for (choice, label) in choices.iter_mut().zip(labels) {
                if let Some(label) = label {
                    choice["label"] = json!(label);
                }
            }
        }
    }
    result
}

thread_local! {
    static PROGRESS_EVENTS: std::cell::RefCell<Option<Vec<Value>>> = const { std::cell::RefCell::new(None) };
    // Request-scoped opt in; this is presentation only and never part of a checkpoint.
    static NUMERIC_DISPLAY: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    // Explicitly experimental, request-scoped. Legacy clients never enable it.
    static REBOOT_AUTO_SELECTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn reboot_auto_selection() -> bool {
    REBOOT_AUTO_SELECTION.get()
}

pub(crate) fn numeric_display() -> bool {
    NUMERIC_DISPLAY.get() != 0
}

pub(crate) fn numeric_debug() -> bool {
    NUMERIC_DISPLAY.get() == 2
}

fn clear_numeric_view(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("numeric_details");
            map.remove("debug_details");
            if let Some(status) = map.get_mut("card_status").and_then(Value::as_object_mut) {
                status.remove("hp");
                status.remove("max_hp");
            }
            for child in map.values_mut() { clear_numeric_view(child); }
        }
        Value::Array(items) if items.first().is_some_and(|item| item.is_object() || item.is_array() || item.is_null()) => {
            items.retain(|item| item["kind"] != "life_change");
            for child in items { clear_numeric_view(child); }
        }
        _ => {}
    }
}

pub(crate) fn record_area_entered(id: i64) {
    crate::debug_cases::coverage_hit(json!(["area",id]));
    PROGRESS_EVENTS.with_borrow_mut(|events| {
        if let Some(events) = events {
            events.push(json!({"kind":"area_entered", "area_id":id}));
        }
    });
}

fn adventuring_inn(session: Option<&Session>, path: &Path) -> bool {
    match session {
        Some(Session::Area(active)) if !active.terminal && !active.conversation.ends_scenario() => {
            active
                .inn
                .as_ref()
                .is_some_and(|inn| inn.matches_path(path))
        }
        Some(Session::Next { session, .. }) => session.uses_active_inn(path),
        _ => false,
    }
}

fn open_system_area(req: &Value, area: i32, files: wsn::Files, state: inn::InnState, inn: inn::Inn) -> Result<AreaSession, String> {
    let definition = state.skin_definition()?.ok_or("missing skin definition")?;
    let location = files.path().to_owned();
    let summary = scenario::Summary { title: definition.name.clone(), description: String::new(), author: definition.author.clone(), level_range: None,
        skin_type: None, skin_name: None, required_coupons: Vec::new(), required_coupon_count: 0, has_image: false, start_area: area,
        format: Format::Wsn, next_variables: Ok(Default::default()), flags: Ok(Default::default()), steps: Ok(Default::default()) };
    open_event(&location, summary, Some(files), state, Some(inn),
                req["visual_playback"] == true, req["yield_waits"] == true, req["capture_stage"] == true, req["effect_booster_playback"] == true, req["effect_booster_blend_capture"] == true, false, req["effect_booster_screen_overlay"] == true)
}

fn handle(
    req: Value,
    session: &mut Option<Session>,
    archive_audio: &mut material::ArchiveAudioCache,
) -> Result<Value, String> {
    let mut result = dispatch(req, session, archive_audio, None)?;
    let Some(Session::Area(active)) = session else { return Ok(result) };
    let Some(request) = active.pending_start.as_ref() else { return Ok(result) };
    if result["skin_system"] != true { return Ok(result); }
    if result["skin_command"]["command"] == "StartScenario" {
        let request = request.clone();
        active.store_skin_variables()?;
        let departure = (active.inn.clone(), active.inn_state.clone());
        *session = None;
        dialogue_glyphs::reset_scenario_index();
        return dispatch(request, session, archive_audio, Some(departure));
    }
    if !result["skin_command"].is_null() || result["finished"] == true
        || matches!(result["phase"].as_str(), Some("game_over" | "battle_defeat"))
        || result["phase"] == "area" && result["cards"].as_array().is_none_or(Vec::is_empty)
            && result["skin_background"] != true {
        *session = None;
        return Err("skin departure did not start the scenario".into());
    }
    result.as_object_mut().unwrap().remove("skin_system");
    result["skin_departure"] = json!(true);
    result["can_save"] = json!(false);
    Ok(result)
}

fn dispatch(
    mut req: Value,
    session: &mut Option<Session>,
    archive_audio: &mut material::ArchiveAudioCache,
    departure: Option<(Option<inn::Inn>, inn::InnState)>,
) -> Result<Value, String> {
    if req["version"].as_u64() != Some(protocol::VERSION) {
        return Err("unsupported protocol version".into());
    }
    if req["command"].as_str() == Some("hello") {
        return protocol::hello(&req);
    }
    // Trace reads/toggles are independent of the interpreter and skin/material
    // resolution, including when the last adventure has already ended.
    if req["command"].as_str() == Some("debug_trace_set") {
        return debug_trace::set(&req, session.is_some());
    }
    if req["command"].as_str() == Some("debug_trace_location") {
        return debug_trace::location(&req);
    }
    if req["command"].as_str() == Some("debug_trace_read") {
        return debug_trace::read(&req);
    }
    if req["command"].as_str() == Some("inn_preflight") {
        return inn::preflight(&req);
    }
    if let Some(command) = req["command"].as_str() {
        if matches!(session.as_ref(), Some(Session::Area(active)) if active.is_skin_system())
            && matches!(command, "start" | "resume" | "suspend" | "save_adventure" | "skin_system_open" | "accept_defeat") {
            return Err("close the skin system area first".into());
        }
        if matches!(command, "start" | "preview" | "resume" | "skin_system_open") {
            dialogue_glyphs::reset_scenario_index();
        }
        if inn::edit::is_session_command(command) {
            return inn::edit::manage(command, &req, |path| {
                adventuring_inn(session.as_ref(), path)
            });
        }
        if departure.is_none() && req.get("edit_id").is_some() {
            req["inn_path"] = json!(inn::edit::route(if matches!(command, "list" | "scenario_scan_begin" | "scenario_card_definitions" | "scenario_search_terms") { "inn_get" } else { command }, &req)?);
        }
    }
    // Only active adventure requests inherit that adventure's root. An
    // unrelated query or a new adventure starts from a cleared context.
    let uses_active_skin = matches!(req["command"].as_str(), Some(
        "scenario_material" | "effect_booster_image" | "numeric_snapshot" | "inspect_member" |
        "set_battle_action" | "start_battle_round" | "escape_battle" | "equip_skill" | "unequip_skill" |
        "use_skill" | "equip_item" | "unequip_item" | "use_item" | "open_camp" | "close_camp" |
        "adventure_inventory" | "adventure_rename_party" | "finish_skill_moves" | "ack_effect_booster_frame" | "ack_capture" |
        "ack_wait" | "choose" | "click" | "save_adventure" | "suspend" | "accept_defeat" | "skin_background" | "skin_system_close"));
    let (active_skin, expected_revision) = if uses_active_skin {
        match session.as_ref() {
            Some(Session::Area(active)) => (active.inn_state.skin.as_ref(), active.inn_state.skin_revision.as_deref()),
            Some(Session::Next{session,..}) => (session.selected_skin(), session.skin_revision()),
            None => (None, None),
        }
    } else { (None, None) };
    let _skin_scope = material::SkinMaterialScope::enter(active_skin)?;
    if uses_active_skin && expected_revision != material::skin_definition_revision().as_deref() {
        return Err("skin definition changed during the adventure".into());
    }
    match req["command"].as_str() {
        Some("skin_list") => skin::list(),
        Some(command @ ("inspect_skin_import" | "import_skin")) => scenario_import::handle_skin(command, &req),
        Some("skin_system_open") => {
            let path = Path::new(req["inn_path"].as_str().ok_or("missing inn_path")?);
            if adventuring_inn(session.as_ref(), path) { return Err("cannot open skin system during an adventure".into()); }
            let (inn, mut state) = inn::Inn::open(path, None)?;
            if !inn.exists() || inn.checkpoint().is_some() { return Err("skin system requires an existing inn without an interrupted adventure".into()); }
            let selection = state.skin.as_ref().ok_or("skin system requires an explicitly selected skin")?;
            let area = req["area_id"].as_i64().and_then(|id|i32::try_from(id).ok()).unwrap_or(1);
            let files = wsn::Files::open_skin(selection)?;
            let _skin = material::SkinMaterialScope::enter(Some(selection))?;
            state.pin_skin_revision()?;
            let mut opened = open_system_area(&req, area, files, state, inn)?;
            let mut result = advance_area(&mut opened)?;
            result["skin_system"] = json!(true);
            *session = Some(Session::Area(opened));
            Ok(result)
        }
        Some("skin_background") => {
            let Some(Session::Area(active)) = session else { return Err("no active skin system area".into()); };
            if !active.is_skin_system() || active.terminal || active.conversation.skin_command.is_some()
                || view(active)?["phase"] != "area" {
                return Err("not in an idle skin area".into());
            }
            let mut updated = active.clone();
            let files = updated.scene.wsn_files.as_ref().unwrap();
            let party = updated.inn_state.party.members.as_ref().is_some_and(|m| !m.is_empty());
            updated.conversation = wsn::skin_background(files, updated.scene.area_id, party)?;
            updated.conversation.start(&mut updated.inn_state, &mut updated.status, &updated.directory, &mut updated.scene)?;
            let result = advance_area(&mut updated)?;
            *active = updated;
            Ok(result)
        }
        Some("skin_system_cancel") => {
            if !matches!(session.as_ref(), Some(Session::Area(active)) if active.is_skin_system()) { return Err("no active skin system area".into()); }
            *session = None;
            Ok(json!({"phase":"skin_system_cancelled","finished":true}))
        }
        Some("skin_system_close") => {
            let Some(Session::Area(active)) = session.as_mut() else { return Err("no active skin system area".into()); };
            let result = active.close_skin_system()?;
            *session = None;
            Ok(result)
        }
        Some("scenario_scan_begin") => {
            let inn = req.get("inn_path").map(|v| {
                let path = v.as_str().filter(|s| !s.is_empty()).ok_or("invalid inn_path")?;
                let (inn, state) = inn::Inn::open(Path::new(path), None)?;
                if !inn.exists() { return Err("inn does not exist".to_owned()); }
                Ok(state)
            }).transpose()?;
            scenario_catalog::begin(&req, inn.as_ref())
        },
        Some("scenario_scan_poll") => scenario_catalog::poll(&req),
        Some("scenario_scan_cancel") => scenario_catalog::cancel(&req),
        Some("list") => {
            let directory = req.get("directory").map(|v| v.as_str().map(Path::new)
                .ok_or("invalid directory")).transpose()?;
            let additional: Vec<PathBuf> = req.get("additional_paths").map(|v| serde_json::from_value(v.clone()))
                .transpose().map_err(|_| "additional_paths must be an array of paths")?.unwrap_or_default();
            if directory.is_none() && req.get("additional_paths").is_none() {
                return Err("missing directory".into());
            }
            let inn = req.get("inn_path").map(|v| {
                let path = v.as_str().filter(|s| !s.is_empty()).ok_or("invalid inn_path")?;
                let (inn, state) = inn::Inn::open(Path::new(path), None)?;
                if !inn.exists() { return Err("inn does not exist".to_owned()); }
                Ok(state)
            }).transpose()?;
            let mut result = scan(directory, additional, inn.as_ref())?;
            scenario_catalog::annotate_list_access(&req,inn.as_ref(),&mut result)?;
            Ok(result)
        },
        Some("export_py_inn") => inn::migration::export::handle(&req),
        Some("inspect_next_transfer_inn") => {
            inn::migration::export::next_transfer::handle(&req, true)
        }
        Some("export_next_transfer_inn") => {
            inn::migration::export::next_transfer::handle(&req, false)
        }
        Some(command @ ("inspect_inn_import" | "import_inn")) => {
            inn::migration::handle(command, &req)
        }
        Some(command @ ("inspect_scenario_import" | "import_scenario" | "import_scenario_archive")) => {
            scenario_import::handle(command, &req)
        }
        Some("scenario_material") => {
            let path = req["path"].as_str().ok_or("missing material path")?;
            let kind = match req["kind"].as_str() {
                None | Some("image") => material::MaterialKind::Image,
                Some("music") => material::MaterialKind::Music,
                Some("sound") => material::MaterialKind::Sound,
                _ => return Err("unsupported material kind".into()),
            };
            let (summary, files) = match session.as_ref().ok_or("no active adventure")? {
                Session::Next { session, .. } => (session.summary_path(), None),
                Session::Area(session) => (session.summary_path.as_path(), session.scene.wsn_files.as_deref()),
            };
            let limit = if kind == material::MaterialKind::Image {
                scenario::MAX_IMAGE_BYTES
            } else {
                8 * 1024 * 1024
            };
            if kind == material::MaterialKind::Image {
                let data = material::read_scenario_data(summary, files, path, kind, limit)?;
                Ok(json!({"image": data.map(|data| data.bytes).unwrap_or_default()}))
            } else {
                let data = material::resolve_scenario_audio(summary, files, path, kind, limit, archive_audio)?;
                let mut result = json!({"data_base64": "", "extension": ""});
                if let Some(data) = data {
                    result["extension"] = json!(data.extension);
                    if let Some(path) = data.file_path {
                        result["file_path"] = json!(path);
                    } else {
                        result["data_base64"] = json!(material::encode_base64(&data.bytes));
                    }
                }
                Ok(result)
            }
        }

        Some("effect_booster_image") => {
            let path = req["path"]
                .as_str()
                .ok_or("missing EffectBooster resource path")?;
            let mask = req["mask"].as_bool().unwrap_or(false);
            let (summary, files, captures) = match session.as_ref().ok_or("no active adventure")? {
                Session::Next { session, .. } => (session.summary_path(), None, session.captures()),
                Session::Area(session) => (
                    session.summary_path.as_path(),
                    session.scene.wsn_files.as_deref(),
                    session
                        .battle
                        .as_ref()
                        .map_or(&session.scene.captures, |active| active.captures()),
                ),
            };
            let (width, height, png) =
                effect_booster::render(summary, files, path, mask, captures)?;
            Ok(json!({"width": width, "height": height, "png": png}))
        }
        Some("numeric_snapshot") => {
            match session.as_ref().ok_or("no active session")? {
                Session::Next { session, .. } => session.numeric_snapshot(),
                Session::Area(session) => {
                    if let Some(battle) = &session.battle {
                        return battle.numeric_snapshot();
                    }
                    if session.terminal || session.conversation.ends_scenario() {
                        return Err("no active adventure".into());
                    }
                    let mut view = json!({});
                    if session.scene.party_visible {
                        session.inn_state.party.write_classic_view(&mut view, &session.status);
                        session.inn_state.party.write_card_statuses(&mut view, &session.status, true);
                    }
                    Ok(json!({"members": view.get("members").cloned().unwrap_or_else(|| json!([]))}))
                }
            }
        }
        Some("inspect_member") => {
            let slot = req["member_slot"]
                .as_u64()
                .and_then(|slot| usize::try_from(slot).ok())
                .ok_or("missing or invalid member_slot")?;
            match session.as_ref().ok_or("no active session")? {
                Session::Next { session, .. } => session.inspect_member(slot),
                Session::Area(session) => {
                    if let Some(battle) = &session.battle {
                        return battle.inspect_member(slot);
                    }
                    if session.terminal || !session.scene.party_visible {
                        return Err("adventurer is not visible".into());
                    }
                    let status = session
                        .status
                        .get(slot)
                        .filter(|status| !status.vanished)
                        .ok_or("adventurer is not visible")?;
                    let member = session
                        .inn_state
                        .party
                        .members
                        .as_ref()
                        .and_then(|members| members.get(slot))
                        .ok_or("unknown party member")?;
                    Ok(inn::inspect_member_view(member, Some(status)))
                }
            }
        }
        Some("scenario_documents" | "scenario_document") => {
            let path = Path::new(req["path"].as_str().ok_or("missing path")?);
            scenario_catalog::validate_version(path, &req)?;
            scenario_archive::documents(path, &req, req["command"] == "scenario_document")
        }
        Some("scenario_card_definitions") => {
            let path = Path::new(req["path"].as_str().ok_or("missing path")?);
            scenario_catalog::validate_version(path, &req)?;
            let inn = req.get("inn_path").map(|value| {
                let path = value.as_str().ok_or("invalid inn_path")?;
                let (inn, state) = inn::Inn::open(Path::new(path), None)?;
                if !inn.exists() { return Err("inn does not exist".to_owned()); }
                Ok(state)
            }).transpose()?;
            let unlocked = scenario_catalog::validate_index_access(path, &req, inn.as_ref())?;
            let definition = req.get("definition_id").map(|value| value.as_str().ok_or("invalid definition_id")).transpose()?;
            let parse = || {
                let archive = scenario_archive::request(path, &req)?;
                scenario_runtime::search::definitions(archive.as_ref().map_or(path, |work| work.path()), definition)
            };
            let mut value = if definition.is_some() { parse()? } else {
                scenario_catalog::informant_cached(path, &req, "definitions", parse)?
            };
            scenario_runtime::search::compare_members(&mut value, inn.as_ref().and_then(|state| state.party.members.as_deref()));
            if let Some(state) = &inn { scenario_runtime::search::mark_owned(&mut value, path, state); }
            if let Some(unlocked) = unlocked { value["content_unlocked"] = json!(unlocked); }
            Ok(value)
        }
        Some("scenario_search_terms") => {
            let path = Path::new(req["path"].as_str().ok_or("missing path")?);
            scenario_catalog::validate_version(path, &req)?;
            let unlocked = if req.get("scenario_version").is_some() || req.get("content_access").is_some() {
                let inn = req.get("inn_path").map(|value| {
                    let path = value.as_str().ok_or("invalid inn_path")?;
                    let (inn,state) = inn::Inn::open(Path::new(path),None)?;
                    if !inn.exists() { return Err("inn does not exist".to_owned()); }
                    Ok(state)
                }).transpose()?;
                scenario_catalog::validate_index_access(path, &req, inn.as_ref())?
            } else { None };
            let mut value = scenario_catalog::informant_cached(path, &req, "terms", || {
                let archive = scenario_archive::request(path, &req)?;
                scenario_runtime::search::terms(archive.as_ref().map_or(path, |work| work.path()))
            })?;
            if let Some(unlocked) = unlocked { value["content_unlocked"] = json!(unlocked); }
            Ok(value)
        }
        Some("scenario_image") => {
            let path = Path::new(req["path"].as_str().ok_or("missing path")?);
            scenario_catalog::validate_version(path, &req)?;
            if let Some(result) = scenario_archive::zip_detail(path, &req, true, false)? { return Ok(result); }
            let archive = scenario_archive::request(path, &req)?;
            let path = archive.as_ref().map_or(path, |work| work.path());
            if !wsn::is_path(path)
                && !path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Summary.wsm"))
            {
                return Err("expected a Summary.wsm, Summary.xml, or .wsn path".into());
            }
            if wsn::is_path(path) {
                let (image, variants) = wsn::read_image_variants(path)?;
                let mut view = json!({"image":image});
                if !variants.is_empty() { view["image_variants"] = json!(variants); }
                Ok(view)
            } else { Ok(json!({"image":scenario::read_image(path)?})) }
        }
        Some(
            command @ ("inn_get"
            | "inn_inventory"
            | "inn_inspect_member"
            | "inn_album"
            | "inn_snapshot_list"
            | "inn_snapshot_status"
            | "inn_save_snapshot"
            | "inn_restore_snapshot"
            | "inn_dispose_card"
            | "inn_move_card"
            | "inn_move_cards"
            | "inn_move_storage_cards"
            | "inn_set_party_money"
            | "inn_utility_funds"
            | "inn_utility_stamp_status"
            | "inn_utility_stamp_set"
            | "inn_set_levelup_suspended"
            | "inn_create"
            | "inn_set_skin"
            | "inn_add_member"
            | "inn_reorder"
            | "inn_duplicate"
            | "inn_delete"
            | "inn_coupon_list"
            | "inn_edit_coupon"
            | "inn_adjust_level" | "inn_set_description"
            | "inn_grow_adventurer"
            | "inn_register_adventurer"
            | "inn_dismiss_adventurer"
            | "inn_dissolve_party"
            | "inn_switch_party"
            | "inn_park_party"
            | "inn_enlist_adventurer"),
        ) => {
            if matches!(
                command,
                "inn_dispose_card"
                    | "inn_move_card"
                    | "inn_move_cards"
                    | "inn_move_storage_cards"
                    | "inn_set_party_money"
                    | "inn_utility_funds"
                    | "inn_utility_stamp_status"
                    | "inn_utility_stamp_set"
                    | "inn_set_levelup_suspended"
                    | "inn_dissolve_party"
                    | "inn_switch_party"
                    | "inn_park_party"
                    | "inn_save_snapshot"
                    | "inn_set_skin"
                    | "inn_coupon_list"
                    | "inn_edit_coupon"
                    | "inn_adjust_level" | "inn_set_description"
                    | "inn_grow_adventurer"
            ) {
                if let Some(path) = req["inn_path"].as_str().map(Path::new) {
                    if adventuring_inn(session.as_ref(), path) {
                        return Err(match command {
                            "inn_dispose_card" => "cannot dispose inn cards during an active adventure",
                            "inn_set_levelup_suspended" => "cannot change level-up suspension during an active adventure",
                            "inn_utility_funds" | "inn_utility_stamp_status" | "inn_utility_stamp_set" => {
                                "cannot access inn utility records during an active adventure"
                            }
                            "inn_set_party_money" => {
                                "cannot redistribute inn money during an active adventure"
                            }
                            "inn_save_snapshot" => {
                                "cannot save an inn snapshot during an active adventure"
                            }
                            "inn_adjust_level" => "cannot adjust level during an active adventure",
                            "inn_set_description" => "cannot edit a description during an active adventure",
                            "inn_coupon_list" | "inn_edit_coupon" => "cannot use the coupon editor during an active adventure",
                            "inn_grow_adventurer" => "cannot age an adventurer during an active adventure",
                            "inn_set_skin" => "cannot change skin during an active adventure",
                            "inn_switch_party" | "inn_park_party" => {
                                "cannot switch party during an active adventure"
                            }
                            "inn_dissolve_party" => {
                                "cannot dissolve party during an active adventure"
                            }
                            _ => "cannot move inn cards during an active adventure",
                        }
                        .into());
                    }
                }
            }
            inn::manage(command, &req)
        }
        Some(command @ ("resume" | "discard_adventure")) => {
            let path = Path::new(
                req["inn_path"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("missing inn_path")?,
            );
            let (inn, state) = inn::Inn::open(path, None)?;
            if command == "discard_adventure" {
                let expected = req
                    .get("revision")
                    .map(|value| {
                        value
                            .as_str()
                            .filter(|revision| !revision.is_empty())
                            .ok_or("revision must be a nonempty string")
                    })
                    .transpose()?;
                inn.discard_checkpoint(expected)?;
                return Ok(json!({"adventure_discarded": true}));
            }
            let _resume_scope = material::SkinMaterialScope::enter(state.skin.as_ref())?;
            if let Some(saved) = inn.checkpoint() {
                if saved["inn_state"]["skin"] != json!(state.skin) {
                    return Err("skin definition changed during the adventure".into());
                }
            }
            let enable_visual_playback = req["visual_playback"] == true;
            // Older clients must not silently show bundled placeholder pixels
            // instead of captures from a newer checkpoint.
            if let Some(saved) = inn.checkpoint().and_then(|value| value.get("captures")) {
                if !saved.is_null() && req["capture_stage"] != true {
                    return Err("this JPDC checkpoint requires capture_stage capability".into());
                }
                if saved["playback"] == true && req["effect_booster_playback"] != true {
                    return Err(
                        "this JPDC checkpoint requires effect_booster_playback capability".into(),
                    );
                }
            }
            let eb_checkpoint = effect_booster_checkpoint_requested(&req);
            if inn.checkpoint().is_some_and(|saved| {
                saved["conversation"]["capture"].is_object()
                    || saved["battle"]["pending"]["input"]["Capture"].is_object()
                    || saved["pending"]["input"]["Capture"].is_object()
            }) && !eb_checkpoint
            {
                return Err("this presentation checkpoint requires EffectBooster checkpoint capabilities".into());
            }
            if inn.checkpoint().is_some_and(wsn_checkpoint::is_area) {
                let (mut opened, mut result) = wsn_checkpoint::resume(inn, enable_visual_playback, eb_checkpoint)?;
                if result["phase"] == "message" && result["battle"].is_null() && wsn_grouped_table(&opened) {
                    result["scene_cards"] = json!(visible_cards_view(&opened)?);
                }
                opened.scene.yield_waits = req["yield_waits"] == true;
                opened.scene.capture_stage = req["capture_stage"] == true;
                opened.scene.captures.playback = req["effect_booster_playback"] == true;
                opened.scene.captures.blend_capture = req["effect_booster_blend_capture"] == true;
                opened.scene.captures.screen_overlay = req["effect_booster_screen_overlay"] == true && opened.scene.captures.playback;
                if let Some(battle) = &mut opened.battle {
                    battle.set_yield_waits(opened.scene.yield_waits);
                    battle.set_capture_stage(opened.scene.capture_stage);
                    battle.set_effect_booster_playback(opened.scene.captures.playback);
                    battle.set_effect_booster_blend_capture(opened.scene.captures.blend_capture);
                    battle.set_effect_booster_checkpoint(eb_checkpoint);
                    battle.set_effect_booster_screen(opened.scene.captures.screen_overlay);
                }
                if let Some(archive) = &opened.archive { archive.describe(&mut result); }
                *session = Some(Session::Area(opened));
                return Ok(result);
            }
            let (mut opened, title, mut result) =
                scenario_runtime::resume_next(inn, enable_visual_playback, eb_checkpoint)?;
            opened.set_yield_waits(req["yield_waits"] == true);
            opened.set_capture_stage(req["capture_stage"] == true);
            opened.set_effect_booster_playback(req["effect_booster_playback"] == true);
            opened.set_effect_booster_blend_capture(req["effect_booster_blend_capture"] == true);
            opened.set_effect_booster_checkpoint(eb_checkpoint);
            opened.set_effect_booster_screen(req["effect_booster_screen_overlay"] == true && req["effect_booster_playback"] == true);
            result["scenario_path"] = json!(opened.summary_path());
            if let Some(archive) = opened.archive() { archive.describe(&mut result); }
            result["scenario_format"] = json!(Format::Next.label());
            let result = next_view(&title, result, &opened);
            *session = Some(Session::Next {
                title,
                session: opened,
            });
            Ok(result)
        }
        Some("accept_defeat") => {
            match session.as_ref() {
                Some(Session::Next { session, .. }) => session.accept_defeat()?,
                Some(Session::Area(active)) => {
                    let inn = active
                        .inn
                        .as_ref()
                        .filter(|inn| inn.can_accept_defeat())
                        .ok_or("no saved inn party in this adventure")?;
                    let wiped = active
                        .wiped_inn
                        .as_ref()
                        .ok_or("no terminal party wipe to accept")?
                        .as_ref()
                        .map_err(Clone::clone)?;
                    inn.save(wiped)?;
                }
                None => return Err("no adventure session".into()),
            }
            *session = None;
            Ok(json!({"finished":true,"phase":"defeat_accepted","inn_saved":true}))
        }
        Some(command @ ("save_adventure" | "suspend")) => {
            match session.as_mut() {
                Some(Session::Next { session, .. }) => session.save_adventure()?,
                Some(Session::Area(session)) => {
                    wsn_checkpoint::save(session)?;
                }
                _ => return Err("no active adventure session".into()),
            }
            if command == "suspend" {
                *session = None;
                Ok(json!({"adventure_saved": true, "finished": true, "phase": "suspended"}))
            } else {
                Ok(json!({"adventure_saved": true}))
            }
        }
        Some(command @ ("start" | "preview")) => {
            let path = Path::new(req["path"].as_str().ok_or("missing summary path")?);
            scenario_catalog::validate_version(path, &req)?;
            let archive = scenario_archive::request(path, &req)?;
            let path = archive.as_ref().map_or(path, |work| work.path());
            let wsn_files = wsn::is_path(path)
                .then(|| wsn::Files::open(path))
                .transpose()?;
            let summary = match &wsn_files {
                Some(files) => wsn::inspect_files(files)?,
                None => scenario::inspect(path)?,
            };
            if command=="start"{debug_cases::coverage_hit(json!(["area",summary.start_area]));}
            let inn_path = req
                .get("inn_path")
                .map(|value| {
                    value
                        .as_str()
                        .filter(|path| !path.is_empty())
                        .ok_or("invalid inn_path")
                })
                .transpose()?;
            if inn_path.is_some() && command != "start" {
                return Err("inn_path requires a play session".into());
            }
            let money = req
                .get("money")
                .map(|value| {
                    value
                        .as_u64()
                        .filter(|&n| n <= u64::from(event::MAX_PARTY_MONEY))
                        .map(|n| n as u32)
                        .ok_or("money must be an integer from 0 to 9999999")
                })
                .transpose()?;
            let member_levels: Option<Vec<u8>> = req
                .get("member_levels")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(|_| "member_levels must be an array of integers from 1 to 255")?;
            let inn_name = req
                .get("inn_name")
                .map(|value| {
                    value
                        .as_str()
                        .filter(|name| !name.trim().is_empty())
                        .ok_or("inn_name must be a nonempty string")
                })
                .transpose()?;
            if summary.format == Format::Next && money.is_some() && inn_path.is_none() {
                return Err("NEXT requires inn_path to set initial money".into());
            }
            let departing = departure.is_some();
            let (inn, mut inn_state) = if let Some(prepared) = departure {
                prepared
            } else if let Some(path) = inn_path {
                let (inn, state) = inn::Inn::open(Path::new(path), money)?;
                if req.get("edit_id").is_some() && !inn.exists() {
                    return Err("inn editing session has no working save".into());
                }
                if let Some(checkpoint) = inn.checkpoint() {
                    let format = wsn_checkpoint::format(checkpoint).label();
                    return Err(format!(
                        "this inn has a saved {format} adventure; use resume or discard_adventure"
                    ));
                }
                (Some(inn), state)
            } else {
                (None, inn::InnState::new(money.unwrap_or(0)))
            };
            if command == "start" && !summary.skin_matches(inn_state.skin.as_ref()) {
                return Err("scenario skin type does not match the selected inn".into());
            }
            let _start_scope = material::SkinMaterialScope::enter(inn_state.skin.as_ref())?;
            inn_state.pin_skin_revision()?;
            if !departing {
                if let Some(name) = inn_name {
                    inn_state.name = Some(name.to_owned());
                }
                if let Some(source) = req.get("classic_party_profiles_path") {
                    if summary.format == Format::Next || command != "start" {
                        return Err("classic_party_profiles_path requires classic play".into());
                    }
                    let path = source
                        .as_str()
                        .filter(|path| !path.is_empty())
                        .ok_or("invalid classic_party_profiles_path")?;
                    scenario_runtime::import_classic_party_profiles(
                        Path::new(path),
                        &mut inn_state.party,
                    )?;
                }
                if command == "start" {
                    inn_state.prepare_skin_slot_coupons()?;
                    if let (Some(selection), Some(house)) = (&inn_state.skin, &inn) {
                        if !skin::material_directories(selection)?.is_empty() {
                            let files = wsn::Files::open_skin(selection)?;
                            if files.resource("Area", 4)?.is_some() {
                                if !summary.requirements_met(inn_state.party.members.iter().flatten()
                                    .flat_map(|member| member.coupons.keys().map(String::as_str))) {
                                    return Err("scenario required coupons are not met".into());
                                }
                                let mut opened = open_system_area(&req, 4, files, inn_state, house.clone())?;
                                opened.pending_start = Some(req.clone());
                                let result = advance_area(&mut opened)?;
                                *session = Some(Session::Area(opened));
                                return Ok(result);
                            }
                        }
                    }
                }
            }
            if command == "start" {
                inn_state.adventure_identity = Some((summary.title.clone(), summary.author.clone()));
            }
            if summary.format == Format::Next {
                let size = req
                    .get("party_size")
                    .map(|value| {
                        value
                            .as_u64()
                            .and_then(|n| u8::try_from(n).ok())
                            .ok_or("invalid NEXT party_size")
                    })
                    .transpose()?;
                let members: Option<Vec<Vec<String>>> = req
                    .get("member_coupons")
                    .map(|value| serde_json::from_value(value.clone()))
                    .transpose()
                    .map_err(|_| "member_coupons must be an array of string arrays")?;
                let member_names: Option<Vec<String>> = req
                    .get("member_names")
                    .map(|value| serde_json::from_value(value.clone()))
                    .transpose()
                    .map_err(|_| "member_names must be an array of strings")?;
                if command == "start" {
                    let met = if let Some(party_members) = &inn_state.party.members {
                        summary.requirements_met(party_members.iter().flat_map(|member| member.coupons.keys().map(String::as_str)))
                    } else if inn.as_ref().is_some_and(inn::Inn::exists) {
                        summary.requirements_met(std::iter::empty())
                    } else if let Some(coupons) = &members {
                        summary.requirements_met(coupons.iter().flatten().map(String::as_str))
                    } else { summary.requirements_met(std::iter::empty()) };
                    if !met { return Err("scenario required coupons are not met".into()); }
                }
                let (mut opened, result) = scenario_runtime::open_next(
                    path,
                    &summary,
                    size,
                    members.as_deref(),
                    member_names,
                    member_levels,
                    (inn, inn_state),
                    req["visual_playback"].as_bool().unwrap_or(false),
                    command == "start" && req["yield_waits"] == true,
                    command == "start" && req["capture_stage"] == true,
                    command == "start" && req["effect_booster_playback"] == true,
                    command == "start" && req["effect_booster_blend_capture"] == true,
                    command == "start" && effect_booster_checkpoint_requested(&req),
                    command == "start" && req["effect_booster_screen_overlay"] == true,
                )?;
                let mut result = next_view(&summary.title, result, &opened);
                if let Some(archive) = &archive { archive.describe(&mut result); }
                opened.set_archive(archive);
                if command == "start" {
                    *session = Some(Session::Next {
                        title: summary.title,
                        session: opened,
                    });
                }
                return Ok(result);
            }
            if let Some(levels) = member_levels {
                if !(1..=6).contains(&levels.len()) || levels.contains(&0) {
                    return Err("classic member_levels requires 1 to 6 positive levels".into());
                }
                if let Some(members) = &inn_state.party.members {
                    if members
                        .iter()
                        .map(|member| member.level)
                        .ne(levels.iter().copied())
                    {
                        return Err("classic member levels must match the saved inn party".into());
                    }
                } else {
                    inn_state.party.members = Some(
                        levels
                            .into_iter()
                            .map(|level| event::Member {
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
                                name: None,
                                coupons: Default::default(),
                                level,
                                registration: None,
                                aptitudes: None,
                                skills: Vec::new(),
                                items: Vec::new(),
                            })
                            .collect(),
                    );
                }
            }
            if command == "start" && !summary.requirements_met(inn_state.party.members.iter().flatten()
                .flat_map(|member| member.coupons.keys().map(String::as_str))) {
                return Err("scenario required coupons are not met".into());
            }
            let mut opened = open_event(
                path,
                summary,
                wsn_files,
                inn_state,
                inn,
                req["visual_playback"].as_bool().unwrap_or(false),
                command == "start" && req["yield_waits"] == true,
                command == "start" && req["capture_stage"] == true,
                command == "start" && req["effect_booster_playback"] == true,
                command == "start" && req["effect_booster_blend_capture"] == true,
                    command == "start" && effect_booster_checkpoint_requested(&req),
                    command == "start" && req["effect_booster_screen_overlay"] == true,
            )?;
            let mut result = advance_area(&mut opened)?;
            if let Some(archive) = &archive { archive.describe(&mut result); }
            opened.archive = archive;
            result["scenario_format"] = json!(if opened.scene.wsn_files.is_some() {
                Format::Wsn.label()
            } else {
                Format::Classic.label()
            });
            if command == "preview"
                && !matches!(
                    result["phase"].as_str(),
                    Some("message" | "member_selection")
                )
            {
                return Err("no opening message".into());
            }
            if command == "start" {
                *session = Some(Session::Area(opened));
            }
            Ok(result)
        }
        Some(command @ ("set_battle_action" | "start_battle_round" | "escape_battle")) => {
            let run = |session: &mut scenario_runtime::Session| {
                if command == "set_battle_action" {
                    let index = |key: &str| {
                        req[key]
                            .as_u64()
                            .and_then(|n| usize::try_from(n).ok())
                            .ok_or_else(|| format!("invalid {key}"))
                    };
                    let target = match (
                        req["enemy_id"].is_null(),
                        req["target_member_slot"].is_null(),
                    ) {
                        (true, true) => None,
                        (false, true) => {
                            Some(scenario_runtime::Selected::Enemy(index("enemy_id")?))
                        }
                        (true, false) => Some(scenario_runtime::Selected::Party(
                            u8::try_from(index("target_member_slot")?)
                                .map_err(|_| "invalid target_member_slot")?,
                        )),
                        _ => return Err("choose only one card target".into()),
                    };
                    session.set_battle_action(index("member_slot")?, index("hand_index")?, target)
                } else if command == "escape_battle" {
                    session.escape_battle()
                } else {
                    session.start_battle_round()
                }
            };
            match session.as_mut().ok_or("no active session")? {
                Session::Next { title, session } => Ok(next_view(title, run(session)?, session)),
                Session::Area(session) => {
                    let mut battle = session.battle.clone().ok_or("no active classic battle")?;
                    let result = run(&mut battle)?;
                    finish_area_action(session, battle, result, true)
                }
            }
        }
        Some(
            command @ ("equip_skill" | "unequip_skill" | "use_skill" | "equip_item"
            | "unequip_item" | "use_item"),
        ) => {
            let index = |key: &str| {
                req[key]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| format!("invalid {key}"))
            };
            let slot = index("member_slot")?;
            let (action, key) = match command {
                "equip_skill" | "equip_item" => (PocketAction::Equip, "backpack_index"),
                "unequip_skill" => (PocketAction::Unequip, "skill_index"),
                "unequip_item" => (PocketAction::Unequip, "item_index"),
                "use_item" => (PocketAction::Use, "item_index"),
                _ => (PocketAction::Use, "skill_index"),
            };
            let item = command.ends_with("_item");
            let target = if req["target_member_slot"].is_null() {
                None
            } else {
                if action != PocketAction::Use {
                    return Err("only card use can have a target".into());
                }
                Some(scenario_runtime::Selected::Party(
                    u8::try_from(index("target_member_slot")?)
                        .map_err(|_| "invalid target_member_slot")?,
                ))
            };
            let menu_target = if req["target_menu_id"].is_null() { None } else {
                if action != PocketAction::Use || target.is_some() {
                    return Err("invalid card target".into());
                }
                Some(index("target_menu_id")?)
            };
            let spend_noeffect = match req.get("spend_noeffect_card") {
                None => true,
                Some(value) if action == PocketAction::Use => value.as_bool().ok_or("invalid spend_noeffect_card")?,
                Some(_) => return Err("only card use can set spend_noeffect_card".into()),
            };
            let index = index(key)?;
            let camp_transfer = match req.get("camp_skill_transfer") {
                None => false,
                Some(value) if !item && action != PocketAction::Use => value.as_bool().ok_or("invalid camp_skill_transfer")?,
                Some(_) => return Err("only skill moves can set camp_skill_transfer".into()),
            };
            match session.as_mut().ok_or("no active session")? {
                Session::Area(session) if item || action == PocketAction::Use => {
                    area_card_action(session, slot, index, action, item, target, menu_target, spend_noeffect)
                }
                Session::Area(session) => area_skill_action(session, slot, index, action, camp_transfer),
                Session::Next { title, session } => {
                    if menu_target.is_some() { return Err("menu card targets are not supported for NEXT".into()); }
                    let result = if item {
                        session.item_action(slot, index, action, target, None, true)?
                    } else {
                        session.skill_action(slot, index, action, target, None, true, camp_transfer)?
                    };
                    Ok(next_view(title, result, session))
                }
            }
        }
        Some(command @ ("open_camp" | "close_camp")) => {
            let Some(Session::Next { title, session }) = session.as_mut() else {
                return Err("no active NEXT session".into());
            };
            let result = session.set_camp(command == "open_camp")?;
            Ok(next_view(title, result, session))
        }
        Some("adventure_rename_party") => {
            let name = req["name"].as_str().ok_or("invalid party name")?;
            match session.as_mut().ok_or("no active adventure session")? {
                Session::Area(active) => {
                    if active.is_skin_system() || active.battle.is_some() || active.terminal {
                        return Err("not in area".into());
                    }
                    let prior = area_view(active)?;
                    if prior["phase"] != "area" || prior["finished"] == true {
                        return Err("not in area".into());
                    }
                    // Validate and redisplay on a clone: failed requests do not
                    // change the active save or its background variables.
                    let mut changed = active.clone();
                    changed.inn_state.party.rename(name)?;
                    changed.scene.redisplay(&changed.inn_state, &changed.status, changed.conversation.selected_slot());
                    let mut result = view(&changed)?;
                    result["camp_open"] = json!(true);
                    // A rename is not event progression or audio/animation playback.
                    for key in ["bgm", "sounds", "audio", "embedded_sounds", "visual_events", "waits_ms"] {
                        result.as_object_mut().unwrap().remove(key);
                    }
                    *active = changed;
                    Ok(result)
                }
                Session::Next { title, session } => {
                    let result = session.rename_party(name)?;
                    Ok(next_view(title, result, session))
                }
            }
        }
        Some("adventure_inventory") => {
            let party = match session.as_ref().ok_or("no active session")? {
                Session::Area(session) if session.battle.is_none() && !session.terminal => {
                    let view = area_view(session)?;
                    if view["phase"] != "area" || view["finished"] == true {
                        return Err("not in area".into());
                    }
                    session.scene.party_environment.check_backpack()?;
                    &session.inn_state.party
                }
                Session::Area(_) => return Err("not in area".into()),
                Session::Next { session, .. } => session.camp_inventory_party()?,
            };
            let mut result = scenario_runtime::inventory::view(party);
            result["supports_skill_moves"] = json!(true);
            Ok(result)
        }
        Some("finish_skill_moves") => {
            if let Some(Session::Next { title, session }) = session.as_mut() {
                let result = session.finish_skill_moves()?;
                return Ok(next_view(title, result, session));
            }
            let Some(Session::Area(session)) = session.as_mut() else {
                return Err("no active classic session".into());
            };
            if session.battle.is_some() || session.terminal {
                return Err("not in area".into());
            }
            let mut result = view(session)?;
            if result["phase"] != "area" || result["finished"] == true {
                return Err("not in area".into());
            }
            session.inn_state.party.finish_skill_moves();
            result["bgm"] = json!([]);
            result["sounds"] = json!([]);
            Ok(result)
        }
        Some("ack_effect_booster_frame") => {
            let id = req["effect_booster_frame_id"]
                .as_u64()
                .ok_or("invalid EffectBooster frame ID")?;
            let session = match session.as_mut().ok_or("no active session")? {
                Session::Next { title, session } => {
                    let result = session
                        .acknowledge_effect_booster(id, req["effect_booster_clicked"] == true)?;
                    return Ok(clear_effect_booster_after_playback(next_view(
                        title, result, session,
                    )));
                }
                Session::Area(session) => session,
            };
            let mut budget = session.wait_area_budget;
            if let Some(mut battle) = session.battle.clone() {
                let result =
                    battle.acknowledge_effect_booster(id, req["effect_booster_clicked"] == true)?;
                return finish_area_action_with_budget(session, battle, result, true, &mut budget)
                    .map(clear_effect_booster_after_playback);
            }
            let mut updated = session.clone();
            updated.conversation.acknowledge_effect_booster(
                id,
                req["effect_booster_clicked"] == true,
                &mut updated.inn_state,
                &mut updated.status,
                &updated.directory,
                &mut updated.scene,
            )?;
            let result = advance_area_with_budget(&mut updated, &mut budget)?;
            *session = updated;
            Ok(clear_effect_booster_after_playback(result))
        }
        Some("ack_capture") => {
            let id = req["capture_id"]
                .as_u64()
                .ok_or("invalid JPDC capture ID")?;
            let w = req["width"].as_u64().ok_or("missing stage width")?;
            let h = req["height"].as_u64().ok_or("missing stage height")?;
            let encoded = req["rgba_b64"]
                .as_str()
                .ok_or("missing logical stage payload")?;
            let frame = (id, w, h, encoded, req["effect_booster_live_overlay"] == true);
            let session = match session.as_mut().ok_or("no active session")? {
                Session::Next { title, session } => {
                    let result = session.acknowledge_capture(frame)?;
                    return Ok(next_view(title, result, session));
                }
                Session::Area(session) => session,
            };
            if let Some(mut battle) = session.battle.clone() {
                let result = battle.acknowledge_capture(frame)?;
                let mut budget = session.wait_area_budget;
                return finish_area_action_with_budget(session, battle, result, true, &mut budget);
            }
            let mut updated = session.clone();
            let mut budget = session.wait_area_budget;
            updated.conversation.acknowledge_capture(
                frame,
                &mut updated.inn_state,
                &mut updated.status,
                &updated.directory,
                &mut updated.scene,
            )?;
            let result = advance_area_with_budget(&mut updated, &mut budget)?;
            *session = updated;
            Ok(result)
        }
        Some("ack_wait") => {
            let wait_id = req["wait_id"].as_u64().ok_or("invalid wait ID")?;
            match session.as_mut().ok_or("no active session")? {
                Session::Next { title, session } => {
                    let result = session.acknowledge_wait(wait_id)?;
                    Ok(next_view(title, result, session))
                }
                Session::Area(session) => {
                    let mut area_budget = session.wait_area_budget;
                    if let Some(mut battle) = session.battle.clone() {
                        let result = battle.acknowledge_wait(wait_id)?;
                        return finish_area_action_with_budget(
                            session,
                            battle,
                            result,
                            true,
                            &mut area_budget,
                        );
                    }
                    let mut updated = session.clone();
                    updated.conversation.acknowledge_wait(
                        wait_id,
                        &mut updated.inn_state,
                        &mut updated.status,
                        &updated.directory,
                        &mut updated.scene,
                    )?;
                    let result = advance_area_with_budget(&mut updated, &mut area_budget)?;
                    *session = updated;
                    Ok(result)
                }
            }
        }
        Some(command @ ("choose" | "click")) => {
            let session = session.as_mut().ok_or("no active session")?;
            let id = req["id"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid ID")?;
            let session = match session {
                Session::Area(session) => session,
                Session::Next { title, session } => {
                    let result = if command == "click" {
                        session.click(id)?
                    } else {
                        session.choose(id)?
                    };
                    return Ok(next_view(title, result, session));
                }
            };
            if session.terminal {
                return Err("scenario already finished".into());
            }
            if session.is_skin_system() && session.conversation.skin_command.is_some() { return Err("close the skin system area before executing its client command".into()); }
            if let Some(mut battle) = session.battle.clone() {
                if command == "click" {
                    return Err("not in area".into());
                }
                let mut budget = if battle.is_auto_advance_choice(id) {
                    session.wait_area_budget
                } else {
                    script_wait::SCENE_CHANGE_LIMIT
                };
                let result = battle.choose(id)?;
                return finish_area_action_with_budget(session, battle, result, true, &mut budget);
            }
            let mut budget = if command == "choose"
                && session.conversation.is_auto_advance_choice(
                    id, &session.scene, (&session.inn_state, &session.status),
                )?
            {
                session.wait_area_budget
            } else {
                script_wait::SCENE_CHANGE_LIMIT
            };
            let mut updated = session.clone();
            let next = if command == "click" {
                if session.conversation.awaits_choice() || session.conversation.ends_scenario() {
                    return Err("not in area".into());
                }
                let (_, card) = visible_cards(session)?
                    .into_iter()
                    .find(|(i, _)| *i == id)
                    .ok_or("unknown or hidden card")?;
                updated.inn_state.party.finish_skill_moves();
                match &card.click {
                    Some(click) => {
                        let mut next = click.clone();
                        next.start(
                            &mut updated.inn_state,
                            &mut updated.status,
                            &session.directory,
                            &mut updated.scene,
                        )?;
                        next
                    }
                    None => {
                        let result = view(session)?;
                        session.inn_state = updated.inn_state;
                        return Ok(result);
                    }
                }
            } else {
                let mut next = session.conversation.clone();
                next.choose(
                    id,
                    &mut updated.inn_state,
                    &mut updated.status,
                    &session.directory,
                    &mut updated.scene,
                )?;
                next
            };
            updated.conversation = next;
            let result = advance_area_with_budget(&mut updated, &mut budget)?;
            *session = updated;
            Ok(result)
        }
        _ => Err("unknown command".into()),
    }
}

fn main() -> io::Result<()> {
    // The Windows main thread's default stack is too small for nested NEXT
    // capture/playback state transitions in debug builds. Keep one bounded
    // protocol worker (matching the typical Unix main stack) without changing
    // event, parser, frame or resource budgets.
    match std::thread::Builder::new()
        .name("cardwirth-protocol".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(run_protocol)?
        .join()
    {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_protocol() -> io::Result<()> {
    let mut session = None;
    let mut archive_audio = material::ArchiveAudioCache::default();
    let mut debug_environment = None;
    let mut case_runner = None;
    loop {
        // Do not keep the stdin lock across an interpreter call: the opt-in
        // cooperative debugger may read a continuation at a safe boundary.
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 { break; }
        let result = serde_json::from_str::<Value>(&line)
            .map_err(|e| e.to_string())
            .and_then(|req| {
                NUMERIC_DISPLAY.set(match req["numeric_display"].as_str() {
                    Some("numeric") => 1,
                    Some("debug") => 2,
                    _ => 0,
                });
                REBOOT_AUTO_SELECTION.set(false);
                let experimental = match req.get("experimental_auto_selection") {
                    None => false,
                    Some(value) => match value.as_str() {
                        Some("legacy") => false,
                        Some("reboot") => true,
                        _ => return Err("invalid experimental_auto_selection".into()),
                    },
                };
                REBOOT_AUTO_SELECTION.set(experimental);
                let track = req["progress_events"] == true;
                PROGRESS_EVENTS.with_borrow_mut(|events| *events = track.then(Vec::new));
                let command = req["command"].as_str().unwrap_or("");
                if let Some(result)=debug_cases::dispatch(&req,&mut case_runner,debug_environment.is_some()||session.is_some()) {return result;}
                if let Some(result) = debug_checkpoints::dispatch(req.clone(), &mut debug_environment, &mut session, &mut archive_audio) { return result; }
                let trace_command = matches!(command, "start" | "resume" | "click" | "choose" |
                    "ack_wait" | "ack_capture" | "ack_effect_booster_frame" | "start_battle_round" |
                    "escape_battle" | "use_skill" | "use_item" | "accept_defeat" | "open_camp" | "close_camp");
                let fresh = matches!(command, "start" | "resume");
                let clears_trace = matches!(command, "suspend" | "skin_system_open" | "discard_adventure");
                let valid_version = req["version"].as_u64() == Some(protocol::VERSION);
                if valid_version && fresh {
                    if req.get("debug_trace").is_some_and(|v| !v.is_boolean()) {
                        return Err("invalid debug_trace".into());
                    }
                    let path = req["path"].as_str();
                    let archived = command=="start" && (req.get("archive_member").is_some() || path.is_some_and(|path| {
                        Path::new(path).extension().and_then(|ext|ext.to_str()).is_some_and(|ext| ["wsn","zip","7z","cab","lzh"].iter().any(|kind|kind.eq_ignore_ascii_case(ext)))
                    }));
                    debug_trace::prepare_start(req["debug_trace"] == true, (command=="start" && !archived).then_some(path).flatten(),archived);
                }
                if trace_command && valid_version { debug_trace::begin(command, &req); }
                let result = handle(req, &mut session, &mut archive_audio);
                if trace_command && valid_version { debug_trace::finish(result.is_ok()); }
                if fresh && valid_version { debug_trace::finish_start(result.is_ok()); }
                if result.is_ok() && clears_trace {
                    debug_trace::clear();
                }
                result
            });
        let events = PROGRESS_EVENTS.with_borrow_mut(Option::take);
        let reply = match result {
            Ok(mut result) => {
                if let (Some(events), Some(response)) = (events, result.as_object_mut()) {
                    response.insert("progress_events".into(), json!(events));
                }
                if !numeric_display() {
                    clear_numeric_view(&mut result);
                } else if !numeric_debug() {
                    fn strip_debug(value: &mut Value) {
                        match value {
                            Value::Object(map) => {
                                map.remove("debug_details");
                                for child in map.values_mut() { strip_debug(child); }
                            }
                            Value::Array(items) if items.first().is_some_and(|item| item.is_object() || item.is_array() || item.is_null()) => {
                                for child in items { strip_debug(child); }
                            }
                            _ => {}
                        }
                    }
                    strip_debug(&mut result);
                }
                json!({"version":protocol::VERSION,"result":result})
            }
            Err(error) => {
                let mut failure = json!({"version":protocol::VERSION});
                error_code::attach(&mut failure, &error);
                failure
            }
        };
        let mut output = io::stdout().lock();
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
    Ok(())
}
