//! Scenario execution shared by Classic, NEXT, and WSN, including battles,
//! card effects, and backgrounds. NEXT also uses this module to run area events.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{json, Value};

use crate::event::{self, decode, read_field, read_i32, take};
use crate::event::{
    default_member_level, BackpackCard, BackpackItem, BackpackSkill, DialogueLine, DialogueSpeaker,
    EquippedItem, Member, NextCardStack, Party, SLOT_COUPONS,
};
use crate::event_commands::InnRecordCommand;
use crate::inn::{Inn, InnState};
use crate::scenario::{self, ClassicStep, Flag, NextVariables};
use crate::skill::{
    half_aptitude, skill_use_limit, Enhancement, LifeStatus, MemberStatus, Mentality, PocketAction,
    TimedCondition,
};

mod area_queries;
mod area_session;
mod background;
pub(crate) use background::captured_backgrounds;
mod battle_round;
mod card_play;

pub(crate) fn validate_import_item(item: &crate::event::BackpackItem) -> Result<(), String> {
    card_play::read_stored_item(item).map(|_| ())
}
mod classic_binary;
pub(crate) mod search;
pub(crate) use classic_binary::{read_inn_member, read_inn_party, InnParty};
mod companions;
mod event_actions;
mod event_branches;
mod event_cards;
mod event_effect;
mod event_loop;
pub(crate) mod inventory;
mod next_binary;
pub(crate) fn skip_owned_next_card(input: &mut &[u8], kind: u8, level: u8) -> Result<(), String> {
    read_next_cast_card(input, kind, level).map(|_| ())
}
mod next_checkpoint;
mod scene_view;
mod session;
mod variable_scope;
pub(crate) use variable_scope::virtual_dialogue_step;
mod wsn_content;
mod wsn_coupon;
mod wsn_keycode;
mod wsn_references;

pub(crate) use area_queries::{
    area_wsn_coupon_branch, area_wsn_card_branch, area_wsn_keycode_branch, area_expand_wsn_coupon_name,
};
pub(crate) use area_session::{
    area_beasts, area_has_keycode, area_items, area_skills, area_lose_wsn_selected_card, area_change_wsn_expanded_coupon, select_area_cast, AreaSkillResult,
    AreaState,
};
pub(crate) use background::{
    classic_background_names, compose_background, is_effect_booster_path, move_wsn_background,
    read_classic_backgrounds, redisplay_backgrounds, replace_wsn_background, write_background_view,
    BackgroundCell, BackgroundContent, BackgroundVariables, ClassicBackgroundNames, WsnText,
};
pub(crate) use card_play::capture_binary_materials;
pub(crate) use card_play::{
    classic_item_view, equipped_item_view, read_owned_skill, skill_status_view,
    stored_item_identity, validate_wsn_beast, SkillDefinition,
};
pub(crate) use classic_binary::{import_classic_party_profiles, read_classic_beast};
pub(crate) use companions::{CompanionStart, Companions};
pub(crate) use event_cards::{dismiss_unconscious_summons, write_summons, SkillLearning};
pub(crate) use event_effect::{
    read_classic_effect, read_wsn_effect, life_change_view, EffectTargetScope, EventEffect, EFFECT_TARGET,
};
pub(crate) use inventory::{
    commit_pending_vanish, item_view, load_party_beasts, recover_vanished_items, save_party_beasts,
    validate_classic_item_uses, validate_item_uses,
};
pub(crate) use next_binary::{
    number, read_beast, read_item, read_skill, signed_number, text, unpack_wid,
};
pub(crate) use next_checkpoint::{inspect_next_checkpoint, resume_next, AreaBattlePause, WsnFighters};
pub use session::open_next;
pub(crate) use wsn_content::load_wsn_item;
pub(crate) use wsn_coupon::{WsnCouponBranch, WsnCouponChange, WsnCouponScope};
pub(crate) use wsn_keycode::{PortraitArt, WsnKeycodeBranch, WsnKeycodeScope, WsnSelectedCard};
pub(crate) use wsn_references::{AreaParty, WsnReferences};

pub(crate) enum SelectionUpdate<T> {
    Keep,
    Set(T),
    Clear,
}

impl<T: PartialEq> SelectionUpdate<T> {
    fn between(before: Option<T>, after: Option<T>) -> Self {
        if before == after {
            Self::Keep
        } else if let Some(target) = after {
            Self::Set(target)
        } else {
            Self::Clear
        }
    }

    pub(crate) fn apply_to(self, selected: &mut Option<T>) {
        match self {
            Self::Keep => {}
            Self::Set(target) => *selected = Some(target),
            Self::Clear => *selected = None,
        }
    }
}

use background::{embedded_image_parts, read_backgrounds};
use battle_round::{
    checked_effect, BattleCard, BattleDeck, BattleProfile, BattleRound, EffectCheck, EffectOutcome,
    NextDraw,
};
use card_play::{
    read_stored_item, stored_item_has_keycode, stored_item_matches, write_item_use_view,
    CardActivation, CardEffect, CardSelection, CombatCard, ItemUse, SavedAttachment,
    RECYCLE_KEYCODE,
};
use event_branches::{keycode_event, numeric_event};
use event_cards::{add_summons, dismiss_summons};
use event_effect::{
    condition_motion, life_motion, read_mentality, AppliedEffect, AttributedMotion,
    CharacterMotion, EffectAttribute, EffectSound, EffectTarget, MotionElement, StatusMotion,
};
use event_loop::{Continuation, Frame, Outcome, Pending, PendingInput};
use inventory::{store_shared_card, teach_skill};
use next_binary::{
    byte, find_wid, find_wid_optional, package, read_beast_header, read_beast_record,
    read_beast_with_keycodes, read_cast_image, read_cast_status, read_item_header,
    read_motion_records, read_next_cast_card, read_next_cast_state, Header, Wid,
};
use next_checkpoint::CardSource;
use scene_view::CoordinateTransform;

pub(crate) type PartyBeasts = HashMap<u8, Vec<CombatCard>>;

struct Node {
    name: String,
    children: Vec<Rc<Node>>,
    action: Action,
}

// Releasing the last handle to a long event chain must not recurse either.
impl Drop for Node {
    fn drop(&mut self) {
        let mut pending = std::mem::take(&mut self.children);
        while let Some(child) = pending.pop() {
            if let Ok(mut child) = Rc::try_unwrap(child) {
                pending.append(&mut child.children);
            }
        }
    }
}

type Roots = Rc<[Rc<Node>]>;

#[derive(Clone, Copy)]
pub(crate) struct WsnCardBranch {
    pub(crate) kind: WsnCardKind,
    pub(crate) id: u32,
    pub(crate) quantity: u32,
    pub(crate) scope: WsnCardScope,
    pub(crate) invert: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsnCardKind {
    Item,
    Skill,
    Beast,
}

impl WsnCardKind {
    pub(crate) fn resource(self) -> &'static str {
        match self {
            Self::Item => "ItemCard",
            Self::Skill => "SkillCard",
            Self::Beast => "BeastCard",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WsnCardScope {
    Selected,
    Random,
    Party,
    Backpack,
    PartyAndBackpack,
    Field,
    Enemy,
    Companions,
    FieldCasts,
}

enum Action {
    Start,
    End {
        complete: bool,
    },
    BadEnd,
    BreakEffect { consume: bool },
    Message {
        text: String,
        portrait: String,
        layers: Vec<event::talk_portraits::Spec>,
        columns: u32,
        layout: event::MessageLayout,
    },
    Dialogue {
        speaker: DialogueSpeaker,
        lines: Vec<DialogueLine>,
        columns: u32,
        select_speaker: bool,
        layout: event::MessageLayout,
    },
    Music(String),
    Sound(String),
    WsnAudio(crate::wsn_audio::Audio),
    Wait(i32),
    ClassicWait(i32),
    ElapseTime,
    CharacterEffect {
        target: EffectTarget,
        motions: Vec<AttributedMotion>,
        sound: Option<EffectSound>,
        check: Option<EffectCheck>,
        attribute: EffectAttribute,
        visual: Option<event_effect::EffectVisual>,
    },
    EventEffect(EventEffect),
    ChangeArea(u32),
    ChangeClassicArea(i32),
    WsnChangeEnvironment(crate::wsn::EnvironmentChange),
    StartBattle(u32),
    BranchArea,
    BranchBattle,
    WsnBranchBattle,
    WsnMoveCard(crate::wsn_card_move::CardMove),
    BranchIsBattle,
    SelectMember {
        all: bool,
        random: bool,
        classic: bool,
    },
    SelectRatedMember(event::RatedMemberSelection),
    BranchClassicCoupon {
        name: String,
        scope: u8,
    },
    BranchCast(Option<u32>),
    WsnJoinCast(u32, CompanionStart),
    ChangeCast {
        id: Option<u32>,
        join: bool,
    },
    ChangeClassicCoupon {
        name: String,
        value: Option<i32>,
        scope: u8,
    },
    ChangeEffectTargets {
        scope: EffectTargetScope,
        holding: String,
        add: bool,
    },
    BranchAbility(event::AbilityCheck),
    ChangeBackground(Vec<Rc<BackgroundCell>>),
    ChangeClassicBackground(Vec<Rc<BackgroundCell>>),
    ChangeWsnBackground(Vec<crate::wsn::Background>),
    MoveWsnBackground(crate::wsn::BackgroundMove),
    ReplaceWsnBackground {
        name: String,
        cells: Vec<crate::wsn::Background>,
        ignore_effect_booster: bool,
    },
    WsnUnsupported(String),
    ChangeWsnCouponHolders {
        holding: String,
        name: String,
        value: Option<i32>,
    },
    SetWsnVariable(crate::wsn_expression::Assignment),
    BranchWsnVariable(String),
    CheckWsnVariable(String),
    ChangeClassicFlag(String, Option<bool>),
    RedisplayClassic,
    MoveBackground {
        name: String,
        position: Option<CoordinateTransform>,
        size: Option<CoordinateTransform>,
    },
    RemoveBackground(String),
    ReplaceBackground(String, Vec<Rc<BackgroundCell>>),
    MoveMenuCards {
        group: String,
        position: Option<CoordinateTransform>,
        flip: bool,
    },
    RestrictOperations(Restrictions),
    PartyVisibility(bool),
    PartySize(u32),
    Coupon {
        name: String,
        scope: u8,
        invert: bool,
    },
    GiveCoupon {
        name: String,
        value: i32,
        scope: u8,
        invert: bool,
    },
    RemoveCoupon {
        name: String,
        scope: u8,
    },
    GiveSkill {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    GiveItem {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    GiveClassicItem {
        id: i32,
        quantity: i32,
        scope: u8,
    },
    WsnCouponBranch(WsnCouponBranch),
    ChangeWsnExpandedCoupon(WsnCouponChange),
    WsnKeycodeBranch(WsnKeycodeBranch),
    WsnCardBranch(WsnCardBranch),
    LoseWsnSelectedCard(WsnCardKind),
    BranchItem {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    RemoveItem {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    GiveInfo(u32),
    BranchInfo(u32),
    RemoveInfo(u32),
    BeastCard {
        operation: CardOperation,
        id: u32,
        quantity: u32,
        scope: u8,
    },
    BranchSkill {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    RemoveSkill {
        id: u32,
        quantity: u32,
        scope: u8,
    },
    BranchKeycode {
        keycode: String,
        scope: u8,
        category: KeycodeCategory,
    },
    BranchRandom(u32),
    WsnMultiRandom,
    SelectClassicRandomCast(event::ClassicRandomCast),
    SelectRandomCast {
        ranges: u8,
        levels: Option<(u32, u32)>,
        status: Option<u8>,
    },
    BranchMoney(u32),
    BranchClassicPartyNumber(i32),
    BranchLevel {
        average: bool,
        minimum: u32,
    },
    BranchClassicLevel {
        average: bool,
        minimum: i32,
    },
    BranchRound {
        reference: i64,
        comparison: std::cmp::Ordering,
    },
    ChangeMoney(i64),
    BranchStep(String),
    BranchClassicStep(String),
    ChangeClassicStep(String, event::StepChange),
    WsnSubstituteStep(String, String),
    ClassicPackage {
        id: i32,
        call: bool,
    },
    BranchStepThreshold(String, i32),
    BranchClassicStepThreshold(String, i32),
    SubstituteClassicStep(String, String),
    CompareClassicSteps(String, String),
    CheckClassicStep(String, i32, event::StepComparison),
    InnRecord(InnRecordCommand),
    BranchStatus {
        status: u8,
        scope: u8,
    },
    BranchClassicStatus(LifeStatus, event::StatusTarget, bool),
    SetStep(String, i32),
    StepUp(String),
    StepDown(String),
    SubstituteStep {
        source: String,
        destination: String,
    },
    CompareSteps(String, String),
    SubstituteFlag {
        source: String,
        destination: String,
    },
    WsnSubstituteFlag(String, String),
    CompareFlags(String, String),
    WsnCompareFlags(String, String),
    BranchFlag(String),
    CheckFlag(String),
    CheckStep {
        name: String,
        value: i32,
        comparison: event::StepComparison,
    },
    SetFlag(String, bool),
    ToggleFlag(String),
    Redisplay,
    Local {
        target: String,
        call: bool,
        classic: bool,
    },
    Package {
        id: u32,
        call: bool,
    },
    Unsupported(&'static str),
}

#[derive(Clone, Copy)]
pub(crate) enum CardOperation {
    Grant,
    Branch,
    Remove,
}

#[derive(Clone, Copy)]
pub(crate) enum KeycodeCategory {
    All,
    Skill,
    Item,
    Beast,
}

impl KeycodeCategory {
    pub(crate) fn read(raw: u8) -> Result<Self, String> {
        [Self::All, Self::Skill, Self::Item, Self::Beast]
            .get(usize::from(raw))
            .copied()
            .ok_or_else(|| format!("unsupported keycode card category {raw}"))
    }
}

#[derive(Clone)]
pub struct Session {
    archive: Option<Rc<crate::scenario_archive::Work>>,
    state: EventState,
    area: Rc<Area>,
    pending: Option<Pending>,
    inn: Option<Inn>,
    finished: bool,
    camp_open: bool,
    party_wiped: bool,
    next_source: Option<u64>,
}

struct Area {
    id: u32,
    path: PathBuf,
    cards: Result<Vec<MenuCard>, String>,
    field_menu_events: std::cell::OnceCell<Result<Vec<FieldMenuEvents>, String>>,
    auto_arrange: bool,
    backgrounds: Vec<Rc<BackgroundCell>>,
    events: Vec<TriggeredEvent>,
}

struct Battle {
    id: u32,
    name: String,
    path: PathBuf,
    music: BattleMusic,
    can_escape: bool,
    auto_arrange: bool,
    enemies: Vec<Enemy>,
    events: Vec<TriggeredEvent>,
}

enum BattleMusic {
    Legacy(String),
    Wsn {
        playback: crate::wsn_audio::Playback,
        continues: bool,
    },
}

struct Enemy {
    auto_actions: [bool; 9],
    layer: Option<u32>,
    group: String,
    dealing_speed: Option<u8>,
    cast_id: u32,
    name: String,
    flag: String,
    scale: u32,
    x: i32,
    y: i32,
    portrait_slot: Option<u8>,
    image: Rc<[u8]>,
    image_layers: Vec<crate::wsn_art::Layer>,
    initial_status: MemberStatus,
    profile: BattleProfile,
    events: Vec<TriggeredEvent>,
    classic_state: Option<CastState>,
}

#[derive(Clone)]
struct CastState {
    auto_hold_pockets: [bool; 2],
    coupons: BTreeMap<String, i32>,
    coupon_order: Vec<String>,
    status: MemberStatus,
    withdrawn: bool,
    deck: BattleDeck,
    items: Vec<BattleCard>,
    item_cards: Vec<CombatCard>,
    skill_cards: Vec<CombatCard>,
    beasts: Vec<CombatCard>,
}

impl CastState {
    fn ordered_coupon_names(&self) -> Vec<&str> {
        event::ordered_coupon_names(&self.coupons, self.coupon_order.iter().map(String::as_str))
    }

    fn change_coupon(&mut self, name: &str, value: Option<i32>) {
        self.coupon_order = self.ordered_coupon_names().into_iter().map(str::to_owned).collect();
        event::update_coupon_order(&mut self.coupon_order, name, value.is_some());
        event::change_classic_coupon(&mut self.coupons, name, value);
    }
}

fn at(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

struct TriggeredEvent {
    roots: Roots,
    triggers: Vec<i32>,
    all: bool,
    keycodes: Vec<String>,
}

#[derive(Clone)]
struct EventState {
    wsn_files: Option<Rc<crate::wsn::Files>>,
    wsn_identity: Option<[String; 2]>,
    party_environment: crate::wsn::PartyEnvironment,
    scenario_ignition: bool,
    wsn_variables: crate::wsn_expression::Variables,
    summary: PathBuf,
    title: String,
    directory: PathBuf,
    party_size: u8,
    member_names: Option<Vec<String>>,
    selected: Option<Selected>,
    battle: Option<Rc<Battle>>,
    enemy_states: HashMap<usize, CastState>,
    battle_decks: Vec<BattleDeck>,
    battle_round: BattleRound,
    variables: Option<NextVariables>,
    classic: bool,
    classic_steps: Result<HashMap<String, ClassicStep>, String>,
    classic_compatibility: event::ClassicCompatibility,
    classic_packages: event::ClassicPackages,
    classic_companions: Companions,
    music: String,
    wsn_music: crate::wsn_audio::Music,
    audio: Vec<crate::wsn_audio::Audio>,
    bgm: Vec<String>,
    sounds: Vec<String>,
    embedded_sounds: Vec<Value>,
    movements: Vec<Value>,
    visual_playback: Option<Vec<Value>>,
    yield_waits: bool,
    capture_stage: bool,
    captures: crate::jpdc::Captures,
    waits_ms: Vec<u64>,
    backgrounds: Vec<Rc<BackgroundCell>>,
    moved_menu_cards: HashMap<usize, MenuPosition>,
    restrictions: Restrictions,
    party_visible: bool,
    info_cards: Vec<InfoCard>,
    inn_state: InnState,
    status: Vec<MemberStatus>,
    card_activation: Option<CardActivation>,
    wsn_selected_card: Option<WsnSelectedCard>,
    wsn_card_layout: crate::wsn_card_move::Layout,
    effect_targets: Option<event_effect::EffectTargets>,
    party_beasts: PartyBeasts,
    field_card_report: Option<(&'static str, Value)>,
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Restrictions(u8);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfoCard {
    pub(crate) id: u32,
    name: String,
    description: String,
}

impl InfoCard {
    pub(crate) fn grant(
        cards: &mut Vec<Self>,
        directory: &Path,
        id: u32,
        classic: bool,
        wsn_files: Option<&crate::wsn::Files>,
    ) -> Result<(), String> {
        if let Some(files) = wsn_files {
            if let Some((name, description)) = crate::wsn::read_info_card(files, id)? {
                cards.retain(|card| card.id != id);
                cards.push(Self {
                    id,
                    name,
                    description,
                });
            }
            return Ok(());
        }
        let wid = if classic {
            classic_binary::find_wid_optional(directory, id, 4)?
        } else {
            find_wid_optional(directory, id, Header::Info)?
        };
        if let Some(wid) = wid {
            let mut input = &wid.bytes[wid.offset..];
            let description = if classic {
                classic_binary::classic_text(&mut input, "classic info card description")
            } else {
                text(&mut input, "NEXT info card description")
            }
            .map_err(|error| at(&wid.path, error))?
            .replace("\r\n", "\n");
            if !classic && !input.is_empty() {
                return Err(at(&wid.path, "unexpected data after NEXT info card"));
            }
            cards.retain(|card| card.id != id);
            cards.push(Self {
                id,
                name: wid.name,
                description,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Selected {
    Party(u8),
    Enemy(usize),
    Companion(u32),
}

struct FieldMenuEvents {
    flag: String,
    events: Vec<TriggeredEvent>,
}

struct MenuCard {
    name: String,
    description: String,
    flag: String,
    image_path: String,
    image: Rc<[u8]>,
    position: MenuPosition,
    group: String,
    expand_variables: bool,
    click: Roots,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct MenuPosition {
    x: i32,
    y: i32,
    scale: u32,
}

pub(crate) fn validate_import_area(
    summary: &Path,
    scenario: &crate::scenario::Summary,
) -> Result<(), String> {
    let directory = summary.parent().ok_or("missing scenario directory")?;
    let id = u32::try_from(scenario.start_area).map_err(|_| "invalid NEXT start area ID")?;
    let (area, _) = Area::load(directory, id)?;
    area.cards()?;
    Ok(())
}

pub(crate) fn random_below(limit: u32) -> u32 {
    (crate::debug_rng::Dice::new().hash_one(0u8) % u64::from(limit)) as u32
}

pub(crate) fn random_slot(candidates: &[u8]) -> Option<u8> {
    (!candidates.is_empty()).then(|| candidates[random_below(candidates.len() as u32) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn test_node(name: &str, action: Action, children: Vec<Rc<Node>>) -> Rc<Node> {
        Rc::new(Node {
            name: name.into(),
            action,
            children,
        })
    }

    #[test]
    fn wsn_cast_branch_checks_joined_companions_by_id() {
        let xml = roxmltree::Document::parse(
            r#"<Event><Contents><Branch type="Cast" id="5"><Contents>
            <Talk type="Message" name="×"><Text>留守</Text></Talk>
            <Talk type="Message" name="○"><Text>同行中</Text></Talk>
            </Contents></Branch></Contents></Event>"#,
        )
        .unwrap();
        let mut scene = event::Scene::new(Ok(HashMap::new()));
        scene.companions.0.push(companions::Companion {
            id: 6,
            name: "別の同行者".into(),
            profile: BattleProfile::default(),
            state: CastState {
                coupons: BTreeMap::new(),
                coupon_order: Vec::new(),
                status: MemberStatus::for_cast(1, 8, 8, 0),
                withdrawn: false,
                auto_hold_pockets: Default::default(),
                deck: BattleDeck::default(),
                items: Vec::new(),
                item_cards: Vec::new(),
                skill_cards: Vec::new(),
                beasts: Vec::new(),
            },
        });
        for (id, expected) in [(6, "留守"), (5, "同行中")] {
            scene.companions.0[0].id = id;
            let mut conversation = crate::wsn::event(xml.root_element()).unwrap();
            conversation
                .start(&mut InnState::new(0), &mut [], Path::new("."), &mut scene)
                .unwrap();
            assert_eq!(conversation.message().unwrap().0, expected);
        }
    }

    #[test]
    fn resumes_a_choice_inside_a_call_and_can_retry_after_an_error() {
        let message = |text: &str| Action::Message {
            text: text.into(),
            portrait: String::new(),
            layers: Vec::new(),
            columns: 1,
            layout: event::MessageLayout::default(),
        };
        let roots = Rc::from([
            test_node(
                "entry",
                Action::Local {
                    target: "question".into(),
                    call: true,
                    classic: false,
                },
                vec![test_node("", message("returned to caller"), vec![])],
            ),
            test_node(
                "question",
                message("choose a branch"),
                vec![
                    test_node(
                        "blocked",
                        Action::SetFlag("changed".into(), true),
                        vec![test_node("", Action::Unsupported("test"), vec![])],
                    ),
                    test_node("", Action::Start, vec![]),
                    test_node("return", Action::Start, vec![]),
                ],
            ),
        ]);
        let mut session = Session {
            state: EventState {
                wsn_files: None,
                wsn_identity: None,
                party_environment: Default::default(),
                scenario_ignition: false,
                wsn_variables: HashMap::new(),
                summary: PathBuf::from("Summary.wsm"),
                title: String::new(),
                directory: PathBuf::from("."),
                party_size: 2,
                member_names: None,
                selected: None,
                battle: None,
                enemy_states: HashMap::new(),
                battle_decks: Vec::new(),
                battle_round: BattleRound::default(),
                card_activation: None,
                wsn_selected_card: None,
                wsn_card_layout: Default::default(),
                effect_targets: None,
                party_beasts: HashMap::new(),
                field_card_report: None,
                music: String::new(),
                wsn_music: Default::default(),
                audio: Vec::new(),
                classic: false,
                classic_steps: Ok(HashMap::new()),
                classic_compatibility: event::ClassicCompatibility::default(),
                classic_packages: Default::default(),
                classic_companions: Companions::default(),
                variables: Some(crate::scenario::NextVariables {
                    flags: HashMap::from([(
                        "changed".into(),
                        crate::scenario::Flag {
                            value: false,
                            on: String::new(),
                            off: String::new(),
                            expand_label: false,
                        },
                    )]),
                    steps: HashMap::new(),
                }),
                bgm: Vec::new(),
                sounds: Vec::new(),
                embedded_sounds: Vec::new(),
                movements: Vec::new(),
                visual_playback: None,
                yield_waits: false,
                capture_stage: false,
                captures: Default::default(),
                waits_ms: Vec::new(),
                backgrounds: Vec::new(),
                moved_menu_cards: HashMap::new(),
                restrictions: Restrictions::default(),
                party_visible: true,
                info_cards: Vec::new(),
                inn_state: InnState::new(0),
                status: Vec::new(),
            },
            area: Rc::new(Area {
                id: 1,
                path: PathBuf::from("Area1.wid"),
                cards: Ok(Vec::new()),
                field_menu_events: Default::default(),
                auto_arrange: true,
                backgrounds: Vec::new(),
                events: Vec::new(),
            }),
            pending: None,
            inn: None,
            finished: false,
            camp_open: false,
            party_wiped: false,
            archive: None,
            next_source: None,
        };
        let question = session
            .advance(session.state.clone(), vec![Frame::entry(roots)])
            .unwrap();
        assert_eq!(
            question["choices"],
            json!([
                {"id": 0, "label": "blocked"}, {"id": 2, "label": "return"},
            ])
        );
        assert_eq!(session.choose(1).unwrap_err(), "unknown choice");
        assert!(session
            .choose(0)
            .unwrap_err()
            .contains("unsupported NEXT content"));
        assert!(!session.state.variables().unwrap().flags["changed"].value);
        assert_eq!(session.choose(2).unwrap()["message"], "returned to caller");
        assert_eq!(session.choose(0).unwrap()["phase"], "area");
    }

    #[test]
    fn selected_coupon_branch_uses_the_slot_selected_by_the_party_branch() {
        let mut preview = EventState {
            wsn_files: None,
            wsn_identity: None,
            party_environment: Default::default(),
            scenario_ignition: false,
            wsn_variables: HashMap::new(),
            summary: PathBuf::from("Summary.wsm"),
            title: String::new(),
            directory: PathBuf::from("."),
            party_size: 2,
            member_names: None,
            selected: None,
            battle: None,
            enemy_states: HashMap::new(),
            battle_decks: Vec::new(),
            battle_round: BattleRound::default(),
            card_activation: None,
            wsn_selected_card: None,
            wsn_card_layout: Default::default(),
            effect_targets: None,
            party_beasts: HashMap::new(),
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
            backgrounds: Vec::new(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state: InnState::new(0),
            status: vec![MemberStatus::new(1); 2],
        };
        let matching_second = preview.branch_coupon("＿２", 0, false).unwrap();
        let initially_selected = preview.selected;
        assert!(matches!(initially_selected, Some(Selected::Party(0 | 1))));
        assert_eq!(
            matching_second,
            initially_selected == Some(Selected::Party(1))
        );
        assert_eq!(
            matching_second,
            preview.branch_coupon("＿２", 0, false).unwrap()
        );
        assert_eq!(preview.selected, initially_selected);
        assert!(preview.branch_coupon("＿２", 1, false).unwrap());
        assert_eq!(preview.selected, Some(Selected::Party(1)));
        assert!(!preview.branch_coupon("＿１", 0, false).unwrap());
        assert!(!preview.branch_coupon("＿２", 0, true).unwrap());
        assert!(preview
            .branch_coupon("称号", 0, false)
            .unwrap_err()
            .contains("party slot 2"));
        preview.inn_state.party.members = Some(vec![
            Member {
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
                level: 1,
                registration: None,
                aptitudes: None,
                skills: Vec::new(),
                items: Vec::new(),
            },
            Member {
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
                coupons: [("称号".into(), 0)].into(),
                level: 1,
                registration: None,
                aptitudes: None,
                skills: Vec::new(),
                items: Vec::new(),
            },
        ]);
        assert!(preview.branch_coupon("称号", 0, false).unwrap());
        assert!(!preview.branch_coupon("称号", 2, false).unwrap());
        assert_eq!(preview.selected, Some(Selected::Party(0)));
    }
}

// Read-only coverage inventory using the same parsed runtime trees. No
// game state, event execution, RNG, or material writes are involved.
pub(crate) fn binary_coverage(summary:&Path)->(Vec<Value>,usize){
    use std::collections::BTreeSet;
    let mut keys=BTreeSet::<String>::new();
    let mut unknown=0usize;
    let Some(dir)=summary.parent()else{return (vec![],1);};
    let format=match crate::scenario::inspect(summary){Ok(v)=>v.format,Err(_)=>return (vec![],1)};
    let next=format==crate::scenario::Format::Next;
    fn roots(keys:&mut BTreeSet<String>,base:Value,event:usize,nodes:&Roots)->bool{
        let e=json!(["event",base,event]);keys.insert(e.to_string());
        let mut stack=nodes.iter().enumerate().rev().map(|(i,n)|(n,vec![i])).collect::<Vec<_>>();
        let mut ok=true;
        while let Some((node,path))=stack.pop(){
            if keys.len()>=8192||path.len()>64{ok=false;continue;}
            keys.insert(json!(["content",e,path]).to_string());
            for (i,child) in node.children.iter().enumerate().rev(){let mut p=path.clone();p.push(i);stack.push((child,p));}
        }
        ok
    }
    let Ok(entries)=fs::read_dir(dir)else{return (vec![],1);};
    let mut seen=BTreeSet::new();
    for e in entries.take(8193){
        let Ok(e)=e else{unknown+=1;continue;};let path=e.path();
        if !path.extension().is_some_and(|v|v.eq_ignore_ascii_case("wid")){continue;}
        let Ok(bytes)=crate::debug_checkpoints::read(&path)else{unknown+=1;continue;};
        if next{
            let Ok(bytes)=unpack_wid(bytes)else{unknown+=1;continue;};
            let stem=path.file_stem().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
            let (kind,header,offset)=if bytes.starts_with(&[0xff,7]){
                if stem.starts_with("battle"){("battle",Header::Battle,2)}else{("area",Header::Area,2)}
            }else if bytes.starts_with(&[7,0,0,0]){("package",Header::Package,4)}else{continue;};
            let mut input=&bytes[offset..];
            let Ok((name,id))=header.identity(&mut input)else{unknown+=1;continue;};
            let base=json!([kind,id]);if !seen.insert(base.to_string()){unknown+=1;continue;}
            keys.insert(base.to_string());
            let offset=bytes.len()-input.len();
            let wid=next_binary::Wid{name,path:path.clone(),bytes,offset};
            match kind{
                "area"=>match Area::read(id,wid){
                    Ok((area,_))=>{
                        for (j,event) in area.events.iter().enumerate(){if !roots(&mut keys,base.clone(),j,&event.roots){unknown+=1;}}
                        match area.cards(){Ok(cards)=>for (i,card) in cards.iter().enumerate(){if !card.click.is_empty()&&!roots(&mut keys,json!(["menu",id,i]),0,&card.click){unknown+=1;}},Err(_)=>unknown+=1}
                    },Err(_)=>unknown+=1
                },
                "battle"=>match Battle::read(dir,id,&wid){
                    Ok((battle,_))=>{
                        for (j,event) in battle.events.iter().enumerate(){if !roots(&mut keys,base.clone(),j,&event.roots){unknown+=1;}}
                        for (i,enemy) in battle.enemies.iter().enumerate(){for (j,event) in enemy.events.iter().enumerate(){if !roots(&mut keys,json!(["enemy",id,i]),j,&event.roots){unknown+=1;}}}
                    },Err(_)=>unknown+=1
                },
                _=>match package(&wid){Ok(nodes)=>if !roots(&mut keys,base.clone(),0,&nodes){unknown+=1;},Err(_)=>unknown+=1}
            }
        }else if bytes.first()==Some(&0){
            let Ok(id)=event::area_id(&path)else{unknown+=1;continue;};
            let base=json!(["area",id]);if !seen.insert(base.to_string()){unknown+=1;continue;}
            keys.insert(base.to_string());
            match classic_binary::read_area_events(&path){Ok(events)=>for (j,event) in events.iter().enumerate(){if !roots(&mut keys,base.clone(),j,&event.roots){unknown+=1;}},Err(_)=>unknown+=1}
            match classic_binary::read_field_menu_events(&path){Ok(cards)=>for (i,card) in cards.iter().enumerate(){for (j,event) in card.events.iter().enumerate(){if !roots(&mut keys,json!(["menu",id,i]),j,&event.roots){unknown+=1;}}},Err(_)=>unknown+=1}
        }else if bytes.first()==Some(&1)&&bytes.get(1)!=Some(&b'B'){
            // Same header parser as classic_binary::find_wid_optional.
            let mut input=&bytes[5.min(bytes.len())..];
            let Ok(name)=classic_binary::classic_text(&mut input,"battle name")else{unknown+=1;continue;};
            let Ok(raw)=classic_binary::unsigned(&mut input,"battle ID")else{unknown+=1;continue;};
            let Some(id)=raw.checked_sub(40000)else{unknown+=1;continue;};
            let base=json!(["battle",id]);if !seen.insert(base.to_string()){unknown+=1;continue;}
            keys.insert(base.to_string());let _=name;
            match classic_binary::read_battle(dir,id){
                Ok(battle)=>{
                    for (j,event) in battle.events.iter().enumerate(){if !roots(&mut keys,base.clone(),j,&event.roots){unknown+=1;}}
                    for (i,enemy) in battle.enemies.iter().enumerate(){for (j,event) in enemy.events.iter().enumerate(){if !roots(&mut keys,json!(["enemy",id,i]),j,&event.roots){unknown+=1;}}}
                },Err(_)=>unknown+=1
            }
        }
        if keys.len()>=8192{unknown+=1;break;}
    }
    if !next{
        match event::classic_package_index(dir){
            Ok(index)=>{
                let packages=event::ClassicPackages::default();let mut work=event::ClassicPackageWork::default();
                for (id,_) in index{
                    let base=json!(["package",id]);keys.insert(base.to_string());
                    match packages.load(dir,id,&mut work){
                        Ok(Some(conv))=>{let e=json!(["event",base,0]);keys.insert(e.to_string());for path in conv.coverage_paths(){keys.insert(json!(["content",e,path]).to_string());}},
                        _=>unknown+=1
                    }
                    if keys.len()>=8192{unknown+=1;break;}
                }
            },Err(_)=>unknown+=1
        }
    }
    (keys.into_iter().take(8192).filter_map(|s|serde_json::from_str(&s).ok()).collect(),unknown)
}
