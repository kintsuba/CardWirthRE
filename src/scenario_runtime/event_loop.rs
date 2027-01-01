//! Event frames, command execution, and continuation across choices.

use super::*;
use crate::event_commands;

// Scope source information to the current frame, including checks performed
// while resolving Continuation::Children after an input wait.
thread_local! {
    static CHECK_CONTEXT: std::cell::RefCell<Option<(Roots,Value,usize)>> = const {std::cell::RefCell::new(None)};
}
struct CheckContextGuard(Option<(Roots,Value,usize)>);
impl Drop for CheckContextGuard {
    fn drop(&mut self) {CHECK_CONTEXT.with_borrow_mut(|v|*v=self.0.take());}
}
impl CheckContextGuard {
    fn new(state:&EventState,area:&Area,frame:&Frame,wsn:bool,is_next:bool)->Option<Self>{
        if !crate::debug_trace::recording_decisions(){return None;}
        let source=next_checkpoint::FrameSource::trace_source(area,state,frame);
        let card=state.card_activation.as_ref().and_then(|c|c.in_use_card.as_ref()).map(|c|c.name.as_str());
        let base=json!({"format":if wsn {"WSN"}else if is_next {"NEXT"}else{"Classic"},
            "area_id":area.id,"source":source,"active_card_name":card});
        Some(Self(CHECK_CONTEXT.with_borrow_mut(|v|v.replace((frame.roots.clone(),base,frame.depth)))))
    }
}
enum Portrait<'a> {
    Image(&'a str),
    Card(PortraitArt),
    Layers(Vec<Value>, Option<event::talk_portraits::Source>),
    PartyMember(u8),
    Enemy(usize),
    Companion(u32),
}

impl From<Selected> for Portrait<'_> {
    fn from(speaker: Selected) -> Self {
        match speaker {
            Selected::Party(slot) => Self::PartyMember(slot),
            Selected::Enemy(index) => Self::Enemy(index),
            Selected::Companion(id) => Self::Companion(id),
        }
    }
}

#[derive(Clone)]
pub(super) struct Frame {
    pub(super) roots: Roots,
    pub(super) next: Option<Continuation>,
    pub(super) depth: usize,
    pub(super) debug_id: u64,
    pub(super) package_path: Option<Rc<Path>>,
    pub(super) scenario_ignition: bool,
    pub(super) checkpoint_source: Option<next_checkpoint::FrameSource>,
}

#[derive(Clone)]
pub(super) enum Continuation {
    Node(Rc<Node>),
    Children(Rc<Node>),
    Effect(Box<event_effect::EffectIgnition>),
}

impl Frame {
    pub(super) fn initial_area_entry(roots: Roots, area: u32) -> Self {
        let mut frame = Self::entry(roots);
        if frame.roots.is_empty() {
            frame.checkpoint_source = Some(next_checkpoint::FrameSource::EmptyAreaEntry(area));
        }
        frame
    }

    pub(super) fn entry(roots: Roots) -> Self {
        Self {
            next: roots.first().cloned().map(Continuation::Node),
            roots,
            depth: 0,
            debug_id: crate::debug_step::frame_id(),
            package_path: None,
            scenario_ignition: false,
            checkpoint_source: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Choice {
    pub(super) id: usize,
    pub(super) next: Option<Rc<Node>>,
}

#[derive(Clone)]
pub(super) struct Pending {
    pub(super) next_message_actions: usize,
    pub(super) next_message_last_wait_actions: usize,
    pub(super) message_scene_changes: usize,
    pub(super) input: PendingInput,
    pub(super) frames: Vec<Frame>,
    pub(super) checkpoint_view: Option<Value>,
}

#[derive(Clone)]
pub(super) enum PendingInput {
    Message(Vec<Choice>),
    SkillLearning(SkillLearning),
    MemberSelection(Vec<u8>, Rc<Node>),
    Wait(crate::script_wait::ScriptWait, crate::script_wait::Work),
    Capture(DeferredCapture, crate::script_wait::Work),
}

#[derive(Clone)]
pub(super) struct DeferredCapture {
    pub(super) plan: crate::jpdc::Plan,
    pub(super) backgrounds: Vec<Rc<BackgroundCell>>,
    pub(super) redisplay: bool,
    pub(super) initial: bool,
}

pub(super) enum Outcome {
    Message(Vec<Choice>, Value),
    SkillLearning(SkillLearning),
    MemberSelection(Vec<u8>, Rc<Node>),
    Wait(crate::script_wait::ScriptWait),
    Capture(DeferredCapture),
    AreaChange(u32),
    ClassicAreaChange(i32),
    BattleStart(u32),
    Complete,
    Defeat,
    ScenarioEnd { complete: bool },
    GameOver,
}

impl EventState {
    pub(super) fn defer_background_capture(
        &mut self,
        cells: &[Rc<BackgroundCell>],
        classic: bool,
        reveal_only: bool,
        replacement_target: Option<Vec<Rc<BackgroundCell>>>,
    ) -> Result<Option<DeferredCapture>, String> {
        if !self.capture_stage && !self.captures.playback {
            return Ok(None);
        }
        let recipes = cells
            .iter().enumerate()
            .filter_map(|(index, cell)| {
                let enabled = |name: &str| {
                    self.variables
                        .as_ref()
                        .and_then(|v| v.flags.get(name))
                        .is_none_or(|flag| flag.value)
                };
                let path = if reveal_only { cell.capture_recipe_on_reveal(enabled) } else { cell.capture_recipe_path(enabled) };
                path.map(|path| (index, path))
            })
            .collect::<Vec<_>>();
        let paths = recipes.iter().map(|(_, path)| *path).collect::<Vec<_>>();
        let indices = recipes.iter().map(|(index, _)| *index).collect::<Vec<_>>();
        let mut capture = if self.capture_stage {
            crate::jpdc::Plan::read(
                &self.directory,
                self.wsn_files.as_deref(),
                paths.iter().copied(),
                self.classic_compatibility.jpdc_before_1_30,
                self.captures.playback && self.captures.blend_capture,
                self.captures.epoch(),
            )?
        } else {
            None
        };
        let playback = if self.captures.playback {
            crate::jpdc::Plan::read_playback(
                &self.directory,
                self.wsn_files.as_deref(),
                &paths,
                &self.captures,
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
            return Ok(None);
        };
        if !plan.needs_client() {
            plan.install_white(&mut self.captures)?;
            return Ok(None);
        }
        if reveal_only {
            plan.allow_legacy_redisplay_fallback();
        }
        let backgrounds = background::captured_backgrounds(
            &self.backgrounds, cells, &indices, &plan, replacement_target, reveal_only, !classic,
        );
        Ok(Some(DeferredCapture {
            plan,
            backgrounds,
            redisplay: classic,
            initial: false,
        }))
    }

    pub(super) fn is_wsn_event(&self) -> bool {
        self.wsn_files.is_some()
            || self
                .card_activation
                .as_ref()
                .is_some_and(|card| card.wsn_scope.is_some())
    }

    pub(super) fn walk(
        &mut self,
        frames: &mut Vec<Frame>,
        area: &Area,
        continuing: &mut crate::script_wait::Work,
    ) -> Result<Outcome, String> {
        let _trace_execution=crate::debug_trace::execution();
        let wsn = self.is_wsn_event();
        let is_next = !self.classic && !wsn;
        let work = continuing;
        while let Some((frame, callers)) = frames.split_last_mut() {
            self.scenario_ignition = frame.scenario_ignition;
            let has_caller = !callers.is_empty();
            // Count real caller frames, not tail links or historical checkpoint depth.
            frame.depth = callers.len();
            if frame.depth > crate::script_wait::EVENT_CALL_DEPTH_LIMIT {
                return Err(if self.classic && !wsn {
                    "classic event exceeds supported call depth"
                } else if is_next {
                    "NEXT event exceeds supported call depth"
                } else {
                    "NEXT event jumps exceed supported depth"
                }
                .into());
            }
            let _check_context=CheckContextGuard::new(self,area,frame,wsn,is_next);
            let next = match frame.next.take() {
                Some(Continuation::Node(node)) => Some(node),
                Some(Continuation::Children(parent)) => {
                    let child=self.child(&parent, |_| true)?;
                    if crate::debug_trace::recording() {
                        crate::debug_trace::row(crate::debug_trace::node_at_depth(frame.depth),json!({"kind":"route","child":child.as_ref().and_then(|n|parent.children.iter().position(|c|Rc::ptr_eq(c,n)))}));
                    }
                    child
                },
                Some(Continuation::Effect(mut ignition)) => {
                    if let Some(roots) = self.resume_effect_ignition(&mut ignition, area)? {
                        let checkpoint_source = ignition.player_event_source(&roots, self, area);
                        frame.next = Some(Continuation::Effect(ignition));
                        let depth = frame.depth + 1;
                        frames.push(Frame {
                            depth,
                            scenario_ignition: true,
                            checkpoint_source,
                            ..Frame::entry(roots)
                        });
                    } else {
                        frames.pop();
                        if self.party_environment.can_game_over(&self.status)
                            && self.inn_state.party.classic_game_over(&self.status)
                        {
                            return Ok(if self.battle.is_some() {
                                Outcome::Complete
                            } else {
                                Outcome::GameOver
                            });
                        }
                    }
                    continue;
                }
                None => None,
            };
            let Some(node) = next else {
                frames.pop();
                continue;
            };
            work.charge_action(if wsn {
                "WSN event exceeds supported action count"
            } else if is_next {
                "NEXT event exceeds supported action count"
            } else {
                "classic event exceeds supported action count"
            })?;
            frame.next = Some(Continuation::Children(node.clone()));
            if let Some(card) = self.card_activation.as_mut() {
                use Action::*;
                let changes = match &node.action {
                    End { .. } | BadEnd | BreakEffect { .. } | Message { .. } | Dialogue { .. }
                    | Music(_) | ElapseTime | CharacterEffect { .. } | EventEffect(_)
                    | ChangeArea(_) | ChangeClassicArea(_) | WsnChangeEnvironment(_)
                    | StartBattle(_) | WsnMoveCard(_) | WsnJoinCast(..) | ChangeCast { .. }
                    | ChangeClassicCoupon { .. } | ChangeEffectTargets { .. } | ChangeBackground(_) | ChangeClassicBackground(_)
                    | ChangeWsnBackground(_) | MoveWsnBackground(_) | ReplaceWsnBackground { .. }
                    | ChangeWsnCouponHolders { .. } | SetWsnVariable(_) | ChangeClassicFlag(..)
                    | RedisplayClassic | MoveBackground { .. } | RemoveBackground(_)
                    | ReplaceBackground(..) | MoveMenuCards { .. } | RestrictOperations(_)
                    | PartyVisibility(_) | PartySize(_) | GiveCoupon { .. } | RemoveCoupon { .. }
                    | GiveSkill { .. } | GiveItem { .. } | GiveClassicItem { .. }
                    | ChangeWsnExpandedCoupon(_) | LoseWsnSelectedCard(_) | RemoveItem { .. }
                    | GiveInfo(_) | RemoveInfo(_) | RemoveSkill { .. } | ChangeMoney(_)
                    | ChangeClassicStep(..) | WsnSubstituteStep(..) | SubstituteClassicStep(..)
                    | SetStep(..) | StepUp(_) | StepDown(_) | SubstituteStep { .. }
                    | SubstituteFlag { .. } | WsnSubstituteFlag(..) | SetFlag(..) | ToggleFlag(_)
                    | Redisplay => true,
                    WsnAudio(audio) => audio.is_bgm(),
                    InnRecord(InnRecordCommand::Change { .. }) => true,
                    BeastCard { operation, .. } => !matches!(operation, CardOperation::Branch),
                    _ => false,
                };
                if changes { card.mark_change(); }
            }
            let trace = if crate::debug_trace::recording() {
                let command = match &node.action {
                    Action::Start => "Start",
                    Action::End { .. } => "End",
                    Action::BadEnd => "BadEnd",
                    Action::BreakEffect { .. } => "BreakEffect",
                    Action::Message { .. } => "Message",
                    Action::Dialogue { .. } => "Dialogue",
                    Action::Music(..) => "Music",
                    Action::Sound(..) => "Sound",
                    Action::WsnAudio(..) => "WsnAudio",
                    Action::Wait(..) => "Wait",
                    Action::ClassicWait(..) => "ClassicWait",
                    Action::ElapseTime => "ElapseTime",
                    Action::CharacterEffect { .. } => "CharacterEffect",
                    Action::EventEffect(..) => "EventEffect",
                    Action::ChangeArea(..) => "ChangeArea",
                    Action::ChangeClassicArea(..) => "ChangeClassicArea",
                    Action::WsnChangeEnvironment(..) => "WsnChangeEnvironment",
                    Action::StartBattle(..) => "StartBattle",
                    Action::BranchArea => "BranchArea",
                    Action::BranchBattle => "BranchBattle",
                    Action::WsnBranchBattle => "WsnBranchBattle",
                    Action::WsnMoveCard(..) => "WsnMoveCard",
                    Action::BranchIsBattle => "BranchIsBattle",
                    Action::SelectMember { .. } => "SelectMember",
                    Action::SelectRatedMember(..) => "SelectRatedMember",
                    Action::BranchClassicCoupon { .. } => "BranchClassicCoupon",
                    Action::BranchCast(..) => "BranchCast",
                    Action::WsnJoinCast(..) => "WsnJoinCast",
                    Action::ChangeCast { .. } => "ChangeCast",
                    Action::ChangeClassicCoupon { .. } => "ChangeClassicCoupon",
                    Action::ChangeEffectTargets { .. } => "ChangeEffectTargets",
                    Action::BranchAbility(..) => "BranchAbility",
                    Action::ChangeBackground(..) => "ChangeBackground",
                    Action::ChangeClassicBackground(..) => "ChangeClassicBackground",
                    Action::ChangeWsnBackground(..) => "ChangeWsnBackground",
                    Action::MoveWsnBackground(..) => "MoveWsnBackground",
                    Action::ReplaceWsnBackground { .. } => "ReplaceWsnBackground",
                    Action::WsnUnsupported(..) => "WsnUnsupported",
                    Action::ChangeWsnCouponHolders { .. } => "ChangeWsnCouponHolders",
                    Action::SetWsnVariable(..) => "SetWsnVariable",
                    Action::BranchWsnVariable(..) => "BranchWsnVariable",
                    Action::CheckWsnVariable(..) => "CheckWsnVariable",
                    Action::ChangeClassicFlag(..) => "ChangeClassicFlag",
                    Action::RedisplayClassic => "RedisplayClassic",
                    Action::MoveBackground { .. } => "MoveBackground",
                    Action::RemoveBackground(..) => "RemoveBackground",
                    Action::ReplaceBackground(..) => "ReplaceBackground",
                    Action::MoveMenuCards { .. } => "MoveMenuCards",
                    Action::RestrictOperations(..) => "RestrictOperations",
                    Action::PartyVisibility(..) => "PartyVisibility",
                    Action::PartySize(..) => "PartySize",
                    Action::Coupon { .. } => "Coupon",
                    Action::GiveCoupon { .. } => "GiveCoupon",
                    Action::RemoveCoupon { .. } => "RemoveCoupon",
                    Action::GiveSkill { .. } => "GiveSkill",
                    Action::GiveItem { .. } => "GiveItem",
                    Action::GiveClassicItem { .. } => "GiveClassicItem",
                    Action::WsnCouponBranch(..) => "WsnCouponBranch",
                    Action::ChangeWsnExpandedCoupon(..) => "ChangeWsnExpandedCoupon",
                    Action::WsnKeycodeBranch(..) => "WsnKeycodeBranch",
                    Action::WsnCardBranch(..) => "WsnCardBranch",
                    Action::LoseWsnSelectedCard(..) => "LoseWsnSelectedCard",
                    Action::BranchItem { .. } => "BranchItem",
                    Action::RemoveItem { .. } => "RemoveItem",
                    Action::GiveInfo(..) => "GiveInfo",
                    Action::BranchInfo(..) => "BranchInfo",
                    Action::RemoveInfo(..) => "RemoveInfo",
                    Action::BeastCard { .. } => "BeastCard",
                    Action::BranchSkill { .. } => "BranchSkill",
                    Action::RemoveSkill { .. } => "RemoveSkill",
                    Action::BranchKeycode { .. } => "BranchKeycode",
                    Action::BranchRandom(..) => "BranchRandom",
                    Action::WsnMultiRandom => "WsnMultiRandom",
                    Action::SelectClassicRandomCast(..) => "SelectClassicRandomCast",
                    Action::SelectRandomCast { .. } => "SelectRandomCast",
                    Action::BranchMoney(..) => "BranchMoney",
                    Action::BranchClassicPartyNumber(..) => "BranchClassicPartyNumber",
                    Action::BranchLevel { .. } => "BranchLevel",
                    Action::BranchClassicLevel { .. } => "BranchClassicLevel",
                    Action::BranchRound { .. } => "BranchRound",
                    Action::ChangeMoney(..) => "ChangeMoney",
                    Action::BranchStep(..) => "BranchStep",
                    Action::BranchClassicStep(..) => "BranchClassicStep",
                    Action::ChangeClassicStep(..) => "ChangeClassicStep",
                    Action::WsnSubstituteStep(..) => "WsnSubstituteStep",
                    Action::ClassicPackage { call, .. } => if *call { "ClassicPackageCall" } else { "ClassicPackageLink" },
                    Action::BranchStepThreshold(..) => "BranchStepThreshold",
                    Action::BranchClassicStepThreshold(..) => "BranchClassicStepThreshold",
                    Action::SubstituteClassicStep(..) => "SubstituteClassicStep",
                    Action::CompareClassicSteps(..) => "CompareClassicSteps",
                    Action::CheckClassicStep(..) => "CheckClassicStep",
                    Action::InnRecord(..) => "InnRecord",
                    Action::BranchStatus { .. } => "BranchStatus",
                    Action::BranchClassicStatus(..) => "BranchClassicStatus",
                    Action::SetStep(..) => "SetStep",
                    Action::StepUp(..) => "StepUp",
                    Action::StepDown(..) => "StepDown",
                    Action::SubstituteStep { .. } => "SubstituteStep",
                    Action::CompareSteps(..) => "CompareSteps",
                    Action::SubstituteFlag { .. } => "SubstituteFlag",
                    Action::WsnSubstituteFlag(..) => "WsnSubstituteFlag",
                    Action::CompareFlags(..) => "CompareFlags",
                    Action::WsnCompareFlags(..) => "WsnCompareFlags",
                    Action::BranchFlag(..) => "BranchFlag",
                    Action::CheckFlag(..) => "CheckFlag",
                    Action::CheckStep { .. } => "CheckStep",
                    Action::SetFlag(..) => "SetFlag",
                    Action::ToggleFlag(..) => "ToggleFlag",
                    Action::Redisplay => "Redisplay",
                    Action::Local { call, .. } => if *call { "LocalCall" } else { "LocalLink" },
                    Action::Package { call, .. } => if *call { "PackageCall" } else { "PackageLink" },
                    Action::Unsupported(..) => "Unsupported",
                };
                let source = next_checkpoint::FrameSource::trace_source(area,self,frame);
                let path = trace_path(&frame.roots,&node);
                let selected=crate::debug_trace::selected(self.selected,&self.inn_state.party);
                crate::debug_trace::observe_selection(selected.clone());
                let card = self.card_activation.as_ref().and_then(|c|c.in_use_card.as_ref()).map(|c|c.name.as_str());
                let location=serde_json::json!({"format":if wsn {"WSN"} else if is_next {"NEXT"} else {"Classic"},"area_id":area.id,"source":source,"path":path,"active_card_name":card});
                if crate::debug_step::enabled() {
                    let mut stack=callers.iter().map(|f|(f.debug_id,json!({"source":next_checkpoint::FrameSource::trace_source(area,self,f),"return_path":match &f.next {Some(Continuation::Node(n)|Continuation::Children(n))=>trace_path(&f.roots,n),_=>None}}))).collect::<Vec<_>>();
                    stack.push((frame.debug_id,location.clone()));
                    crate::debug_step::boundary(command,location.clone(),stack)?;
                }
                let seq = crate::debug_trace::node(frame.depth,command,location);
                let names = match &node.action {
                    Action::ChangeClassicFlag(n,_) | Action::SetFlag(n,_) | Action::ToggleFlag(n) | Action::WsnSubstituteFlag(_,n) | Action::SubstituteFlag{destination:n,..} => vec![("flag",n.clone())],
                    Action::ChangeClassicStep(n,_) | Action::SetStep(n,_) | Action::StepUp(n) | Action::StepDown(n) | Action::WsnSubstituteStep(_,n) | Action::SubstituteClassicStep(_,n) | Action::SubstituteStep{destination:n,..} => vec![("step",n.clone())],
                    Action::SetWsnVariable(a) => vec![("flag",a.flag.clone()),("step",a.step.clone())],
                    _ => vec![],
                };
                let values=names.into_iter().filter(|(_,n)|!n.is_empty()).map(|(k,n)| {
                    let (scope,v)=self.trace_variable(k,&n); if scope=="unloaded" {crate::debug_trace::watch(k,&n);} (k,n,scope,v)
                }).collect::<Vec<_>>();
                Some((seq,selected,values,node.clone(),frame.depth))
            } else { None };
            self.inn_state.diagnostic_observe_live("before_content",None,&self.party_beasts);
            let debug_cards=(crate::debug_step::watches("card_gain")&&matches!(&node.action,Action::GiveItem{..}|Action::GiveClassicItem{..}|Action::GiveSkill{..}|Action::BeastCard{operation:CardOperation::Grant,..})).then(||crate::debug_step::cards(&self.inn_state.party));
            macro_rules! trace_finish {
                () => { self.inn_state.diagnostic_observe_live("content",trace.as_ref().map(|v|v.0),&self.party_beasts); if let Some(cards)=debug_cards.as_ref(){crate::debug_step::card_changes(cards,&self.inn_state.party);}
                    if let Some((seq,before,values,_,_))=trace.as_ref() {
                    crate::debug_trace::selection(*seq,before.clone(),crate::debug_trace::selected(self.selected,&self.inn_state.party));
                    for (k,n,scope,old) in values {
                        let (_,v)=self.trace_variable(k,n);
                        let (scope,before)=if *scope=="unloaded" {("scenario",crate::debug_trace::baseline(k,n))} else {(*scope,old.clone())};
                        crate::debug_trace::variable(*seq,k,n,scope,before,v);
                    }
                } }
            }
            macro_rules! trace_outcome {
                ($outcome:expr) => {{
                    let outcome=$outcome;
                    trace_finish!();
                    if let (Some((seq,_,_,_,_)), Outcome::Message(_,view))=(trace.as_ref(),&outcome) {
                        crate::debug_trace::row(*seq,serde_json::json!({"kind":"message","speaker_slot":view["speaker_slot"],"speaker_enemy_id":view["speaker_enemy_id"],"speaker_companion_id":view["speaker_companion_id"],"speaker_name":view["speaker_slot"].as_u64().and_then(|slot|self.inn_state.party.member_name(slot as u8)).or_else(||view["speaker_companion_id"].as_u64().and_then(|id|self.classic_companions.name(id as u32))).or_else(||view["speaker_enemy_id"].as_u64().and_then(|id|self.battle.as_ref()?.enemies.get(id as usize).map(|e|e.name.as_str()))),"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party),"waiting":true}));
                    }
                    if let Some((seq,_,_,_,_))=trace.as_ref() {
                        let result=match &outcome {
                            Outcome::Message(..)=>"message", Outcome::SkillLearning(..)=>"skill_learning",
                            Outcome::MemberSelection(..)=>"member_selection", Outcome::Wait(..)=>"wait",
                            Outcome::Capture(..)=>"capture", Outcome::AreaChange(..)|Outcome::ClassicAreaChange(..)=>"area_change",
                            Outcome::BattleStart(..)=>"battle_start", Outcome::Complete=>"complete",
                            Outcome::Defeat=>"defeat",Outcome::ScenarioEnd{..}=>"scenario_end",Outcome::GameOver=>"game_over",
                        };
                        crate::debug_trace::row(*seq,json!({"kind":"outcome","result":result}));
                    }
                    Ok(outcome)
                }}
            }
            match &node.action {
                Action::Start => {}
                Action::End { complete } => {
                    if *complete {
                        self.inn_state.change_completion_stamp(&self.title, true);
                    }
                    return trace_outcome!(Outcome::ScenarioEnd {
                        complete: *complete,
                    });
                }
                Action::BreakEffect { consume } => {
                    self.effect_targets = None;
                    if let Some(card) = &mut self.card_activation {
                        card.break_effect(*consume);
                    }
                    return trace_outcome!(Outcome::Complete);
                }
                Action::Music(track) => self.play_music(track),
                Action::Sound(sound) => self.play_sound(sound),
                Action::WsnAudio(audio) => self.play_wsn_event_audio(audio),
                Action::Wait(value) => {
                    // NEXT v7 uses tenths of a second or negative milliseconds.
                    let millis = u64::from(value.unsigned_abs()) * if *value < 0 { 1 } else { 100 };
                    if self.yield_waits && millis > 0 {
                        return trace_outcome!(Outcome::Wait(crate::script_wait::ScriptWait::new(millis)));
                    }
                    self.waits_ms.push(millis);
                    if self.visual_playback.is_some() {
                        self.record_visual_event(
                            area,
                            json!({ "kind": "wait", "millis": millis }),
                        )?;
                    }
                }
                Action::ClassicWait(value) => {
                    let millis = event::classic_wait_ms(*value);
                    if self.yield_waits && millis > 0 {
                        return trace_outcome!(Outcome::Wait(crate::script_wait::ScriptWait::new(millis)));
                    }
                    self.waits_ms.push(millis);
                }
                Action::ElapseTime => {
                    self.elapse_party_time();
                    if !self.status.is_empty() && self.party_defeated() {
                        if self.battle.is_none() {
                            return trace_outcome!(Outcome::GameOver);
                        }
                        if let Some(card) = &mut self.card_activation {
                            card.interrupted = true;
                        }
                        self.battle_round.resolving = true;
                        return trace_outcome!(Outcome::Complete);
                    }
                }
                Action::ChangeArea(id) => return trace_outcome!(Outcome::AreaChange(*id)),
                Action::WsnChangeEnvironment(change) => change.apply(&mut self.party_environment),
                Action::ChangeClassicArea(id) => return trace_outcome!(Outcome::ClassicAreaChange(*id)),
                Action::StartBattle(id) => return trace_outcome!(Outcome::BattleStart(*id)),
                Action::BadEnd => {
                    return trace_outcome!(if self.classic && self.battle.is_some() {
                        if self.party_environment.can_game_over(&self.status) {
                            Outcome::Defeat
                        } else {
                            Outcome::Complete
                        }
                    } else {
                        Outcome::GameOver
                    });
                }
                Action::BranchIsBattle => {
                    frame.next = self.boolean_branch(&node, self.battle.is_some())?;
                }
                Action::WsnBranchBattle => {
                    // A card from another scenario cannot resolve a battle ID against
                    // the host scenario. Reboot takes its first available child.
                    let target = if self.foreign_card() {
                        self.child(&node, |_| true)?
                    } else {
                        let id = self.battle
                            .as_ref()
                            .map(|battle| battle.id)
                            .or(self.battle_round.result_battle_id)
                            .and_then(|id| i32::try_from(id).ok())
                            .unwrap_or(-1);
                        crate::event_commands::classic_value_branch(id, |value| {
                            self.child(&node, |name| event::classic_value_label(name) == Some(value))
                        })?
                    };
                    frame.next = target.map(Continuation::Node);
                }
                Action::BranchArea | Action::BranchBattle => {
                    // The current area remains the originating area while in battle.
                    let id = if matches!(node.action, Action::BranchArea) {
                        Some(area.id)
                    } else {
                        self.battle
                            .as_ref()
                            .map(|battle| battle.id)
                            .or(self.battle_round.result_battle_id)
                    };
                    let mut target = match id {
                        Some(id) if self.classic => self.child(&node, |name| {
                            event::classic_value_label(name) == i32::try_from(id).ok()
                        })?,
                        Some(id) => {
                            self.child(&node, |name| name.parse::<u32>().ok() == Some(id))?
                        }
                        None => None,
                    };
                    if target.is_none() {
                        target = self.child(&node, |name| matches!(name, "Default" | "-1"))?;
                    }
                    frame.next = target.map(Continuation::Node);
                }
                Action::SelectMember {
                    all,
                    random,
                    classic,
                } => {
                    let candidates = if *classic {
                        event::classic_member_candidates(
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                            *all,
                        )
                    } else {
                        self.member_candidates(*all)
                    };
                    if !random {
                        return trace_outcome!(Outcome::MemberSelection(candidates, node));
                    }
                    self.selected = random_slot(&candidates).map(Selected::Party);
                    frame.next = self.boolean_branch(&node, self.selected.is_some())?;
                }
                Action::SelectRatedMember(selection) => {
                    let found = selection.branch(
                        &self.status,
                        self.inn_state.party.members.as_deref(),
                        &mut self.selected,
                    );
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchAbility(check) => {
                    let result = match self.selected {
                        Some(fighter @ (Selected::Enemy(_) | Selected::Companion(_)))
                            if check.uses_selected() =>
                        {
                            let aptitude = self
                                .fighter_profile(fighter)
                                .aptitude(check.physical, check.mental);
                            !self.fighter_reversed(fighter)
                                && check
                                    .roll(&self.cast_state(fighter)?.status, aptitude)
                                    .unwrap_or(false)
                        }
                        _ => {
                            let mut selected = match self.selected {
                                Some(Selected::Party(slot)) => Some(slot),
                                _ => None,
                            };
                            let result = check.party(
                                &self.status,
                                self.inn_state.party.members.as_deref(),
                                &mut selected,
                            );
                            self.selected = selected.map(Selected::Party);
                            result
                        }
                    };
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::ChangeBackground(cells) => {
                    if let Some(capture) = self.defer_background_capture(cells, false, false, None)? {
                        return trace_outcome!(Outcome::Capture(capture));
                    }
                    compose_background(&mut self.backgrounds, cells, true);
                }
                Action::ChangeWsnBackground(cells) => {
                    let path = self
                        .wsn_files
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    let cells = crate::wsn::read_backgrounds(path, cells, false)?;
                    if let Some(capture) = self.defer_background_capture(&cells, true, false, None)? {
                        return trace_outcome!(Outcome::Capture(capture));
                    }
                    compose_background(&mut self.backgrounds, &cells, false);
                    self.redisplay_classic()?;
                }
                Action::MoveWsnBackground(movement) => {
                    if move_wsn_background(&mut self.backgrounds, movement) {
                        self.redisplay_classic()?;
                    }
                }
                Action::ReplaceWsnBackground {
                    name,
                    cells,
                    ignore_effect_booster,
                } => {
                    let path = self
                        .wsn_files
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    let mut backgrounds = self.backgrounds.clone();
                    if let Some(replacements) = replace_wsn_background(
                        &mut backgrounds, path, name, cells, *ignore_effect_booster,
                    )? {
                        if let Some(capture) = self.defer_background_capture(&replacements, true, false, Some(backgrounds.clone()))? {
                            return trace_outcome!(Outcome::Capture(capture));
                        }
                        self.backgrounds = backgrounds;
                        self.redisplay_classic()?;
                    }
                }
                Action::WsnUnsupported(kind) => {
                    return Err(format!("unsupported WSN event content: {kind}"))
                }
                Action::ChangeClassicBackground(cells) => {
                    if let Some(capture) = self.defer_background_capture(cells, true, false, None)? {
                        return trace_outcome!(Outcome::Capture(capture));
                    }
                    compose_background(&mut self.backgrounds, cells, false);
                    self.redisplay_classic()?;
                }
                Action::RedisplayClassic => {
                    if self.classic
                        && self.wsn_files.is_none()
                        && self.captures.playback
                        && self.captures.blend_capture
                    {
                        let cells = self.backgrounds.clone();
                        if let Ok(Some(capture)) = self.defer_background_capture(&cells, true, true, None)
                        {
                            return trace_outcome!(Outcome::Capture(capture));
                        }
                    }
                    self.redisplay_classic()?;
                }
                Action::ChangeClassicFlag(name, value) => {
                    let before = self.wsn_auto_enemy_count()?;
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = value.unwrap_or(!flag.value);
                    }
                    self.wsn_redraw_changed_enemies(before)?;
                }
                Action::MoveBackground {
                    name,
                    position,
                    size,
                } => self.move_background(area, name, position.as_ref(), size.as_ref())?,
                Action::RemoveBackground(name) => {
                    self.replace_background(name, &[]);
                }
                Action::ReplaceBackground(name, cells) => self.replace_background(name, cells),
                Action::WsnMoveCard(movement) => self.move_wsn_cards(movement)?,
                Action::MoveMenuCards {
                    group,
                    position,
                    flip,
                } => {
                    if let Some(position) = position
                        .as_ref()
                        .filter(|_| !group.is_empty() && self.battle.is_none())
                    {
                        self.move_menu_cards(area, group, position, *flip)?;
                    }
                }
                Action::RestrictOperations(restrictions) => self.restrictions = *restrictions,
                Action::PartyVisibility(visible) => self.party_visible = *visible,
                Action::PartySize(threshold) => {
                    let size = self.member_candidates(true).len() as u32;
                    frame.next = self.boolean_branch(&node, size >= *threshold)?;
                }
                Action::Coupon {
                    name,
                    scope,
                    invert,
                } => {
                    let found = self.branch_coupon(name, *scope, *invert)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::GiveCoupon {
                    name,
                    value,
                    scope,
                    invert,
                } => {
                    self.change_coupon(name, *scope, *invert, Some(*value))?;
                }
                Action::WsnCouponBranch(branch) => {
                    frame.next = self
                        .wsn_coupon_branch(&node, branch)?
                        .map(Continuation::Node);
                }
                Action::BranchClassicCoupon { name, scope } => {
                    let found = self.branch_coupon_in_format(name, *scope, false, true)?;
                    if crate::debug_trace::recording(){crate::debug_trace::decision("coupon",json!(found),json!({"name":crate::debug_trace::short(name),"scope":scope,"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party)}));}
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::ChangeWsnExpandedCoupon(change) => self.change_wsn_expanded_coupon(change)?,
                Action::ChangeClassicCoupon { name, value, scope } => {
                    self.change_classic_coupon(name, *value, *scope)?;
                }
                Action::ChangeEffectTargets {
                    scope,
                    holding,
                    add,
                } => {
                    self.change_wsn_effect_targets(*scope, holding, *add)?;
                }
                Action::ChangeWsnCouponHolders {
                    holding,
                    name,
                    value,
                } => {
                    event::change_wsn_party_coupons(
                        &mut self.inn_state.party,
                        &self.status,
                        holding,
                        name,
                        *value,
                    );
                    if let Some(battle) = self.battle.clone() {
                        for (index, enemy) in battle.enemies.iter().enumerate() {
                            if !self.enemy_visible(index, enemy)? {
                                continue;
                            }
                            let cast = self.enemy_state(index)?;
                            if !cast.status.vanished
                                && !cast.coupons.contains_key("：Ｒ")
                                && cast.coupons.contains_key(holding)
                            {
                                cast.change_coupon(name, *value);
                            }
                        }
                    }
                }
                Action::RemoveCoupon { name, scope } => {
                    self.change_coupon(name, *scope, false, None)?;
                }
                Action::InnRecord(command) => match command {
                    InnRecordCommand::Branch(record) => {
                        frame.next =
                            self.boolean_branch(&node, record.is_present(&self.inn_state))?;
                    }
                    InnRecordCommand::Change { record, add } => {
                        record.change(&mut self.inn_state, *add);
                    }
                },
                Action::CharacterEffect {
                    target,
                    motions,
                    sound,
                    check,
                    attribute,
                    visual,
                } => {
                    if self.apply_character_effect(*target, motions, *check, *attribute, *visual)? {
                        if let Some(sound) = sound {
                            self.play_effect_sound(sound);
                        }
                    }
                    if self.status.iter().any(|status| status.vanished) && self.party_defeated() {
                        return trace_outcome!(if self.battle.is_some() {
                            Outcome::Complete
                        } else {
                            Outcome::GameOver
                        });
                    }
                }
                Action::EventEffect(effect) => {
                    if effect.ignites() {
                        let ignition = self.start_effect_ignition(effect, area)?;
                        let depth = frame.depth + 1;
                        frames.push(Frame {
                            next: Some(Continuation::Effect(Box::new(ignition))),
                            depth,
                            ..Frame::entry(Roots::default())
                        });
                        trace_finish!(); continue;
                    }
                    self.apply_event_effect(effect)?;
                    if self.status.iter().any(|status| status.vanished)
                        && self.party_environment.can_game_over(&self.status)
                        && self.inn_state.party.classic_game_over(&self.status)
                    {
                        return trace_outcome!(if self.battle.is_some() {
                            Outcome::Complete
                        } else {
                            Outcome::GameOver
                        });
                    }
                }
                Action::BranchCast(id) => {
                    let present = id.is_some_and(|id| self.classic_companions.get(id).is_some());
                    frame.next = self.boolean_branch(&node, present)?;
                }
                Action::WsnJoinCast(id, timing) => {
                    let path = self.wsn_files.as_deref().ok_or("no WSN scenario path")?;
                    if self.classic_companions.join_wsn(path, *id)? {
                        if let Some(battle) = self.battle.clone() {
                            self.activate_wsn_companion(&battle, *id, *timing)?;
                        }
                    }
                }
                Action::ChangeCast { id, join } => {
                    if let Some(id) = *id {
                        self.classic_companions.change_in_format(
                            &self.directory,
                            id,
                            *join,
                            self.classic,
                        )?;
                        if !join {
                            let fighter = Selected::Companion(id);
                            self.battle_round.remove_companion(id);
                            if let Some(card) = &mut self.card_activation {
                                card.fighter_left(fighter);
                            }
                            if self.selected == Some(fighter) {
                                self.selected = None;
                            }
                        }
                    }
                }
                Action::GiveItem {
                    id,
                    quantity,
                    scope,
                } => self.give_item(*id, *quantity, *scope)?,
                Action::GiveClassicItem {
                    id,
                    quantity,
                    scope,
                } => {
                    self.give_classic_item(*id, *quantity, *scope)?;
                }
                Action::GiveSkill {
                    id,
                    quantity,
                    scope,
                } => {
                    if let Some(learning) = self.give_skill(*id, *quantity, *scope)? {
                        return trace_outcome!(Outcome::SkillLearning(learning));
                    }
                }
                Action::LoseWsnSelectedCard(kind) => self.lose_wsn_selected_card(*kind)?,
                Action::WsnCardBranch(branch) => {
                    let found = self.wsn_card_branch(*branch)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchItem {
                    id,
                    quantity,
                    scope,
                } => {
                    let found = self.has_item(*id, *quantity, *scope)?;
                    if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("owned_item",json!(found),json!({"id":id,"requested":quantity,"scope":scope,"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party)}));}
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::RemoveItem {
                    id,
                    quantity,
                    scope,
                } => self.remove_item(*id, *quantity, *scope)?,
                Action::GiveInfo(id) => {
                    InfoCard::grant(
                        &mut self.info_cards,
                        &self.directory,
                        *id,
                        self.classic,
                        self.wsn_files.as_deref(),
                    )?;
                }
                Action::BranchInfo(id) => {
                    let found = self.info_cards.iter().any(|card| card.id == *id);
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::RemoveInfo(id) => self.info_cards.retain(|card| card.id != *id),
                Action::BeastCard {
                    operation,
                    id,
                    quantity,
                    scope,
                } => match operation {
                    CardOperation::Grant => self.give_beast(*id, *quantity, *scope)?,
                    CardOperation::Branch => {
                        let found = self.has_beast(*id, *quantity, *scope)?;
                    if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("owned_beast",json!(found),json!({"id":id,"requested":quantity,"scope":scope,"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party)}));}
                        frame.next = self.boolean_branch(&node, found)?;
                    }
                    CardOperation::Remove => self.remove_beast(*id, *quantity, *scope)?,
                },
                Action::BranchSkill {
                    id,
                    quantity,
                    scope,
                } => {
                    let found = self.branch_skill(*id, *quantity, *scope)?;
                    if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("owned_skill",json!(found),json!({"id":id,"requested":quantity,"scope":scope,"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party)}));}
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::RemoveSkill {
                    id,
                    quantity,
                    scope,
                } => self.remove_skill(*id, *quantity, *scope)?,
                Action::WsnKeycodeBranch(branch) => {
                    let found = self.wsn_keycode_branch(branch)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchKeycode {
                    keycode,
                    scope,
                    category,
                } => {
                    let found = self.has_keycode(*scope, *category, keycode)?;
                    if crate::debug_trace::recording(){crate::debug_trace::decision("owned_keycode",json!(found),json!({"keycode":crate::debug_trace::short(keycode),"scope":scope,"selected":crate::debug_trace::selected(self.selected,&self.inn_state.party)}));}
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchStatus { status, scope } => {
                    let result = self.branch_status(*status, *scope)?;
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::BranchClassicStatus(condition, target, invert) => {
                    let condition = self.classic_compatibility.status(*condition);
                    let result = if matches!(target, event::StatusTarget::Selected) {
                        if let Some(fighter) = self.classic_selected_member() {
                            let reversed = self.fighter_reversed(fighter);
                            let status = match fighter {
                                Selected::Party(slot) => &self.status[usize::from(slot)],
                                cast => &self.cast_state(cast)?.status,
                            };
                            status.matches_classic_life_status(condition, reversed) ^ *invert
                        } else {
                            false
                        }
                    } else {
                        target.party_branch(
                            condition,
                            *invert,
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                            &mut self.selected,
                        )
                    };
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::WsnMultiRandom => {
                    let mut candidates = Vec::new();
                    for child in &node.children {
                        if self.check_child(child)? {
                            candidates.push(child.clone());
                        }
                    }
                    frame.next = (!candidates.is_empty()).then(|| {
                        Continuation::Node(
                            candidates[random_below(candidates.len() as u32) as usize].clone(),
                        )
                    });
                }
                Action::BranchRandom(percent) => {
                    let roll=random_below(100);
                    if crate::debug_trace::recording(){crate::debug_trace::decision("random",json!(roll<*percent),json!({"roll":roll,"operator":"<","threshold":percent,"range":100}));}
                    frame.next = self.boolean_branch(&node, roll < *percent)?;
                }
                Action::SelectClassicRandomCast(selection) => {
                    let found = self.select_classic_random_cast(*selection)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::SelectRandomCast {
                    ranges,
                    levels,
                    status,
                } => {
                    let found = self.select_random_cast(*ranges, *levels, *status)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchMoney(amount) => {
                    frame.next =
                        self.boolean_branch(&node, self.inn_state.party.money >= *amount)?;
                }
                Action::BranchLevel { average, minimum } => {
                    let level = if *average {
                        let total: u32 = self
                            .status
                            .iter()
                            .map(|member| u32::from(member.level))
                            .sum();
                        total.checked_div(self.status.len() as u32)
                    } else {
                        self.selected_or_random()?
                            .map(|slot| u32::from(self.status[usize::from(slot)].level))
                    };
                    frame.next =
                        self.boolean_branch(&node, level.is_some_and(|level| level >= *minimum))?;
                }
                Action::BranchClassicLevel { average, minimum } => {
                    let level = if *average {
                        event::classic_average_level(
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                        )
                    } else {
                        match self.classic_selected_member() {
                            Some(Selected::Party(slot)) => {
                                Some(i32::from(self.status[usize::from(slot)].level))
                            }
                            Some(cast) => Some(i32::from(self.cast_state(cast)?.status.level)),
                            None => None,
                        }
                    };
                    frame.next =
                        self.boolean_branch(&node, level.is_some_and(|level| level >= *minimum))?;
                }
                Action::BranchRound {
                    reference,
                    comparison,
                } => {
                    let matched = self.battle.is_some()
                        && reference.cmp(&i64::from(self.battle_round.number)) == *comparison;
                    frame.next = self.boolean_branch(&node, matched)?;
                }
                Action::ChangeMoney(amount) => self.inn_state.party.change_money(*amount),
                Action::BranchClassicPartyNumber(minimum) => {
                    let count = self.inn_state.party.members.as_ref().map_or(0, Vec::len) as i32;
                    frame.next = self.boolean_branch(&node, count >= *minimum)?;
                }
                Action::BranchClassicStep(name) => {
                    let value=self.event_step(name)?.map(|s|s.value);
                    if crate::debug_trace::recording(){let (scope,_)=self.trace_variable("step",name); crate::debug_trace::reference("step",scope,name,json!(value));}
                    if let Some(value) = value {
                        frame.next = event_commands::classic_value_branch(value, |value| {
                            self.child(&node, |label| {
                                event::classic_value_label(label) == Some(value)
                            })
                        })?
                        .map(Continuation::Node);
                    }
                }
                Action::WsnSubstituteStep(from, to) => {
                    let selected = match self.selected {
                        Some(Selected::Party(slot)) => Some(slot),
                        _ => None,
                    };
                    let value = event::substitute_step_value(
                        from,
                        self.event_step(from)?,
                        self.event_step(to)?,
                        selected,
                    );
                    if let Some(value) = value {
                        if let Some(steps) = self.event_steps_mut(to)? {
                            event::StepChange::Set(value).apply(steps, to);
                        }
                    }
                }
                Action::ChangeClassicStep(name, change) => {
                    if let Some(steps) = self.event_steps_mut(name)? {
                        change.apply(steps, name);
                    }
                }
                Action::BranchStep(name) => {
                    let value = self
                        .variables()?
                        .steps
                        .get(name)
                        .ok_or_else(|| format!("undefined NEXT step {name:?}"))?
                        .value;
                    if crate::debug_trace::recording(){crate::debug_trace::reference("step","scenario",name,json!(value));}
                    let selected = self.child(&node, |name| name.parse() == Ok(value))?;
                    frame.next = match selected {
                        Some(child) => Some(Continuation::Node(child)),
                        None => self
                            .child(&node, |name| name == "Default")?
                            .map(Continuation::Node),
                    };
                }
                Action::SetStep(name, value) => {
                    let step = self
                        .variables()?
                        .steps
                        .get_mut(name)
                        .ok_or_else(|| format!("undefined NEXT step {name:?}"))?;
                    step.value = u32::try_from(*value)
                        .unwrap_or(0)
                        .min(step.count.saturating_sub(1));
                }
                Action::BranchClassicStepThreshold(name, minimum) => {
                    let value=self.event_step(name)?.map(|s|s.value);
                    if crate::debug_trace::recording(){let (scope,_)=self.trace_variable("step",name);crate::debug_trace::variable_decision("step",scope,name,json!(value),">=",json!(minimum),json!(value.map(|v|v>=*minimum)));}
                    if let Some(value)=value {frame.next=self.boolean_branch(&node,value>=*minimum)?;}
                }
                Action::SubstituteClassicStep(source, destination) => {
                    let selected = match self.selected {
                        Some(Selected::Party(slot)) => Some(slot),
                        _ => None,
                    };
                    if self.wsn_files.is_some() {
                        let value = self.event_step(source)?.map(|step| step.value);
                        if let Some(steps) = self.event_steps_mut(destination)? {
                            if let Some(value) = value {
                                event::StepChange::Set(value).apply(steps, destination);
                            } else if matches!(
                                source.to_ascii_lowercase().as_str(),
                                "??random" | "??selectedplayer"
                            ) {
                                event::substitute_classic_step(
                                    steps,
                                    source,
                                    destination,
                                    selected,
                                );
                            }
                        }
                    } else {
                        event::substitute_classic_step(
                            self.classic_steps.as_mut().map_err(|error| error.clone())?,
                            source,
                            destination,
                            selected,
                        );
                    }
                }
                Action::CompareClassicSteps(first, second) => {
                    let label = event_commands::comparison_label(
                        self.event_step(first)?.map(|step| step.value),
                        self.event_step(second)?.map(|step| step.value),
                    );
                    frame.next = self
                        .child(&node, |name| Some(name) == label)?
                        .map(Continuation::Node);
                }
                Action::BranchStepThreshold(name, minimum) => {
                    if let Some(step) = self.variables()?.steps.get(name) {
                        let meets_threshold = i64::from(step.value) >= i64::from(*minimum);
                        if crate::debug_trace::recording(){crate::debug_trace::variable_decision("step","scenario",name,json!(step.value),">=",json!(minimum),json!(meets_threshold));}
                        frame.next = self.boolean_branch(&node, meets_threshold)?;
                    }
                }
                Action::StepUp(name) => {
                    if let Some(step) = self.variables()?.steps.get_mut(name) {
                        if step.value < step.count.saturating_sub(1) {
                            step.value += 1;
                        }
                    }
                }
                Action::StepDown(name) => {
                    if let Some(step) = self.variables()?.steps.get_mut(name) {
                        step.value = step.value.saturating_sub(1);
                    }
                }
                Action::SubstituteStep {
                    source,
                    destination,
                } => {
                    let selected = self.selected;
                    let steps = &mut self.variables()?.steps;
                    let source_value = steps.get(source).map(|step| step.value);
                    let step = steps
                        .get_mut(destination)
                        .ok_or_else(|| format!("undefined NEXT step {destination:?}"))?;
                    let value = match source_value {
                        Some(value) => value,
                        None if source.eq_ignore_ascii_case("??SelectedPlayer") => match selected {
                            Some(Selected::Party(slot)) => u32::from(slot) + 1,
                            _ => 0,
                        },
                        None if source.eq_ignore_ascii_case("??Random") => {
                            random_below(step.count.max(1))
                        }
                        None => return Err(format!("undefined NEXT step {source:?}")),
                    };
                    step.value = value.min(step.count.saturating_sub(1));
                }
                Action::CompareSteps(first, second) => {
                    let steps = &self.variables()?.steps;
                    let a=steps.get(first).map(|v|v.value);
                    let b=steps.get(second).map(|v|v.value);
                    let label=event_commands::comparison_label(a,b);
                    if crate::debug_trace::recording_decisions(){
                        crate::debug_trace::compare_references("step",("scenario",first,json!(a)),("scenario",second,json!(b)),json!(label));
                    }
                    frame.next = if let Some(branch)=label {
                        self.child(&node, |name| name == branch)?
                            .map(Continuation::Node)
                    } else {
                        None
                    };
                }
                Action::SubstituteFlag {
                    source,
                    destination,
                } => {
                    event::substitute_flag(&mut self.variables()?.flags, source, destination);
                }
                Action::WsnSubstituteFlag(source, destination) => {
                    let before = self.wsn_auto_enemy_count()?;
                    // Resolve both names in Reboot's local-first WSN scope.
                    // A foreign card must never read/write the host's flags.
                    if self.event_flag(destination)?.is_some() {
                        let value = self.event_flag(source)?.map(|flag| flag.value).or_else(|| {
                            source.eq_ignore_ascii_case("??Random").then(|| random_below(2) == 0)
                        });
                        if let Some(value) = value {
                            if let Some(flag) = self.event_flag_mut(destination)? {
                                flag.value = value;
                            }
                        }
                    }
                    self.wsn_redraw_changed_enemies(before)?;
                }
                Action::WsnCompareFlags(first, second) => {
                    let a = self.event_flag(first)?.map(|flag|flag.value);
                    let b = self.event_flag(second)?.map(|flag|flag.value);
                    let equal=a.zip(b).map(|(a,b)|a==b);
                    if crate::debug_trace::recording_decisions(){
                        let (scope_a,_)=self.trace_variable("flag",first);
                        let (scope_b,_)=self.trace_variable("flag",second);
                        crate::debug_trace::compare_references("flag",(scope_a,first,json!(a)),(scope_b,second,json!(b)),json!(equal));
                    }
                    if let Some(equal)=equal {
                        frame.next = self.boolean_branch(&node, equal)?;
                    } else if !self.foreign_card() {
                        frame.next = None;
                    }
                    // Reboot uses the first child for an undefined foreign-card flag.
                }
                Action::CompareFlags(first, second) => {
                    let flags = &self.variables()?.flags;
                    let a=flags.get(first).map(|v|v.value);
                    let b=flags.get(second).map(|v|v.value);
                    let result=a.zip(b).map(|(a,b)|a==b);
                    if crate::debug_trace::recording_decisions(){
                        crate::debug_trace::compare_references("flag",("scenario",first,json!(a)),("scenario",second,json!(b)),json!(result));
                    }
                    frame.next = if let Some(equal)=result {
                        self.boolean_branch(&node, equal)?
                    } else {
                        None
                    };
                }
                Action::BranchFlag(name) => {
                    // Reboot follows the first child when the flag is undefined.
                    let value=self.event_flag(name)?.map(|flag|flag.value);
                    if crate::debug_trace::recording(){
                        let (scope,_)=self.trace_variable("flag",name);
                        crate::debug_trace::variable_decision("flag",scope,name,json!(value),"=",json!(true),json!(value));
                    }
                    if let Some(found)=value {frame.next=self.boolean_branch(&node,found)?;}
                }
                Action::SetWsnVariable(assignment) => {
                    let before = self.wsn_auto_enemy_count()?;
                    self.assign_wsn(assignment)?;
                    self.wsn_redraw_changed_enemies(before)?;
                }
                Action::BranchWsnVariable(expression) => {
                    let result = self.wsn_condition(expression);
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::CheckFlag(_)
                | Action::CheckStep { .. }
                | Action::CheckClassicStep(..)
                | Action::CheckWsnVariable(_) => {
                    if !self.check(&node.action)? {
                        frame.next = None;
                    }
                }
                Action::SetFlag(name, value) => {
                    let before = self.wsn_auto_enemy_count()?;
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = *value;
                    } else if self.wsn_files.is_none() {
                        return Err(format!("undefined NEXT flag {name:?}"));
                    }
                    self.wsn_redraw_changed_enemies(before)?;
                }
                Action::ToggleFlag(name) => {
                    let before = self.wsn_auto_enemy_count()?;
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = !flag.value;
                    } else if self.wsn_files.is_none() {
                        return Err(format!("undefined NEXT flag {name:?}"));
                    }
                    self.wsn_redraw_changed_enemies(before)?;
                }
                Action::Redisplay => {} // Card visibility is evaluated when displaying the area.
                Action::Local {
                    target,
                    call,
                    classic,
                } => {
                    let start = frame
                        .roots
                        .iter()
                        .find(|root| root.name == *target)
                        .cloned();
                    let Some(start) = start else {
                        if *classic {
                            trace_finish!(); continue;
                        }
                        return Err(format!("undefined NEXT event start {target:?}"));
                    };
                    let returns = *call && (!classic || !node.children.is_empty());
                    let target_frame = Frame {
                        next: Some(Continuation::Node(start)),
                        depth: frame.depth + usize::from(returns),
                        debug_id: if returns {crate::debug_step::frame_id()} else {frame.debug_id},
                        ..frame.clone()
                    };
                    if returns {
                        frames.push(target_frame);
                    } else {
                        *frame = target_frame;
                    }
                }
                Action::ClassicPackage { id, call } => {
                    if self.wsn_files.is_some() && self.foreign_card() {
                        trace_finish!(); continue;
                    }
                    let source = next_checkpoint::FrameSource::ClassicPackage(*id);
                    let shared = callers.iter().chain(std::iter::once(&*frame))
                        .find(|f| f.checkpoint_source.as_ref() == Some(&source))
                        .map(|f| f.roots.clone());
                    let roots = if shared.is_some() {
                        shared
                    } else {
                        match &self.wsn_files {
                            Some(path) => crate::wsn::read_package(path, *id)?,
                            None => self.classic_packages.load(&self.directory, *id, &mut work.packages)?,
                        }.map(|package| event_actions::event_roots(&package))
                    };
                    if let Some(roots) = roots {
                        let returns = (*call || has_caller) && !node.children.is_empty();
                        let target_frame = Frame {
                            depth: frame.depth + usize::from(returns),
                            debug_id: if returns {crate::debug_step::frame_id()} else {frame.debug_id},
                            scenario_ignition: wsn || frame.scenario_ignition,
                            checkpoint_source: Some(source),
                            ..Frame::entry(roots)
                        };
                        if returns {
                            frames.push(target_frame);
                        } else {
                            *frame = target_frame;
                        }
                    }
                }
                Action::Package { id, call } => {
                    let source = next_checkpoint::FrameSource::Package(*id);
                    let (roots, package_path) = if let Some(shared) =
                        callers.iter().chain(std::iter::once(&*frame))
                            .find(|f| f.checkpoint_source.as_ref() == Some(&source))
                    {
                        (shared.roots.clone(), shared.package_path.clone())
                    } else {
                        let wid = find_wid(&self.directory, *id, Header::Package)?;
                        (package(&wid).map_err(|error| at(&wid.path, error))?,
                            Some(Rc::from(wid.path.as_path())))
                    };
                    let target_frame = Frame {
                        depth: frame.depth + usize::from(*call),
                        debug_id: if *call {crate::debug_step::frame_id()} else {frame.debug_id},
                        package_path,
                        checkpoint_source: Some(source),
                        ..Frame::entry(roots)
                    };
                    if *call {
                        frames.push(target_frame);
                    } else {
                        *frame = target_frame;
                    }
                }
                Action::Message {
                    text,
                    portrait,
                    layers,
                    columns,
                    layout,
                } => {
                    let composed = if layers.is_empty() {
                        self.message_portrait(portrait)
                    } else {
                        self.message_portraits(layers)?
                    };
                    let Some(portrait) = composed else {
                        trace_finish!(); continue;
                    };
                    if let Some(outcome) = self.message(&node, text, portrait, *columns, *layout)? {
                        return trace_outcome!(outcome);
                    }
                }
                Action::Dialogue {
                    speaker,
                    lines,
                    columns,
                    select_speaker,
                    layout,
                } => {
                    let speaker = match speaker {
                        DialogueSpeaker::Selected => {
                            // In battle, "selected" can be the enemy or a companion.
                            // Only a missing selection falls back to a party member.
                            self.selected =
                                self.selected.or_else(|| self.random_party_member(None));
                            self.selected
                        }
                        DialogueSpeaker::Random | DialogueSpeaker::Unselected => {
                            let except = match speaker {
                                DialogueSpeaker::Unselected => self.selected,
                                _ => None,
                            };
                            self.random_party_member(except)
                        }
                        DialogueSpeaker::Rated { initial, weights } => {
                            event_commands::rated_speaker(
                                (0..self.party_size).zip(&self.status),
                                *initial,
                                weights,
                                |slot, coupon| self.has_coupon(slot, coupon),
                            )?
                            .map(Selected::Party)
                        }
                    };
                    if let Some(speaker) = speaker {
                        let line = event_commands::dialogue_line(lines, |coupon| match speaker {
                            Selected::Party(slot) => self.has_coupon(slot, coupon),
                            cast => self.fighter_has_coupon(cast, coupon),
                        })?;
                        if *select_speaker {
                            self.selected = Some(speaker);
                        }
                        let Some(line) = line else { trace_finish!(); continue };
                        if let Some(outcome) = self.message(
                            &node,
                            &lines[line].text,
                            Portrait::from(speaker),
                            *columns,
                            *layout,
                        )? {
                            return trace_outcome!(outcome);
                        }
                    }
                }
                Action::Unsupported(label) => {
                    return Err(format!("unsupported NEXT content: {label} ({})", node.name));
                }
            }
            trace_finish!();
            if let Some((seq,_,_,original,depth))=trace.as_ref() {
                if let Some(frame)=frames.get(*depth) {
                    match &frame.next {
                        Some(Continuation::Node(child)) => {
                            if let Some(index)=original.children.iter().position(|c|Rc::ptr_eq(c,child)) {
                                crate::debug_trace::row(*seq,json!({"kind":"route","child":index}));
                            }
                        }
                        None => crate::debug_trace::row(*seq,json!({"kind":"route","child":null})),
                        _=>{}
                    }
                }
            }
        }
        Ok(Outcome::Complete)
    }

    // Attribute speculative checks to the checked child, not to the branch
    // that asks the question. Do not change the execution frame/selection.
    pub(super) fn check_child(&mut self,child:&Rc<Node>)->Result<bool,String>{
        let command=match &child.action {
            Action::CheckFlag(..)=>Some("CheckFlag"),
            Action::CheckStep{..}|Action::CheckClassicStep(..)=>Some("CheckStep"),
            Action::CheckWsnVariable(..)=>Some("CheckWsnVariable"),
            _=>None,
        };
        let _check=if crate::debug_trace::recording_decisions(){
            command.map(|command|{
                let (location,depth)=CHECK_CONTEXT.with_borrow(|v|v.as_ref().map(|(roots,base,depth)|{
                    let mut location=base.clone();location["path"]=json!(trace_path(roots,child));(location,*depth)
                }).unwrap_or((Value::Null,0)));
                crate::debug_trace::check_scope(command,location,depth)
            })
        }else{None};
        self.check(&child.action)
    }
    // Check contents gate a child before it contributes a branch or reply.
    pub(super) fn check(&mut self, action: &Action) -> Result<bool, String> {
        match action {
            Action::CheckFlag(name) => {
                let value=self.event_flag(name)?.map(|flag|flag.value);
                let result=value==Some(true);
                if crate::debug_trace::recording_decisions(){let (scope,_)=self.trace_variable("flag",name);crate::debug_trace::variable_decision("flag",scope,name,json!(value),"=",json!(true),json!(result));}
                Ok(result)
            },
            Action::CheckStep {
                name,
                value,
                comparison,
            } => {
                let actual=self.variables()?.steps.get(name).map(|s|s.value);
                let result=actual.is_some_and(|v|comparison.matches(*value,v));
                if crate::debug_trace::recording_decisions(){crate::debug_trace::variable_decision("step","scenario",name,json!(actual),comparison.trace_operator(),json!(value),json!(result));}
                Ok(result)
            },
            Action::CheckClassicStep(name, value, comparison) => {
                let actual=self.event_step(name)?.map(|s|s.value);
                let result=actual.is_some_and(|v|comparison.matches(*value,v));
                if crate::debug_trace::recording_decisions(){let (scope,_)=self.trace_variable("step",name);crate::debug_trace::variable_decision("step",scope,name,json!(actual),comparison.trace_operator(),json!(value),json!(result));}
                Ok(result)
            },
            Action::CheckWsnVariable(expression) => Ok(self.wsn_condition(expression)),
            _ => Ok(true),
        }
    }

    pub(super) fn child(
        &mut self,
        node: &Node,
        matches: impl Fn(&str) -> bool,
    ) -> Result<Option<Rc<Node>>, String> {
        Ok(event_commands::first_child(
            node.children
                .iter()
                .map(|child| (child, child.name.as_str())),
            matches,
            |child| self.check_child(child),
        )?
        .cloned())
    }

    pub(super) fn boolean_branch(
        &mut self,
        node: &Node,
        result: bool,
    ) -> Result<Option<Continuation>, String> {
        if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("boolean_branch",json!(result),json!({}));}
        let branch = event_commands::boolean_label(result);
        Ok(self
            .child(node, |name| name == branch)?
            .map(Continuation::Node))
    }

    fn message_portrait<'a>(&mut self, path: &'a str) -> Option<Portrait<'a>> {
        let wsn = self.wsn_files.is_some() || self.foreign_card();
        if wsn && path.ends_with("??Card") {
            // A card may have been selected by a keycode branch, rather than
            // being the card whose event is running. Use that exact card.
            self.wsn_selected_card.as_ref()?;
            return Some(Portrait::Card(
                self.selected_card_portrait().unwrap_or_default(),
            ));
        }
        let speaker = match path {
            "??Selected" => {
                if self.selected.is_none()
                    || (wsn
                        && self
                            .selected
                            .is_some_and(|card| self.fighter_vanished(card)))
                {
                    self.selected = self.random_party_member(None);
                }
                self.selected
            }
            "??Random" if wsn => {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            }
            "??Random" => self.random_party_member(None),
            "??Unselected" => self.random_party_member(self.selected),
            _ => return Some(Portrait::Image(path)),
        };
        if wsn && path == "??Unselected" && speaker.is_none() {
            return None;
        }
        Some(speaker.map_or(Portrait::Image(""), Portrait::from))
    }

    fn message_portraits<'a>(
        &mut self,
        layers: &'a [event::talk_portraits::Spec],
    ) -> Result<Option<Portrait<'a>>, String> {
        use event::talk_portraits::Source;
        let mut views = Vec::new();
        let mut first = None;
        for spec in layers {
            let Some(portrait) = self.message_portrait(spec.token()) else {
                continue;
            };
            let (source, art, slot) = match portrait {
                Portrait::Image(path) if path.is_empty() => continue,
                Portrait::Image(path) => {
                    let (image, raster_variants) = self.event_portrait_variants(path)?;
                    views.push(spec.view_variants(Source::Static, image.unwrap_or_default(), None, 1, raster_variants));
                    continue;
                },
                Portrait::PartyMember(slot) => (
                    Source::Character(Selected::Party(slot)),
                    event::talk_portraits::party_art(&self.inn_state.party, slot),
                    Some(slot),
                ),
                Portrait::Enemy(id) => {
                    let (art, party_slot) = self.enemy_talk_art(id)?;
                    (
                        Source::Character(Selected::Enemy(id)),
                        art,
                        party_slot,
                    )
                }
                Portrait::Companion(id) => {
                    let art = self.companion_talk_art(id)?;
                    (Source::Character(Selected::Companion(id)), art, None)
                }
                Portrait::Card(art) => (Source::Card, art, None),
                Portrait::Layers(..) => unreachable!("nested portrait layers"),
            };
            if matches!(source, Source::Character(_) | Source::Card) {
                first.get_or_insert(source);
            }
            views.extend(event::talk_portraits::dynamic_views(spec, source, art, slot));
        }
        event::talk_portraits::cap_views(&mut views)?;
        if views.is_empty() && layers.iter().any(|spec| matches!(spec.token(), "??Random" | "??Selected")) {
            return Ok(Some(Portrait::Image("")));
        }
        Ok((!views.is_empty()).then_some(Portrait::Layers(views, first)))
    }

    fn enemy_talk_art(&self, id: usize) -> Result<(PortraitArt, Option<u8>), String> {
        let Some(enemy) = self.battle.as_ref().and_then(|battle| battle.enemies.get(id)) else {
            return Ok((PortraitArt::default(), None));
        };
        if let Some(files) = self.wsn_files.as_deref() {
            // Reboot's Talk uses the CastCard's original imgpaths, not the
            // optional battlefield-only EnemyCard override artwork.
            return Ok((event::talk_portraits::cast_art(files, enemy.cast_id)?, None));
        }
        Ok((PortraitArt { image: Some(enemy.image.to_vec()), layers: enemy.image_layers.clone() },
            enemy.portrait_slot))
    }

    fn companion_talk_art(&self, id: u32) -> Result<PortraitArt, String> {
        self.wsn_files.as_deref().map(|files| event::talk_portraits::cast_art(files, id))
            .transpose().map(Option::unwrap_or_default)
    }

    pub(super) fn owned_event_materials(&self) -> Option<&event::owned_materials::MaterialSet> {
        if self.scenario_ignition {
            return None;
        }
        let card = self.card_activation.as_ref()?;
        card.materials.as_ref().or_else(|| card.wsn_scope.as_ref()?.materials.as_ref())
    }

    fn event_portrait_variants(&self, path: &str) -> Result<(Option<Vec<u8>>, Vec<crate::wsn_art::Variant>), String> {
        let scaled = if !self.scenario_ignition {
            self.card_activation.as_ref().and_then(|card| card.wsn_scope.as_ref()).map(|scope| scope.scaled_images)
        } else { None };
        if let Some(materials) = self.owned_event_materials() {
            let image = self.event_portrait_image(path)?;
            let mut budget = crate::wsn_art::MAX_LAYER_BYTES.saturating_sub(image.as_ref().map_or(0, Vec::len));
            let variants = crate::wsn_art::variants(path, &mut budget, |name, density| {
                // Retained base files are never resolved against the current scenario.
                let retained_variant = crate::wsn_art::scaled_path_for(name, density)
                    .and_then(|high| materials.get(&high));
                if materials.get(name).is_some() ||
                    (image.as_ref().is_none_or(Vec::is_empty) && retained_variant.is_some()) {
                    return Ok(if scaled.unwrap_or(false) {
                        retained_variant.map(|b| b.to_vec())
                    } else { None });
                }
                crate::material::read_shared_image_variant(name, density, scenario::MAX_IMAGE_BYTES)
            });
            return Ok((image, variants));
        }
        if let Some(files) = self.wsn_files.as_deref() {
            let (image, variants) = crate::wsn::portrait_variants(files, path,
                scaled.unwrap_or(files.scaled_images()?))?;
            return Ok((Some(image), variants));
        }
        Ok((self.event_portrait_image(path)?, Vec::new()))
    }

    // Some(empty) explicitly means an owned card's material was absent.
    // Only None allows the client to resolve against the current scenario.
    fn event_portrait_image(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        if path.is_empty() {
            return Ok(None);
        }
        if let Some(materials) = self.owned_event_materials() {
            return match materials.get(path) {
                Some(data) => Ok(Some(data.to_vec())),
                None => Ok(Some(
                    crate::material::read_shared_image(path, scenario::MAX_IMAGE_BYTES)?
                        .unwrap_or_default(),
                )),
            };
        }
        self.wsn_files
            .as_deref()
            .map(|scenario| crate::wsn::read_portrait(scenario, path))
            .transpose()
    }

    fn message(
        &mut self,
        node: &Node,
        text: &str,
        portrait: Portrait<'_>,
        columns: u32,
        layout: event::MessageLayout,
    ) -> Result<Option<Outcome>, String> {
        let wsn = self.wsn_files.is_some() || self.foreign_card();
        let authored_text = text;
        let text = if wsn {
            self.expand_event_wsn_text(text)
        } else if text.contains(['%', '$']) {
            self.variables()?.expand_text(text, true)
        } else {
            text.to_owned()
        };
        let text = if wsn {
            Cow::Borrowed(text.as_str())
        } else {
            scenario::expand_classic_steps(&text, self.classic_steps.as_ref().ok())
        };
        let replies = event_commands::message_choices(
            node.children
                .iter()
                .map(|child| (child, child.name.as_str())),
            |child| self.check_child(child),
        )?;
        if text.is_empty() && replies.entries.len() <= 1 {
            return Ok(None);
        }
        let choices: Vec<_> = replies
            .entries
            .iter()
            .map(|(id, label, _)| json!({"id": id, "label": label}))
            .collect();
        let mut view = json!({
            "phase": "message",
            "finished": false,
            "message": text,
            "_dialogue_source": authored_text,
            "portrait": "",
            "choices": choices,
            "selection_columns": columns.max(1),
            "bgm": self.bgm,
            "sounds": self.sounds,
        });
        if let Some(choice) = replies.auto_advance {
            view["auto_advance_choice"] = json!(choice);
        }
        layout.add_to(&mut view);
        match portrait {
            Portrait::Image(path) => {
                view["portrait"] = json!(path);
                let (image, variants) = self.event_portrait_variants(path)?;
                if let Some(image) = image {
                    if self.owned_event_materials().is_some() {
                        view["portrait"] = json!("");
                    }
                    if !image.is_empty() || !variants.is_empty() {
                        if !variants.is_empty() {
                            let spec = event::talk_portraits::Spec { path: path.to_owned(), position: crate::wsn_art::Position::Default };
                            view["portrait_layers"] = json!([spec.view_variants(event::talk_portraits::Source::Static, image, None, 1, variants)]);
                        } else {
                            view["portrait_image"] = json!(image);
                        }
                    }
                }
            }
            Portrait::Card(art) => {
                event::talk_portraits::add_dynamic_art(&mut view, "??Card", event::talk_portraits::Source::Card, art)?;
                if let Some(card) = &self.wsn_selected_card {
                    view["speaker_card_name"] = json!(card.name);
                }
            }
            Portrait::Layers(layers, speaker) => {
                use event::talk_portraits::Source;
                view["portrait_layers"] = json!(layers);
                match speaker {
                    Some(Source::Character(Selected::Party(slot))) => view["speaker_slot"] = json!(slot),
                    Some(Source::Character(Selected::Enemy(id))) => view["speaker_enemy_id"] = json!(id),
                    Some(Source::Character(Selected::Companion(id))) => view["speaker_companion_id"] = json!(id),
                    Some(Source::Card) => if let Some(card) = &self.wsn_selected_card {
                        view["speaker_card_name"] = json!(card.name);
                    },
                    _ => (),
                }
            }
            Portrait::PartyMember(slot) => {
                view["speaker_slot"] = json!(slot);
                if wsn {
                    let art = event::talk_portraits::party_art(&self.inn_state.party, slot);
                    event::talk_portraits::add_dynamic_art(&mut view, "??Selected", event::talk_portraits::Source::Character(Selected::Party(slot)), art)?;
                }
            }
            Portrait::Enemy(index) => {
                view["speaker_enemy_id"] = json!(index);
                if wsn {
                    let (art, _) = self.enemy_talk_art(index)?;
                    event::talk_portraits::add_dynamic_art(&mut view, "??Selected", event::talk_portraits::Source::Character(Selected::Enemy(index)), art)?;
                }
            }
            Portrait::Companion(id) => {
                view["speaker_companion_id"] = json!(id);
                if wsn {
                    let art = self.companion_talk_art(id)?;
                    event::talk_portraits::add_dynamic_art(&mut view, "??Selected", event::talk_portraits::Source::Character(Selected::Companion(id)), art)?;
                }
            }
        }
        Ok(Some(Outcome::Message(
            replies
                .entries
                .into_iter()
                .map(|(id, _, next)| Choice {
                    id,
                    next: next.cloned(),
                })
                .collect(),
            view,
        )))
    }
}


fn trace_path(roots: &Roots, target: &Rc<Node>) -> Option<Vec<usize>> {
    fn search(node: &Rc<Node>, target: &Rc<Node>, path: &mut Vec<usize>, budget: &mut usize) -> bool {
        if *budget == 0 || path.len()>64 { return false; }
        *budget -= 1;
        if Rc::ptr_eq(node,target) { return true; }
        for (i,child) in node.children.iter().enumerate() {
            if *budget==0 {break;}
            path.push(i);
            if search(child,target,path,budget) { return true; }
            path.pop();
        }
        false
    }
    let mut budget=4096;
    for (i,root) in roots.iter().enumerate() {
        let mut path=vec![i];
        if search(root,target,&mut path,&mut budget) { return Some(path); }
        if budget==0 {break;}
    }
    None
}
