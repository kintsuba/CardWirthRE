use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use encoding_rs::SHIFT_JIS;
use serde::{Deserialize, Serialize};

use crate::event_commands::{self, InnRecord, InnRecordCommand, MessageChoices};
use crate::inn::InnState;
use crate::scenario::{ClassicStep, Flag};
use crate::scenario_runtime::{self, BackgroundCell};
use crate::skill::{half_aptitude, Enhancement, LifeStatus, MemberStatus, TimedCondition};
pub(crate) mod talk_portraits;

#[derive(Clone)]
pub struct Conversation {
    tree: Arc<EventTree>,
    current: Option<usize>,
    returns: Vec<EventReturn>,
    jump_depth: usize,
    debug_frame: u64,
    message_actions: usize,
    message_last_wait_actions: usize,
    selected: Option<scenario_runtime::Selected>,
    dialogue_line: Option<(u8, usize)>,
    message_speaker: Option<u8>,
    message_talkers: Vec<talk_portraits::Source>,
    member_selection: Option<Vec<u8>>,
    skill_learning: Option<scenario_runtime::SkillLearning>,
    pending_effect: Option<(scenario_runtime::EventEffect, Option<usize>, usize)>,
    pending_capture: Option<Box<PendingCapture>>,
    pending_wait: Option<(
        crate::script_wait::ScriptWait,
        Option<usize>,
        crate::script_wait::Work,
    )>,
    pub bgm: Vec<String>,
    pub sounds: Vec<String>,
    pub(crate) audio: Vec<crate::wsn_audio::Audio>,
    pub(crate) waits_ms: Vec<u64>,
    completion: Option<bool>,
    pub(crate) game_over: bool,
    pub(crate) area_change: Option<i32>,
    pub(crate) skin_command: Option<crate::skin::SystemCommand>,
}

#[derive(Clone)]
struct PendingCapture {
    origin: usize,
    plan: crate::jpdc::Plan,
    backgrounds: Vec<Rc<BackgroundCell>>,
    next: Option<usize>,
    work: crate::script_wait::Work,
}

#[derive(Clone)]
struct EventReturn {
    tree: Arc<EventTree>,
    next: usize,
    depth: usize,
    debug_frame: u64,
}

struct EventTree {
    source: Option<ConversationSource>,
    event_index:Option<usize>,
    nodes: Vec<Node>,
    roots: Vec<usize>,
}

/// A checkpoint stores only an index into an unchanged source, never
/// interpreter nodes that could be injected through a save file.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub(crate) enum ConversationSource {
    Entry(u64),
    Menu(usize, u64),
    Package(i32, u64),
}

pub(crate) fn conversation_stamp(bytes: &[u8]) -> u64 {
    // Stable FNV-1a detects source changes across process and application updates.
    // This is an integrity check for indexing engine-parsed content, not a signature.
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[derive(Deserialize, Serialize)]
pub(crate) struct ConversationPause {
    tree: ConversationSource,
    current: usize,
    returns: Vec<(ConversationSource, usize, usize)>,
    jump_depth: usize,
    #[serde(default)]
    message_actions: usize,
    #[serde(default)]
    message_last_wait_actions: usize,
    dialogue_line: Option<(u8, usize)>,
    message_speaker: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    message_talkers: Vec<talk_portraits::Source>,
    member_selection: Option<Vec<u8>>,
    #[serde(default)]
    skill_learning: Option<scenario_runtime::SkillLearning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect: Option<AreaEffectPause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<AreaCapturePause>,
}

#[derive(Deserialize, Serialize)]
struct AreaEffectPause {
    next: Option<usize>,
}

#[derive(Deserialize, Serialize)]
struct AreaCapturePause {
    plan: crate::jpdc::SavedPlan,
    backgrounds: Vec<Rc<BackgroundCell>>,
    next: Option<usize>,
    work: crate::script_wait::SavedWork,
}


impl Conversation {
    pub(crate) fn coverage_paths(&self)->Vec<Vec<usize>>{(0..self.tree.nodes.len().min(4096)).filter_map(|id|trace_classic_editor_path(&self.tree,id)).collect()}

    pub(crate) fn set_event_index(&mut self,index:usize){Arc::get_mut(&mut self.tree).expect("newly parsed event tree").event_index=Some(index);}
    pub(crate) fn set_source(&mut self, source: ConversationSource) {
        Arc::get_mut(&mut self.tree)
            .expect("newly parsed event tree")
            .source = Some(source);
    }

    pub(crate) fn prepare_initial_background(&mut self, scene: &mut Scene, cells: Vec<Rc<BackgroundCell>>) {
        if !cells.iter().any(|cell| cell.effect_recipe_path().is_some()) {
            scenario_runtime::compose_background(&mut scene.backgrounds, &cells, false);
            return;
        }
        // The initial load is a source-derived head, not part of the author's
        // event. It must complete before the first entry command is executed.
        let tree = Arc::get_mut(&mut self.tree).expect("unshared entry event");
        let id = tree.nodes.len();
        tree.nodes.push(Node {
            name: String::new(), kind: Kind::InitialBackground(cells),
            children: self.current.into_iter().collect(), selection_columns: 1,
            message_layout: Default::default(), message_layers: Vec::new(),
        });
        tree.roots.insert(0, id);
        self.current = Some(id);
    }

    pub(crate) fn initial_background_pending(&self) -> bool {
        self.pending_capture.as_ref().is_some_and(|capture| self.tree.nodes.get(capture.origin)
            .is_some_and(|node| matches!(node.kind, Kind::InitialBackground(_))))
    }

    pub(crate) fn can_checkpoint(&self) -> bool {
        !self.game_over
            && !self.ends_scenario()
            && self.area_change.is_none()
            && self.pending_effect.is_none()
            && self.pending_wait.is_none()
            && self.pending_capture.is_none()
            && self.current.is_none_or(|_| {
                self.awaits_choice()
                    && self.tree.source.is_some()
                    && self.returns.iter().all(|frame| frame.tree.source.is_some())
            })
    }

    pub(crate) fn can_checkpoint_effect(&self) -> bool {
        self.pending_effect.as_ref().is_some_and(|(effect, next, index)| {
            effect.ignites()
                && self.current.is_none()
                && self.tree.source.is_some()
                && self.returns.iter().all(|frame| frame.tree.source.is_some())
                && self.tree.nodes.get(*index).is_some_and(|node| {
                    matches!(node.kind, Kind::Effect(_))
                        && next.is_none_or(|id| node.children.contains(&id))
                })
                && !self.game_over
                && !self.ends_scenario()
                && self.area_change.is_none()
                && self.pending_wait.is_none()
                && self.pending_capture.is_none()
        })
    }

    pub(crate) fn can_checkpoint_capture(&self) -> bool {
        self.pending_capture.as_ref().is_some_and(|capture| {
            self.current.is_none() && self.tree.source.is_some()
                && self.returns.iter().all(|frame| frame.tree.source.is_some())
                && self.tree.nodes.get(capture.origin).is_some_and(|node| {
                    matches!(node.kind, Kind::InitialBackground(_) | Kind::ChangeBackground(_) | Kind::WsnBackground(_)
                        | Kind::WsnReplaceBackground { .. } | Kind::Redisplay)
                        && capture.next.is_none_or(|id| node.children.contains(&id))
                })
                && !self.game_over && !self.ends_scenario() && self.area_change.is_none()
                && self.pending_effect.is_none() && self.pending_wait.is_none()
        })
    }

    pub(crate) fn checkpoint_capture(&self, scenario: &Path) -> Result<ConversationPause, String> {
        if !self.can_checkpoint_capture() {
            return Err("this background capture cannot be suspended safely".into());
        }
        let capture = self.pending_capture.as_ref().unwrap();
        let mut saved = self.pause(capture.origin, None);
        saved.capture = Some(AreaCapturePause {
            plan: capture.plan.checkpoint(scenario)?,
            backgrounds: capture.backgrounds.clone(),
            next: capture.next,
            work: crate::script_wait::SavedWork::capture(&capture.work),
        });
        Ok(saved)
    }

    pub(crate) fn checkpoint_effect(&self) -> Result<ConversationPause, String> {
        if !self.can_checkpoint_effect() {
            return Err("this area effect cannot be suspended safely".into());
        }
        let (_, next, index) = self.pending_effect.as_ref().unwrap();
        Ok(self.pause(*index, Some(AreaEffectPause { next: *next })))
    }

    pub(crate) fn checkpoint(&self) -> Result<Option<ConversationPause>, String> {
        if !self.can_checkpoint() {
            return Err("this event cannot be suspended safely".into());
        }
        Ok(self.current.map(|current| self.pause(current, None)))
    }

    fn pause(&self, current: usize, effect: Option<AreaEffectPause>) -> ConversationPause {
        ConversationPause {
            tree: self.tree.source.unwrap(),
            current,
            returns: self
                .returns
                .iter()
                .map(|frame| (frame.tree.source.unwrap(), frame.next, frame.depth))
                .collect(),
            jump_depth: self.jump_depth,
            message_actions: self.message_actions,
            message_last_wait_actions: self.message_last_wait_actions,
            dialogue_line: self.dialogue_line,
            message_speaker: self.message_speaker,
            message_talkers: self.message_talkers.clone(),
            member_selection: self.member_selection.clone(),
            skill_learning: self.skill_learning.clone(),
            effect,
            capture: None,
        }
    }
}

impl ConversationPause {
    pub(crate) fn is_effect(&self) -> bool {
        self.effect.is_some()
    }

    pub(crate) fn is_capture(&self) -> bool { self.capture.is_some() }

    pub(crate) fn restore(
        self,
        entry: &Conversation,
        cards: &[crate::cards::Card],
        scene: &Scene,
        directory: &Path,
        status: &[MemberStatus],
        scenario: &Path,
    ) -> Result<Conversation, String> {
        use ConversationSource::*;
        if self.returns.len() > crate::script_wait::EVENT_CALL_DEPTH_LIMIT
            || self.jump_depth > crate::script_wait::EVENT_CALL_DEPTH_LIMIT
        {
            return Err("invalid conversation call stack in checkpoint".into());
        }
        if !crate::script_wait::valid_event_budget(
            self.message_actions, self.message_last_wait_actions,
        ) {
            return Err("invalid conversation action count in checkpoint".into());
        }
        let mut budget = ClassicPackageWork::default();
        let mut restored = HashMap::<ConversationSource, Arc<EventTree>>::new();
        let mut load = |source: ConversationSource| -> Result<Arc<EventTree>, String> {
            if let Some(tree) = restored.get(&source) {
                return Ok(tree.clone());
            }
            let conversation = match source {
                Entry(_) => Some(entry.clone()),
                Menu(id, _) => cards.get(id).and_then(|c| c.click.clone()),
                Package(id, _) => match scene.wsn_files.as_deref() {
                    Some(files) => crate::wsn::read_package(files, id)?,
                    None => scene.classic_packages.load(directory, id, &mut budget)?,
                },
            };
            let tree = conversation
                .map(|conversation| conversation.tree)
                .filter(|tree| tree.source == Some(source))
                .ok_or("the scenario event changed since suspension")?;
            restored.insert(source, tree.clone());
            Ok(tree)
        };
        let tree = load(self.tree)?;
        let node = tree
            .nodes
            .get(self.current)
            .ok_or("invalid paused event index")?;
        let slot_valid = |slot: u8| usize::from(slot) < status.len();
        let valid = match (&node.kind, &self.member_selection, self.dialogue_line) {
            (Kind::SelectMember { random: false, .. }, Some(slots), None) => {
                slots.len() <= status.len() && slots.iter().copied().all(slot_valid)
            }
            (Kind::Dialogue(_, lines), None, Some((slot, line))) => {
                slot_valid(slot) && line < lines.len()
            }
            (Kind::Message(..), None, None) => true,
            _ => false,
        };
        let pending_effect = if let Some(saved) = &self.effect {
            let Kind::Effect(effect) = &node.kind else {
                return Err("invalid paused area effect source".into());
            };
            if !effect.ignites()
                || saved.next.is_some_and(|id| !node.children.contains(&id))
                || self.member_selection.is_some()
                || self.dialogue_line.is_some()
                || self.skill_learning.is_some()
                || self.message_speaker.is_some()
                || !self.message_talkers.is_empty()
            {
                return Err("invalid paused area effect continuation".into());
            }
            Some((effect.clone(), saved.next, self.current))
        } else {
            None
        };
        let pending_capture = if let Some(saved) = self.capture {
            if pending_effect.is_some()
                || !matches!(node.kind, Kind::InitialBackground(_) | Kind::ChangeBackground(_) | Kind::WsnBackground(_)
                    | Kind::WsnReplaceBackground { .. } | Kind::Redisplay)
                || saved.next.is_some_and(|id| !node.children.contains(&id))
                || self.member_selection.is_some() || self.dialogue_line.is_some()
                || self.skill_learning.is_some() || self.message_speaker.is_some()
                || !self.message_talkers.is_empty()
            {
                return Err("invalid paused background capture source".into());
            }
            Some(Box::new(PendingCapture {
                origin: self.current, plan: saved.plan.restore(scenario)?,
                backgrounds: saved.backgrounds, next: saved.next, work: saved.work.restore()?,
            }))
        } else {
            None
        };
        let valid = if pending_effect.is_some() || pending_capture.is_some() {
            true
        } else if let Some(learning) = &self.skill_learning {
            matches!(node.kind, Kind::SkillCard { .. })
                && learning.remaining > 0
                && self.member_selection.is_none()
                && self.dialogue_line.is_none()
        } else {
            valid
        };
        if !valid || self.message_speaker.is_some_and(|slot| !slot_valid(slot)) {
            return Err("invalid pending conversation state".into());
        }
        if !self.message_talkers.is_empty()
            && !talk_portraits::valid_sources(
                &node.message_layers,
                &self.message_talkers,
                status.len(),
            )
        {
            return Err("invalid paused message portraits".into());
        }
        let returns = self
            .returns
            .into_iter()
            .map(|(source, next, depth)| {
                let tree = load(source)?;
                if next >= tree.nodes.len() || depth >= self.jump_depth {
                    return Err("invalid conversation return in checkpoint".into());
                }
                Ok(EventReturn { tree, next, depth, debug_frame: crate::debug_step::frame_id() })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut conversation = conversation_from_tree(tree);
        conversation.current = (pending_effect.is_none() && pending_capture.is_none()).then_some(self.current);
        conversation.pending_effect = pending_effect;
        conversation.pending_capture = pending_capture;
        conversation.returns = returns;
        conversation.jump_depth = self.jump_depth;
        conversation.message_actions = self.message_actions;
        conversation.message_last_wait_actions = self.message_last_wait_actions;
        conversation.dialogue_line = self.dialogue_line;
        conversation.message_speaker = self.message_speaker;
        conversation.message_talkers = self.message_talkers;
        conversation.member_selection = self.member_selection;
        conversation.skill_learning = self.skill_learning;
        Ok(conversation)
    }
}

#[derive(Clone)]
pub(crate) struct Scene {
    pub(crate) area_id: i32,
    pub(crate) classic_packages: ClassicPackages,
    pub(crate) wsn_files: Option<Rc<crate::wsn::Files>>,
    pub(crate) wsn_identity: Option<[String; 2]>,
    pub(crate) party_environment: crate::wsn::PartyEnvironment,
    pub(crate) wsn_music: crate::wsn_audio::Music,
    pub(crate) wsn_selected_card: Option<scenario_runtime::WsnSelectedCard>,
    pub(crate) wsn_card_layout: crate::wsn_card_move::Layout,
    pub(crate) wsn_variables: crate::wsn_expression::Variables,
    pub(crate) flags: Result<HashMap<String, Flag>, String>,
    pub(crate) steps: Result<HashMap<String, ClassicStep>, String>,
    pub(crate) backgrounds: Vec<Rc<BackgroundCell>>,
    pub(crate) party_visible: bool,
    pub(crate) visual_playback: bool,
    pub(crate) yield_waits: bool,
    pub(crate) capture_stage: bool,
    pub(crate) captures: crate::jpdc::Captures,
    pub(crate) visual_events: Vec<serde_json::Value>,
    pub(crate) companions: scenario_runtime::Companions,
    pub(crate) party_beasts: scenario_runtime::PartyBeasts,
    pub(crate) info_cards: Vec<scenario_runtime::InfoCard>,
    pub(crate) compatibility: ClassicCompatibility,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ClassicCompatibility {
    pub(crate) cancel_before_redisposition: bool,
    pub(crate) keep_companions: bool,
    pub(crate) engine_1_20_or_earlier: bool,
    pub(crate) jpdc_before_1_30: bool,
    pub(crate) old_dialogue_palette: bool,
}

impl ClassicCompatibility {
    pub(crate) fn card_layer(&self, explicit: Option<u32>) -> u32 {
        explicit.unwrap_or(if self.engine_1_20_or_earlier { 300 } else { 100 })
    }

    pub(crate) fn load(directory: &Path) -> Self {
        let Ok(bytes) = fs::read(directory.join("mode.ini")) else {
            return Self::default();
        };
        let Ok(text) = std::str::from_utf8(&bytes)
            .map(str::to_owned)
            .or_else(|_| decode(&bytes))
        else {
            return Self::default();
        };
        let mut rules = Self::default();
        let mut compatibility = false;
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if let Some(section) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
                compatibility = section.0 == "Compatibility";
            } else if compatibility {
                if let Some((key, value)) = line.split_once(['=', ':']) {
                    let value = value.trim();
                    if key.trim().eq_ignore_ascii_case("engine") {
                        if let Ok(version) = value.parse::<f32>() {
                            rules.keep_companions = version <= 1.50;
                            rules.engine_1_20_or_earlier = version <= 1.20;
                            rules.jpdc_before_1_30 = version < 1.30;
                            rules.old_dialogue_palette = version < 1.30;
                        }
                    } else if key
                        .trim()
                        .eq_ignore_ascii_case("enableVanishMemberCancellation")
                    {
                        rules.cancel_before_redisposition =
                            value == "1" || value.eq_ignore_ascii_case("true");
                    }
                }
            }
        }
        rules
    }

    pub(crate) fn status(self, condition: LifeStatus) -> LifeStatus {
        use crate::skill::Mentality::Sleep;

        if !self.engine_1_20_or_earlier {
            return condition;
        }
        match condition {
            LifeStatus::Poisoned => LifeStatus::Mentality(Sleep),
            LifeStatus::Mentality(Sleep) => LifeStatus::Timed(TimedCondition::Bind),
            LifeStatus::Timed(TimedCondition::Bind) => LifeStatus::Paralyzed,
            LifeStatus::Paralyzed => LifeStatus::Poisoned,
            _ => condition,
        }
    }
}

impl Scene {
    pub(crate) fn valid_selection(
        &self,
        selected: Option<scenario_runtime::Selected>,
        status: &[MemberStatus],
    ) -> Option<scenario_runtime::Selected> {
        selected.filter(|&cast| match cast {
            scenario_runtime::Selected::Party(slot) => status
                .get(usize::from(slot))
                .is_some_and(|status| !status.vanished),
            scenario_runtime::Selected::Companion(id) => {
                self.companions.selected_status(id).is_some()
            }
            scenario_runtime::Selected::Enemy(_) => false,
        })
    }

    pub(crate) fn new(flags: Result<HashMap<String, Flag>, String>) -> Self {
        Self {
            area_id: 0,
            classic_packages: Default::default(),
            wsn_files: None,
            wsn_identity: None,
            party_environment: Default::default(),
            wsn_music: Default::default(),
            wsn_selected_card: None,
            wsn_card_layout: Default::default(),
            wsn_variables: HashMap::new(),
            flags,
            steps: Ok(HashMap::new()),
            backgrounds: Vec::new(),
            party_visible: true,
            visual_playback: false,
            yield_waits: false,
            capture_stage: false,
            captures: Default::default(),
            visual_events: Vec::new(),
            companions: scenario_runtime::Companions::default(),
            party_beasts: scenario_runtime::PartyBeasts::new(),
            info_cards: Vec::new(),
            compatibility: ClassicCompatibility::default(),
        }
    }

    pub(crate) fn redisplay(
        &mut self,
        inn: &InnState,
        status: &[MemberStatus],
        selected: Option<u8>,
    ) {
        scenario_runtime::redisplay_backgrounds(
            &mut self.backgrounds,
            &scenario_runtime::BackgroundVariables {
                flags: self.flags.as_ref().ok(),
                steps: self.steps.as_ref().ok(),
                common: self.wsn_files.as_ref().map(|_| &self.wsn_variables),
            },
            |text| {
                scenario_runtime::classic_background_names(
                    text,
                    inn,
                    status,
                    selected,
                    selected.and_then(|slot| inn.party.member_name(slot)),
                    None,
                )
            },
        );
    }
}

pub const MAX_PARTY_MONEY: u32 = 9_999_999;

fn is_false(value: &bool) -> bool { !*value }

#[derive(Clone, Deserialize, Serialize)]
pub struct Party {
    pub money: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) levelup_suspended: bool,
    pub backpack: Vec<BackpackCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<Member>>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Member {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source_profile: Option<Arc<SourceProfile>>,
    pub name: Option<String>,
    pub coupons: BTreeMap<String, i32>,
    /// Live title order for WSN indexed lookup; older saves use source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) coupon_order: Vec<String>,
    #[serde(skip)]
    pub(crate) classic_slot_coupons: [Option<bool>; 6],
    #[serde(default, skip_serializing_if = "no_pocket_holds")]
    pub(crate) auto_hold_pockets: [bool; 2],
    /// Cards released by manual level regulation, in removal order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) level_card_memories: Vec<(String, [u8; 32])>,
    /// The Py skin can rename only the first temporary party-number title.
    /// Persist the alias in a checkpoint so a resumed event does not change meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) first_slot_coupon: Option<String>,
    #[serde(
        default = "default_member_level",
        skip_serializing_if = "is_default_member_level"
    )]
    pub level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) registration: Option<crate::inn::Registration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) aptitudes: Option<MemberAptitudes>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) classic_attachments: Vec<Rc<[u8]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) wsn_attachments: Vec<BackpackItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) next_attachments: Vec<Rc<[u8]>>,
    #[serde(default, skip_serializing_if = "owned_materials::AttachmentMaterials::is_empty")]
    pub(crate) binary_attachment_materials: owned_materials::AttachmentMaterials,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<BackpackSkill>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EquippedItem>,
}

pub(crate) fn no_pocket_holds(holds: &[bool; 2]) -> bool { !holds.iter().any(|&hold| hold) }

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct SourceProfile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) portraits: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) portrait_layers: Vec<crate::wsn_art::Layer>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) description: String,
    // Original order and duplicates are archival. Game checks use Member::coupons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) original_coupons: Vec<(String, i32)>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct MemberAptitudes {
    // Binary order: dexterity, agility, intelligence, strength, vitality, mind.
    pub(crate) physical: [i32; 6],
    // Aggressive, cheerful, brave, cautious, trickish.
    pub(crate) mental: [i32; 5],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) life: Option<LifeAdjustment>,
    #[serde(default, skip_serializing_if = "InnateTraits::is_default")]
    pub(crate) innate: InnateTraits,
    #[serde(default, skip_serializing_if = "GrowthCoefficients::is_default")]
    pub(crate) growth: GrowthCoefficients,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct GrowthCoefficients {
    pub(crate) level: f64,
    pub(crate) ep: i32,
}
impl Default for GrowthCoefficients {
    fn default() -> Self { Self { level: 1.0, ep: 10 } }
}
impl GrowthCoefficients {
    pub(crate) fn is_default(&self) -> bool { *self == Self::default() }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.level.is_finite() || self.level <= 0.0 || self.level > 10_000.0 {
            return Err("invalid growth level coefficient".into());
        }
        Ok(())
    }
}

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct InnateTraits {
    // Same ordering as BattleProfile and the ten Classic adventurer flags.
    pub(crate) flags: u8,
    pub(crate) weaknesses: u8,
    pub(crate) avoidance: i32,
    pub(crate) resistance: i32,
    pub(crate) defense: i32,
}

impl InnateTraits {
    pub(crate) fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

pub(crate) fn member_numeric_view(member: &Member, status: Option<&MemberStatus>) -> serde_json::Value {
    let mut view = serde_json::json!({});
    if let Some(values) = &member.aptitudes {
        let [dexterity, agility, intelligence, strength, vitality, mind] = values.physical;
        let [aggressive, cheerful, brave, cautious, trickish] = values.mental;
        view["physical"] = serde_json::json!({"dexterity": dexterity, "agility": agility,
            "intelligence": intelligence, "strength": strength, "vitality": vitality, "mind": mind});
        view["mental"] = serde_json::json!({"aggressive": aggressive, "cheerful": cheerful,
            "brave": brave, "cautious": cautious, "trickish": trickish});
        view["innate"] = serde_json::json!({"avoidance": values.innate.avoidance,
            "resistance": values.innate.resistance, "defense": values.innate.defense});
    }
    if let Some(status) = status {
        view["status"] = status.numeric_view();
    }
    view
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct LifeAdjustment {
    level: u8,
    maximum: u32,
    pub(crate) coefficient: f64,
}

impl MemberAptitudes {
    fn base_life(&self, level: u8) -> u32 {
        let vitality = self.physical[4].clamp(1, 65536) as u32;
        let mind = self.physical[5].clamp(1, 65536) as u32;
        ((vitality + 8) * (u32::from(level) + 1) + mind) / 2
    }

    pub(crate) fn import_life(&mut self, level: u8, maximum: u32, coefficient: Option<f64>) {
        let base = self.base_life(level);
        let coefficient = coefficient
            .filter(|c| c.is_finite() && *c > 0.0)
            .unwrap_or_else(|| f64::from(maximum) / f64::from(base));
        self.life = (maximum != base || coefficient != 1.0).then_some(LifeAdjustment {
            level,
            maximum,
            coefficient,
        });
    }

    pub(crate) fn max_life(&self, level: u8) -> Result<u32, String> {
        self.growth.validate()?;
        let base = self.base_life(level);
        let Some(life) = &self.life else {
            return Ok(base);
        };
        if life.level == 0
            || life.maximum == 0
            || !life.coefficient.is_finite()
            || life.coefficient <= 0.0
        {
            return Err("invalid maximum life adjustment".into());
        }
        // Preserve the source value exactly. Never derive a new coefficient from rounded HP.
        if level == life.level {
            return Ok(life.maximum);
        }
        let adjusted = (f64::from(base) * life.coefficient).round_ties_even();
        if adjusted > f64::from(u32::MAX) {
            return Err("adjusted maximum life exceeds the supported range".into());
        }
        Ok((adjusted as u32).max(1))
    }

    pub(crate) fn aptitude(&self, physical: i32, mental: i32) -> i32 {
        let base = self.physical[physical as usize].clamp(0, 65536);
        let modifier = self.mental[mental.unsigned_abs() as usize - 1].clamp(-65536, 65536);
        (base + modifier * mental.signum()).clamp(-65536, 65536)
    }
}

pub(crate) fn default_member_level() -> u8 {
    1
}

fn is_default_member_level(level: &u8) -> bool {
    *level == default_member_level()
}

impl Member {
    pub(crate) fn ordered_coupon_names(&self) -> Vec<&str> {
        let source = self.source_profile.as_ref().map(|p| &p.original_coupons[..]).unwrap_or_default();
        if self.coupon_order.is_empty() {
            ordered_coupon_names(&self.coupons, source.iter().map(|(name, _)| name.as_str()))
        } else {
            ordered_coupon_names(&self.coupons, self.coupon_order.iter().map(String::as_str))
        }
    }

    pub(crate) fn reversed(&self) -> bool {
        self.coupons.contains_key("：Ｒ")
    }

    pub(crate) fn slot_coupon_index(&self, name: &str) -> Option<usize> {
        if let Some(first) = &self.first_slot_coupon {
            if name == first { return Some(0); }
            if name == SLOT_COUPONS[0] { return None; }
        }
        SLOT_COUPONS.iter().position(|coupon| *coupon == name)
    }

    pub(crate) fn change_coupon(&mut self, name: &str, value: Option<i32>) {
        if let Some(index) = self.slot_coupon_index(name) {
            self.classic_slot_coupons[index] = Some(value.is_some());
        } else {
            self.coupon_order = self.ordered_coupon_names().into_iter().map(str::to_owned).collect();
            update_coupon_order(&mut self.coupon_order, name, value.is_some());
            change_classic_coupon(&mut self.coupons, name, value);
        }
    }

    pub(crate) fn equipped_card_count(&self) -> usize {
        self.skills.len()
    }

    pub(crate) fn pocket_capacity(&self) -> usize {
        item_pocket_capacity(self.level)
    }
}

pub(crate) fn item_pocket_capacity(level: u8) -> usize {
    (usize::from(level).div_ceil(2) + 2).min(10)
}

#[derive(Clone, Deserialize, Serialize)]
pub struct BackpackItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) materials: Option<owned_materials::MaterialSet>,
    pub id: i32,
    pub name: String,
    pub quantity: u32,
    pub origin: PathBuf,
    #[serde(default, skip_serializing_if = "<[u8]>::is_empty")]
    pub classic_wid: Arc<[u8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) wsn: Option<WsnItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) remaining_uses: Option<u32>,
}

pub(crate) mod owned_materials;

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub(crate) struct WsnItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) materials: Option<owned_materials::MaterialSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) image_layers: Vec<crate::wsn_art::Layer>,
    pub(crate) xml: Arc<str>,
    pub(crate) image: Arc<[u8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scenario: Option<[String; 2]>,
    #[serde(
        default,
        skip_serializing_if = "crate::wsn_variables::SavedValues::is_empty"
    )]
    pub(crate) variables: crate::wsn_variables::SavedValues,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum EquippedItem {
    Next(NextCardStack),
    Classic(BackpackItem),
}

impl EquippedItem {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Next(card) => &card.name,
            Self::Classic(card) => &card.name,
        }
    }

    pub(crate) fn remaining_uses(&self) -> Option<u32> {
        match self {
            Self::Next(card) => card.remaining_uses,
            Self::Classic(card) => card.remaining_uses,
        }
    }

    pub(crate) fn set_remaining_uses(&mut self, uses: u32) {
        match self {
            Self::Next(card) => card.remaining_uses = Some(uses),
            Self::Classic(card) => card.remaining_uses = Some(uses),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackpackCard {
    ClassicItem(BackpackItem),
    NextSkill(BackpackSkill),
    NextItem(NextCardStack),
    NextBeast(NextCardStack),
    ClassicBeast(BackpackItem),
}

#[derive(Clone, Deserialize, Serialize)]
pub struct NextCardStack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) materials: Option<owned_materials::MaterialSet>,
    pub id: u32,
    pub name: String,
    pub quantity: u32,
    pub origin: PathBuf,
    pub next_wid: Arc<[u8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) remaining_uses: Option<u32>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct BackpackSkill {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) materials: Option<owned_materials::MaterialSet>,
    pub id: u32,
    pub name: String,
    pub origin: PathBuf,
    #[serde(rename = "next_wid")]
    pub wid: Arc<[u8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) wsn: Option<WsnItem>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) learned: bool,
    #[serde(skip)]
    pub(crate) remaining_uses: Option<u8>,
    #[serde(skip)]
    pub(crate) return_uses: Option<(usize, u8)>,
}

pub(crate) struct Node {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) children: Vec<usize>,
    pub(crate) selection_columns: u32,
    pub(crate) message_layout: MessageLayout,
    pub(crate) message_layers: Vec<talk_portraits::Spec>,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize)]
pub(crate) struct MessageLayout {
    pub(crate) centering_x: bool,
    pub(crate) centering_y: bool,
    pub(crate) boundary_check: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) monospace: bool,
}

impl MessageLayout {
    pub(crate) fn add_to(self, view: &mut serde_json::Value) {
        if self != Self::default() {
            view["message_layout"] = serde_json::json!(self);
        }
    }
}

pub(crate) enum Kind {
    Start,
    Battle(u32),
    ChangeArea(i32),
    WsnChangeEnvironment(crate::wsn::EnvironmentChange),
    BreakEffect { consume: bool },
    SkinPost(String, String),
    Music(String),
    Sound(String),
    WsnAudio(crate::wsn_audio::Audio),
    Wait(i32),
    ElapseTime,
    SelectMember {
        all: bool,
        random: bool,
    },
    SelectRatedMember(RatedMemberSelection),
    BranchFlag(String),
    BranchRandom(u32),
    WsnMultiRandom,
    SelectRandomCast(ClassicRandomCast),
    BranchKeycode {
        scope: u8,
        category: scenario_runtime::KeycodeCategory,
        keycode: String,
    },
    BranchAbility(AbilityCheck),
    CheckFlag(String),
    ChangeFlag(String, Option<bool>),
    SubstituteFlag(String, String),
    WsnSubstituteFlag(String, String),
    CompareFlags(String, String),
    WsnCompareFlags(String, String),
    BranchPartyNumber(i32),
    BranchCast(i32),
    WsnJoinCast(u32, scenario_runtime::CompanionStart),
    BranchInfo(u32),
    GiveInfo(u32),
    RemoveInfo(u32),
    ChangeCast {
        id: i32,
        join: bool,
    },
    BranchStep(String),
    BranchStepThreshold(String, i32),
    SubstituteStep(String, String),
    CompareSteps(String, String),
    CheckStep(String, i32, StepComparison),
    ChangeStep(String, StepChange),
    WsnSubstituteStep(String, String),
    Local {
        target: String,
        call: bool,
    },
    Package {
        id: i32,
        call: bool,
    },
    ChangeBackground(Vec<Rc<BackgroundCell>>),
    InitialBackground(Vec<Rc<BackgroundCell>>),
    WsnBackground(Vec<crate::wsn::Background>),
    WsnMoveBackground(crate::wsn::BackgroundMove),
    WsnMoveCard(crate::wsn_card_move::CardMove),
    WsnReplaceBackground {
        name: String,
        cells: Vec<crate::wsn::Background>,
        ignore_effect_booster: bool,
    },
    Redisplay,
    PartyVisibility(bool),
    BranchMoney(i32),
    BranchCoupon {
        name: String,
        scope: u8,
    },
    ChangeCoupon {
        name: String,
        value: Option<i32>,
        scope: u8,
    },
    ChangeWsnCouponHolders {
        holding: String,
        name: String,
        value: Option<i32>,
    },
    InnRecord(InnRecordCommand),
    ChangeMoney(i64),
    Effect(scenario_runtime::EventEffect),
    GetItem {
        id: i32,
        quantity: i32,
        scope: u8,
    },
    SkillCard {
        operation: scenario_runtime::CardOperation,
        id: u32,
        quantity: u32,
        scope: u8,
    },
    BeastCard {
        operation: scenario_runtime::CardOperation,
        id: u32,
        quantity: u32,
        scope: u8,
    },
    WsnCouponBranch(scenario_runtime::WsnCouponBranch),
    ChangeWsnExpandedCoupon(scenario_runtime::WsnCouponChange),
    WsnKeycodeBranch(scenario_runtime::WsnKeycodeBranch),
    WsnCardBranch(scenario_runtime::WsnCardBranch),
    LoseWsnSelectedCard(scenario_runtime::WsnCardKind),
    SearchItem {
        remove: bool,
        id: u32,
        quantity: u32,
        scope: u8,
    },
    Message(String, String),
    Dialogue(DialogueSpeaker, Vec<DialogueLine>),
    End {
        complete: bool,
    },
    BadEnd,
    BranchIsBattle,
    BranchArea,
    BranchBattle,
    WsnBranchBattle,
    BranchLevel {
        average: bool,
        minimum: i32,
    },
    BranchStatus(LifeStatus, StatusTarget, bool),
    BranchRound(i32, std::cmp::Ordering),
    Blocked(u8),
    WsnUnsupported(String),
    SetWsnVariable(crate::wsn_expression::Assignment),
    ChangeEffectTargets {
        scope: scenario_runtime::EffectTargetScope,
        holding: String,
        add: bool,
    },
    BranchWsnVariable(String),
    CheckWsnVariable(String),
}

#[derive(Clone, Copy)]
pub(crate) enum StatusTarget {
    Selected,
    AnyPartyMember,
    AllPartyMembers,
}

impl StatusTarget {
    fn read(scope: u8) -> Result<Self, String> {
        match scope {
            0 | 3 => Ok(Self::Selected),
            1 | 4 => Ok(Self::AnyPartyMember),
            2 | 5 | 6 => Ok(Self::AllPartyMembers),
            _ => Err(format!("unsupported classic status scope {scope}")),
        }
    }

    pub(crate) fn party_branch(
        self,
        condition: LifeStatus,
        invert: bool,
        status: &[MemberStatus],
        members: Option<&[Member]>,
        selected: &mut Option<scenario_runtime::Selected>,
    ) -> bool {
        let candidates = classic_member_candidates(status, members, true);
        let any = matches!(self, Self::AnyPartyMember);
        let decisive = candidates
            .iter()
            .copied()
            .find(|&slot| (status[usize::from(slot)].matches_life_status(condition) ^ invert) == any);
        if let Some(slot) = decisive {
            *selected = Some(scenario_runtime::Selected::Party(slot));
            any
        } else {
            !any && !candidates.is_empty()
        }
    }
}

pub(crate) fn read_round_comparison(value: u8) -> Result<std::cmp::Ordering, String> {
    use std::cmp::Ordering;

    match value {
        0 => Ok(Ordering::Equal),
        1 => Ok(Ordering::Less),
        2 => Ok(Ordering::Greater),
        _ => Err(format!("unsupported round comparison {value}")),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AbilityCheck {
    level: i32,
    target: u8,
    pub(crate) physical: i32,
    pub(crate) mental: i32,
}

impl AbilityCheck {
    pub(crate) fn new(level: i32, target: u8, physical: i32, mental: i32) -> Self {
        Self {
            level,
            target,
            physical,
            mental,
        }
    }

    pub(crate) fn uses_selected(self) -> bool {
        matches!(self.target, 0 | 3)
    }

    pub(crate) fn roll(self, member: &MemberStatus, aptitude: i32) -> Option<bool> {
        let condition = if matches!(self.target, 3..=5) {
            LifeStatus::Alive
        } else {
            LifeStatus::Active
        };
        if !member.matches_life_status(condition) {
            if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("ability",serde_json::Value::Null,serde_json::json!({"reason":"ineligible","member_level":member.level,"required_level":self.level}));}
            return None;
        }
        let dice =
            || i64::from(2 + scenario_runtime::random_below(6) + scenario_runtime::random_below(6));
        let rolled = dice();
        let mut opposing = None;
        let mut correction = None;
        let result=match rolled {
            12 => true,
            2 => false,
            _ => {
                let aptitude = aptitude + member.enhancement(Enhancement::Action);
                let bonus = i64::from(half_aptitude(aptitude));
                let other=dice();
                opposing=Some(other);
                correction=Some(bonus);
                i64::from(member.level) + rolled + bonus >= i64::from(self.level) + other + 3
            }
        };
        if crate::debug_trace::recording(){crate::debug_trace::decision("ability",serde_json::json!(result),serde_json::json!({"roll":rolled,"opposing_roll":opposing,"aptitude":aptitude,"bonus":correction,"member_level":member.level,"required_level":self.level,"automatic":rolled==12||rolled==2}));}
        Some(result)
    }

    pub(crate) fn party(
        self,
        status: &[MemberStatus],
        members: Option<&[Member]>,
        selected: &mut Option<u8>,
    ) -> bool {
        let roll = |slot: u8| {
            let index = usize::from(slot);
            let aptitude = members
                .and_then(|members| members.get(index))
                .and_then(|member| member.aptitudes.as_ref())
                .map_or(6, |aptitudes| {
                    aptitudes.aptitude(self.physical, self.mental)
                });
            let result=self.roll(status.get(index)?, aptitude);
            if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("ability_target",serde_json::json!(result),serde_json::json!({"slot":slot}));}
            result
        };
        if self.uses_selected() {
            *selected = selected.or_else(|| classic_random_member(status, members));
            return selected
                .filter(|&slot| {
                    !members
                        .and_then(|members| members.get(usize::from(slot)))
                        .is_some_and(|member| member.coupons.contains_key("：Ｒ"))
                })
                .and_then(roll)
                .unwrap_or(false);
        }
        let any = matches!(self.target, 1 | 4);
        let mut tested = false;
        *selected = None;
        for slot in classic_member_candidates(status, members, true) {
            if let Some(success) = roll(slot) {
                tested = true;
                if success == any {
                    *selected = Some(slot);
                    return success;
                }
            }
        }
        tested && !any
    }
}

#[derive(Clone, Copy)]
pub(crate) enum StepComparison {
    Equal,
    NotEqual,
    Less,
    Greater,
}

#[derive(Clone, Copy)]
pub(crate) struct ClassicRandomCast {
    pub(crate) ranges: u8,
    pub(crate) levels: Option<(i32, i32)>,
    pub(crate) status: Option<LifeStatus>,
    pub(crate) invert: bool,
}

impl ClassicRandomCast {
    pub(crate) fn matches(self, member: &MemberStatus) -> bool {
        let level = i32::from(member.level);
        let eligible = self
            .levels
            .is_none_or(|(min, max)| (min <= 0 || min <= level) && (max <= 0 || level <= max))
            && self
                .status
                .is_none_or(|test| member.matches_classic_life_status(test, false));
        !member.vanished && eligible != self.invert
    }
}

impl StepComparison {
    pub(crate) fn read(code: u8) -> Result<Self, String> {
        match code {
            0 => Ok(Self::Equal),
            1 => Ok(Self::NotEqual),
            2 => Ok(Self::Less),
            3 => Ok(Self::Greater),
            _ => Err(format!("unsupported step comparison {code}")),
        }
    }

    // matches compares the reference against current; display the inverse
    // operator so the debugger reads "actual <operator> reference".
    pub(crate) fn trace_operator(self)->&'static str {match self {Self::Equal=>"=",Self::NotEqual=>"!=",Self::Less=>">",Self::Greater=>"<"}}
    pub(crate) fn matches(self, reference: i32, current: impl Into<i64>) -> bool {
        let reference = i64::from(reference);
        let current = current.into();
        match self {
            Self::Equal => reference == current,
            Self::NotEqual => reference != current,
            Self::Less => reference < current,
            Self::Greater => reference > current,
        }
    }
}

pub(crate) fn substitute_flag(flags: &mut HashMap<String, Flag>, source: &str, destination: &str) {
    let value = substitute_flag_value(source, flags.get(source), flags.get(destination));
    if let Some(value) = value {
        flags.get_mut(destination).expect("destination exists").value = value;
    }
}

/// Reboot resolves literal flag names first (including a flag named ??Random).
/// The random pseudo-name is used only when the source flag is undefined.
pub(crate) fn substitute_flag_value(
    from: &str,
    source: Option<&Flag>,
    target: Option<&Flag>,
) -> Option<bool> {
    target?;
    source.map(|flag| flag.value).or_else(|| {
        from.eq_ignore_ascii_case("??Random")
            .then(|| scenario_runtime::random_below(2) == 0)
    })
}

pub(crate) fn substitute_classic_step(
    steps: &mut HashMap<String, ClassicStep>,
    source: &str,
    destination: &str,
    selected: Option<u8>,
) {
    if !steps.contains_key(destination) {
        return;
    }
    let value = if let Some(step) = steps.get(source) {
        step.value
    } else if source.eq_ignore_ascii_case("??Random") {
        scenario_runtime::random_below(10) as i32
    } else if source.eq_ignore_ascii_case("??SelectedPlayer") {
        selected.map_or(0, |slot| i32::from(slot) + 1)
    } else {
        return;
    };
    StepChange::Set(value).apply(steps, destination);
}

pub(crate) fn compare_classic_steps(
    steps: &HashMap<String, ClassicStep>,
    first: &str,
    second: &str,
) -> Option<&'static str> {
    crate::event_commands::comparison_label(
        steps.get(first).map(|step| step.value),
        steps.get(second).map(|step| step.value),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum StepChange {
    Set(i32),
    Up,
    Down,
}

pub(crate) fn substitute_step_value(
    from: &str,
    source: Option<&ClassicStep>,
    target: Option<&ClassicStep>,
    selected: Option<u8>,
) -> Option<i32> {
    let target = target?;
    if let Some(source) = source {
        return Some(source.value);
    }
    if from.eq_ignore_ascii_case("??Random") {
        return Some(scenario_runtime::random_below((target.maximum() + 1) as u32) as i32);
    }
    if from.eq_ignore_ascii_case("??SelectedPlayer") {
        return Some(selected.map_or(0, |slot| i32::from(slot) + 1));
    }
    None
}

impl StepChange {
    pub(crate) fn apply(self, steps: &mut HashMap<String, ClassicStep>, name: &str) {
        if let Some(step) = steps.get_mut(name) {
            let maximum = step.maximum();
            let value = &mut step.value;
            let next = match self {
                Self::Set(next) => next,
                Self::Up if *value < maximum => value.saturating_add(1),
                Self::Down if *value > 0 => value.saturating_sub(1),
                _ => return,
            };
            *value = next.clamp(0, maximum);
        }
    }
}

#[derive(Clone)]
pub(crate) enum DialogueSpeaker {
    Selected,
    Random,
    Unselected,
    Rated {
        initial: i32,
        weights: Vec<(String, i32)>,
    },
}

#[derive(Clone)]
pub(crate) struct DialogueLine {
    pub(crate) coupons: Vec<String>,
    pub(crate) text: String,
}

impl DialogueLine {
    pub(crate) fn new(coupons: &str, text: String) -> Self {
        Self {
            coupons: coupons
                .lines()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
            text: text.replace("\r\n", "\n"),
        }
    }
}

impl Conversation {
    pub(crate) fn pending_effect(&self) -> Option<&scenario_runtime::EventEffect> {
        self.pending_effect.as_ref().map(|(effect, _, _)| effect)
    }

    pub(crate) fn resume_effect(
        &mut self,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        let (_, next, _) = self.pending_effect.take().expect("pending area effect");
        self.seek(next, inn_state, status, directory, scene)
    }

    pub(crate) fn battle(&self) -> Option<u32> {
        match self.tree.nodes.get(self.current?).map(|node| &node.kind) {
            Some(Kind::Battle(id)) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn finish_battle(&mut self) {
        self.pending_effect = None;
        self.current = None;
        self.returns.clear();
        self.jump_depth = 0;
        self.bgm.clear();
        self.sounds.clear();
        self.audio.clear();
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = (&[Node], usize)> {
        self.tree
            .roots
            .iter()
            .map(|&root| (self.tree.nodes.as_slice(), root))
    }

    pub fn start(
        &mut self,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        self.seek(self.current, inn_state, status, directory, scene)
    }

    pub(crate) fn execution_work(&self) -> crate::script_wait::Work {
        crate::script_wait::Work {
            actions: self.message_actions,
            last_wait_actions: self.message_last_wait_actions,
            ..Default::default()
        }
    }

    pub(crate) fn start_continuing(
        &mut self,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
        work: crate::script_wait::Work,
    ) -> Result<(), String> {
        self.seek_with_work(self.current, inn_state, status, directory, scene, work)
    }

    pub fn ends_scenario(&self) -> bool {
        self.completion.is_some()
    }

    pub(crate) fn end_without_completion(&mut self) {
        self.completion = Some(false);
    }

    pub fn completes_scenario(&self) -> bool {
        self.completion == Some(true)
    }

    pub fn message(&self) -> Option<(&str, &str)> {
        let node = &self.tree.nodes[self.current?];
        match &node.kind {
            Kind::Message(text, _) if !self.message_talkers.is_empty() => Some((text, "")),
            Kind::Message(text, portrait) => match portrait.as_str() {
                "??Selected" | "??Random" | "??Unselected" => Some((text, "")),
                _ => Some((text, portrait)),
            },
            Kind::Dialogue(_, lines) => {
                let (_, line) = self.dialogue_line?;
                Some((&lines[line].text, ""))
            }
            _ => None,
        }
    }

    pub(crate) fn speaker_slot(&self) -> Option<u8> {
        self.dialogue_line
            .map(|(slot, _)| slot)
            .or(self.message_speaker)
    }

    pub(crate) fn message_first_talker(&self) -> Option<talk_portraits::Source> {
        self.message_talkers.iter().copied().find(|source| matches!(source,
            talk_portraits::Source::Character(_) | talk_portraits::Source::Card))
            .or_else(|| {
                let node = self.current.and_then(|id| self.tree.nodes.get(id))?;
                if matches!(&node.kind, Kind::Message(_, path) if path == "??Selected") {
                    return self.selected.map(talk_portraits::Source::Character);
                }
                None
            })
    }

    pub(crate) fn message_layer_view(
        &self,
        scene: &Scene,
        party: &Party,
    ) -> Result<Vec<serde_json::Value>, String> {
        use talk_portraits::Source;
        let Some(node) = self.current.and_then(|id| self.tree.nodes.get(id)) else {
            return Ok(Vec::new());
        };
        let Some(files) = scene.wsn_files.as_deref() else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        let mut total = 0usize;
        for (spec, source) in node.message_layers.iter().zip(&self.message_talkers) {
            let (image, variants) = match source {
                Source::Static => {
                    crate::wsn::portrait_variants(files, &spec.path, files.scaled_images()?)?
                }
                Source::Character(scenario_runtime::Selected::Party(slot)) => {
                    result.extend(talk_portraits::dynamic_views(spec, *source,
                        talk_portraits::party_art(party, *slot), Some(*slot)));
                    continue;
                }
                Source::Character(scenario_runtime::Selected::Companion(id)) => {
                    result.extend(talk_portraits::dynamic_views(spec, *source,
                        talk_portraits::cast_art(files, *id)?, None));
                    continue;
                }
                Source::Card => {
                    let art = scene
                        .wsn_selected_card
                        .as_ref()
                        .and_then(|c| c.area_portrait(scene, party))
                        .unwrap_or_default();
                    result.extend(talk_portraits::dynamic_views(spec, *source, art, None));
                    continue;
                }
                _ => continue,
            };
            total = total.saturating_add(image.len());
            if total > talk_portraits::MAX_BYTES {
                return Err("WSN message portrait bytes exceed supported limit".into());
            }
            result.push(spec.view_variants(*source, image, None, 1, variants));
        }
        talk_portraits::cap_views(&mut result)?;
        Ok(result)
    }

    pub(crate) fn message_layout(&self) -> MessageLayout {
        self.current.map_or_else(MessageLayout::default, |id| {
            self.tree.nodes[id].message_layout
        })
    }

    pub(crate) fn selection_columns(&self) -> u32 {
        self.current
            .map_or(1, |id| self.tree.nodes[id].selection_columns)
    }

    pub(crate) fn selected_slot(&self) -> Option<u8> {
        match self.selected {
            Some(scenario_runtime::Selected::Party(slot)) => Some(slot),
            _ => None,
        }
    }

    pub(crate) fn selection(&self) -> Option<scenario_runtime::Selected> {
        self.selected
    }

    pub(crate) fn set_selection(&mut self, selected: Option<scenario_runtime::Selected>) {
        self.selected = selected;
    }

    pub(crate) fn selected_companion(&self) -> Option<u32> {
        match self.selected {
            Some(scenario_runtime::Selected::Companion(id)) => Some(id),
            _ => None,
        }
    }

    fn update_party_selection<T>(&mut self, update: impl FnOnce(&mut Option<u8>) -> T) -> T {
        let previous = self.selected_slot();
        let mut slot = previous;
        let result = update(&mut slot);
        if slot != previous {
            self.selected = slot.map(scenario_runtime::Selected::Party);
        }
        result
    }

    fn selected_status<'a>(
        &mut self,
        status: &'a [MemberStatus],
        party: &Party,
        scene: &'a Scene,
    ) -> Option<(&'a MemberStatus, bool)> {
        if let Some(scenario_runtime::Selected::Companion(id)) = self.selected {
            if let Some(found) = scene.companions.selected_status(id) {
                return Some(found);
            }
        }
        let slot = self
            .selected_slot()
            .filter(|&slot| {
                status
                    .get(usize::from(slot))
                    .is_some_and(|member| !member.vanished)
            })
            .or_else(|| classic_random_member(status, party.members.as_deref()));
        self.selected = slot.map(scenario_runtime::Selected::Party);
        slot.map(|slot| (&status[usize::from(slot)], party.member_reversed(slot)))
    }

    pub(crate) fn member_selection(&self) -> Option<&[u8]> {
        self.member_selection.as_deref()
    }

    pub(crate) fn skill_learning(&self) -> Option<&scenario_runtime::SkillLearning> {
        self.skill_learning.as_ref()
    }

    pub(crate) fn awaits_choice(&self) -> bool {
        self.pending_wait.is_some()
            || self.pending_capture.is_some()
            || self.member_selection.is_some()
            || self.skill_learning.is_some()
            || self.message().is_some()
    }

    pub(crate) fn choices(
        &self,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> Result<MessageChoices<'_, usize>, String> {
        let Some(id) = self.current else {
            return Ok(MessageChoices::default());
        };
        event_commands::message_choices(
            self.tree.nodes[id]
                .children
                .iter()
                .map(|&child| (child, self.tree.nodes[child].name.as_str())),
            |child| self.check(child, scene, party),
        )
    }

    pub(crate) fn is_auto_advance_choice(
        &self,
        id: usize,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> Result<bool, String> {
        Ok(self.member_selection.is_none()
            && self.skill_learning.is_none()
            && self.choices(scene, party)?.auto_advance == Some(id))
    }

    pub(crate) fn pending_capture(&self) -> Option<&crate::jpdc::Plan> {
        self.pending_capture.as_ref().map(|capture| &capture.plan)
    }

    pub(crate) fn acknowledge_capture(
        &mut self,
        frame: (u64, u64, u64, &str, bool),
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        let mut capture = self
            .pending_capture
            .clone()
            .ok_or("no pending JPDC capture")?;
        if capture.plan.awaits_backdrop() {
            if capture.plan.acknowledge_backdrop(
                frame,
                directory,
                scene.wsn_files.as_deref(),
                &mut scene.captures,
            )? {
                self.pending_capture = Some(capture);
                return Ok(());
            }
        } else {
            let (id, w, h, rgba, _) = frame;
            capture
                .plan
                .acknowledge(id, w, h, rgba, &mut scene.captures)?;
        }
        scene.backgrounds = capture.backgrounds;
        scene.redisplay(inn_state, status, self.selected_slot());
        self.seek_with_work(
            capture.next,
            inn_state,
            status,
            directory,
            scene,
            capture.work,
        )
    }

    pub(crate) fn acknowledge_effect_booster(
        &mut self,
        id: u64,
        clicked: bool,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        let capture = self
            .pending_capture
            .as_mut()
            .ok_or("no pending EffectBooster frame")?;
        if !capture.plan.acknowledge_playback(id, clicked)? {
            return Ok(());
        }
        let mut capture = self.pending_capture.take().unwrap();
        capture.plan.commit_ordered_images(&mut scene.captures);
        scene.backgrounds = capture.backgrounds;
        scene.redisplay(inn_state, status, self.selected_slot());
        self.seek_with_work(
            capture.next,
            inn_state,
            status,
            directory,
            scene,
            capture.work,
        )
    }

    fn defer_jpdc_background(
        &mut self,
        directory: &Path,
        scene: &mut Scene,
        cells: &[Rc<BackgroundCell>],
        origin: usize,
        next: Option<usize>,
        work: &crate::script_wait::Work,
        reveal_only: bool,
        replacement_target: Option<Vec<Rc<BackgroundCell>>>,
    ) -> Result<bool, String> {
        if !scene.capture_stage && !scene.captures.playback {
            return Ok(false);
        }
        let recipes = cells
            .iter().enumerate()
            .filter_map(|(index, cell)| {
                let enabled = |name: &str| {
                    scene
                        .flags
                        .as_ref()
                        .ok()
                        .and_then(|flags| flags.get(name))
                        .is_none_or(|flag| flag.value)
                };
                let path = if reveal_only { cell.capture_recipe_on_reveal(enabled) } else { cell.capture_recipe_path(enabled) };
                path.map(|path| (index, path))
            })
            .collect::<Vec<_>>();
        let paths = recipes.iter().map(|(_, path)| *path).collect::<Vec<_>>();
        let indices = recipes.iter().map(|(index, _)| *index).collect::<Vec<_>>();
        let mut capture = if scene.capture_stage {
            crate::jpdc::Plan::read(
                directory,
                scene.wsn_files.as_deref(),
                paths.iter().copied(),
                scene.compatibility.jpdc_before_1_30,
                scene.captures.playback && scene.captures.blend_capture,
                scene.captures.epoch(),
            )?
        } else {
            None
        };
        let playback = if scene.captures.playback {
            crate::jpdc::Plan::read_playback(
                directory,
                scene.wsn_files.as_deref(),
                &paths,
                &scene.captures,
                if capture
                    .as_ref()
                    .is_some_and(crate::jpdc::Plan::is_initial_timeline_capture)
                {
                    capture.take()
                } else {
                    None
                },
            )?
        } else {
            None
        };
        if capture.is_some() && playback.is_some() {
            return Err(
                "mixed JPDC and timed JPY1 in one background change is not supported".into(),
            );
        }
        let Some(mut plan) = capture.or(playback) else {
            return Ok(false);
        };
        if !plan.needs_client() {
            plan.install_white(&mut scene.captures)?;
            return Ok(false);
        }
        if reveal_only {
            plan.allow_legacy_redisplay_fallback();
        }
        let backgrounds = scenario_runtime::captured_backgrounds(
            &scene.backgrounds, cells, &indices, &plan, replacement_target, reveal_only, false,
        );
        self.pending_capture = Some(Box::new(PendingCapture {
            origin,
            plan,
            backgrounds,
            next,
            work: work.clone(),
        }));
        Ok(true)
    }

    pub(crate) fn pending_wait(&self) -> Option<crate::script_wait::ScriptWait> {
        self.pending_wait.as_ref().map(|entry| entry.0)
    }

    pub(crate) fn acknowledge_wait(
        &mut self,
        id: u64,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        let (wait, next, mut work) = self.pending_wait.clone().ok_or("no pending wait")?;
        if wait.id != id {
            return Err("stale or unknown wait ID".into());
        }
        work.start_slice();
        self.seek_with_work(next, inn_state, status, directory, scene, work)
    }

    pub fn choose(
        &mut self,
        choice: usize,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        let _trace_execution=crate::debug_trace::execution();
        if self.pending_wait.is_some() || self.pending_capture.is_some() {
            return Err("scenario is waiting for acknowledgement".into());
        }
        if let Some(learning) = &mut self.skill_learning {
            learning.teach(&mut inn_state.party, status, choice)?;
            learning.remaining -= 1;
            if learning.remaining > 0 {
                self.bgm.clear();
                self.sounds.clear();
                self.audio.clear();
                self.waits_ms.clear();
                return Ok(());
            }
            let node = &self.tree.nodes[self.current.ok_or("event finished")?];
            let next = self.child(node, scene, (inn_state, status), |_| true)?;
            return self.seek(next, inn_state, status, directory, scene);
        }
        if let Some(candidates) = &self.member_selection {
            let confirmed = choice != status.len();
            if confirmed {
                let slot = u8::try_from(choice).map_err(|_| "unknown party member")?;
                if !candidates.contains(&slot) {
                    return Err("unknown party member".into());
                }
                let previous = self.selected;
                self.selected = Some(scenario_runtime::Selected::Party(slot));
                if crate::debug_trace::recording() { crate::debug_trace::selection(crate::debug_trace::last_node(), crate::debug_trace::selected(previous,&inn_state.party), crate::debug_trace::selected(self.selected,&inn_state.party)); }
            }
            let node = &self.tree.nodes[self.current.ok_or("event finished")?];
            let next = self.boolean_child(node, confirmed, scene, (inn_state, status))?;
            if crate::debug_trace::recording() {
                let child = next.and_then(|id| node.children.iter().position(|c| *c == id));
                crate::debug_trace::row(crate::debug_trace::last_node(), serde_json::json!({"kind":"route","child":child}));
            }
            return self.seek(next, inn_state, status, directory, scene);
        }
        let choices = self.choices(scene, (inn_state, status))?;
        let (_, _, next) = choices
            .entries
            .into_iter()
            .find(|(id, _, _)| *id == choice)
            .ok_or("invalid choice")?;
        if crate::debug_trace::recording() { crate::debug_trace::row(crate::debug_trace::last_node(),serde_json::json!({"kind":"choice","choice":choice,"node_index":next})); }
        let work = if choices.auto_advance == Some(choice) {
            crate::script_wait::Work {
                actions: self.message_actions,
                last_wait_actions: self.message_last_wait_actions,
                ..Default::default()
            }
        } else {
            Default::default()
        };
        self.seek_with_work(next, inn_state, status, directory, scene, work)
    }

    fn seek(
        &mut self,
        next: Option<usize>,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
    ) -> Result<(), String> {
        self.seek_with_work(
            next,
            inn_state,
            status,
            directory,
            scene,
            Default::default(),
        )
    }

    fn seek_with_work(
        &mut self,
        mut next: Option<usize>,
        inn_state: &mut InnState,
        status: &mut [MemberStatus],
        directory: &Path,
        scene: &mut Scene,
        mut work: crate::script_wait::Work,
    ) -> Result<(), String> {
        let _trace_execution=crate::debug_trace::execution();
        self.pending_wait = None;
        self.pending_capture = None;
        self.message_actions = work.actions;
        self.message_last_wait_actions = work.last_wait_actions;
        self.bgm.clear();
        self.sounds.clear();
        self.audio.clear();
        self.waits_ms.clear();
        self.current = None;
        self.dialogue_line = None;
        self.message_speaker = None;
        self.message_talkers.clear();
        self.member_selection = None;
        self.skill_learning = None;
        let wsn = scene.wsn_files.is_some();
        loop {
            let Some(id) = next else {
                let Some(return_to) = self.returns.pop() else {
                    break;
                };
                self.tree = return_to.tree;
                self.jump_depth = return_to.depth;
                self.debug_frame = return_to.debug_frame;
                next = Some(return_to.next);
                continue;
            };
            work.charge_action(if wsn {
                "WSN event exceeds supported action count"
            } else {
                "classic event exceeds supported action count"
            })?;
            self.message_actions = work.actions;
            self.message_last_wait_actions = work.last_wait_actions;
            let tree = Arc::clone(&self.tree);
            let node = &tree.nodes[id];
            let trace = if crate::debug_trace::recording() {
                let command = match &node.kind {
                    Kind::Start => "Start",
                    Kind::Battle(..) => "Battle",
                    Kind::ChangeArea(..) => "ChangeArea",
                    Kind::WsnChangeEnvironment(..) => "WsnChangeEnvironment",
                    Kind::BreakEffect { .. } => "BreakEffect",
                    Kind::SkinPost(..) => "SkinPost",
                    Kind::Music(..) => "Music",
                    Kind::Sound(..) => "Sound",
                    Kind::WsnAudio(..) => "WsnAudio",
                    Kind::Wait(..) => "Wait",
                    Kind::ElapseTime => "ElapseTime",
                    Kind::SelectMember { .. } => "SelectMember",
                    Kind::SelectRatedMember(..) => "SelectRatedMember",
                    Kind::BranchFlag(..) => "BranchFlag",
                    Kind::BranchRandom(..) => "BranchRandom",
                    Kind::WsnMultiRandom => "WsnMultiRandom",
                    Kind::SelectRandomCast(..) => "SelectRandomCast",
                    Kind::BranchKeycode { .. } => "BranchKeycode",
                    Kind::BranchAbility(..) => "BranchAbility",
                    Kind::CheckFlag(..) => "CheckFlag",
                    Kind::ChangeFlag(..) => "ChangeFlag",
                    Kind::SubstituteFlag(..) => "SubstituteFlag",
                    Kind::WsnSubstituteFlag(..) => "WsnSubstituteFlag",
                    Kind::CompareFlags(..) => "CompareFlags",
                    Kind::WsnCompareFlags(..) => "WsnCompareFlags",
                    Kind::BranchPartyNumber(..) => "BranchPartyNumber",
                    Kind::BranchCast(..) => "BranchCast",
                    Kind::WsnJoinCast(..) => "WsnJoinCast",
                    Kind::BranchInfo(..) => "BranchInfo",
                    Kind::GiveInfo(..) => "GiveInfo",
                    Kind::RemoveInfo(..) => "RemoveInfo",
                    Kind::ChangeCast { .. } => "ChangeCast",
                    Kind::BranchStep(..) => "BranchStep",
                    Kind::BranchStepThreshold(..) => "BranchStepThreshold",
                    Kind::SubstituteStep(..) => "SubstituteStep",
                    Kind::CompareSteps(..) => "CompareSteps",
                    Kind::CheckStep(..) => "CheckStep",
                    Kind::ChangeStep(..) => "ChangeStep",
                    Kind::WsnSubstituteStep(..) => "WsnSubstituteStep",
                    Kind::Local { call, .. } => if *call { "LocalCall" } else { "LocalLink" },
                    Kind::Package { call, .. } => if *call { "PackageCall" } else { "PackageLink" },
                    Kind::ChangeBackground(..) => "ChangeBackground",
                    Kind::InitialBackground(..) => "InitialBackground",
                    Kind::WsnBackground(..) => "WsnBackground",
                    Kind::WsnMoveBackground(..) => "WsnMoveBackground",
                    Kind::WsnMoveCard(..) => "WsnMoveCard",
                    Kind::WsnReplaceBackground { .. } => "WsnReplaceBackground",
                    Kind::Redisplay => "Redisplay",
                    Kind::PartyVisibility(..) => "PartyVisibility",
                    Kind::BranchMoney(..) => "BranchMoney",
                    Kind::BranchCoupon { .. } => "BranchCoupon",
                    Kind::ChangeCoupon { .. } => "ChangeCoupon",
                    Kind::ChangeWsnCouponHolders { .. } => "ChangeWsnCouponHolders",
                    Kind::InnRecord(..) => "InnRecord",
                    Kind::ChangeMoney(..) => "ChangeMoney",
                    Kind::Effect(..) => "Effect",
                    Kind::GetItem { .. } => "GetItem",
                    Kind::SkillCard { .. } => "SkillCard",
                    Kind::BeastCard { .. } => "BeastCard",
                    Kind::WsnCouponBranch(..) => "WsnCouponBranch",
                    Kind::ChangeWsnExpandedCoupon(..) => "ChangeWsnExpandedCoupon",
                    Kind::WsnKeycodeBranch(..) => "WsnKeycodeBranch",
                    Kind::WsnCardBranch(..) => "WsnCardBranch",
                    Kind::LoseWsnSelectedCard(..) => "LoseWsnSelectedCard",
                    Kind::SearchItem { .. } => "SearchItem",
                    Kind::Message(..) => "Message",
                    Kind::Dialogue(..) => "Dialogue",
                    Kind::End { .. } => "End",
                    Kind::BadEnd => "BadEnd",
                    Kind::BranchIsBattle => "BranchIsBattle",
                    Kind::BranchArea => "BranchArea",
                    Kind::BranchBattle => "BranchBattle",
                    Kind::WsnBranchBattle => "WsnBranchBattle",
                    Kind::BranchLevel { .. } => "BranchLevel",
                    Kind::BranchStatus(..) => "BranchStatus",
                    Kind::BranchRound(..) => "BranchRound",
                    Kind::Blocked(..) => "Blocked",
                    Kind::WsnUnsupported(..) => "WsnUnsupported",
                    Kind::SetWsnVariable(..) => "SetWsnVariable",
                    Kind::ChangeEffectTargets { .. } => "ChangeEffectTargets",
                    Kind::BranchWsnVariable(..) => "BranchWsnVariable",
                    Kind::CheckWsnVariable(..) => "CheckWsnVariable",
                };
                let selected=crate::debug_trace::selected(self.selected,&inn_state.party);
                crate::debug_trace::observe_selection(selected.clone());
                let branch = command.starts_with("Branch") || command.starts_with("Compare") || command.starts_with("WsnCompare") || command.starts_with("Select");
                let location=serde_json::json!({"format":if wsn {"WSN"} else {"Classic"},
                        "area_id":scene.area_id,"source":tree.source,"event_index":tree.event_index,"node_index":id,"path":trace_classic_path(&tree,id),"editor_path":trace_classic_editor_path(&tree,id)});
                if crate::debug_step::enabled() {
                    let mut frames=self.returns.iter().map(|r|(r.debug_frame,serde_json::json!({"source":r.tree.source,"event_index":r.tree.event_index,"return_node":r.next,"path":trace_classic_path(&r.tree,r.next)}))).collect::<Vec<_>>();
                    frames.push((self.debug_frame,location.clone()));
                    crate::debug_step::boundary(command,location.clone(),frames)?;
                }
                let seq = crate::debug_trace::node(self.returns.len(), command,location);
                let names = match &node.kind {
                    Kind::ChangeFlag(name, _) | Kind::SubstituteFlag(_, name) | Kind::WsnSubstituteFlag(_, name) => vec![("flag", name.as_str())],
                    Kind::ChangeStep(name, _) | Kind::SubstituteStep(_, name) | Kind::WsnSubstituteStep(_, name) => vec![("step", name.as_str())],
                    Kind::SetWsnVariable(a) => vec![("flag",a.flag.as_str()),("step",a.step.as_str())],
                    _ => vec![],
                };
                let values = names.into_iter().filter(|(_,n)|!n.is_empty()).map(|(k,n)| {
                    let v = if k=="flag" {serde_json::json!(scene.flags.as_ref().ok().and_then(|f|f.get(n)).map(|f|f.value))}
                        else if k=="variant" {crate::wsn_expression::trace_value(scene.wsn_variables.get(n))}
                        else {serde_json::json!(scene.steps.as_ref().ok().and_then(|f|f.get(n)).map(|f|f.value))};
                    (k,n,v)
                }).collect::<Vec<_>>();
                Some((seq, selected, values, branch))
            } else { None };
            inn_state.diagnostic_observe_live("before_content",None,&scene.party_beasts);
            let debug_cards=(crate::debug_step::watches("card_gain")&&matches!(&node.kind,Kind::GetItem{..}|Kind::SkillCard{operation:scenario_runtime::CardOperation::Grant,..}|Kind::BeastCard{operation:scenario_runtime::CardOperation::Grant,..})).then(||crate::debug_step::cards(&inn_state.party));
            macro_rules! trace_finish {
                ($branch:expr) => { inn_state.diagnostic_observe_live("content",trace.as_ref().map(|v|v.0),&scene.party_beasts);
                    if let Some(cards)=debug_cards.as_ref(){crate::debug_step::card_changes(cards,&inn_state.party);}
                    if let Some((seq,before,values,is_branch)) = trace.as_ref() {
                        crate::debug_trace::selection(*seq,before.clone(),crate::debug_trace::selected(self.selected,&inn_state.party));
                        for (k,n,old) in values {
                            let v=if *k=="flag" {serde_json::json!(scene.flags.as_ref().ok().and_then(|f|f.get(*n)).map(|f|f.value))}
                                else if *k=="variant" {crate::wsn_expression::trace_value(scene.wsn_variables.get(*n))}
                                else {serde_json::json!(scene.steps.as_ref().ok().and_then(|f|f.get(*n)).map(|f|f.value))};
                            crate::debug_trace::variable(*seq,k,n,"scenario",old.clone(),v);
                        }
                        if $branch && Arc::ptr_eq(&tree,&self.tree) {
                            let child=next.and_then(|n|node.children.iter().position(|c|*c==n));
                            if *is_branch || child.is_some() {
                                crate::debug_trace::row(*seq,serde_json::json!({"kind":"route","child":child}));
                            }
                        }
                        if !$branch {
                            let result=if self.pending_wait.is_some() {"wait"} else if self.pending_capture.is_some() {"capture"} else if self.member_selection.is_some() {"member_selection"} else if self.skill_learning.is_some() {"skill_learning"} else if self.area_change.is_some() {"area_change"} else if self.completion.is_some() {"scenario_end"} else if self.current==Some(id) {"input_wait"} else {"stopped_or_skipped"};
                            crate::debug_trace::row(*seq,serde_json::json!({"kind":"outcome","result":result}));
                        }
                        if self.current==Some(id) && matches!(&node.kind,Kind::Message(..)|Kind::Dialogue(..)) {
                            let speaker = self.speaker_slot();
                            let talker = self.message_first_talker();
                            let companion = match talker { Some(talk_portraits::Source::Character(scenario_runtime::Selected::Companion(id)))=>Some(id), _=>None };
                            let speaker_name=speaker.and_then(|slot|inn_state.party.member_name(slot)).or_else(||companion.and_then(|id|scene.companions.name(id)));
                            crate::debug_trace::row(*seq,serde_json::json!({"kind":"message","speaker_slot":speaker,"speaker_companion_id":companion,"speaker_name":speaker_name,"selected":crate::debug_trace::selected(self.selected,&inn_state.party),"waiting":true}));
                        }
                    }
                }
            }
            next = self.child(node, scene, (inn_state, status), |_| true)?;
            match &node.kind {
                Kind::Message(text, portrait)
                    if self.shows_message(node, text, scene, (inn_state, status))? =>
                {
                    let members = inn_state.party.members.as_deref();
                    if !node.message_layers.is_empty() {
                        use scenario_runtime::Selected;
                        use talk_portraits::Source;
                        let mut talkers = Vec::new();
                        for spec in &node.message_layers {
                            let selected = self.selected.filter(|target| match target {
                                Selected::Party(slot) => {
                                    status.get(usize::from(*slot)).is_some_and(|s| !s.vanished)
                                }
                                Selected::Companion(id) => {
                                    scene.companions.selected_status(*id).is_some()
                                }
                                _ => false,
                            });
                            let choice = match spec.token() {
                                "??Selected" => {
                                    self.selected = selected.or_else(|| {
                                        classic_random_member(status, members).map(Selected::Party)
                                    });
                                    self.selected
                                        .map(Source::Character)
                                        .unwrap_or(Source::Missing)
                                }
                                "??Random" => classic_random_member(status, members)
                                    .map(|slot| Source::Character(Selected::Party(slot)))
                                    .unwrap_or(Source::Missing),
                                "??Unselected" => classic_random_member_except(
                                    status,
                                    members,
                                    selected.and_then(|s| match s {
                                        Selected::Party(slot) => Some(slot),
                                        _ => None,
                                    }),
                                )
                                .map(|slot| Source::Character(Selected::Party(slot)))
                                .unwrap_or(Source::Missing),
                                "??Card" if scene.wsn_selected_card.is_some() => Source::Card,
                                "??Card" => Source::Missing,
                                _ => Source::Static,
                            };
                            talkers.push(choice);
                        }
                        if talkers.iter().all(|s| matches!(s, Source::Missing))
                            && !node.message_layers.iter().any(|spec| matches!(spec.token(), "??Random" | "??Selected")) {
                            trace_finish!(false); continue;
                        }
                        self.message_speaker = talkers.iter().find_map(|s| match s {
                            Source::Character(Selected::Party(slot)) => Some(*slot),
                            _ => None,
                        });
                        self.message_talkers = talkers;
                        self.current = Some(id);
                        trace_finish!(false); return Ok(());
                    }
                    // Py skips a message whose only talker is a selected card
                    // when there is no selected card. Its path may be prefixed
                    // with Material/ by the editor.
                    if wsn && portrait.ends_with("??Card") && scene.wsn_selected_card.is_none() {
                        trace_finish!(false); continue;
                    }
                    self.message_speaker = match portrait.as_str() {
                        "??Selected" => {
                            if self.selected.is_none()
                                || (wsn
                                    && self.selected_slot().is_some_and(|slot| {
                                        status.get(usize::from(slot)).is_some_and(|s| s.vanished)
                                    }))
                            {
                                self.selected = classic_random_member(status, members)
                                    .map(scenario_runtime::Selected::Party);
                            }
                            self.selected_slot()
                        }
                        "??Random" => classic_random_member(status, members),
                        "??Unselected" => {
                            let Some(slot) =
                                classic_random_member_except(status, members, self.selected_slot())
                            else {
                                trace_finish!(false); continue;
                            };
                            Some(slot)
                        }
                        _ => None,
                    };
                    self.current = Some(id);
                    trace_finish!(false); return Ok(());
                }
                Kind::Dialogue(speaker, lines) => {
                    let Some(members) = inn_state.party.members.as_deref() else {
                        trace_finish!(false); continue;
                    };
                    let speaker_slot = self.update_party_selection(|selection| {
                        Self::dialogue_speaker(selection, speaker, members, status)
                    })?;
                    let Some(slot) = speaker_slot else {
                        trace_finish!(false); continue;
                    };
                    let line = event_commands::dialogue_line(lines, |coupon| {
                        Ok(has_party_coupon(members, slot, coupon))
                    })?;
                    if let Some(line) = line {
                        if self.shows_message(
                            node,
                            &lines[line].text,
                            scene,
                            (inn_state, status),
                        )? {
                            self.current = Some(id);
                            self.dialogue_line = Some((slot, line));
                            trace_finish!(false); return Ok(());
                        }
                    }
                }
                Kind::Music(track) => self.bgm.push(track.clone()),
                Kind::Battle(_) => {
                    self.current = Some(id);
                    trace_finish!(false); return Ok(());
                }
                Kind::BadEnd => {
                    self.game_over = true;
                    trace_finish!(false); return Ok(());
                }
                Kind::BranchIsBattle => {
                    next = self.boolean_child(node, false, scene, (inn_state, status))?
                }
                Kind::BreakEffect { .. } => { trace_finish!(false); break; },
                Kind::SkinPost(command, arg) => {
                    if scene.wsn_files.as_ref().is_some_and(|files| files.is_skin()) {
                        self.skin_command = Some(crate::skin::SystemCommand::new(command, arg)?);
                    }
                    // Reboot terminates this event; scenarios never get a host command.
                    self.returns.clear();
                    trace_finish!(false); break;
                }
                Kind::Sound(path) => self.sounds.push(path.clone()),
                Kind::WsnAudio(audio) => audio.emit(
                    &mut scene.wsn_music,
                    &mut self.bgm,
                    &mut self.sounds,
                    &mut self.audio,
                ),
                Kind::Wait(tenths) => {
                    let millis = classic_wait_ms(*tenths);
                    if scene.yield_waits && millis > 0 {
                        self.pending_wait =
                            Some((crate::script_wait::ScriptWait::new(millis), next, work));
                        trace_finish!(false); return Ok(());
                    }
                    self.waits_ms.push(millis);
                }
                Kind::ElapseTime => {
                    let before = (scene.visual_playback && scene.party_visible && crate::numeric_display())
                        .then(|| status.iter().map(MemberStatus::hp).collect::<Vec<_>>());
                    inn_state
                        .party
                        .elapse_time(status, Some(&mut scene.party_beasts));
                    if let Some(before) = before {
                        for (slot, hp) in before.into_iter().enumerate() {
                            if let Some(event) = scenario_runtime::life_change_view(
                                scenario_runtime::Selected::Party(slot as u8), hp, status[slot].hp()) {
                                scene.visual_events.push(event);
                            }
                        }
                    }
                    if scene.party_environment.can_game_over(status)
                        && inn_state.party.classic_game_over(status)
                    {
                        self.game_over = true;
                        trace_finish!(false); return Ok(());
                    }
                }
                Kind::SelectMember { all, random } => {
                    let candidates =
                        classic_member_candidates(status, inn_state.party.members.as_deref(), *all);
                    if !random {
                        self.current = Some(id);
                        self.member_selection = Some(candidates);
                        trace_finish!(false); return Ok(());
                    }
                    self.selected = scenario_runtime::random_slot(&candidates)
                        .map(scenario_runtime::Selected::Party);
                    next = self.boolean_child(
                        node,
                        self.selected.is_some(),
                        scene,
                        (inn_state, status),
                    )?;
                }
                Kind::SelectRatedMember(selection) => {
                    let found = selection.branch(
                        status,
                        inn_state.party.members.as_deref(),
                        &mut self.selected,
                    );
                    next = self.boolean_child(node, found, scene, (inn_state, status))?;
                }
                Kind::BranchArea => {
                    next = crate::event_commands::classic_value_branch(scene.area_id, |value| {
                        self.child(node, scene, (inn_state, status), |label| {
                            classic_value_label(label) == Some(value)
                        })
                    })?;
                }
                Kind::BranchBattle | Kind::WsnBranchBattle => {
                    next = self.child(node, scene, (inn_state, status), |name| {
                        classic_value_label(name) == Some(-1)
                    })?;
                }
                Kind::BranchLevel { average, minimum } => {
                    let members = inn_state.party.members.as_deref();
                    let level = if *average {
                        classic_average_level(status, members)
                    } else {
                        self.selected_status(status, &inn_state.party, scene)
                            .map(|(member, _)| i32::from(member.level))
                    };
                    next = self.boolean_child(
                        node,
                        level.is_some_and(|level| level >= *minimum),
                        scene,
                        (inn_state, status),
                    )?;
                }
                Kind::BranchStatus(condition, target, invert) => {
                    let condition = scene.compatibility.status(*condition);
                    let members = inn_state.party.members.as_deref();
                    let result = if matches!(target, StatusTarget::Selected) {
                        self.selected_status(status, &inn_state.party, scene)
                            .is_some_and(|(member, reversed)| {
                                member.matches_classic_life_status(condition, reversed) ^ *invert
                            })
                    } else {
                        target.party_branch(condition, *invert, status, members, &mut self.selected)
                    };
                    next = self.boolean_child(node, result, scene, (inn_state, status))?;
                }
                Kind::BranchRound(..) => {
                    next = self.boolean_child(node, false, scene, (inn_state, status))?
                }
                Kind::BranchFlag(name) => {
                    let flag = scene.flags.as_ref().map_err(Clone::clone)?.get(name);
                    if crate::debug_trace::recording() {
                        let value=flag.map(|f|f.value);
                        crate::debug_trace::variable_decision("flag","scenario",name,serde_json::json!(value),"=",serde_json::json!(true),serde_json::json!(value));
                    }
                    if let Some(flag) = flag {
                        next = self.boolean_child(node, flag.value, scene, (inn_state, status))?;
                    }
                }
                Kind::WsnMultiRandom => {
                    let mut candidates = Vec::new();
                    for &id in &node.children {
                        if self.check(id, scene, (inn_state, status))? {
                            candidates.push(id);
                        }
                    }
                    next = (!candidates.is_empty()).then(|| {
                        candidates[scenario_runtime::random_below(candidates.len() as u32) as usize]
                    });
                }
                Kind::BranchRandom(percent) => {
                    let roll=scenario_runtime::random_below(100);
                    if crate::debug_trace::recording() {crate::debug_trace::decision("random",serde_json::json!(roll<*percent),serde_json::json!({"roll":roll,"operator":"<","threshold":percent,"range":100}));}
                    next = self.boolean_child(
                        node,
                        roll < *percent,
                        scene,
                        (inn_state, status),
                    )?;
                }
                Kind::SelectRandomCast(selection) => {
                    let candidate = scenario_runtime::select_area_cast(
                        &inn_state.party,
                        status,
                        scene,
                        *selection,
                    );
                    self.selected = candidate.or(self.selected);
                    next =
                        self.boolean_child(node, candidate.is_some(), scene, (inn_state, status))?;
                }
                Kind::BranchKeycode {
                    scope,
                    category,
                    keycode,
                } => {
                    let (found, selected) = scenario_runtime::area_has_keycode(
                        directory,
                        scene,
                        inn_state,
                        status,
                        self.selected,
                        *scope,
                        *category,
                        keycode,
                    )?;
                    self.selected = selected;
                    if crate::debug_trace::recording() {crate::debug_trace::decision("owned_keycode",serde_json::json!(found),serde_json::json!({"keycode":crate::debug_trace::short(keycode),"scope":scope,"selected":crate::debug_trace::selected(self.selected,&inn_state.party)}));}
                    next = self.boolean_child(node, found, scene, (inn_state, status))?;
                }
                Kind::BranchAbility(check) => {
                    let result = if let Some(result) = self
                        .selected_companion()
                        .filter(|_| check.uses_selected())
                        .and_then(|id| scene.companions.check_ability(id, *check))
                    {
                        result
                    } else {
                        let mut selected = self.selected_slot();
                        let result =
                            check.party(status, inn_state.party.members.as_deref(), &mut selected);
                        self.selected = selected.map(scenario_runtime::Selected::Party);
                        result
                    };
                    next = self.boolean_child(node, result, scene, (inn_state, status))?;
                }
                Kind::ChangeFlag(name, value) => {
                    if let Some(current) = scene
                        .flags
                        .as_mut()
                        .map_err(|error| error.clone())?
                        .get_mut(name)
                    {
                        current.value = value.unwrap_or(!current.value);
                    }
                    next = self.child(node, scene, (inn_state, status), |_| true)?;
                }
                Kind::SubstituteFlag(source, destination)
                | Kind::WsnSubstituteFlag(source, destination) => {
                    substitute_flag(
                        scene.flags.as_mut().map_err(|error| error.clone())?,
                        source,
                        destination,
                    );
                    next = self.child(node, scene, (inn_state, status), |_| true)?;
                }
                Kind::CompareFlags(first, second) | Kind::WsnCompareFlags(first, second) => {
                    let flags = scene.flags.as_ref().map_err(Clone::clone)?;
                    let a=flags.get(first).map(|v|v.value);
                    let b=flags.get(second).map(|v|v.value);
                    let result=a.zip(b).map(|(a,b)|a==b);
                    if crate::debug_trace::recording_decisions(){
                        crate::debug_trace::compare_references("flag",("scenario",first,serde_json::json!(a)),("scenario",second,serde_json::json!(b)),serde_json::json!(result));
                    }
                    next = match result {
                        Some(equal) => self.boolean_child(node,equal,scene,(inn_state,status))?,
                        None => None,
                    };
                }
                Kind::CheckFlag(_) if !self.check(id, scene, (inn_state, status))? => next = None,
                Kind::CheckFlag(_) => {}
                Kind::BranchPartyNumber(minimum) => {
                    let count = inn_state.party.members.as_ref().map_or(0, Vec::len) as i32;
                    next =
                        self.boolean_child(node, count >= *minimum, scene, (inn_state, status))?;
                }
                Kind::BranchCast(id) => {
                    next = self.boolean_child(
                        node,
                        scene.companions.contains(*id),
                        scene,
                        (inn_state, status),
                    )?;
                }
                Kind::ChangeCast { id, join } => {
                    scene.companions.change(directory, *id, *join)?;
                    if wsn
                        && !join
                        && self
                            .selected_companion()
                            .is_some_and(|selected| u32::try_from(*id).ok() == Some(selected))
                    {
                        self.selected = None;
                    }
                }
                Kind::WsnJoinCast(id, _) => {
                    let path = scene.wsn_files.as_deref().ok_or("no WSN scenario path")?;
                    scene.companions.join_wsn(path, *id)?;
                }
                Kind::BranchInfo(id) => {
                    let found = scene.info_cards.iter().any(|card| card.id == *id);
                    next = self.boolean_child(node, found, scene, (inn_state, status))?;
                }
                Kind::GiveInfo(id) => {
                    scenario_runtime::InfoCard::grant(
                        &mut scene.info_cards,
                        directory,
                        *id,
                        true,
                        scene.wsn_files.as_deref(),
                    )?;
                }
                Kind::RemoveInfo(id) => scene.info_cards.retain(|card| card.id != *id),
                Kind::BranchStep(name) => {
                    let step=scene.steps.as_ref().map_err(Clone::clone)?.get(name);
                    if crate::debug_trace::recording() {crate::debug_trace::reference("step","scenario",name,serde_json::json!(step.map(|s|s.value)));}
                    if let Some(step) = step {
                        next = crate::event_commands::classic_value_branch(step.value, |value| {
                            self.child(node, scene, (inn_state, status), |label| {
                                classic_value_label(label) == Some(value)
                            })
                        })?;
                    }
                }
                Kind::BranchStepThreshold(name, minimum) => {
                    let step=scene.steps.as_ref().map_err(Clone::clone)?.get(name);
                    if crate::debug_trace::recording() {
                       let value=step.map(|s|s.value);
                       crate::debug_trace::variable_decision("step","scenario",name,serde_json::json!(value),">=",serde_json::json!(minimum),serde_json::json!(value.map(|v|v>=*minimum)));
                    }
                    if let Some(step) = step {
                        next = self.boolean_child(
                            node,
                            step.value >= *minimum,
                            scene,
                            (inn_state, status),
                        )?;
                    }
                }
                Kind::SubstituteStep(source, destination) => {
                    substitute_classic_step(
                        scene.steps.as_mut().map_err(|error| error.clone())?,
                        source,
                        destination,
                        self.selected_slot(),
                    );
                    next = self.child(node, scene, (inn_state, status), |_| true)?;
                }
                Kind::CompareSteps(first, second) => {
                    let steps=scene.steps.as_ref().map_err(Clone::clone)?;
                    let label = compare_classic_steps(steps,first,second);
                    if crate::debug_trace::recording_decisions(){
                        crate::debug_trace::compare_references("step",("scenario",first,serde_json::json!(steps.get(first).map(|s|s.value))),("scenario",second,serde_json::json!(steps.get(second).map(|s|s.value))),serde_json::json!(label));
                    }
                    next =
                        self.child(node, scene, (inn_state, status), |name| Some(name) == label)?;
                }
                Kind::CheckStep(..) if !self.check(id, scene, (inn_state, status))? => next = None,
                Kind::CheckStep(..) => {}
                Kind::SetWsnVariable(assignment) => {
                    let references = scenario_runtime::WsnReferences::area(
                        (inn_state, status),
                        self.selected,
                        &scene.companions,
                        &scene.party_beasts,
                        scene.wsn_selected_card.as_ref(),
                    );
                    assignment.apply(
                        &mut scene.wsn_variables,
                        scene.steps.as_mut().ok(),
                        scene.flags.as_mut().ok(),
                        &|name, arguments, tables| references.get_scoped(name, arguments, Default::default(), tables),
                    );
                }
                Kind::BranchWsnVariable(expression) => {
                    let result = self.wsn_condition(expression, scene, (inn_state, status));
                    next = self.boolean_child(node, result, scene, (inn_state, status))?;
                }
                Kind::CheckWsnVariable(_) if !self.check(id, scene, (inn_state, status))? => {
                    next = None
                }
                Kind::CheckWsnVariable(_) => {}
                Kind::WsnSubstituteStep(from, to) => {
                    let selected = self.selected_slot();
                    let steps = scene.steps.as_mut().map_err(|error| error.clone())?;
                    if let Some(value) =
                        substitute_step_value(from, steps.get(from), steps.get(to), selected)
                    {
                        StepChange::Set(value).apply(steps, to);
                    }
                }
                Kind::ChangeStep(name, change) => {
                    change.apply(scene.steps.as_mut().map_err(|error| error.clone())?, name);
                    next = self.child(node, scene, (inn_state, status), |_| true)?;
                }
                Kind::Local { target, call } => {
                    let start = self
                        .tree
                        .roots
                        .iter()
                        .copied()
                        .find(|&root| self.tree.nodes[root].name == *target);
                    if let Some(start) = start {
                        self.jump(if *call { next } else { None })?;
                        next = Some(start);
                    }
                }
                Kind::Package { id, call } => {
                    // Recursion to a package already in the active call stack
                    // need not parse another copy of the same immutable tree.
                    let shared = std::iter::once(&self.tree)
                        .chain(self.returns.iter().map(|frame| &frame.tree))
                        .find(|tree| matches!(tree.source, Some(ConversationSource::Package(package_id, _)) if package_id == *id));
                    let package = if let Some(tree) = shared {
                        Some(conversation_from_tree(tree.clone()))
                    } else {
                        match &scene.wsn_files {
                            Some(path) => crate::wsn::read_package(path, *id)?,
                            None => scene.classic_packages.load(directory, *id, &mut work.packages)?,
                        }
                    };
                    if let Some(package) = package {
                        // Reboot gives package links a continuation inside an active call.
                        let returns = *call || !self.returns.is_empty();
                        self.jump(if returns { next } else { None })?;
                        self.tree = package.tree;
                        next = package.current;
                    }
                }
                Kind::ChangeBackground(cells) | Kind::InitialBackground(cells) => {
                    if self.defer_jpdc_background(directory, scene, cells, id, next, &work, false, None)? {
                        trace_finish!(false); return Ok(());
                    }
                    scenario_runtime::compose_background(&mut scene.backgrounds, cells, false);
                    scene.redisplay(inn_state, status, self.selected_slot());
                }
                Kind::WsnBackground(cells) => {
                    let path = scene
                        .wsn_files
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    let cells = crate::wsn::read_backgrounds(path, cells, false)?;
                    if self.defer_jpdc_background(directory, scene, &cells, id, next, &work, false, None)? {
                        trace_finish!(false); return Ok(());
                    }
                    scenario_runtime::compose_background(&mut scene.backgrounds, &cells, false);
                    scene.redisplay(inn_state, status, self.selected_slot());
                }
                Kind::WsnMoveCard(movement) => {
                    let flags = scene.flags.as_ref().map_err(Clone::clone)?;
                    let default_layer = scene.compatibility.card_layer(None);
                    let moved = scene.wsn_card_layout.move_menu(movement,
                        |flag| flags.get(flag).is_none_or(|f| f.value), default_layer);
                    if scene.visual_playback && !moved.is_empty() {
                        let cards = scene.wsn_card_layout.menu_view(
                            |flag| flags.get(flag).is_none_or(|f| f.value),
                            default_layer, &inn_state.party, |name| scene.expand_wsn_text(name));
                        let mut snapshot = serde_json::json!({"scene_frame_required":true, "cards":cards});
                        scenario_runtime::write_background_view(
                            &mut snapshot, &scene.backgrounds, |_| true,
                            &scenario_runtime::BackgroundVariables {
                                flags: Some(flags), steps: scene.steps.as_ref().ok(),
                                common: Some(&scene.wsn_variables),
                            }, None);
                        scene.visual_events.push(serde_json::json!({
                            "kind":"menu_cards","animation":"flip","wsn":true,
                            "cards":moved,"scene":snapshot,
                        }));
                    }
                }
                Kind::WsnMoveBackground(movement) => {
                    if scenario_runtime::move_wsn_background(&mut scene.backgrounds, movement) {
                        scene.redisplay(inn_state, status, self.selected_slot());
                    }
                }
                Kind::WsnReplaceBackground {
                    name,
                    cells,
                    ignore_effect_booster,
                } => {
                    let path = scene
                        .wsn_files
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    let mut backgrounds = scene.backgrounds.clone();
                    if let Some(replacements) = scenario_runtime::replace_wsn_background(
                        &mut backgrounds, path, name, cells, *ignore_effect_booster,
                    )? {
                        if self.defer_jpdc_background(directory, scene, &replacements, id, next, &work, false, Some(backgrounds.clone()))? {
                            trace_finish!(false); return Ok(());
                        }
                        scene.backgrounds = backgrounds;
                        scene.redisplay(inn_state, status, self.selected_slot());
                    }
                }
                Kind::Redisplay => {
                    if scene.wsn_files.is_none()
                        && scene.captures.playback
                        && scene.captures.blend_capture
                    {
                        let cells = scene.backgrounds.clone();
                        if self
                            .defer_jpdc_background(directory, scene, &cells, id, next, &work, true, None)
                            .unwrap_or(false)
                        {
                            trace_finish!(false); return Ok(());
                        }
                    }
                    scene.redisplay(inn_state, status, self.selected_slot());
                }
                Kind::PartyVisibility(visible) => scene.party_visible = *visible,
                Kind::BranchMoney(amount) => {
                    next = self.boolean_child(
                        node,
                        i64::from(inn_state.party.money) >= i64::from(*amount),
                        scene,
                        (inn_state, status),
                    )?;
                }
                Kind::BranchCoupon { name, scope } => {
                    let members = inn_state.party.members.as_deref();
                    let passes = match scope {
                        _ if name.is_empty() => false,
                        0 => {
                            if let Some(found) = self
                                .selected_companion()
                                .and_then(|id| scene.companions.has_coupon(id, name))
                            {
                                found
                            } else {
                                self.selected = self
                                    .selected_slot()
                                    .or_else(|| classic_random_member(status, members))
                                    .map(scenario_runtime::Selected::Party);
                                self.selected_slot().is_some_and(|slot| {
                                    name == CLASSIC_MP3_COUPON
                                        || has_party_coupon(members.unwrap_or(&[]), slot, name)
                                })
                            }
                        }
                        1..=3 => {
                            let any = *scope != 2;
                            let slots = if any {
                                member_candidates(status, true)
                            } else {
                                classic_member_candidates(status, members, true)
                            };
                            if name == CLASSIC_MP3_COUPON && !slots.is_empty() {
                                true
                            } else {
                                self.selected = slots
                                    .iter()
                                    .copied()
                                    .find(|&slot| {
                                        let found=has_party_coupon(members.unwrap_or(&[]),slot,name);
                                        if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("coupon_target",serde_json::json!(found),serde_json::json!({"slot":slot,"name":crate::debug_trace::short(name)}));}
                                        found==any
                                    })
                                    .map(scenario_runtime::Selected::Party);
                                slots.is_empty() || (self.selected.is_some() == any)
                            }
                        }
                        _ => {
                            return Err(format!(
                                "unsupported classic coupon scope {scope} ({})",
                                node.name
                            ))
                        }
                    };
                    if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("coupon",serde_json::json!(passes),serde_json::json!({"name":crate::debug_trace::short(name),"scope":scope,"selected":crate::debug_trace::selected(self.selected,&inn_state.party)}));}
                    next = self.boolean_child(node, passes, scene, (inn_state, status))?;
                }
                Kind::ChangeCoupon { name, value, scope } => {
                    if classic_coupon_change_allowed(name, *scope)?
                        && !(*scope == 0
                            && self.selected_companion().is_some_and(|id| {
                                scene.companions.change_selected_coupon(id, name, *value)
                            }))
                    {
                        let members = inn_state.party.members.as_deref_mut().unwrap_or(&mut []);
                        let random = || classic_random_member(status, Some(members));
                        let slot = match scope {
                            0 => {
                                let selected = self.selected_slot().or_else(random);
                                self.selected = selected.map(scenario_runtime::Selected::Party);
                                selected
                            }
                            1 => random(),
                            _ => None,
                        };
                        for (index, member) in members.iter_mut().enumerate() {
                            if !status[index].vanished
                                && (matches!(scope, 2 | 4 | 5) || slot == Some(index as u8))
                            {
                                member.change_coupon(name, *value);
                            }
                        }
                    }
                }
                Kind::ChangeWsnExpandedCoupon(change) => {
                    let name = scenario_runtime::area_expand_wsn_coupon_name(
                        scene, (inn_state, status), self.selected, &change.name);
                    self.selected = scenario_runtime::area_change_wsn_expanded_coupon(
                        directory, scene, inn_state, status, self.selected, change, &name)?;
                }
                Kind::ChangeWsnCouponHolders {
                    holding,
                    name,
                    value,
                } => {
                    change_wsn_party_coupons(&mut inn_state.party, status, holding, name, *value);
                }
                Kind::ChangeEffectTargets { .. } => {}
                Kind::InnRecord(command) => match command {
                    InnRecordCommand::Branch(record) => {
                        next = self.boolean_child(
                            node,
                            record.is_present(inn_state),
                            scene,
                            (inn_state, status),
                        )?;
                    }
                    InnRecordCommand::Change { record, add } => record.change(inn_state, *add),
                },
                Kind::Effect(effect) => {
                    // The party-only path would replace a selected NPC with a random adventurer.
                    if effect.ignites()
                        || (effect.targets_selected() && self.selected_companion().is_some())
                    {
                        self.pending_effect = Some((effect.clone(), next, id));
                        trace_finish!(false); return Ok(());
                    }
                    let previous = self.selected_slot();
                    let mut selected = previous;
                    let sound_start = self.sounds.len();
                    let vanished = effect.apply_in_area(
                        &mut selected,
                        status,
                        inn_state.party.members.as_deref_mut(),
                        &mut scene.party_beasts,
                        &mut self.sounds,
                        scene.compatibility,
                        scene.party_visible,
                        scene.visual_playback.then_some(&mut scene.visual_events),
                    )?;
                    if scene.wsn_files.is_some() {
                        self.audio.extend(
                            self.sounds[sound_start..]
                                .iter()
                                .map(|path| crate::wsn_audio::Audio::sound(path)),
                        );
                    }
                    if selected != previous {
                        self.selected = selected.map(scenario_runtime::Selected::Party);
                    }
                    for slot in vanished.iter().copied() {
                        let slot = usize::from(slot);
                        if !status[slot].vanish_pending {
                            scenario_runtime::recover_vanished_items(&mut inn_state.party, slot)?;
                        }
                    }
                    if !vanished.is_empty()
                        && scene.party_environment.can_game_over(status)
                        && inn_state.party.classic_game_over(status)
                    {
                        self.game_over = true;
                        trace_finish!(false); return Ok(());
                    }
                }
                Kind::ChangeMoney(amount) => {
                    inn_state.party.change_money(*amount);
                }
                Kind::GetItem {
                    id,
                    quantity,
                    scope,
                } => {
                    if *scope == 0 && *quantity > 0 {
                        self.selected = self
                            .selected_slot()
                            .or_else(|| {
                                classic_random_member(status, inn_state.party.members.as_deref())
                            })
                            .map(scenario_runtime::Selected::Party);
                    }
                    inn_state.party.grant_classic_item(
                        directory,
                        scene.wsn_files.as_deref(),
                        *id,
                        *quantity,
                        *scope,
                        self.selected_slot(),
                        status,
                    )?;
                }
                Kind::SkillCard {
                    operation,
                    id: resource,
                    quantity,
                    scope,
                } => {
                    use scenario_runtime::AreaSkillResult;
                    let (result, selected) = scenario_runtime::area_skills(
                        directory,
                        scene,
                        inn_state,
                        status,
                        self.selected,
                        *operation,
                        *resource,
                        *quantity,
                        *scope,
                    )?;
                    self.selected = selected;
                    match result {
                        AreaSkillResult::Branch(found) => {
                            next = self.boolean_child(node, found, scene, (inn_state, status))?
                        }
                        AreaSkillResult::Learn(learning) => {
                            self.current = Some(id);
                            self.skill_learning = Some(learning);
                            trace_finish!(false); return Ok(());
                        }
                        AreaSkillResult::Continue => {}
                    }
                }
                Kind::BeastCard {
                    operation,
                    id,
                    quantity,
                    scope,
                } => {
                    let (found, selected) = scenario_runtime::area_beasts(
                        directory,
                        scene,
                        inn_state,
                        status,
                        self.selected,
                        *operation,
                        *id,
                        *quantity,
                        *scope,
                    )?;
                    self.selected = selected;
                    if let Some(found) = found {
                        next = self.boolean_child(node, found, scene, (inn_state, status))?;
                    }
                }
                Kind::WsnCouponBranch(branch) => {
                    let party = (inn_state as &InnState, status as &[_]);
                    let children = node
                        .children
                        .iter()
                        .map(|&child| (child, tree.nodes[child].name.as_str()));
                    let (child, selection) = scenario_runtime::area_wsn_coupon_branch(
                        scene,
                        party,
                        self.selected,
                        branch,
                        children,
                        |id, selected| self.check_with_selection(id, scene, party, selected),
                    )?;
                    next = child;
                    selection.apply_to(&mut self.selected);
                }
                Kind::WsnKeycodeBranch(branch) => {
                    let (found, selection) = scenario_runtime::area_wsn_keycode_branch(
                        scene,
                        (inn_state, status),
                        self.selected,
                        branch,
                    )?;
                    selection.apply_to(&mut self.selected);
                    next = self.boolean_child(node, found, scene, (inn_state, status))?;
                }
                Kind::LoseWsnSelectedCard(kind) => {
                    scenario_runtime::area_lose_wsn_selected_card(
                        directory, scene, inn_state, status, self.selected, *kind)?;
                }
                Kind::WsnCardBranch(branch) => {
                    let (found, selection) = scenario_runtime::area_wsn_card_branch(
                        directory,
                        scene,
                        (inn_state, status),
                        self.selected,
                        *branch,
                    )?;
                    selection.apply_to(&mut self.selected);
                    next = self.boolean_child(node, found, scene, (inn_state, status))?;
                }
                Kind::SearchItem {
                    remove,
                    id,
                    quantity,
                    scope,
                } => {
                    let (found, selected) = scenario_runtime::area_items(
                        directory,
                        scene,
                        inn_state,
                        status,
                        self.selected,
                        *remove,
                        *id,
                        *quantity,
                        *scope,
                    )?;
                    self.selected = selected;
                    if !remove {
                        next = self.boolean_child(node, found, scene, (inn_state, status))?;
                    }
                }
                Kind::Start | Kind::Message(_, _) => (),
                Kind::WsnChangeEnvironment(change) => change.apply(&mut scene.party_environment),
                Kind::ChangeArea(id) => {
                    self.area_change = Some(*id);
                    trace_finish!(false); return Ok(());
                }
                Kind::End { complete } => {
                    self.returns.clear();
                    self.completion = Some(*complete);
                    trace_finish!(false); return Ok(());
                }
                Kind::Blocked(opcode) => {
                    return Err(format!(
                        "unsupported content opcode {opcode} ({})",
                        node.name
                    ));
                }
                Kind::WsnUnsupported(kind) => {
                    return Err(format!("unsupported WSN content {kind} ({})", node.name));
                }
            }
            trace_finish!(true);
        }
        self.returns.clear();
        self.jump_depth = 0;
        scene.party_visible = true;
        Ok(())
    }

    fn jump(&mut self, next: Option<usize>) -> Result<(), String> {
        if next.is_none() {
            return Ok(());
        }
        if self.jump_depth >= crate::script_wait::EVENT_CALL_DEPTH_LIMIT {
            return Err("classic event exceeds supported call depth".into());
        }
        if let Some(next) = next {
            self.returns.push(EventReturn {
                tree: self.tree.clone(),
                next,
                depth: self.jump_depth,
                debug_frame: self.debug_frame,
            });
            self.debug_frame=crate::debug_step::frame_id();
        }
        self.jump_depth += 1;
        Ok(())
    }

    fn shows_message(
        &self,
        node: &Node,
        text: &str,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> Result<bool, String> {
        // The area runner decides whether to pause before the view expands variables.
        if !text.is_empty() {
            return Ok(true);
        }
        let mut named = 0;
        for &child in &node.children {
            if !self.tree.nodes[child].name.is_empty() && self.check(child, scene, party)? {
                named += 1;
            }
        }
        Ok(named > 1)
    }

    fn dialogue_speaker(
        selected: &mut Option<u8>,
        speaker: &DialogueSpeaker,
        members: &[Member],
        status: &[MemberStatus],
    ) -> Result<Option<u8>, String> {
        use crate::scenario_runtime::random_slot;
        let random = |except| {
            [false, true].into_iter().find_map(|all| {
                let mut slots = member_candidates(status, all);
                slots.retain(|slot| Some(*slot) != except);
                random_slot(&slots)
            })
        };
        match speaker {
            DialogueSpeaker::Selected => {
                *selected = selected.or_else(|| random(None));
                Ok(*selected)
            }
            DialogueSpeaker::Random => Ok(random(None)),
            DialogueSpeaker::Unselected => Ok(random(*selected)),
            DialogueSpeaker::Rated { initial, weights } => event_commands::rated_speaker(
                (0..status.len() as u8).zip(status),
                *initial,
                weights,
                |slot, coupon| Ok(has_party_coupon(members, slot, coupon)),
            ),
        }
    }

    fn boolean_child(
        &self,
        node: &Node,
        passes: bool,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> Result<Option<usize>, String> {
        if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("boolean_branch",serde_json::json!(passes),serde_json::json!({}));}
        let label = crate::event_commands::boolean_label(passes);
        self.child(node, scene, party, |name| name == label)
    }

    fn child(
        &self,
        node: &Node,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
        matches: impl Fn(&str) -> bool,
    ) -> Result<Option<usize>, String> {
        crate::event_commands::first_child(
            node.children
                .iter()
                .map(|&id| (id, self.tree.nodes[id].name.as_str())),
            matches,
            |id| self.check(id, scene, party),
        )
    }

    fn wsn_condition(
        &self,
        expression: &str,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> bool {
        Self::wsn_condition_with_selection(expression, scene, party, self.selected)
    }

    fn wsn_condition_with_selection(
        expression: &str,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
        selected: Option<scenario_runtime::Selected>,
    ) -> bool {
        let references = scenario_runtime::WsnReferences::area(
            party,
            selected,
            &scene.companions,
            &scene.party_beasts,
            scene.wsn_selected_card.as_ref(),
        );
        crate::wsn_expression::condition(
            expression,
            &scene.wsn_variables,
            scene.steps.as_ref().ok(),
            scene.flags.as_ref().ok(),
            &|name, arguments, tables| references.get_scoped(name, arguments, Default::default(), tables),
        )
    }

    fn check(
        &self,
        node: usize,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
    ) -> Result<bool, String> {
        self.check_with_selection(node, scene, party, self.selected)
    }

    fn check_with_selection(
        &self,
        node: usize,
        scene: &Scene,
        party: scenario_runtime::AreaParty<'_>,
        selected: Option<scenario_runtime::Selected>,
    ) -> Result<bool, String> {
        let kind=&self.tree.nodes[node].kind;
        let _check=if crate::debug_trace::recording_decisions() {
            let command=match kind {
                Kind::CheckFlag(..)=>Some("CheckFlag"),
                Kind::CheckStep(..)=>Some("CheckStep"),
                Kind::CheckWsnVariable(..)=>Some("CheckWsnVariable"),
                _=>None,
            };
            command.map(|command|crate::debug_trace::check_scope(command,
                serde_json::json!({"format":if scene.wsn_files.is_some(){"WSN"}else{"Classic"},
                "area_id":scene.area_id,"source":self.tree.source,"event_index":self.tree.event_index,
                "node_index":node,"path":trace_classic_path(&self.tree,node),
                "editor_path":trace_classic_editor_path(&self.tree,node)}),self.returns.len()))
        } else {None};
        match kind {
            Kind::CheckFlag(name) => {
                let value=scene.flags.as_ref().map_err(Clone::clone)?.get(name).map(|f|f.value);
                let result=value==Some(true);
                if crate::debug_trace::recording_decisions(){crate::debug_trace::variable_decision("flag","scenario",name,serde_json::json!(value),"=",serde_json::json!(true),serde_json::json!(result));}
                Ok(result)
            },
            Kind::CheckStep(name, reference, comparison) => {
                let value=scene.steps.as_ref().map_err(Clone::clone)?.get(name).map(|s|s.value);
                let result=value.is_some_and(|v|comparison.matches(*reference,v));
                if crate::debug_trace::recording_decisions(){crate::debug_trace::variable_decision("step","scenario",name,serde_json::json!(value),comparison.trace_operator(),serde_json::json!(reference),serde_json::json!(result));}
                Ok(result)
            },
            Kind::CheckWsnVariable(expression) => Ok(Self::wsn_condition_with_selection(
                expression, scene, party, selected,
            )),
            _ => Ok(true),
        }
    }
}

pub(crate) fn classic_wait_ms(tenths: i32) -> u64 {
    tenths.max(0) as u64 * 100
}

pub(crate) fn member_candidates(status: &[MemberStatus], all: bool) -> Vec<u8> {
    status
        .iter()
        .enumerate()
        .filter(|(_, member)| {
            !member.vanished && (all || member.matches_life_status(LifeStatus::Active))
        })
        .map(|(slot, _)| slot as u8)
        .collect()
}

pub(crate) fn classic_member_candidates(
    status: &[MemberStatus],
    members: Option<&[Member]>,
    all: bool,
) -> Vec<u8> {
    let mut candidates = member_candidates(status, all);
    if let Some(members) = members {
        candidates.retain(|&slot| !members[usize::from(slot)].coupons.contains_key("：Ｒ"));
    }
    candidates
}

pub(crate) fn classic_card_grant_candidates(
    status: &[MemberStatus],
    members: Option<&[Member]>,
) -> Vec<u8> {
    let active = classic_member_candidates(status, members, false);
    if active.is_empty() {
        classic_member_candidates(status, members, true)
    } else {
        active
    }
}

#[derive(Clone)]
pub(crate) struct RatedMemberSelection {
    pub(crate) all: bool,
    pub(crate) initial: i32,
    pub(crate) weights: Vec<(String, i32)>,
}

impl RatedMemberSelection {
    pub(crate) fn branch(
        &self,
        status: &[MemberStatus],
        members: Option<&[Member]>,
        selected: &mut Option<scenario_runtime::Selected>,
    ) -> bool {
        let mut best = 0;
        let mut candidates = Vec::new();
        for slot in classic_member_candidates(status, members, self.all) {
            let score = i64::from(self.initial)
                + self
                    .weights
                    .iter()
                    .filter(|(name, _)| has_party_coupon(members.unwrap_or(&[]), slot, name))
                    .map(|(_, weight)| i64::from(*weight))
                    .sum::<i64>();
            if score > best {
                best = score;
                candidates.clear();
            }
            if score == best && score > 0 {
                candidates.push(slot);
            }
        }
        if let Some(slot) = scenario_runtime::random_slot(&candidates) {
            *selected = Some(scenario_runtime::Selected::Party(slot));
            true
        } else {
            false
        }
    }
}

pub(crate) fn classic_coupon_change_allowed(name: &str, scope: u8) -> Result<bool, String> {
    if scope > 5 {
        return Err(format!("unsupported classic coupon change scope {scope}"));
    }
    Ok(!name.is_empty() && !name.starts_with('＠'))
}

pub(crate) fn change_classic_coupon(
    coupons: &mut BTreeMap<String, i32>,
    name: &str,
    value: Option<i32>,
) {
    if let Some(value) = value {
        coupons.insert(name.to_owned(), value.clamp(-9999, 9999));
    } else {
        coupons.remove(name);
    }
}

// Preserve the authored/source order, including pre-existing duplicates. A
// legacy save without ordering metadata can only supply the remaining map order.
pub(crate) fn ordered_coupon_names<'a>(
    coupons: &'a BTreeMap<String, i32>,
    order: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut known = std::collections::BTreeSet::new();
    let mut names = Vec::new();
    for name in order {
        if coupons.contains_key(name) {
            known.insert(name);
            names.push(name);
        }
    }
    names.extend(coupons.keys().map(String::as_str).filter(|name| !known.contains(name)));
    names
}

pub(crate) fn update_coupon_order(order: &mut Vec<String>, name: &str, add: bool) {
    // Reboot removes a same-name coupon before adding its replacement at the end.
    order.retain(|current| current != name);
    if add {
        order.push(name.to_owned());
    }
}

pub(crate) fn change_wsn_party_coupons(
    party: &mut Party,
    status: &[MemberStatus],
    holding: &str,
    name: &str,
    value: Option<i32>,
) {
    let Some(members) = &mut party.members else {
        return;
    };
    for slot in classic_member_candidates(status, Some(members), true) {
        if has_party_coupon(members, slot, holding) {
            members[usize::from(slot)].change_coupon(name, value);
        }
    }
}

pub(crate) fn message_kind(text: String, portrait: String) -> Kind {
    // Classic and WSN may prefix a special portrait with a material directory.
    for token in ["??Selected", "??Random", "??Unselected"] {
        if portrait.ends_with(token) {
            return Kind::Message(text, token.into());
        }
    }
    Kind::Message(text, portrait)
}

pub(crate) fn classic_random_member(
    status: &[MemberStatus],
    members: Option<&[Member]>,
) -> Option<u8> {
    classic_random_member_except(status, members, None)
}

fn classic_random_member_except(
    status: &[MemberStatus],
    members: Option<&[Member]>,
    except: Option<u8>,
) -> Option<u8> {
    [false, true].into_iter().find_map(|all| {
        let mut slots = classic_member_candidates(status, members, all);
        slots.retain(|&slot| Some(slot) != except);
        scenario_runtime::random_slot(&slots)
    })
}

pub(crate) fn classic_average_level(
    status: &[MemberStatus],
    members: Option<&[Member]>,
) -> Option<i32> {
    let candidates = classic_member_candidates(status, members, true);
    candidates
        .iter()
        .map(|&slot| i32::from(status[usize::from(slot)].level))
        .sum::<i32>()
        .checked_div(candidates.len() as i32)
}

pub(crate) const SLOT_COUPONS: [&str; 6] = ["＿１", "＿２", "＿３", "＿４", "＿５", "＿６"];
pub(crate) const CLASSIC_MP3_COUPON: &str = "＠ＭＰ３";

pub(crate) fn has_party_coupon(members: &[Member], slot: u8, coupon: &str) -> bool {
    let slot = usize::from(slot);
    if let Some(member) = members.get(slot) {
        if let Some(index) = member.slot_coupon_index(coupon) {
            return member.classic_slot_coupons[index].unwrap_or(slot == index);
        }
        return member.coupons.contains_key(coupon);
    }
    SLOT_COUPONS.get(slot).is_some_and(|name| *name == coupon)
}

impl Party {
    pub(crate) fn display_name(&self, leader: Option<&str>) -> Option<std::borrow::Cow<'_, str>> {
        use std::borrow::Cow;
        if let Some(name) = self.name.as_deref() {
            return Some(Cow::Borrowed(name));
        }
        let leader = leader.filter(|name| !name.is_empty())?;
        Some(Cow::Owned(format!("{leader}一行")))
    }

    // Match the Py party editor (18 UTF-16 code units on Windows). An empty
    // name is a valid explicit name, distinct from an unassigned default.
    pub(crate) fn rename(&mut self, name: &str) -> Result<(), String> {
        if name.encode_utf16().count() > 18 || name.chars().any(char::is_control) {
            return Err("invalid party name".into());
        }
        if self.members.as_ref().is_none_or(Vec::is_empty) {
            return Err("party is empty".into());
        }
        self.name = Some(name.to_owned());
        Ok(())
    }

    pub(crate) fn member_name(&self, slot: u8) -> Option<&str> {
        self.members
            .as_ref()?
            .get(usize::from(slot))?
            .name
            .as_deref()
    }

    pub(crate) fn member_reversed(&self, slot: u8) -> bool {
        self.members
            .as_ref()
            .and_then(|members| members.get(usize::from(slot)))
            .is_some_and(Member::reversed)
    }

    pub(crate) fn classic_game_over(&self, status: &[MemberStatus]) -> bool {
        !status.is_empty()
            && !status.iter().enumerate().any(|(slot, status)| {
                !self.member_reversed(slot as u8) && status.matches_life_status(LifeStatus::Alive)
            })
    }

    pub fn new(money: u32) -> Self {
        Self {
            money,
            name: None,
            levelup_suspended: false,
            backpack: Vec::new(),
            members: None,
        }
    }

    pub(crate) fn remove_vanished_members(&mut self, status: &[MemberStatus]) {
        if let Some(members) = &mut self.members {
            let mut statuses = status.iter();
            members.retain(|_| !statuses.next().is_some_and(|status| status.vanished));
            if members.is_empty() {
                self.members = None;
                self.levelup_suspended = false;
            }
        }
    }

    pub fn remove_timed_coupons(&mut self) {
        if let Some(members) = &mut self.members {
            for member in members {
                member
                    .coupons
                    .retain(|name, _| !name.starts_with(['：', '；']));
            }
        }
    }

    pub(crate) fn elapse_time(
        &mut self,
        status: &mut [MemberStatus],
        mut classic_beasts: Option<&mut scenario_runtime::PartyBeasts>,
    ) {
        let mut remaining = status.iter_mut();
        if let Some(members) = &mut self.members {
            for (slot, member) in members.iter_mut().enumerate() {
                let member_status = remaining.next();
                if classic_beasts.is_some()
                    && (member.coupons.contains_key("：Ｒ")
                        || member_status.as_ref().is_some_and(|status| status.vanished))
                {
                    continue;
                }
                elapse_timed_coupons(&mut member.coupons);
                if let Some(member_status) = member_status {
                    let recovery_aptitude = member
                        .aptitudes
                        .as_ref()
                        .map_or(6, |aptitudes| aptitudes.aptitude(4, 1));
                    member_status.elapse_turn(recovery_aptitude);
                    if let Some(beasts) = classic_beasts
                        .as_deref_mut()
                        .and_then(|beasts| beasts.get_mut(&(slot as u8)))
                    {
                        scenario_runtime::dismiss_unconscious_summons(beasts, member_status);
                    }
                }
            }
        }
        let offset = self.members.as_ref().map_or(0, Vec::len);
        for (index, member_status) in remaining.enumerate() {
            if member_status.vanished {
                continue;
            }
            member_status.elapse_turn(6);
            if let Some(beasts) = classic_beasts
                .as_deref_mut()
                .and_then(|beasts| beasts.get_mut(&((index + offset) as u8)))
            {
                scenario_runtime::dismiss_unconscious_summons(beasts, member_status);
            }
        }
    }

    pub fn change_money(&mut self, amount: i64) {
        self.money = (i64::from(self.money) + amount).clamp(0, i64::from(MAX_PARTY_MONEY)) as u32;
    }

    pub(crate) fn write_classic_view(&self, view: &mut serde_json::Value, status: &[MemberStatus]) {
        self.write_view(view);
        if let Some(members) = view
            .get_mut("members")
            .and_then(serde_json::Value::as_array_mut)
        {
            let party = self.members.as_deref().unwrap_or_default();
            for ((member, actual), status) in members.iter_mut().zip(party).zip(status) {
                if status.vanished {
                    *member = serde_json::json!({"vanished": true});
                } else {
                    member["details"] = crate::inn::member_details(actual, Some(status));
                }
            }
        }
    }

    pub(crate) fn write_card_statuses(
        &self,
        view: &mut serde_json::Value,
        status: &[MemberStatus],
        visible: bool,
    ) {
        let Some(rows) = view.get_mut("members").and_then(serde_json::Value::as_array_mut) else {
            return;
        };
        for (slot, row) in rows.iter_mut().enumerate() {
            let Some(current) = status.get(slot).filter(|_| visible) else {
                if let Some(object) = row.as_object_mut() {
                    object.remove("card_status");
                }
                continue;
            };
            if current.vanished {
                // Leave the vacant slot in its original position.
                *row = serde_json::json!({"vanished": true});
            }
            row["card_status"] = current.card_status(self.member_reversed(slot as u8));
        }
    }

    pub(crate) fn hide_inspector_profiles(view: &mut serde_json::Value) {
        if let Some(members) = view
            .get_mut("members")
            .and_then(serde_json::Value::as_array_mut)
        {
            for member in members {
                if let Some(member) = member.as_object_mut() {
                    member.remove("details");
                }
            }
        }
    }

    pub(crate) fn write_inspector_conditions(
        &self,
        view: &mut serde_json::Value,
        status: &[MemberStatus],
    ) {
        let Some(rows) = view
            .get_mut("members")
            .and_then(serde_json::Value::as_array_mut)
        else {
            return;
        };
        for ((row, member), status) in rows
            .iter_mut()
            .zip(self.members.as_deref().unwrap_or_default())
            .zip(status)
        {
            if status.vanished {
                if let Some(object) = row.as_object_mut() {
                    object.remove("details");
                }
            } else {
                row["details"] = crate::inn::member_details(member, Some(status));
            }
        }
    }

    pub fn write_view(&self, result: &mut serde_json::Value) {
        use serde_json::{json, Value};

        result["money"] = json!(self.money);
        result["backpack"] = Value::Array(
            self.backpack
                .iter()
                .map(|card| match card {
                    BackpackCard::ClassicItem(item) => {
                        json!({"id":item.id,"name":item.name,"quantity":item.quantity})
                    }
                    BackpackCard::NextItem(item) => {
                        let mut view = crate::scenario_runtime::item_view(item);
                        view["quantity"] = json!(item.quantity);
                        view
                    }
                    BackpackCard::ClassicBeast(beast) => json!({
                        "kind":"beast", "id":beast.id, "name":beast.name,
                        "quantity":beast.quantity,
                    }),
                    BackpackCard::NextBeast(beast) => json!({
                        "kind":"beast", "id":beast.id, "name":beast.name,
                        "quantity":beast.quantity,
                    }),
                    BackpackCard::NextSkill(skill) => json!({
                        "kind":"skill", "id":skill.id, "name":skill.name,
                        "quantity":1,
                    }),
                })
                .collect(),
        );
        let classic_items: Vec<_> = self
            .backpack
            .iter()
            .enumerate()
            .filter_map(|(index, card)| {
                let BackpackCard::ClassicItem(item) = card else {
                    return None;
                };
                let mut card = crate::scenario_runtime::classic_item_view(item);
                if card["kind"] != "item" {
                    return None;
                }
                card["backpack_index"] = json!(index);
                Some(card)
            })
            .collect();
        if !classic_items.is_empty() {
            result["backpack_items"] = json!(classic_items);
        }
        if let Some(members) = &self.members {
            result["members"] = Value::Array(
                members
                    .iter()
                    .map(|member| {
                        let mut view = json!({
                            "name": member.name, "coupons": member.coupons,
                            "details": crate::inn::member_details(member, None),
                        });
                        if !member.items.is_empty() {
                            view["items"] = json!(member
                                .items
                                .iter()
                                .map(crate::scenario_runtime::equipped_item_view)
                                .collect::<Vec<_>>());
                        }
                        view
                    })
                    .collect(),
            );
        }
    }

    pub(crate) fn grant_classic_item(
        &mut self,
        directory: &Path,
        wsn_files: Option<&crate::wsn::Files>,
        id: i32,
        quantity: i32,
        scope: u8,
        selected: Option<u8>,
        status: &[MemberStatus],
    ) -> Result<(), String> {
        let quantity = u32::try_from(quantity).map_err(|_| "invalid classic item quantity")?;
        if scope > 5 {
            return Err(format!("unsupported classic item grant scope {scope}"));
        }
        if quantity == 0 {
            return Ok(());
        }
        let mut overflow = quantity;
        let mut placements = Vec::new();
        if scope < 3 {
            let Some(members) = self.members.as_deref() else {
                return Ok(());
            };
            let slots = match scope {
                0 => selected
                    .filter(|&slot| {
                        status
                            .get(usize::from(slot))
                            .is_some_and(|status| !status.vanished)
                    })
                    .into_iter()
                    .collect(),
                1 => classic_card_grant_candidates(status, Some(members)),
                _ => classic_member_candidates(status, Some(members), true),
            };
            if slots.is_empty() {
                return Ok(());
            }
            let mut available: Vec<_> = slots
                .into_iter()
                .map(|slot| {
                    let slot = usize::from(slot);
                    let member = &members[slot];
                    let space = member.pocket_capacity().saturating_sub(member.items.len());
                    (slot, space as u32)
                })
                .collect();
            overflow = 0;
            if scope == 1 {
                let mut remaining = quantity;
                while remaining > 0 && available.iter().any(|&(_, space)| space > 0) {
                    let pick = scenario_runtime::random_below(available.len() as u32) as usize;
                    let (slot, space) = &mut available[pick];
                    if *space == 0 {
                        overflow += 1;
                    } else {
                        *space -= 1;
                        placements.push((*slot, 1));
                    }
                    remaining -= 1;
                }
                overflow += remaining;
            } else {
                for (slot, space) in available {
                    let equipped = quantity.min(space);
                    placements.push((slot, equipped));
                    overflow = overflow
                        .checked_add(quantity - equipped)
                        .ok_or("classic item quantity overflow")?;
                }
            }
        }
        let mut item = BackpackItem::load(directory, wsn_files, id)?;
        if overflow > 0 {
            item.quantity = overflow;
            self.store_classic_item(item.clone())?;
            item.quantity = 1;
        }
        if let Some(members) = &mut self.members {
            for (slot, count) in placements {
                members[slot].items.extend(std::iter::repeat_n(
                    EquippedItem::Classic(item.clone()),
                    count as usize,
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn store_classic_item(&mut self, incoming: BackpackItem) -> Result<(), String> {
        if let Some(item) = self.backpack.iter_mut().find_map(|card| match card {
            BackpackCard::ClassicItem(item)
                if item.id == incoming.id
                    && item.origin == incoming.origin
                    && item.classic_wid == incoming.classic_wid
                    && item.wsn == incoming.wsn
                    && item.materials == incoming.materials
                    && item.remaining_uses == incoming.remaining_uses =>
            {
                Some(item)
            }
            _ => None,
        }) {
            item.quantity = item
                .quantity
                .checked_add(incoming.quantity)
                .ok_or("item quantity overflow")?;
        } else {
            self.backpack.push(BackpackCard::ClassicItem(incoming));
        }
        Ok(())
    }
}

impl BackpackItem {
    pub(crate) fn load(
        directory: &Path,
        wsn_files: Option<&crate::wsn::Files>,
        id: i32,
    ) -> Result<Self, String> {
        if let Some(files) = wsn_files {
            return crate::scenario_runtime::load_wsn_item(files, id);
        }
        let (name, bytes) = crate::cards::find_item(directory, id)?;
        let materials = crate::scenario_runtime::capture_binary_materials(directory, &bytes, 3)?;
        Ok(Self {
            materials: Some(materials),
            id,
            name,
            quantity: 1,
            origin: crate::scenario_archive::persistent_origin(directory),
            classic_wid: bytes.into(),
            wsn: None,
            remaining_uses: None,
        })
    }
}

pub(crate) fn elapse_timed_coupons(coupons: &mut BTreeMap<String, i32>) {
    coupons.retain(|name, value| {
        if name.starts_with(['：', '；']) && *value != 0 {
            *value = value.saturating_sub(1).clamp(0, 999);
            return *value > 0;
        }
        true
    });
}

pub fn open_area(
    path: &Path,
    expected_area_id: i32,
    scene: &mut Scene,
) -> Result<(Conversation, Result<Vec<crate::cards::Card>, String>), String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut input = bytes.as_slice();
    if crate::debug_trace::source_tracking(){crate::debug_trace::source_loaded(path,&format!("area:id:{expected_area_id}"),&bytes);}
    let stamp = conversation_stamp(&bytes);
    let mut conversation = read_entry(&mut input, expected_area_id)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    conversation.set_source(ConversationSource::Entry(stamp));
    scene.area_id = expected_area_id;
    let cards = crate::cards::read_cards(&mut input)
        .map_err(|error| format!("{}: {error}", path.display()))
        .map(|mut cards| {
            for (id, card) in cards.iter_mut().enumerate() {
                if let Some(click) = &mut card.click {
                    click.set_source(ConversationSource::Menu(id, stamp));
                }
            }
            cards
        });
    if cards.is_ok() && !input.is_empty() {
        let cells = scenario_runtime::read_classic_backgrounds(&mut input)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        conversation.prepare_initial_background(scene, cells);
    }
    Ok((conversation, cards))
}
pub fn area_id(path: &Path) -> Result<i32, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    read_area_id(&mut bytes.as_slice()).map_err(|error| format!("{}: {error}", path.display()))
}

fn read_area_id(input: &mut &[u8]) -> Result<i32, String> {
    // CardWirthPy Reboot reads the WID type and header before the area name,
    // area ID and event count. The older 'B' header has a different layout.
    // https://bitbucket.org/k4nagatsuki/cardwirthpy-reboot/src/master/cw/binary/area.py
    let header = take(input, 5, "area header")?;
    if header[0] != 0 || header[1] == b'B' {
        return Err("unsupported WID header (expected classic v4 area)".into());
    }
    read_field(input, "area name")?;
    let raw_area_id = read_i32(input, "area ID")?;
    if !(40_000..50_000).contains(&raw_area_id) {
        return Err("unsupported WID area ID encoding (expected classic v4)".into());
    }
    Ok(raw_area_id - 40_000)
}

fn read_entry(input: &mut &[u8], expected_area_id: i32) -> Result<Conversation, String> {
    let area_id = read_area_id(input)?;
    if area_id != expected_area_id {
        return Err(format!(
            "expected area ID {expected_area_id}, found {area_id}"
        ));
    }
    // Key number 1 is the area-entry trigger (cw/thread.py).
    Ok(read_triggered(input, 1)?.unwrap_or_else(|| conversation(Vec::new(), Vec::new())))
}

pub(crate) fn conversation(nodes: Vec<Node>, roots: Vec<usize>) -> Conversation {
    conversation_from_tree(Arc::new(EventTree {
        source: None,
        event_index:None,
        nodes,
        roots,
    }))
}

fn conversation_from_tree(tree: Arc<EventTree>) -> Conversation {
    Conversation {
        current: tree.roots.first().copied(),
        tree,
        returns: Vec::new(),
        jump_depth: 0,
        debug_frame: crate::debug_step::frame_id(),
        message_actions: 0,
        message_last_wait_actions: 0,
        selected: None,
        dialogue_line: None,
        message_speaker: None,
        message_talkers: Vec::new(),
        member_selection: None,
        skill_learning: None,
        pending_effect: None,
        pending_capture: None,
        pending_wait: None,
        bgm: Vec::new(),
        sounds: Vec::new(),
        audio: Vec::new(),
        waits_ms: Vec::new(),
        completion: None,
        game_over: false,
        area_change: None,
        skin_command: None,
    }
}

pub(crate) fn classic_value_label(name: &str) -> Option<i32> {
    if name == "Default" {
        Some(-1)
    } else {
        name.trim().parse().ok()
    }
}

#[derive(Clone, Default)]
pub(crate) struct ClassicPackages(Rc<std::cell::RefCell<ClassicPackageStore>>);

#[derive(Default)]
struct ClassicPackageStore {
    directory: Option<PathBuf>,
    index: Option<HashMap<i32, PathBuf>>,
    trees: HashMap<i32, (Arc<EventTree>, usize)>,
    order: std::collections::VecDeque<i32>,
    source_bytes: usize,
    nodes: usize,
}

#[derive(Clone, Default)]
pub(crate) struct ClassicPackageWork {
    loads: usize,
    bytes: usize,
}

const CLASSIC_PACKAGE_FILE_LIMIT: usize = 32 * 1024 * 1024;
const CLASSIC_PACKAGE_LOAD_LIMIT: usize = 512;

pub(crate) fn classic_package_index(directory: &Path) -> Result<HashMap<i32, PathBuf>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut index = HashMap::new();
    for entry in fs::read_dir(directory).map_err(|e| format!("classic package directory: {e}"))? {
        let entry = entry.map_err(|e| format!("classic package index: {e}"))?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wid"))
            || !path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.to_ascii_lowercase().starts_with("package"))
        {
            continue;
        }
        let ty = entry
            .file_type()
            .map_err(|e| format!("classic package index {}: {e}", path.display()))?;
        if !ty.is_file() {
            continue;
        }
        if index.len() >= 8192 {
            return Err("classic package index exceeds supported work budget".into());
        }
        let mut file = fs::File::open(&path)
            .map_err(|e| format!("classic package header I/O {}: {e}", path.display()))?;
        let mut header = [0; 8];
        let mut id = [0; 4];
        let mut malformed = false;
        let read = (|| -> std::io::Result<()> {
            file.read_exact(&mut header)?;
            let length = i32::from_le_bytes(header[4..8].try_into().unwrap());
            if length < 0 || length as usize > CLASSIC_PACKAGE_FILE_LIMIT {
                malformed = true;
                return Ok(());
            }
            file.seek(SeekFrom::Current(i64::from(length)))?;
            file.read_exact(&mut id)
        })();
        if let Err(e) = read {
            let category = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                "malformed classic package header"
            } else {
                "classic package header I/O"
            };
            return Err(format!("{category} {}: {e}", path.display()));
        }
        if malformed {
            return Err(format!(
                "malformed classic package header {}",
                path.display()
            ));
        }
        let id = i32::from_le_bytes(id);
        if index.insert(id, path).is_some() {
            return Err(format!("duplicate classic package ID {id}"));
        }
    }
    Ok(index)
}

impl ClassicPackages {
    pub(crate) fn load(
        &self,
        directory: &Path,
        id: i32,
        work: &mut ClassicPackageWork,
    ) -> Result<Option<Conversation>, String> {
        use std::io::Read;
        let mut store = self.0.borrow_mut();
        if store.directory.as_deref() != Some(directory) {
            *store = ClassicPackageStore {
                directory: Some(directory.to_path_buf()),
                ..Default::default()
            };
        }
        if let Some((tree, _)) = store.trees.get(&id) {
            return Ok(Some(conversation_from_tree(tree.clone())));
        }
        if store.index.is_none() {
            store.index = Some(classic_package_index(directory)?);
        }
        let Some(path) = store
            .index
            .as_ref()
            .and_then(|index| index.get(&id))
            .cloned()
        else {
            return Ok(None);
        };
        work.loads += 1;
        if work.loads > CLASSIC_PACKAGE_LOAD_LIMIT {
            return Err("classic package reads/parses exceed supported count".into());
        }
        let file = fs::File::open(&path)
            .map_err(|e| format!("classic package read I/O {}: {e}", path.display()))?;
        let available = CLASSIC_PACKAGE_FILE_LIMIT.saturating_sub(work.bytes);
        let mut bytes = Vec::new();
        file.take(available as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("classic package read I/O {}: {e}", path.display()))?;
        if bytes.len() > available {
            return Err("classic package read/parse exceeds supported byte budget".into());
        }
        work.bytes += bytes.len();
        let read = || -> Result<Option<Conversation>, String> {
            let mut input = bytes.as_slice();
            read_i32(&mut input, "classic package header")?;
            read_field(&mut input, "classic package name")?;
            if read_i32(&mut input, "classic package ID")? != id {
                return Err("classic package ID changed since indexing".into());
            }
            if read_count(&mut input, "classic package event count")? == 0 {
                return Ok(None);
            }
            let mut package = read_simple_event(&mut input)?;
            package.set_source(ConversationSource::Package(id, conversation_stamp(&bytes)));
            package.set_event_index(0);
            if crate::debug_trace::source_tracking(){crate::debug_trace::source_loaded(&path,&format!("package:id:{id}"),&bytes);}
            Ok(package.current.is_some().then_some(package))
        };
        let package =
            read().map_err(|e| format!("classic package parse {}: {e}", path.display()))?;
        if let Some(package) = &package {
            const CACHE_BYTES: usize = 8 * 1024 * 1024;
            const CACHE_NODES: usize = 32_768;
            let nodes = package.tree.nodes.len();
            if bytes.len() <= CACHE_BYTES && nodes <= CACHE_NODES {
                while store.source_bytes + bytes.len() > CACHE_BYTES
                    || store.nodes + nodes > CACHE_NODES
                    || store.trees.len() >= 256
                {
                    let Some(old) = store.order.pop_front() else {
                        break;
                    };
                    if let Some((old_tree, size)) = store.trees.remove(&old) {
                        store.nodes -= old_tree.nodes.len();
                        store.source_bytes -= size;
                    }
                }
                store.source_bytes += bytes.len();
                store.nodes += nodes;
                store.order.push_back(id);
                store.trees.insert(id, (package.tree.clone(), bytes.len()));
            }
        }
        Ok(package)
    }
}

pub(crate) fn read_triggered(
    input: &mut &[u8],
    trigger: i32,
) -> Result<Option<Conversation>, String> {
    let mut matching_event = None;
    let mut budget = ClassicBudget::new(input);
    for index in 0..read_count(input, "event count")? {
        let mut event = read_card_event(input, &mut budget, 0)?;
        event.set_event_index(index as usize);
        let mut matches = false;
        for _ in 0..read_count(input, "event ignition count")? {
            matches |= read_i32(input, "event ignition number")? == trigger;
        }
        read_field(input, "event keycodes")?;
        if matches && matching_event.is_none() {
            matching_event = Some(event);
        }
    }
    Ok(matching_event)
}

pub(crate) fn read_battle_events(
    input: &mut &[u8],
) -> Result<Vec<(Conversation, Vec<i32>, String)>, String> {
    let mut budget = ClassicBudget::new(input);
    (0..read_count(input, "event count")?)
        .map(|_| {
            let event = read_card_event(input, &mut budget, 0)?;
            let triggers = (0..read_count(input, "event ignition count")?)
                .map(|_| read_i32(input, "event ignition number"))
                .collect::<Result<Vec<_>, _>>()?;
            let keycodes = decode(read_field(input, "event keycodes")?)?;
            Ok((event, triggers, keycodes))
        })
        .collect()
}

pub(crate) fn read_simple_event(input: &mut &[u8]) -> Result<Conversation, String> {
    read_card_event(input, &mut ClassicBudget::new(input), 0)
}

// A single forward-only reader shares this allowance across sibling roots,
// events and embedded cards. Count work, not the shape of the event tree.
pub(crate) struct ClassicBudget {
    remaining: usize,
    minimum_left: usize,
}

impl ClassicBudget {
    pub(crate) fn new(input: &[u8]) -> Self {
        Self {
            remaining: crate::scenario::MAX_EVENT_PARSE_WORK,
            minimum_left: input.len().saturating_sub(32 * 1024 * 1024),
        }
    }

    pub(crate) fn charge(&mut self, input: &[u8]) -> Result<(), String> {
        self.check_size(input)?;
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("classic event exceeds supported work budget")?;
        Ok(())
    }

    pub(crate) fn check_size(&self, input: &[u8]) -> Result<(), String> {
        if input.len() < self.minimum_left {
            return Err("classic event exceeds supported byte budget".into());
        }
        Ok(())
    }
}

pub(crate) fn read_card_event(
    input: &mut &[u8],
    budget: &mut ClassicBudget,
    embedded_depth: u8,
) -> Result<Conversation, String> {
    budget.charge(input)?;
    let mut nodes = Vec::new();
    let roots = (0..read_count(input, "event root count")?)
        .map(|_| read_node(input, &mut nodes, budget, embedded_depth))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(conversation(nodes, roots))
}

fn read_count(input: &mut &[u8], label: &str) -> Result<usize, String> {
    let count = usize::try_from(read_i32(input, label)?).map_err(|_| format!("invalid {label}"))?;
    if count > input.len() {
        return Err(format!("truncated WID at {label}"));
    }
    Ok(count)
}

fn read_node(
    input: &mut &[u8],
    nodes: &mut Vec<Node>,
    budget: &mut ClassicBudget,
    embedded_depth: u8,
) -> Result<usize, String> {
    // Classic stores the header before all children, but properties after them.
    // Keep unfinished parents here so even branching trees use one reader frame.
    let mut parents = Vec::new();
    let mut current = read_node_header(input, budget)?;
    loop {
        if current.children.len() < current.child_count {
            parents.push(current);
            current = read_node_header(input, budget)?;
            continue;
        }

        let kind = read_node_properties(
            input,
            current.opcode,
            current.version,
            budget,
            embedded_depth,
        )?;
        budget.check_size(input)?;
        let id = nodes.len();
        nodes.push(Node {
            name: current.name,
            kind,
            children: current.children,
            selection_columns: 1,
            message_layout: MessageLayout::default(),
            message_layers: Vec::new(),
        });
        let Some(parent) = parents.pop() else {
            return Ok(id);
        };
        current = parent;
        current.children.push(id);
    }
}

struct PendingNode {
    opcode: u8,
    name: String,
    version: i32,
    child_count: usize,
    children: Vec<usize>,
}

fn read_node_header(input: &mut &[u8], budget: &mut ClassicBudget) -> Result<PendingNode, String> {
    budget.charge(input)?;
    let opcode = take(input, 1, "content opcode")?[0];
    let name = decode(read_field(input, "content name")?)?;
    let (version, count) = match read_i32(input, "content child count")? {
        n @ 0..=39_999 => (2, n),
        n @ 40_000..=49_999 => (4, n - 40_000),
        n @ 50_000..=59_999 => (5, n - 50_000),
        n => return Err(format!("unsupported content count/version {n}")),
    };
    Ok(PendingNode {
        opcode,
        name,
        version,
        child_count: count as usize,
        children: Vec::new(),
    })
}

fn read_node_properties(
    input: &mut &[u8],
    opcode: u8,
    version: i32,
    budget: &mut ClassicBudget,
    embedded_depth: u8,
) -> Result<Kind, String> {
    if version == 5 {
        read_i32(input, "version 5 content marker")?;
    }
    // Properties follow the child trees in classic content.
    // https://bitbucket.org/k4nagatsuki/cardwirthpy-reboot/src/master/cw/binary/content.py
    Ok(match opcode {
        0 => Kind::Start,
        1 | 52 => Kind::Local {
            target: decode(read_field(input, "classic start target")?)?,
            call: opcode == 52,
        },
        2 => Kind::Battle(
            u32::try_from(read_i32(input, "battle ID")?).map_err(|_| "invalid battle ID")?,
        ),
        3 => Kind::End {
            complete: take(input, 1, "scenario completion flag")?[0] != 0,
        },
        4 => Kind::BadEnd,
        5 => Kind::ChangeArea(read_i32(input, "area destination")?),
        7 => Kind::Music(decode(read_field(input, "BGM path")?)?),
        8 => Kind::ChangeBackground(scenario_runtime::read_classic_backgrounds(input)?),
        9 => Kind::Sound(decode(read_field(input, "sound path")?)?),
        10 => Kind::Wait(read_i32(input, "wait duration")?),
        11 if version >= 4 => scenario_runtime::read_classic_effect(input, budget, embedded_depth)?
            .map(Kind::Effect)
            .unwrap_or(Kind::Blocked(opcode)),
        12 => Kind::SelectMember {
            all: take(input, 1, "member selection scope")?[0] != 0,
            random: take(input, 1, "random member selection")?[0] != 0,
        },
        13 => {
            let level = read_i32(input, "ability check level")?;
            let target = take(input, 1, "ability check target")?[0];
            let physical = read_i32(input, "ability check physical trait")?;
            let mental = read_i32(input, "ability check mental trait")?;
            if target <= 6
                && (0..=5).contains(&physical)
                && (1..=5).contains(&mental.unsigned_abs())
            {
                Kind::BranchAbility(AbilityCheck {
                    level,
                    target,
                    physical,
                    mental,
                })
            } else {
                Kind::Blocked(opcode)
            }
        }
        14 => Kind::BranchRandom(read_i32(input, "random branch percentage")?.clamp(0, 100) as u32),
        15 => Kind::BranchFlag(decode(read_field(input, "flag name")?)?),
        16 => Kind::ChangeFlag(
            decode(read_field(input, "flag name")?)?,
            Some(take(input, 1, "flag value")?[0] != 0),
        ),
        17 => Kind::BranchStep(decode(read_field(input, "step name")?)?),
        18 => Kind::ChangeStep(
            decode(read_field(input, "step name")?)?,
            StepChange::Set(read_i32(input, "step value")?),
        ),
        19 => Kind::BranchCast(read_i32(input, "companion cast ID")?),
        20 | 34 => {
            let id = read_i32(input, "classic item ID")? as u32;
            let (quantity, scope) = read_card_quantity_scope(input, version)?;
            Kind::SearchItem {
                remove: opcode == 34,
                id,
                quantity,
                scope,
            }
        }
        21 | 28 | 35 => {
            let id = read_i32(input, "classic skill ID")? as u32;
            let (quantity, scope) = read_card_quantity_scope(input, version)?;
            Kind::SkillCard {
                operation: match opcode {
                    21 => scenario_runtime::CardOperation::Branch,
                    28 => scenario_runtime::CardOperation::Grant,
                    _ => scenario_runtime::CardOperation::Remove,
                },
                id,
                quantity,
                scope,
            }
        }
        22 => Kind::BranchInfo(read_i32(input, "classic info card ID")? as u32),
        23 | 30 | 37 => {
            let id = read_i32(input, "classic beast ID")? as u32;
            let (quantity, scope) = read_card_quantity_scope(input, version)?;
            Kind::BeastCard {
                operation: match opcode {
                    23 => scenario_runtime::CardOperation::Branch,
                    30 => scenario_runtime::CardOperation::Grant,
                    _ => scenario_runtime::CardOperation::Remove,
                },
                id,
                quantity,
                scope,
            }
        }
        24 => Kind::BranchMoney(read_i32(input, "money threshold")?),
        25 => {
            let name = decode(read_field(input, "coupon name")?)?;
            read_i32(input, "coupon value")?;
            let scope = take(input, 1, "coupon scope")?[0];
            Kind::BranchCoupon { name, scope }
        }
        27 => {
            let id = read_i32(input, "item ID")?;
            let (quantity, scope) = if version >= 4 {
                (
                    read_i32(input, "item quantity")?,
                    take(input, 1, "item scope")?[0],
                )
            } else {
                (1, 4)
            };
            Kind::GetItem {
                id,
                quantity,
                scope,
            }
        }
        29 => Kind::GiveInfo(read_i32(input, "classic info card ID")? as u32),
        36 => Kind::RemoveInfo(read_i32(input, "classic info card ID")? as u32),
        32 | 39 => {
            let name = decode(read_field(input, "coupon name")?)?;
            let points = read_i32(input, "coupon value")?;
            let scope = take(input, 1, "coupon scope")?[0];
            Kind::ChangeCoupon {
                name,
                value: (opcode == 32).then_some(points),
                scope,
            }
        }
        26 | 33 => Kind::ChangeCast {
            id: read_i32(input, "companion cast ID")?,
            join: opcode == 26,
        },
        31 | 38 => {
            let amount = i64::from(read_i32(input, "money change")?);
            Kind::ChangeMoney(if opcode == 31 { amount } else { -amount })
        }
        40 => read_dialogue(input)?,
        41 | 42 => Kind::ChangeStep(
            decode(read_field(input, "step name")?)?,
            if opcode == 41 {
                StepChange::Up
            } else {
                StepChange::Down
            },
        ),
        43 => Kind::ChangeFlag(decode(read_field(input, "flag name")?)?, None),
        44 => Kind::BranchStepThreshold(
            decode(read_field(input, "step name")?)?,
            read_i32(input, "step threshold")?,
        ),
        45 => Kind::ElapseTime,
        46 => Kind::BranchLevel {
            average: take(input, 1, "party average level")?[0] != 0,
            minimum: read_i32(input, "level threshold")?,
        },
        47 => Kind::BranchStatus(
            LifeStatus::read(take(input, 1, "branch status")?[0])?,
            StatusTarget::read(take(input, 1, "status scope")?[0])?,
            false,
        ),
        48 => Kind::BranchPartyNumber(read_i32(input, "minimum party size")?),
        49 | 50 => Kind::PartyVisibility(opcode == 49),
        51 => Kind::BreakEffect { consume: true },
        53 | 54 => Kind::Package {
            id: read_i32(input, "classic package ID")?,
            call: opcode == 54,
        },
        55 => Kind::BranchArea,
        56 => Kind::BranchBattle,
        57 => Kind::InnRecord(InnRecordCommand::Branch(InnRecord::CompletionStamp(
            decode(read_field(input, "completion stamp")?)?,
        ))),
        58 | 59 => Kind::InnRecord(InnRecordCommand::Change {
            record: InnRecord::CompletionStamp(decode(read_field(input, "completion stamp")?)?),
            add: opcode == 58,
        }),
        60 => Kind::InnRecord(InnRecordCommand::Branch(InnRecord::Gossip(decode(
            read_field(input, "gossip name")?,
        )?))),
        61 | 62 => Kind::InnRecord(InnRecordCommand::Change {
            record: InnRecord::Gossip(decode(read_field(input, "gossip name")?)?),
            add: opcode == 61,
        }),
        63 => Kind::BranchIsBattle,
        64 => Kind::Redisplay,
        65 => Kind::CheckFlag(decode(read_field(input, "check flag name")?)?),
        66 => Kind::SubstituteStep(
            decode(read_field(input, "source step name")?)?,
            decode(read_field(input, "destination step name")?)?,
        ),
        67 => Kind::SubstituteFlag(
            decode(read_field(input, "source flag name")?)?,
            decode(read_field(input, "destination flag name")?)?,
        ),
        68 => Kind::CompareSteps(
            decode(read_field(input, "first step name")?)?,
            decode(read_field(input, "second step name")?)?,
        ),
        69 => Kind::CompareFlags(
            decode(read_field(input, "first flag name")?)?,
            decode(read_field(input, "second flag name")?)?,
        ),
        70 => {
            let ranges = take(input, 1, "classic random selection ranges")?[0];
            let options = take(input, 1, "classic random selection options")?[0];
            let levels = if options & 1 != 0 {
                Some((
                    read_i32(input, "minimum level")?,
                    read_i32(input, "maximum level")?,
                ))
            } else {
                None
            };
            let status = if options & 2 != 0 {
                Some(LifeStatus::read(
                    take(input, 1, "random selection status")?[0],
                )?)
            } else {
                None
            };
            Kind::SelectRandomCast(ClassicRandomCast {
                ranges,
                levels,
                status,
                invert: false,
            })
        }
        71 => Kind::BranchKeycode {
            scope: take(input, 1, "classic keycode scope")?[0],
            category: scenario_runtime::KeycodeCategory::read(
                take(input, 1, "classic keycode category")?[0],
            )?,
            keycode: decode(read_field(input, "classic keycode")?)?,
        },
        72 => Kind::CheckStep(
            decode(read_field(input, "step name")?)?,
            read_i32(input, "step reference value")?,
            StepComparison::read(take(input, 1, "step comparison")?[0])?,
        ),
        73 => {
            let comparison = read_round_comparison(take(input, 1, "round comparison")?[0])?;
            Kind::BranchRound(read_i32(input, "reference round")?, comparison)
        }
        6 => {
            let portrait = decode(read_field(input, "message portrait")?)?;
            let text = decode(read_field(input, "message text")?)?.replace("\r\n", "\n");
            message_kind(text, portrait)
        }
        _ => {
            read_unsupported(input, opcode)?;
            Kind::Blocked(opcode)
        }
    })
}

fn read_card_quantity_scope(input: &mut &[u8], version: i32) -> Result<(u32, u8), String> {
    if version < 4 {
        return Ok((1, 4));
    }
    let quantity = u32::try_from(read_i32(input, "classic card quantity")?)
        .map_err(|_| "invalid classic card quantity")?;
    Ok((quantity, take(input, 1, "classic card scope")?[0]))
}

fn read_dialogue(input: &mut &[u8]) -> Result<Kind, String> {
    let speaker = match take(input, 1, "dialogue speaker")?[0] {
        0 | 255 => DialogueSpeaker::Selected,
        1 => DialogueSpeaker::Random,
        2 => DialogueSpeaker::Unselected,
        3 => {
            let mut initial = 0;
            let mut weights = BTreeMap::new();
            for index in 0..read_count(input, "dialogue speaker coupon count")? {
                let name = decode(read_field(input, "dialogue speaker coupon")?)?;
                let weight = read_i32(input, "dialogue speaker coupon weight")?;
                if index == 0 && name.is_empty() {
                    initial = weight;
                } else {
                    weights.insert(name, weight);
                }
            }
            DialogueSpeaker::Rated {
                initial,
                weights: weights.into_iter().collect(),
            }
        }
        value => return Err(format!("unsupported classic dialogue speaker {value}")),
    };
    let mut lines = Vec::new();
    for _ in 0..read_count(input, "dialogue line count")? {
        let coupons = decode(read_field(input, "dialogue required coupons")?)?;
        let text = decode(read_field(input, "dialogue text")?)?;
        lines.push(DialogueLine::new(&coupons, text));
    }
    Ok(Kind::Dialogue(speaker, lines))
}

fn read_unsupported(input: &mut &[u8], opcode: u8) -> Result<(), String> {
    match opcode {
        1 | 52 => {
            read_field(input, "content text property")?;
        }
        2 | 5 | 10 | 22 | 29 | 36 | 53 => {
            read_i32(input, "content numeric property")?;
        }
        12 => {
            take(input, 2, "content properties")?;
        }
        32 | 39 => {
            read_field(input, "content text property")?;
            take(input, 5, "content properties")?;
        }
        _ => return Err(format!("unsupported content opcode {opcode}")),
    }
    Ok(())
}
pub(crate) fn decode(bytes: &[u8]) -> Result<String, String> {
    SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.into_owned())
        .ok_or_else(|| "invalid Windows-31J text in event".into())
}
pub(crate) fn read_field<'a>(input: &mut &'a [u8], label: &str) -> Result<&'a [u8], String> {
    let size = usize::try_from(read_i32(input, label)?)
        .map_err(|_| format!("invalid length for {label}"))?;
    let field = take(input, size, label)?;
    Ok(field.strip_suffix(&[0]).unwrap_or(field))
}

pub(crate) fn read_i32(input: &mut &[u8], label: &str) -> Result<i32, String> {
    let (value, remaining) = input
        .split_first_chunk::<4>()
        .ok_or_else(|| format!("truncated WID at {label}"))?;
    *input = remaining;
    Ok(i32::from_le_bytes(*value))
}

pub(crate) fn take<'a>(input: &mut &'a [u8], size: usize, label: &str) -> Result<&'a [u8], String> {
    let (field, remaining) = input
        .split_at_checked(size)
        .ok_or_else(|| format!("truncated WID at {label}"))?;
    *input = remaining;
    Ok(field)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_maximum_life_preserves_coefficient_across_level_changes() {
        let mut stats = MemberAptitudes {
            growth: Default::default(),
            physical: [6; 6],
            mental: [0; 5],
            life: None,
            innate: Default::default(),
        };
        stats.import_life(2, 24, None);
        assert!(stats.life.is_none());
        stats.import_life(2, 12, None);
        let saved = serde_json::to_vec(&stats).unwrap();
        let mut stats: MemberAptitudes = serde_json::from_slice(&saved).unwrap();
        assert_eq!(stats.max_life(1).unwrap(), 8); // 8.5 rounds to even
        assert_eq!(stats.max_life(3).unwrap(), 16); // 15.5 rounds to even
        assert_eq!(stats.max_life(2).unwrap(), 12);
        stats.import_life(2, 12, Some(0.49));
        assert_eq!(stats.max_life(3).unwrap(), 15);
        stats.import_life(2, 1, None);
        assert_eq!(stats.max_life(1).unwrap(), 1);
        stats.import_life(2, 48, None);
        assert_eq!(stats.max_life(3).unwrap(), 62);
    }

    #[test]
    fn saved_member_aptitude_adds_or_subtracts_mental_trait() {
        let aptitudes = MemberAptitudes {
            growth: Default::default(),
            physical: [1, 2, 3, 4, 9, 7],
            mental: [3, -2, 0, 0, 0],
            life: None,
            innate: Default::default(),
        };
        assert_eq!(aptitudes.aptitude(4, 1), 12);
        assert_eq!(aptitudes.aptitude(4, -1), 6);
        assert_eq!(aptitudes.aptitude(2, -2), 5);
        assert_eq!(half_aptitude(aptitudes.aptitude(0, 2)), 0);
    }

    fn parse_event(mut input: &[u8], area_id: i32) -> Result<Conversation, String> {
        let mut event = read_entry(&mut input, area_id)?;
        event.start(
            &mut InnState::new(0),
            &mut [],
            Path::new("."),
            &mut Scene::new(Ok(HashMap::new())),
        )?;
        Ok(event)
    }

    fn fixture(opcode: u8, ignition: i32) -> Vec<u8> {
        fn number(bytes: &mut Vec<u8>, value: i32) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        fn field(bytes: &mut Vec<u8>, value: &[u8]) {
            number(bytes, value.len() as i32);
            bytes.extend_from_slice(value);
        }

        let mut bytes = vec![0; 5];
        field(&mut bytes, b"Area\0");
        number(&mut bytes, 40_002);
        number(&mut bytes, 1); // event count
        number(&mut bytes, 1); // root count
        bytes.push(0);
        field(&mut bytes, b"Start\0");
        number(&mut bytes, 40_001);
        bytes.push(opcode);
        field(&mut bytes, b"Message\0");
        number(&mut bytes, 40_000);
        field(&mut bytes, b"\0");
        field(&mut bytes, b"\x93\xfa\x96\x7b\r\n\x87\x40\0");
        number(&mut bytes, 1);
        number(&mut bytes, ignition);
        field(&mut bytes, b"");
        bytes
    }

    #[test]
    fn classic_branch_keeps_siblings_in_order_and_reads_properties_last() {
        fn header(bytes: &mut Vec<u8>, opcode: u8, name: &[u8], count: i32) {
            bytes.push(opcode);
            bytes.extend_from_slice(&(name.len() as i32).to_le_bytes());
            bytes.extend_from_slice(name);
            bytes.extend_from_slice(&count.to_le_bytes());
        }

        let mut bytes = 1_i32.to_le_bytes().to_vec();
        header(&mut bytes, 15, b"Branch\0", 50_002);
        header(&mut bytes, 0, b"First\0", 40_001);
        header(&mut bytes, 10, b"Pause\0", 0);
        bytes.extend_from_slice(&3_i32.to_le_bytes());
        header(&mut bytes, 10, b"Second\0", 50_000);
        bytes.extend_from_slice(&0_i32.to_le_bytes()); // v5 marker for Second
        bytes.extend_from_slice(&7_i32.to_le_bytes());
        bytes.extend_from_slice(&0_i32.to_le_bytes()); // v5 marker for Branch
        bytes.extend_from_slice(&5_i32.to_le_bytes());
        bytes.extend_from_slice(b"Flag\0");

        let mut input = bytes.as_slice();
        let event = read_simple_event(&mut input).unwrap();
        assert!(input.is_empty());
        let nodes = &event.tree.nodes;
        assert_eq!(event.tree.roots, [3]);
        assert_eq!(nodes[3].children, [1, 2]);
        assert_eq!(nodes[1].children, [0]);
        assert_eq!(nodes[1].name, "First");
        assert_eq!(nodes[2].name, "Second");
        assert!(matches!(nodes[0].kind, Kind::Wait(3)));
        assert!(matches!(nodes[2].kind, Kind::Wait(7)));
        assert!(matches!(&nodes[3].kind, Kind::BranchFlag(name) if name == "Flag"));
    }

    #[test]
    fn classic_tail_transfer_does_not_consume_a_return_frame() {
        let mut event = conversation(Vec::new(), Vec::new());
        event.jump(Some(1)).unwrap();
        event.jump(None).unwrap();
        assert_eq!(event.jump_depth, 1);
        assert_eq!(event.returns.len(), 1);
    }

    #[test]
    fn classic_package_index_reuses_definition_but_not_execution_state() {
        let dir =
            std::env::temp_dir().join(format!("reiwa-classic-package-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("Package99.wid");
        let mut data = Vec::new();
        for value in [0_i32, 0, 7, 1, 1] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.push(0); // Start
        data.extend_from_slice(&0_i32.to_le_bytes()); // name
        data.extend_from_slice(&40_000_i32.to_le_bytes()); // no children
        fs::write(&path, &data).unwrap();
        let cache = ClassicPackages::default();
        let mut work = ClassicPackageWork::default();
        let mut first = cache.load(&dir, 7, &mut work).unwrap().unwrap();
        first.current = None;
        let second = cache.clone().load(&dir, 7, &mut work).unwrap().unwrap();
        assert!(Arc::ptr_eq(&first.tree, &second.tree));
        assert_eq!(second.current, Some(0));
        assert!(cache.load(&dir, 99, &mut work).unwrap().is_none());
        assert_eq!(work.loads, 1);
        let duplicate = dir.join("Package2.wid");
        fs::write(&duplicate, data).unwrap();
        let error = ClassicPackages::default()
            .load(&dir, 7, &mut work)
            .err()
            .unwrap();
        assert!(error.contains("duplicate classic package ID"));
        fs::remove_file(duplicate).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn classic_budget_is_shared_across_roots() {
        let mut budget = ClassicBudget {
            remaining: 1,
            minimum_left: 0,
        };
        budget.charge(&[]).unwrap();
        assert!(budget.charge(&[]).is_err());
    }

    #[test]
    fn reads_single_area_entry_message() {
        assert_eq!(
            parse_event(&fixture(6, 1), 2).unwrap().message().unwrap().0,
            "日本\n①"
        );
    }

    #[test]
    fn reads_message_after_bgm_and_consumes_its_path_before_ignition() {
        let mut bytes = fixture(6, 1);
        let child = bytes.windows(8).position(|b| b == b"Message\0").unwrap() - 5;
        let ignition = bytes.len() - 12;
        bytes.splice(ignition..ignition, [2, 0, 0, 0, b'a', 0]);
        bytes.splice(child..child, [7, 0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(
            parse_event(&bytes, 2).unwrap().message().unwrap().0,
            "日本\n①"
        );
    }

    #[test]
    fn rejects_wrong_area_and_opcode_and_ignores_unmatched_ignition() {
        assert!(parse_event(&fixture(6, 1), 1).is_err());
        assert!(parse_event(&fixture(99, 1), 2).is_err());
        assert!(parse_event(&fixture(6, 2), 2).unwrap().message().is_none());
    }

    #[test]
    fn reads_all_roots_and_events_and_runs_the_first_matching_tree() {
        let first = fixture(6, 2);
        let second = fixture(6, 1);
        let event_offset = 5 + 4 + 5 + 4 + 4;
        let ignition_offset = first.len() - 12;
        let mut bytes = first[..ignition_offset].to_vec();
        bytes[event_offset - 4..event_offset].copy_from_slice(&2_i32.to_le_bytes());
        bytes[event_offset..event_offset + 4].copy_from_slice(&2_i32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&first[ignition_offset..]);
        bytes.extend_from_slice(&second[event_offset..]);
        bytes.push(42);

        let mut input = bytes.as_slice();
        let mut event = read_entry(&mut input, 2).unwrap();
        event
            .start(
                &mut InnState::new(0),
                &mut [],
                Path::new("."),
                &mut Scene::new(Ok(HashMap::new())),
            )
            .unwrap();
        assert_eq!(event.message().unwrap().0, "日本\n①");
        assert_eq!(input, &[42]);
    }

    #[test]
    fn money_branch_without_a_matching_child_ends_the_event() {
        let mut bytes = fixture(6, 1);
        let message = bytes.windows(8).position(|b| b == b"Message\0").unwrap();
        bytes[message + 8..message + 12].copy_from_slice(&40_001_i32.to_le_bytes());
        let branch: [u8; 13] = [24, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0];
        bytes.splice(message + 12..message + 12, branch);

        let mut event = parse_event(&bytes, 2).unwrap();
        assert_eq!(event.message().unwrap().0, "日本\n①");
        let mut inn_state = InnState::new(50);
        event
            .choose(
                0,
                &mut inn_state,
                &mut [],
                Path::new("."),
                &mut Scene::new(Ok(HashMap::new())),
            )
            .unwrap();
        assert!(event.message().is_none());
        assert_eq!(inn_state.party.money, 50);
        assert!(!event.ends_scenario());
    }

    #[test]
    fn rejects_truncated_event_data() {
        let data = fixture(6, 1);
        for length in 0..data.len() {
            assert!(parse_event(&data[..length], 2).is_err());
        }
    }
}

fn trace_classic_path(tree:&EventTree, target:usize) -> Option<Vec<usize>> {
    fn search(tree:&EventTree,id:usize,target:usize,path:&mut Vec<usize>,budget:&mut usize)->bool {
        if *budget==0 || path.len()>64 {return false;}
        *budget-=1;
        if id==target {return true;}
        let Some(node)=tree.nodes.get(id) else {return false;};
        for (i,child) in node.children.iter().enumerate() {
            if *budget==0 {break;}
            path.push(i);
            if search(tree,*child,target,path,budget) {return true;}
            path.pop();
        }
        false
    }
    let mut budget=4096;
    for (i,id) in tree.roots.iter().enumerate() {
        let mut path=vec![i];
        if search(tree,*id,target,&mut path,&mut budget) {return Some(path);}
        if budget==0 {break;}
    }
    None
}

fn trace_classic_editor_path(tree:&EventTree,target:usize)->Option<Vec<usize>> {
    let path=trace_classic_path(tree,target)?;
    let synthetic=tree.roots.first().and_then(|id|tree.nodes.get(*id)).is_some_and(|n|matches!(n.kind,Kind::InitialBackground(_)));
    if !synthetic{return Some(path);}
    if path[0]==0{return (path.len()>1).then(||path[1..].to_vec());}
    let mut path=path;path[0]-=1;Some(path)
}
