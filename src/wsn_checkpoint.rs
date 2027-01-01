use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::event::{self, BackpackCard, BackpackSkill, Scene};
use crate::inn::{Inn, InnState};
use crate::scenario::{ClassicStep, Flag, Format};
use crate::scenario_runtime::{
    AreaBattlePause, AreaState, BackgroundCell, InfoCard, Selected, WsnFighters,
};
use crate::skill::MemberStatus;
use crate::{wsn, AreaSession};

const LEGACY_WSN_VERSION: u32 = 1;
const VERSION: u32 = 2;
const CAPTURE_VERSION: u32 = 3;
const ORDERED_CAPTURE_VERSION: u32 = 4;
const EFFECT_CONTINUATION_VERSION: u32 = 5;
const PRESENTATION_VERSION: u32 = 6;
const RUNTIME_CHARGE_VERSION: u32 = 7;
const FIELD_CARD_POLICY_VERSION: u32 = 8;
const PRIORITY_HISTORY_VERSION: u32 = 9;

#[derive(Deserialize, Serialize)]
struct SkillUses {
    remaining: Option<u8>,
    return_uses: Option<(usize, u8)>,
}

impl SkillUses {
    fn capture(skill: &BackpackSkill) -> Self {
        Self {
            remaining: skill.remaining_uses,
            return_uses: skill.return_uses,
        }
    }
    fn restore(self, skill: &mut BackpackSkill) {
        skill.remaining_uses = self.remaining;
        skill.return_uses = self.return_uses;
    }
}

#[derive(Deserialize, Serialize)]
struct MemberProgress {
    slot_coupons: [Option<bool>; 6],
    skills: Vec<SkillUses>,
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    format: String,
    version: u32,
    path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_revision: Option<String>,
    area: i32,
    #[serde(default = "default_scene_budget")]
    remaining_scene_changes: usize,
    inn_state: InnState,
    status: Vec<MemberStatus>,
    members: Vec<MemberProgress>,
    backpack_skills: Vec<SkillUses>,
    selection: Option<Selected>,
    background: Vec<Rc<BackgroundCell>>,
    party_visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    party_environment: Option<wsn::PartyEnvironment>,
    #[serde(default)]
    card_positions: crate::wsn_card_move::SavedPositions,
    #[serde(default)]
    visual_playback: bool,
    info_cards: Vec<InfoCard>,
    fighters: WsnFighters,
    flags: HashMap<String, Flag>,
    steps: HashMap<String, ClassicStep>,
    variants: crate::wsn_expression::Variables,
    music: String,
    #[serde(default)]
    wsn_music: Option<crate::wsn_audio::Music>,
    #[serde(default)]
    conversation: Option<event::ConversationPause>,
    #[serde(default)]
    selected_card: Option<crate::scenario_runtime::WsnSelectedCard>,
    #[serde(default)]
    battle: Option<AreaBattlePause>,
    #[serde(default)]
    source_revision: Option<u64>,
    #[serde(default)]
    area_selection: Option<Selected>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    captures: Option<crate::jpdc::SavedCaptures>,
}

fn default_scene_budget() -> usize {
    crate::script_wait::SCENE_CHANGE_LIMIT
}

pub(crate) fn format(value: &Value) -> Format {
    match value["format"].as_str() {
        Some("classic") => Format::Classic,
        Some("wsn") => Format::Wsn,
        _ => Format::Next,
    }
}

pub(crate) fn is_area(value: &Value) -> bool {
    format(value) != Format::Next
}

pub(crate) fn can_save(session: &AreaSession) -> bool {
    !session.terminal
        && !session.is_skin_system()
        && session.inn.is_some()
        && if let Some(battle) = &session.battle {
            let outer_effect = session.conversation.pending_effect();
            (outer_effect.is_none() || session.conversation.can_checkpoint_effect())
                && battle.can_suspend_area_battle(outer_effect)
        } else {
            session.scene.flags.is_ok()
                && session.scene.steps.is_ok()
                && (session.conversation.can_checkpoint()
                    || session.scene.captures.checkpoint_playback && session.conversation.can_checkpoint_capture())
        }
}

pub(crate) fn save(session: &mut AreaSession) -> Result<(), String> {
    let data = data(session)?;
    session.inn.as_mut().ok_or("saving an adventure requires inn_path")?.save_checkpoint(data)
}

pub(crate) fn data(session: &AreaSession) -> Result<Value, String> {
    if !can_save(session) {
        return Err(if session.battle.is_some() {
            "this adventure can only be saved in an idle area or a supported interaction, not during this battle"
        } else { "the adventure cannot be suspended safely in this state" }.into());
    }
    let paused_runtime = session.battle.as_ref().map(|battle| battle.area_snapshot());
    let (scene, inn_state, status, selection) = paused_runtime
        .as_ref()
        .map(|runtime| {
            (
                &runtime.scene,
                &runtime.inn_state,
                &runtime.status,
                runtime.selected,
            )
        })
        .unwrap_or((
            &session.scene,
            &session.inn_state,
            &session.status,
            session.conversation.selection(),
        ));
    let path = scene.wsn_files.as_deref().map_or_else(
        || session.summary_path.clone(),
        |files| files.path().to_owned(),
    );
    let outer_effect = session.conversation.pending_effect();
    let battle = session
        .battle
        .as_ref()
        .map(|runtime| AreaBattlePause::capture(runtime, outer_effect))
        .transpose()?;
    let effect_continuation = battle.as_ref().is_some_and(AreaBattlePause::has_effects);
    let presentation = session.conversation.can_checkpoint_capture()
        || battle.as_ref().is_some_and(AreaBattlePause::has_presentation);
    let source_revision = battle
        .as_ref()
        .map(|_| battle_source_revision(&path, scene.wsn_files.is_some()))
        .transpose()?;
    let captures = scene.captures.checkpoint(&path)?;
    let checkpoint = Checkpoint {
        format: if scene.wsn_files.is_some() {
            "wsn"
        } else {
            "classic"
        }
        .into(),
        version: if battle.as_ref().is_some_and(AreaBattlePause::has_priority_history) {
            PRIORITY_HISTORY_VERSION
        } else if battle.as_ref().is_some_and(AreaBattlePause::has_field_policy) {
            FIELD_CARD_POLICY_VERSION
        } else if battle.as_ref().is_some_and(AreaBattlePause::has_runtime_charge) {
            RUNTIME_CHARGE_VERSION
        } else if presentation || captures.as_ref().is_some_and(crate::jpdc::SavedCaptures::has_cell_occurrences) {
            PRESENTATION_VERSION
        } else if effect_continuation {
            EFFECT_CONTINUATION_VERSION
        } else if captures
            .as_ref()
            .is_some_and(crate::jpdc::SavedCaptures::has_occurrences)
        {
            ORDERED_CAPTURE_VERSION
        } else if captures.is_some() {
            CAPTURE_VERSION
        } else {
            VERSION
        },
        path: session.archive.as_ref().map_or_else(|| path.clone(), |work| work.source().to_owned()),
        archive_member: session.archive.as_ref().map(|work| work.member().to_owned()),
        archive_revision: session.archive.as_ref().map(|work| work.revision().to_owned()),
        area: scene.area_id,
        remaining_scene_changes: session.wait_area_budget,
        inn_state: inn_state.clone(),
        status: status.clone(),
        members: inn_state
            .party
            .members
            .iter()
            .flatten()
            .map(|member| MemberProgress {
                slot_coupons: member.classic_slot_coupons,
                skills: member.skills.iter().map(SkillUses::capture).collect(),
            })
            .collect(),
        backpack_skills: inn_state
            .party
            .backpack
            .iter()
            .filter_map(|entry| match entry {
                BackpackCard::NextSkill(skill) => Some(SkillUses::capture(skill)),
                _ => None,
            })
            .collect(),
        selection,
        background: scene.backgrounds.clone(),
        party_visible: scene.party_visible,
        party_environment: (scene.wsn_files.is_some() || !scene.party_environment.is_default())
            .then_some(scene.party_environment),
        card_positions: scene.wsn_card_layout.saved.clone(),
        visual_playback: scene.visual_playback,
        info_cards: scene.info_cards.clone(),
        fighters: WsnFighters::capture(scene)?,
        flags: scene.flags.clone()?,
        steps: scene.steps.clone()?,
        variants: scene.wsn_variables.clone(),
        music: session.music.clone(),
        wsn_music: scene.wsn_files.as_ref().map(|_| scene.wsn_music.clone()),
        conversation: if outer_effect.is_some() {
            Some(session.conversation.checkpoint_effect()?)
        } else if battle.is_none() {
            if session.conversation.can_checkpoint_capture() {
                Some(session.conversation.checkpoint_capture(&path)?)
            } else { session.conversation.checkpoint()? }
        } else {
            None
        },
        area_selection: session.conversation.selection(),
        battle,
        source_revision,
        selected_card: scene.wsn_selected_card.clone(),
        captures,
    };
    serde_json::to_value(checkpoint).map_err(|error| error.to_string())
}

fn validate_version(value: &Value) -> Result<(), String> {
    if !matches!(value["format"].as_str(), Some("classic" | "wsn")) {
        return Err("unsupported area checkpoint version".into());
    }
    let format = format(value);
    let version = value["version"].as_u64();
    if !matches!(version, Some(v) if v == u64::from(VERSION) || v == u64::from(CAPTURE_VERSION) || v == u64::from(ORDERED_CAPTURE_VERSION) || v == u64::from(PRESENTATION_VERSION) || v == u64::from(FIELD_CARD_POLICY_VERSION))
        && !(format == Format::Wsn && matches!(version, Some(v) if v == u64::from(LEGACY_WSN_VERSION) || v == u64::from(EFFECT_CONTINUATION_VERSION) || v == u64::from(RUNTIME_CHARGE_VERSION) || v == u64::from(PRIORITY_HISTORY_VERSION)))
    {
        return Err("unsupported area checkpoint version".into());
    }
    Ok(())
}

fn validate_effect_version(saved: &Checkpoint) -> Result<(), String> {
    let has_effects = saved.battle.as_ref().is_some_and(AreaBattlePause::has_effects);
    let outer = saved.conversation.as_ref().is_some_and(event::ConversationPause::is_effect);
    let presentation = saved.conversation.as_ref().is_some_and(event::ConversationPause::is_capture)
        || saved.battle.as_ref().is_some_and(AreaBattlePause::has_presentation);
    let new_format = presentation || saved.captures.as_ref().is_some_and(crate::jpdc::SavedCaptures::has_cell_occurrences);
    let runtime_charge = saved.battle.as_ref().is_some_and(AreaBattlePause::has_runtime_charge);
    let runtime_version = saved.version == RUNTIME_CHARGE_VERSION;
    let field_policy = saved.battle.as_ref().is_some_and(AreaBattlePause::has_field_policy);
    let field_version = saved.version == FIELD_CARD_POLICY_VERSION;
    let priority = saved.battle.as_ref().is_some_and(AreaBattlePause::has_priority_history);
    let priority_version = saved.version == PRIORITY_HISTORY_VERSION;
    if priority != priority_version || (field_policy && runtime_charge)
        || (!priority_version && (field_policy != field_version || runtime_charge != runtime_version
            || (!runtime_version && !field_version && (new_format != (saved.version == PRESENTATION_VERSION)
                || (!new_format && has_effects != (saved.version == EFFECT_CONTINUATION_VERSION))))))
        || (outer && !has_effects)
        || (saved.battle.is_some() && saved.conversation.is_some() && !outer)
    {
        return Err("invalid area effect checkpoint version or source".into());
    }
    Ok(())
}

pub(crate) fn inspect_checkpoint(value: &Value) -> Result<(), String> {
    validate_version(value)?;
    let saved = serde_json::from_value::<Checkpoint>(value.clone())
        .map_err(|error| format!("invalid area checkpoint: {error}"))?;
    validate_effect_version(&saved)?;
    crate::scenario_archive::validate_saved_reference(&saved.path, saved.archive_member.as_deref(), saved.archive_revision.as_deref())
}

pub(crate) fn resume(inn: Inn, enable_visual_playback: bool, checkpoint_playback: bool) -> Result<(AreaSession, Value), String> {
    let value = inn
        .checkpoint()
        .ok_or("this inn has no saved area adventure")?;
    validate_version(value)?;
    let format = format(value);
    let mut saved: Checkpoint = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid area checkpoint: {error}"))?;
    validate_effect_version(&saved)?;
    let archive = crate::scenario_archive::saved(&saved.path, value.get("archive_member"), value.get("archive_revision"))?;
    if let Some(archive) = &archive { saved.path = archive.path().to_owned(); }
    saved.inn_state.pin_skin_revision()?;
    if saved.remaining_scene_changes > crate::script_wait::SCENE_CHANGE_LIMIT {
        return Err("invalid checkpoint scene-change count".into());
    }
    if !saved.path.is_absolute() {
        return Err("expected an absolute scenario path in the checkpoint".into());
    }
    if !matches!(saved.version, EFFECT_CONTINUATION_VERSION | PRESENTATION_VERSION | RUNTIME_CHARGE_VERSION | FIELD_CARD_POLICY_VERSION | PRIORITY_HISTORY_VERSION)
        && (matches!(saved.version, CAPTURE_VERSION | ORDERED_CAPTURE_VERSION)
            != saved.captures.is_some()
            || (saved.version == ORDERED_CAPTURE_VERSION)
                != saved
                    .captures
                    .as_ref()
                    .is_some_and(crate::jpdc::SavedCaptures::has_occurrences))
    {
        return Err("invalid JPDC area checkpoint version".into());
    }
    if saved.battle.is_some()
        && saved.source_revision
            != Some(battle_source_revision(&saved.path, format == Format::Wsn)?)
    {
        return Err("the battle scenario changed since suspension".into());
    }
    let (summary, files) = match format {
        Format::Wsn if wsn::is_path(&saved.path) => {
            let files = Rc::new(wsn::Files::open(&saved.path)?);
            (wsn::inspect_files(&files)?, Some(files))
        }
        Format::Classic => (crate::scenario::inspect(&saved.path)?, None),
        _ => return Err("unexpected scenario format in area checkpoint".into()),
    };
    if summary.format != format {
        return Err("the saved scenario format changed".into());
    }
    crate::inn::validate_party(&saved.inn_state.party)?;
    saved.inn_state.validate_adventurers()?;
    let members = saved
        .inn_state
        .party
        .members
        .as_deref_mut()
        .unwrap_or_default();
    if members.len() != saved.status.len()
        || members.len() != saved.members.len()
        || saved
            .status
            .iter()
            .any(|status| status.level == 0 || status.hp() > status.max_hp())
    {
        return Err("invalid party in WSN checkpoint".into());
    }
    for (member, progress) in members.iter_mut().zip(saved.members) {
        if member.skills.len() != progress.skills.len() {
            return Err("invalid member skill count in WSN checkpoint".into());
        }
        member.classic_slot_coupons = progress.slot_coupons;
        for (skill, uses) in member.skills.iter_mut().zip(progress.skills) {
            uses.restore(skill);
        }
    }
    let mut backpack = saved.backpack_skills.into_iter();
    for entry in &mut saved.inn_state.party.backpack {
        if let BackpackCard::NextSkill(skill) = entry {
            backpack
                .next()
                .ok_or("invalid backpack skill count in WSN checkpoint")?
                .restore(skill);
        }
    }
    if backpack.next().is_some() {
        return Err("invalid backpack skill count in WSN checkpoint".into());
    }
    let directory = saved
        .path
        .parent()
        .ok_or("missing WSN scenario directory")?
        .to_owned();
    // The original engines only suspend outside a running event or battle.
    // Keep REIWA's extended mid-interaction checkpoints exact; apply the
    // deliberate legacy marker only when returning to an idle area.
    let mut legacy_redraw = false;
    if crate::debug_rng::get().is_none() && format == Format::Classic && saved.conversation.is_none() && saved.battle.is_none() {
        if let Ok(defaults) = &summary.flags {
            legacy_redraw |= crate::scenario::reset_marked_resume_values(
                &mut saved.flags,
                defaults,
                |value, initial| value.value = initial.value,
            );
        }
        if let Ok(defaults) = &summary.steps {
            legacy_redraw |= crate::scenario::reset_marked_resume_values(
                &mut saved.steps,
                defaults,
                |value, initial| value.value = initial.value,
            );
        }
    }
    let mut scene = Scene::new(Ok(saved.flags));
    if let Some(files) = files {
        scene.wsn_identity = Some([summary.title.clone(), summary.author]);
        scene.party_environment = wsn::PartyEnvironment::read(&files)?;
        scene.wsn_files = Some(files);
    }
    if let Some(environment) = saved.party_environment {
        scene.party_environment = environment;
    }
    let (area_path, (entry, cards)) = crate::open_area(&directory, saved.area, &mut scene)?
        .ok_or("missing area in checkpoint")?;
    scene.wsn_card_layout.saved = saved.card_positions;
    scene.steps = Ok(saved.steps);
    scene.wsn_variables = saved.variants;
    scene.wsn_selected_card = saved.selected_card;
    scene.backgrounds = saved.background;
    scene.party_visible = saved.party_visible;
    scene.visual_playback = saved.visual_playback || enable_visual_playback;
    scene.info_cards = saved.info_cards;
    if let Some(captures) = saved.captures.take() {
        scene.captures = captures.restore(&saved.path)?;
    }
    scene.captures.checkpoint_playback = checkpoint_playback;
    scene.compatibility = event::ClassicCompatibility::load(&directory);
    saved
        .fighters
        .restore(&mut scene, &saved.status, &directory)?;

    let mut conversation = match saved.conversation {
        Some(pause) => pause.restore(
            &entry,
            cards.as_ref().map_err(Clone::clone)?,
            &scene,
            &directory,
            &saved.status,
            &saved.path,
        )?,
        None => event::conversation(Vec::new(), Vec::new()),
    };
    let preserved_selection = if saved.battle.is_some() {
        saved.area_selection
    } else {
        saved.selection
    };
    conversation.set_selection(scene.valid_selection(preserved_selection, &saved.status));
    if legacy_redraw {
        let selected = match conversation.selection() {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        scene.redisplay(&saved.inn_state, &saved.status, selected);
    }
    let runtime = if let Some(battle) = saved.battle.take() {
        Some(battle.restore(
            &area_path,
            &summary.title,
            AreaState {
                scene: scene.clone(),
                inn_state: saved.inn_state.clone(),
                status: saved.status.clone(),
                selected: saved.selection,
            },
            conversation.pending_effect(),
        )?)
    } else {
        None
    };
    let playback: Vec<_> = if let Some(music) = saved.wsn_music {
        music.tracks().cloned().collect()
    } else if format == Format::Wsn && !saved.music.is_empty() {
        vec![crate::wsn_audio::Playback::bgm(&saved.music, 0)]
    } else {
        Vec::new()
    };
    for track in playback {
        crate::wsn_audio::Audio::bgm(track).emit(
            &mut scene.wsn_music,
            &mut conversation.bgm,
            &mut conversation.sounds,
            &mut conversation.audio,
        );
    }
    if format == Format::Classic && !saved.music.is_empty() {
        conversation.bgm.push(saved.music.clone());
    }
    let mut session = AreaSession {
        archive,
        title: summary.title,
        conversation,
        cards,
        scene,
        directory,
        summary_path: saved.path,
        area_path,
        inn_state: saved.inn_state,
        status: saved.status,
        inn: Some(inn),
        battle: None,
        terminal: false,
        wiped_inn: None,
        wait_area_budget: saved.remaining_scene_changes,
        music: saved.music,
        pending_start: None,
        system_variables: None,
    };
    let mut result = if let Some((battle, result)) = runtime {
        let mut result = crate::next_view(&session.title, result, &battle);
        crate::write_area_framing(&session, &mut result);
        session.battle = Some(battle);
        result
    } else {
        crate::view(&session)?
    };
    session.conversation.audio.clear();
    result["scenario_path"] = json!(session.summary_path);
    result["scenario_format"] = json!(format.label());
    Ok((session, result))
}

fn battle_source_revision(path: &std::path::Path, wsn: bool) -> Result<u64, String> {
    use std::fs;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::io::Read;

    let mut records = vec![path.to_owned()];
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
    {
        let directory = path.parent().ok_or("missing scenario directory")?;
        let mut directories = vec![directory.to_owned()];
        let mut visited = 0;
        while let Some(directory) = directories.pop() {
            for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
                visited += 1;
                if visited > 16_384 {
                    return Err("too many files to protect a battle checkpoint".into());
                }
                let entry = entry.map_err(|e| e.to_string())?;
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                let file = entry.path();
                if kind.is_dir() && wsn {
                    directories.push(file);
                } else if kind.is_file()
                    && file != path
                    && (if wsn {
                        file.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
                    } else {
                        file.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
                            || file
                                .file_name()
                                .is_some_and(|name| name.eq_ignore_ascii_case("mode.ini"))
                    })
                {
                    records.push(file);
                }
            }
        }
    }
    records.sort_unstable();
    let mut hash = DefaultHasher::new();
    let mut remaining = 256 * 1024 * 1024;
    let mut buffer = [0; 16384];
    for record in records {
        // Canonical root-relative names, not machine-dependent absolute paths.
        record
            .strip_prefix(path.parent().unwrap_or(path))
            .unwrap_or(&record)
            .hash(&mut hash);
        let mut file = fs::File::open(&record).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size > remaining {
            return Err("battle checkpoint source exceeds the size limit".into());
        }
        size.hash(&mut hash);
        let mut read = 0;
        loop {
            let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            read += count as u64;
            if read > size {
                return Err("battle checkpoint source changed while reading".into());
            }
            hash.write(&buffer[..count]);
        }
        if read != size {
            return Err("battle checkpoint source changed while reading".into());
        }
        remaining -= read;
    }
    Ok(hash.finish())
}
