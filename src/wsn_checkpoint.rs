use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::event::{self, BackpackCard, BackpackSkill, Scene};
use crate::inn::{Inn, InnState};
use crate::scenario::{ClassicStep, Flag};
use crate::scenario_runtime::{BackgroundCell, InfoCard, Selected, WsnFighters};
use crate::skill::MemberStatus;
use crate::{wsn, AreaSession};

const VERSION: u32 = 1;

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
    area: i32,
    inn_state: InnState,
    status: Vec<MemberStatus>,
    members: Vec<MemberProgress>,
    backpack_skills: Vec<SkillUses>,
    selection: Option<Selected>,
    background: Vec<Rc<BackgroundCell>>,
    party_visible: bool,
    info_cards: Vec<InfoCard>,
    fighters: WsnFighters,
    flags: HashMap<String, Flag>,
    steps: HashMap<String, ClassicStep>,
    variants: crate::wsn_expression::Variables,
    music: String,
    #[serde(default)]
    wsn_music: Option<crate::wsn_audio::Music>,
}

pub(crate) fn is_wsn(value: &Value) -> bool {
    value["format"] == "wsn"
}

pub(crate) fn save(session: &mut AreaSession) -> Result<(), String> {
    if session.terminal
        || session.battle.is_some()
        || session.conversation.awaits_choice()
        || session.conversation.ends_scenario()
        || session.conversation.game_over
    {
        return Err("WSN adventures can only be saved in an idle area".into());
    }
    let inn = session
        .inn
        .as_mut()
        .ok_or("saving an adventure requires inn_path")?;
    let scene = &session.scene;
    let checkpoint = Checkpoint {
        format: "wsn".into(),
        version: VERSION,
        path: scene
            .wsn_files
            .as_deref()
            .ok_or("missing WSN scenario path")?
            .path()
            .to_owned(),
        area: scene.area_id,
        inn_state: session.inn_state.clone(),
        status: session.status.clone(),
        members: session
            .inn_state
            .party
            .members
            .iter()
            .flatten()
            .map(|member| MemberProgress {
                slot_coupons: member.classic_slot_coupons,
                skills: member.skills.iter().map(SkillUses::capture).collect(),
            })
            .collect(),
        backpack_skills: session
            .inn_state
            .party
            .backpack
            .iter()
            .filter_map(|entry| match entry {
                BackpackCard::NextSkill(skill) => Some(SkillUses::capture(skill)),
                _ => None,
            })
            .collect(),
        selection: session.conversation.selection(),
        background: scene.backgrounds.clone(),
        party_visible: scene.party_visible,
        info_cards: scene.info_cards.clone(),
        fighters: WsnFighters::capture(scene)?,
        flags: scene.flags.clone()?,
        steps: scene.steps.clone()?,
        variants: scene.wsn_variables.clone(),
        music: session.music.clone(),
        wsn_music: Some(scene.wsn_music.clone()),
    };
    inn.save_checkpoint(serde_json::to_value(checkpoint).map_err(|error| error.to_string())?)
}

pub(crate) fn resume(inn: Inn) -> Result<(AreaSession, Value), String> {
    let value = inn
        .checkpoint()
        .ok_or("this inn has no saved WSN adventure")?;
    if value["version"].as_u64() != Some(u64::from(VERSION)) {
        return Err("unsupported WSN checkpoint version".into());
    }
    let mut saved: Checkpoint = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid WSN checkpoint: {error}"))?;
    if !saved.path.is_absolute() {
        return Err("expected an absolute scenario path in the WSN checkpoint".into());
    }
    if !wsn::is_path(&saved.path) {
        return Err("the saved scenario is not in WSN format".into());
    }
    let files = Rc::new(wsn::Files::open(&saved.path)?);
    let summary = wsn::inspect_files(&files)?;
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
    let mut scene = Scene::new(Ok(saved.flags));
    let (_, cards) =
        wsn::open_area(&files, saved.area, &mut scene)?.ok_or("missing area in WSN checkpoint")?;
    scene.wsn_identity = Some([summary.title.clone(), summary.author]);
    scene.steps = Ok(saved.steps);
    scene.party_environment = wsn::PartyEnvironment::read(&files)?;
    scene.wsn_files = Some(files);
    scene.wsn_variables = saved.variants;
    scene.backgrounds = saved.background;
    scene.party_visible = saved.party_visible;
    scene.info_cards = saved.info_cards;
    scene.compatibility = event::ClassicCompatibility::load(&directory);
    saved.fighters.restore(&mut scene, &saved.status)?;

    let mut conversation = event::conversation(Vec::new(), Vec::new());
    let selected = saved.selection.filter(|selected| match *selected {
        Selected::Party(slot) => saved
            .status
            .get(usize::from(slot))
            .is_some_and(|member| !member.vanished),
        Selected::Companion(id) => scene.companions.selected_status(id).is_some(),
        Selected::Enemy(_) => false,
    });
    conversation.set_selection(selected);
    let playback: Vec<_> = if let Some(music) = saved.wsn_music {
        music.tracks().cloned().collect()
    } else if !saved.music.is_empty() {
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
    let mut session = AreaSession {
        title: summary.title,
        conversation,
        cards,
        scene,
        directory,
        area_path: saved.path,
        inn_state: saved.inn_state,
        status: saved.status,
        inn: Some(inn),
        battle: None,
        terminal: false,
        music: saved.music,
    };
    let mut result = crate::view(&session)?;
    session.conversation.audio.clear();
    result["scenario_path"] = json!(session.area_path);
    Ok((session, result))
}
