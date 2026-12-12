//! Scenario execution shared by Classic, NEXT, and WSN, including battles,
//! card effects, and backgrounds. NEXT also uses this module to run area events.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use flate2::{Decompress, FlushDecompress, Status};
use serde_json::{json, Value};

use crate::event::{self, decode, read_field, read_i32, take};
use crate::event::{
    default_member_level, BackpackCard, BackpackItem, BackpackSkill, DialogueLine, DialogueSpeaker,
    EquippedItem, Member, NextCardStack, Party, SLOT_COUPONS,
};
use crate::inn::{Inn, InnState};
use crate::scenario::{self, ClassicStep, Flag, NextVariables};
use crate::skill::{
    half_aptitude, skill_use_limit, Enhancement, LifeStatus, MemberStatus, Mentality, PocketAction,
    TimedCondition,
};

mod area_session;
mod battle_round;
mod card_play;
mod classic_binary;
mod companions;
mod event_actions;
mod event_effect;
pub(crate) mod inventory;
mod next_checkpoint;
mod variable_scope;
mod wsn_content;
mod wsn_references;
pub(crate) use wsn_references::{AreaParty, WsnReferences};

pub(crate) use area_session::{
    area_beasts, area_has_keycode, area_items, area_skills, area_wsn_coupon_branch,
    area_wsn_item_branch, area_wsn_keycode_branch, select_area_cast, AreaSkillResult,
};
use battle_round::{checked_effect, BattleProfile, BattleRound, EffectCheck, EffectOutcome};
use card_play::{CardActivation, CardSelection, CombatCard, SavedAttachment};
pub(crate) use classic_binary::{import_classic_party_profiles, read_classic_beast};
pub(crate) use companions::{CompanionStart, Companions};
pub(crate) use event_effect::{read_classic_effect, read_wsn_effect, EventEffect};
pub(crate) use event_effect::{EffectTargetScope, EFFECT_TARGET};
pub(crate) use inventory::{load_party_beasts, save_party_beasts};
use next_checkpoint::CardSource;
pub(crate) use next_checkpoint::{resume_next, WsnFighters};
pub(crate) use wsn_content::load_wsn_item;

pub(crate) type PartyBeasts = HashMap<u8, Vec<CombatCard>>;

struct Node {
    name: String,
    children: Vec<Rc<Node>>,
    action: Action,
}

type Roots = Rc<[Rc<Node>]>;

mod wsn_coupon;
mod wsn_keycode;
pub(crate) use wsn_coupon::{WsnCouponBranch, WsnCouponScope};
pub(crate) use wsn_keycode::{WsnKeycodeBranch, WsnKeycodeScope, WsnSelectedCard};

#[derive(Clone, Copy)]
pub(crate) struct WsnItemBranch {
    pub(crate) id: u32,
    pub(crate) quantity: u32,
    pub(crate) scope: WsnItemScope,
    pub(crate) invert: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsnItemScope {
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
    BreakEffect,
    Message {
        text: String,
        portrait: String,
        columns: u32,
    },
    Dialogue {
        speaker: DialogueSpeaker,
        lines: Vec<DialogueLine>,
        columns: u32,
        select_speaker: bool,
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
    },
    EventEffect(EventEffect),
    ChangeArea(u32),
    ChangeClassicArea(i32),
    StartBattle(u32),
    BranchArea,
    BranchBattle,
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
    WsnKeycodeBranch(WsnKeycodeBranch),
    WsnItemBranch(WsnItemBranch),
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
    ClassicPackage {
        id: i32,
        call: bool,
    },
    BranchStepThreshold(String, i32),
    BranchClassicStepThreshold(String, i32),
    SubstituteClassicStep(String, String),
    CompareClassicSteps(String, String),
    CheckClassicStep(String, i32, event::StepComparison),
    BranchGossip(String),
    ChangeGossip {
        name: String,
        add: bool,
    },
    BranchStatus {
        status: u8,
        scope: u8,
    },
    BranchClassicStatus(LifeStatus, event::StatusTarget),
    SetStep(String, i32),
    BranchCompletionStamp(String),
    ChangeCompletionStamp {
        title: String,
        add: bool,
    },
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
    CompareFlags(String, String),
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

enum Portrait<'a> {
    Image(&'a str),
    PartyMember(u8),
    Enemy(usize),
    Companion(u32),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct BackgroundLayer {
    x: i32,
    y: i32,
    width: u32,
    height: i32,
    mask: bool,
    foreground: bool,
    content: BackgroundContent,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum BackgroundContent {
    Image(String),
    EmbeddedImage {
        data: Rc<[u8]>,
        path: Option<String>,
    },
    PartyPortrait(u8),
    Text {
        text: String,
        font: String,
        size: u32,
        rgba: [u8; 4],
        style: u8,
        border: Option<(u8, [u8; 4], u32)>,
        #[serde(default)]
        antialias: bool,
    },
    Color {
        blend: u8,
        gradient: u8,
        rgba: [u8; 4],
        end_rgba: Option<[u8; 4]>,
    },
}

impl BackgroundLayer {
    fn covers_area(&self) -> bool {
        !self.mask
            && !self.foreground
            && (self.x, self.y, self.width, self.height) == (0, 0, 632, 420)
    }

    fn bounds_view(&self) -> Value {
        json!({
            "x": self.x, "y": self.y,
            "width": self.width, "height": self.height,
        })
    }

    fn view(&self, expanded_text: Option<&str>) -> Value {
        let mut view = self.bounds_view();
        view["mask"] = json!(self.mask);
        view["foreground"] = json!(self.foreground);
        match &self.content {
            BackgroundContent::Image(path) => view["image_path"] = json!(path),
            BackgroundContent::EmbeddedImage { data, path } => {
                view["kind"] = json!("embedded_image");
                view["image_bytes"] = json!(data);
                if let Some(path) = path {
                    view["image_path"] = json!(path);
                }
            }
            BackgroundContent::PartyPortrait(number) => {
                view["kind"] = json!("party_portrait");
                view["member_slot"] = json!(number.checked_sub(1));
            }
            BackgroundContent::Text {
                text,
                font,
                size,
                rgba,
                style,
                border,
                antialias,
            } => {
                view["kind"] = json!("text");
                view["text"] = json!(expanded_text.unwrap_or(text));
                view["font"] = json!(font);
                view["font_size"] = json!(size);
                view["rgba"] = json!(rgba);
                view["style"] = json!(style);
                if let Some((kind, rgba, width)) = border {
                    view["border"] = json!({"kind":kind,"rgba":rgba,"width":width});
                }
                if *antialias {
                    view["antialias"] = json!(true);
                }
            }
            BackgroundContent::Color {
                blend,
                gradient,
                rgba,
                end_rgba,
            } => {
                view["kind"] = json!("color");
                view["blend"] = json!(blend);
                view["gradient"] = json!(gradient);
                view["rgba"] = json!(rgba);
                if let Some(end_rgba) = end_rgba {
                    view["end_rgba"] = json!(end_rgba);
                }
            }
        }
        view
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct BackgroundCell {
    flag: String,
    name: String,
    layer: Option<BackgroundLayer>,
    classic_visible: Option<bool>,
    classic_text_fixed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_text: Option<WsnText>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct WsnText {
    refresh_names: bool,
    #[serde(default)]
    names: BTreeMap<String, String>,
}

impl WsnText {
    pub(crate) fn new(refresh_names: bool) -> Self {
        Self {
            refresh_names,
            names: BTreeMap::new(),
        }
    }
}

pub(crate) struct BackgroundVariables<'a> {
    pub(crate) flags: Option<&'a HashMap<String, Flag>>,
    pub(crate) steps: Option<&'a HashMap<String, ClassicStep>>,
    pub(crate) common: Option<&'a crate::wsn_expression::Variables>,
}

impl BackgroundVariables<'_> {
    fn expand<'a>(&'a self, text: &str, names: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
        let markers: &[_] = if self.common.is_some() {
            &['%', '$', '@', '#']
        } else {
            &['%', '$', '#']
        };
        text.contains(markers).then(|| {
            scenario::expand_variables(text, markers, |marker, name| match marker {
                '%' => Some(Cow::Borrowed(self.flags?.get(name)?.label())),
                '$' => Some(Cow::Borrowed(self.steps?.get(name)?.label())),
                '@' => Some(Cow::Owned(self.common?.get(name)?.display())),
                '#' => names(name).map(Cow::Borrowed),
                _ => None,
            })
        })
    }
}

impl BackgroundCell {
    pub(crate) fn wsn(
        flag: String,
        name: String,
        content: BackgroundContent,
        bounds: (i32, i32, u32, i32),
        mask: bool,
        foreground: bool,
        wsn_text: Option<WsnText>,
    ) -> Self {
        let (x, y, width, height) = bounds;
        Self {
            flag,
            name,
            layer: Some(BackgroundLayer {
                x,
                y,
                width,
                height,
                mask,
                foreground,
                content,
            }),
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text,
        }
    }

    fn is_effect_booster(&self) -> bool {
        let path = match self.layer.as_ref().map(|layer| &layer.content) {
            Some(BackgroundContent::Image(path))
            | Some(BackgroundContent::EmbeddedImage {
                path: Some(path), ..
            }) => path,
            _ => return false,
        };
        is_effect_booster_path(path)
    }

    fn is_visible(&self, flag_enabled: impl FnOnce(&str) -> bool) -> bool {
        self.layer.is_some()
            && (self.flag.is_empty()
                || self
                    .classic_visible
                    .unwrap_or_else(|| flag_enabled(&self.flag)))
    }
}

impl BackgroundContent {
    fn embedded_image(image: &[u8]) -> Option<Self> {
        let (data, path) = embedded_image_parts(image);
        (!data.is_empty()).then(|| Self::EmbeddedImage {
            data: Rc::from(data),
            path,
        })
    }
}

fn embedded_image_parts(image: &[u8]) -> (&[u8], Option<String>) {
    image
        .strip_suffix(b":INNER_BINARY_IMAGE")
        .and_then(|image| {
            let split = image.iter().rposition(|&byte| byte == 0)?;
            let path = std::str::from_utf8(&image[split + 1..]).ok()?;
            Some((&image[..split], Some(path.to_owned())))
        })
        .unwrap_or((image, None))
}

fn replaces_background(cell: &BackgroundCell) -> bool {
    cell.name.is_empty()
        && cell.layer.as_ref().is_some_and(|layer| {
            layer.covers_area()
                && matches!(
                    layer.content,
                    BackgroundContent::Image(_) | BackgroundContent::EmbeddedImage { .. }
                )
        })
}

pub(crate) fn change_classic_background(
    backgrounds: &mut Vec<Rc<BackgroundCell>>,
    cells: &[Rc<BackgroundCell>],
) {
    let mut cells = cells.iter().cloned();
    if let Some(mut first) = cells.next() {
        if replaces_background(&first) {
            backgrounds.clear();
            if !first.flag.is_empty() {
                // Classic ignores a flag on the first full-area, unmasked image.
                Rc::make_mut(&mut first).flag.clear();
            }
        }
        backgrounds.push(first);
        backgrounds.extend(cells);
    }
}

pub(crate) fn is_effect_booster_path(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| {
        ["jpy1", "jptx", "jpdc"]
            .iter()
            .any(|kind| extension.eq_ignore_ascii_case(kind))
    })
}

pub(crate) fn replace_wsn_background(
    backgrounds: &mut Vec<Rc<BackgroundCell>>,
    path: &Path,
    name: &str,
    cells: &[crate::wsn::Background],
    ignore_effect_booster: bool,
) -> Result<bool, String> {
    if name.is_empty() {
        return Ok(false);
    }
    let matches = |cell: &Rc<BackgroundCell>| {
        cell.name == name && !(ignore_effect_booster && cell.is_effect_booster())
    };
    let Some(index) = backgrounds.iter().position(matches) else {
        return Ok(false);
    };
    let replacements = if cells.is_empty() {
        Vec::new()
    } else {
        crate::wsn::read_backgrounds(path, cells, ignore_effect_booster)?
    };
    backgrounds.retain(|cell| !matches(cell));
    backgrounds.splice(index..index, replacements);
    Ok(true)
}

pub(crate) fn write_background_view(
    view: &mut Value,
    cells: &[Rc<BackgroundCell>],
    flag_enabled: impl Fn(&str) -> bool,
    variables: &BackgroundVariables<'_>,
) {
    let layers: Vec<_> = cells
        .iter()
        .filter(|cell| cell.is_visible(&flag_enabled))
        .filter_map(|cell| cell.layer.as_ref().map(|layer| (cell, layer)))
        .collect();
    if let [(_, layer)] = layers.as_slice() {
        if let BackgroundContent::Image(path) = &layer.content {
            if layer.covers_area() {
                view["background"] = json!({
                    "image_path": path, "x": layer.x, "y": layer.y,
                    "width": layer.width, "height": layer.height,
                });
            }
        }
    }
    if !layers.is_empty() {
        view["background_layers"] = Value::Array(
            layers
                .into_iter()
                .map(|(cell, layer)| {
                    let expanded = match (&cell.wsn_text, &layer.content) {
                        (Some(wsn), BackgroundContent::Text { text, .. }) => {
                            variables.expand(text, |name| {
                                wsn.names
                                    .get(&name.to_ascii_lowercase())
                                    .map(String::as_str)
                            })
                        }
                        _ => None,
                    };
                    layer.view(expanded.as_deref())
                })
                .collect(),
        );
    }
}

pub(crate) fn redisplay_backgrounds<'a>(
    cells: &mut [Rc<BackgroundCell>],
    variables: &BackgroundVariables<'_>,
    mut names: impl FnMut(&str) -> ClassicBackgroundNames<'a>,
) {
    for cell in cells {
        let visible = cell.flag.is_empty()
            || variables
                .flags
                .and_then(|flags| flags.get(&cell.flag))
                .is_none_or(|flag| flag.value);
        let update_text = visible
            && (!cell.classic_text_fixed
                || cell.wsn_text.as_ref().is_some_and(|wsn| wsn.refresh_names));
        if cell.classic_visible == Some(visible) && !update_text {
            continue;
        }
        let cell = Rc::make_mut(cell);
        cell.classic_visible = Some(visible);
        if update_text {
            if let Some(BackgroundLayer {
                content: BackgroundContent::Text { text, .. },
                ..
            }) = &mut cell.layer
            {
                if let Some(wsn) = &mut cell.wsn_text {
                    if text.contains('#') {
                        let names = names(text);
                        wsn.names = ["m", "r", "u", "y", "t", "c"]
                            .into_iter()
                            .filter_map(|key| {
                                names
                                    .lookup(key)
                                    .map(|value| (key.to_owned(), value.to_owned()))
                            })
                            .collect();
                    }
                } else {
                    let names = names(text);
                    if let Some(expanded) = variables.expand(text, |name| names.lookup(name)) {
                        *text = expanded;
                    }
                }
            }
            cell.classic_text_fixed = true;
        }
    }
}

pub(crate) struct ClassicBackgroundNames<'a> {
    selected: Option<&'a str>,
    random: Option<&'a str>,
    unselected: Option<&'a str>,
    inn: Option<&'a str>,
    party: Option<&'a str>,
    card: Option<&'a str>,
}

impl<'a> ClassicBackgroundNames<'a> {
    fn lookup(&self, key: &str) -> Option<&'a str> {
        let value = match key.as_bytes()[0].to_ascii_lowercase() {
            b'm' => self.selected,
            b'r' => self.random,
            b'u' => self.unselected,
            b'y' => self.inn,
            b't' => self.party,
            b'c' => self.card,
            _ => return None,
        };
        Some(value.unwrap_or_default())
    }
}

pub(crate) fn classic_background_names<'a>(
    text: &str,
    inn: &'a InnState,
    status: &[MemberStatus],
    selected_slot: Option<u8>,
    selected: Option<&'a str>,
    card: Option<&'a str>,
) -> ClassicBackgroundNames<'a> {
    let members = inn.party.members.as_deref();
    let random = |exclude| {
        [false, true]
            .into_iter()
            .find_map(|all| {
                let mut slots = event::classic_member_candidates(status, members, all);
                slots.retain(|&slot| Some(slot) != exclude);
                random_slot(&slots)
            })
            .and_then(|slot| inn.party.member_name(slot))
    };
    let has_marker = |letter: u8| {
        text.as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'#' && pair[1].eq_ignore_ascii_case(&letter))
    };
    ClassicBackgroundNames {
        selected,
        random: has_marker(b'r').then(|| random(None)).flatten(),
        unselected: has_marker(b'u').then(|| random(selected_slot)).flatten(),
        inn: inn.name.as_deref(),
        party: inn.party.name.as_deref(),
        card,
    }
}

enum CoordinateTransform {
    Absolute(i32, i32),
    Relative(i32, i32),
    Percentage(i32, i32),
}

impl CoordinateTransform {
    fn read(input: &mut &[u8]) -> Result<Self, String> {
        let mode = byte(input, "NEXT coordinate mode")?;
        let x = signed_number(input, "NEXT horizontal coordinate")?;
        let y = signed_number(input, "NEXT vertical coordinate")?;
        match mode {
            0 => Ok(Self::Absolute(x, y)),
            1 => Ok(Self::Relative(x, y)),
            2 => Ok(Self::Percentage(x, y)),
            _ => Err(format!("unsupported NEXT coordinate mode {mode}")),
        }
    }

    fn apply(&self, x: i64, y: i64) -> (i64, i64) {
        match *self {
            Self::Absolute(a, b) => (i64::from(a), i64::from(b)),
            Self::Relative(a, b) => (x + i64::from(a), y + i64::from(b)),
            Self::Percentage(a, b) => {
                let scale =
                    |value: i64, percent: i32| (value * i64::from(percent) + 50).div_euclid(100);
                (scale(x, a), scale(y, b))
            }
        }
    }
}

#[derive(Clone)]
pub struct Session {
    state: EventState,
    area: Rc<Area>,
    pending: Option<Pending>,
    inn: Option<Inn>,
    finished: bool,
    camp_open: bool,
}

struct Area {
    id: u32,
    path: PathBuf,
    cards: Result<Vec<MenuCard>, String>,
    auto_arrange: bool,
    backgrounds: Vec<Rc<BackgroundCell>>,
    events: Vec<TriggeredEvent>,
}

impl Area {
    fn load(directory: &Path, id: u32) -> Result<(Rc<Self>, Roots), String> {
        let wid = find_wid(directory, id, Header::Area)?;
        let mut layout = &wid.bytes[wid.offset..];
        let events = read_area_events(&mut layout).map_err(|error| at(&wid.path, error))?;
        let entry = numeric_event(&events, 1).unwrap_or_default();
        let auto_arrange = layout.first() == Some(&0);
        let cards = menu_cards(&mut layout);
        let backgrounds = if cards.is_ok() {
            read_backgrounds(&mut layout).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok((
            Rc::new(Self {
                id,
                path: wid.path,
                cards,
                auto_arrange,
                backgrounds,
                events,
            }),
            entry,
        ))
    }

    fn cards(&self) -> Result<&[MenuCard], String> {
        self.cards.as_deref().map_err(|error| at(&self.path, error))
    }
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
    cast_id: u32,
    name: String,
    flag: String,
    scale: u32,
    x: i32,
    y: i32,
    portrait_slot: Option<u8>,
    image: Rc<[u8]>,
    initial_status: MemberStatus,
    profile: BattleProfile,
    events: Vec<TriggeredEvent>,
    classic_state: Option<CastState>,
}

fn read_cast_image(mut input: &[u8]) -> Result<Rc<[u8]>, String> {
    const LABEL: &str = "cast image";
    let size = usize::try_from(read_i32(&mut input, LABEL)?)
        .map_err(|_| format!("invalid length for {LABEL}"))?;
    let bytes = take(&mut input, size, LABEL)?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Ok(Rc::from([]));
    }
    Ok(Rc::from(embedded_image_parts(bytes).0))
}

impl Battle {
    fn load(directory: &Path, id: u32) -> Result<(Rc<Self>, Roots), String> {
        let wid = find_wid(directory, id, Header::Battle)?;
        Self::read(directory, id, &wid).map_err(|error| at(&wid.path, error))
    }

    // CWXEditor loadBattle, v7. Enemy events use a fixed-width event count.
    fn read(directory: &Path, id: u32, wid: &Wid) -> Result<(Rc<Self>, Roots), String> {
        let mut input = &wid.bytes[wid.offset..];
        let count = number(&mut input, "battle event count")?;
        let mut events = Vec::new();
        for _ in 0..count {
            events.push(read_event(&mut input)?);
        }
        let opening = numeric_event(&events, 5).unwrap_or_default();
        let auto_arrange = byte(&mut input, "battle card arrangement")? == 0;
        let count = number(&mut input, "enemy count")?;
        let mut enemies = Vec::new();
        let mut cast_names = std::collections::HashMap::new();
        for _ in 0..count {
            let cast_id = number(&mut input, "enemy cast ID")?;
            let event_count = fixed_number(&mut input, "enemy event count")?;
            let mut card_events = Vec::new();
            for _ in 0..event_count {
                card_events.push(read_event(&mut input)?);
            }
            let flag = decode(read_field(&mut input, "enemy flag")?)?;
            let scale = fixed_number(&mut input, "enemy scale")?;
            let x = read_i32(&mut input, "enemy x")?;
            let y = read_i32(&mut input, "enemy y")?;
            let options = byte(&mut input, "enemy options")?;
            let portrait_slot = if options & 2 != 0 {
                byte(&mut input, "enemy portrait slot")?.checked_sub(1)
            } else {
                None
            };
            let (cast_name, initial_status, profile, image) = match cast_names.entry(cast_id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let cast = find_wid(directory, cast_id, Header::Cast)?;
                    let (status, profile) = read_cast_status(&mut &cast.bytes[cast.offset..])
                        .map_err(|error| at(&cast.path, error))?;
                    let image = read_cast_image(&cast.bytes[Header::Cast.marker().len()..])?;
                    entry.insert((cast.name, status, profile, image))
                }
            };
            let name = if options & 4 != 0 {
                text(&mut input, "enemy display name")?
            } else {
                cast_name.clone()
            };
            enemies.push(Enemy {
                cast_id,
                name,
                flag,
                scale,
                x,
                y,
                portrait_slot,
                image: Rc::clone(image),
                initial_status: initial_status.clone(),
                profile: *profile,
                events: card_events,
                classic_state: None,
            });
        }
        let music = text(&mut input, "battle music")?;
        Ok((
            Rc::new(Self {
                id,
                name: wid.name.clone(),
                path: wid.path.clone(),
                music: BattleMusic::Legacy(music),
                can_escape: true,
                auto_arrange,
                enemies,
                events,
            }),
            opening,
        ))
    }
}

#[derive(Clone)]
struct CastState {
    coupons: BTreeMap<String, i32>,
    status: MemberStatus,
    withdrawn: bool,
    deck: BattleDeck,
    items: Vec<BattleCard>,
    item_cards: Vec<CombatCard>,
    skill_cards: Vec<CombatCard>,
    beasts: Vec<CombatCard>,
}

#[derive(Clone, PartialEq, Eq)]
enum BattleCard {
    Action(i8),
    Item { slot: u32, name: Rc<str> },
    Skill { slot: u32, name: Rc<str> },
    Beast { slot: u32, name: Rc<str> },
}

impl BattleCard {
    fn keep_after_pocket_removal(&mut self, index: usize, item: bool) -> bool {
        let slot = match self {
            Self::Item { slot, .. } if item => slot,
            Self::Skill { slot, .. } if !item => slot,
            _ => return true,
        };
        match (*slot as usize).cmp(&index) {
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Greater => {
                *slot -= 1;
                true
            }
            std::cmp::Ordering::Less => true,
        }
    }

    fn action_name(id: i8) -> &'static str {
        [
            "混乱",
            "カード交換",
            "攻撃",
            "渾身の一撃",
            "会心の一撃",
            "フェイント",
            "防御",
            "見切り",
            "逃走",
        ][(id + 1) as usize]
    }

    fn view(&self) -> Value {
        match self {
            Self::Action(id) => json!({"kind": "action", "id": id, "name": Self::action_name(*id)}),
            Self::Item { slot, name } => {
                json!({"kind": "item", "slot": slot, "name": name.as_ref()})
            }
            Self::Skill { slot, name } => {
                json!({"kind": "skill", "slot": slot, "name": name.as_ref()})
            }
            Self::Beast { slot, name } => {
                json!({"kind": "beast", "slot": slot, "name": name.as_ref()})
            }
        }
    }
}

fn equipped_battle_items(member: Option<&Member>) -> Vec<BattleCard> {
    member
        .into_iter()
        .flat_map(|member| &member.items)
        .enumerate()
        .map(|(slot, item)| BattleCard::Item {
            slot: slot as u32,
            name: item.name().into(),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum NextDraw {
    Action(i8),
    Skill,
}

#[derive(Clone, Default)]
struct BattleDeck {
    next_cards: std::collections::VecDeque<NextDraw>,
    discard_hand: bool,
    used: Option<WsnSelectedCard>,
    hand: Vec<BattleCard>,
    talon: Vec<BattleCard>,
}

impl BattleDeck {
    fn remove_pocket_card(&mut self, index: usize, item: bool) -> Vec<usize> {
        let mut removed = Vec::new();
        let mut hand_index = 0;
        self.hand.retain_mut(|card| {
            let keep = card.keep_after_pocket_removal(index, item);
            if !keep {
                removed.push(hand_index);
            }
            hand_index += 1;
            keep
        });
        self.talon
            .retain_mut(|card| card.keep_after_pocket_removal(index, item));
        removed
    }

    fn sync_skills<'a>(&mut self, skills: impl Iterator<Item = (usize, &'a str, u32)>) {
        let mut remaining: Vec<_> = skills
            .map(|(slot, name, uses)| (slot, name, uses))
            .collect();
        let mut keep = |card: &BattleCard| {
            let BattleCard::Skill { slot, .. } = card else {
                return true;
            };
            let Some((_, _, uses)) = remaining.get_mut(*slot as usize) else {
                return false;
            };
            if *uses == 0 {
                return false;
            }
            *uses -= 1;
            true
        };
        self.hand.retain(&mut keep);
        self.talon.retain(&mut keep);
        for (slot, name, uses) in remaining {
            let card = BattleCard::Skill {
                slot: slot as u32,
                name: name.into(),
            };
            self.talon.extend(std::iter::repeat_n(card, uses as usize));
        }
    }

    fn apply(&mut self, motion: CharacterMotion) {
        match motion {
            CharacterMotion::DealCard(card) => self.next_cards.push_back(card),
            CharacterMotion::DiscardHand => self.discard_hand = true,
            _ => unreachable!("not a battle deck effect"),
        }
    }

    fn prepare(&mut self, level: u8, items: &[BattleCard], skills: Vec<BattleCard>) {
        // SkinBase action-card distribution. Exchange is always available in the hand.
        self.talon = skills;
        for (index, count) in [40, 15, 5, 10, 15, 15, 5].into_iter().enumerate() {
            self.talon.extend(std::iter::repeat_n(
                BattleCard::Action((index + 1) as i8),
                count,
            ));
        }
        self.draw(level, items);
    }

    fn shuffle(&mut self) {
        for index in (1..self.talon.len()).rev() {
            let other = random_below(index as u32 + 1) as usize;
            self.talon.swap(index, other);
        }
    }

    fn draw(&mut self, level: u8, items: &[BattleCard]) {
        if self.discard_hand || self.hand.is_empty() {
            self.talon.extend(
                self.hand.drain(..).filter(|card| {
                    matches!(card, BattleCard::Action(1..) | BattleCard::Skill { .. })
                }),
            );
            self.shuffle();
            self.hand.push(BattleCard::Action(0));
            self.hand.extend_from_slice(items);
            self.discard_hand = false;
        }
        let max = (usize::from(level).div_ceil(2) + 4).clamp(5, 12);
        self.hand.truncate(max);
        while self.hand.len() < max && !self.talon.is_empty() {
            let next = match self.next_cards.pop_front() {
                Some(NextDraw::Action(id)) => {
                    let card = BattleCard::Action(id);
                    if let Some(index) = self.talon.iter().position(|entry| *entry == card) {
                        self.talon.remove(index);
                    }
                    card
                }
                Some(NextDraw::Skill) => {
                    match self
                        .talon
                        .iter()
                        .position(|card| matches!(card, BattleCard::Skill { .. }))
                    {
                        Some(index) => self.talon.remove(index),
                        None => self.talon.pop().unwrap(),
                    }
                }
                None => self.talon.pop().unwrap(),
            };
            self.hand.push(next);
        }
    }
}

// NEXT v7 MateCard layout (CWXEditor loadCast).
fn read_cast_status(input: &mut &[u8]) -> Result<(MemberStatus, BattleProfile), String> {
    let traits = take(input, 2, "NEXT cast traits")?.try_into().unwrap();
    let level = number(input, "NEXT cast level")?.min(255) as u8;
    text(input, "NEXT cast description")?;
    let hp = number(input, "NEXT cast life")?;
    let max_hp = number(input, "NEXT cast maximum life")?;
    let paralysis = number(input, "NEXT cast paralysis")?;
    let poison = number(input, "NEXT cast poison")?;
    let profile = BattleProfile::read(input, traits)?;
    let mentality = byte(input, "NEXT cast mentality")?;
    let mentality_turns = number(input, "NEXT cast mentality duration")?;
    let mut status = MemberStatus::for_cast(level, hp, max_hp, poison);
    status.change_paralysis(paralysis.min(40) as i32);
    status.set_mentality(
        mentality.checked_sub(1).and_then(read_mentality),
        mentality_turns.min(999) as u16,
    );
    for condition in [
        TimedCondition::Bind,
        TimedCondition::Silence,
        TimedCondition::FaceUp,
        TimedCondition::AntiMagic,
    ] {
        status.set_condition(
            condition,
            number(input, "NEXT cast condition duration")?.min(999) as u16,
        );
    }
    for kind in Enhancement::ALL {
        let value = signed_number(input, "NEXT cast temporary enhancement")?;
        let turns = number(input, "NEXT cast enhancement duration")?;
        status.set_enhancement(kind, value, turns);
    }
    Ok((status, profile))
}

fn read_next_cast_state(mut input: &[u8]) -> Result<(BattleProfile, CastState), String> {
    let (status, profile) = read_cast_status(&mut input)?;
    let mut items = Vec::new();
    let mut item_cards = Vec::new();
    let mut skill_cards = Vec::new();
    let mut beasts = Vec::new();
    for kind in [3, 5, 6] {
        for slot in 0..number(&mut input, "NEXT cast card count")? {
            let card = read_next_cast_card(&mut input, kind, status.level)?;
            match kind {
                3 => {
                    items.push(BattleCard::Item {
                        slot,
                        name: card.selection.name.as_str().into(),
                    });
                    item_cards.push(card);
                }
                5 => skill_cards.push(card),
                _ => beasts.push(card),
            }
        }
    }
    byte(&mut input, "NEXT cast coupon prefix")?;
    let mut coupons = BTreeMap::new();
    for _ in 0..number(&mut input, "NEXT cast coupon count")? {
        let name = decode(read_field(&mut input, "NEXT cast coupon name")?)?;
        let value = read_i32(&mut input, "NEXT cast coupon value")?;
        coupons.insert(name, value);
    }
    Ok((
        profile,
        CastState {
            coupons,
            status,
            withdrawn: false,
            deck: BattleDeck::default(),
            items,
            item_cards,
            skill_cards,
            beasts,
        },
    ))
}

fn read_next_cast_card(input: &mut &[u8], kind: u8, owner_level: u8) -> Result<CombatCard, String> {
    let start = *input;
    if take(input, 3, "NEXT cast card header")? != [0x80, 7, kind] {
        return Err("unsupported NEXT cast card header".into());
    }
    read_field(input, "NEXT cast card image")?;
    let name = text(input, "NEXT cast card name")?;
    number(input, "NEXT cast card ID")?;
    let description = text(input, "NEXT cast card description")?.replace("\r\n", "\n");
    let effect = read_card_effect(input, 0)?;
    let rarity = take(input, 2, "NEXT cast card rarity and options")?[0];
    text(input, "NEXT cast card scenario")?;
    text(input, "NEXT cast card author")?;
    let events = read_card_events(input)?;
    byte(input, "NEXT cast card hold flag")?;
    let first = number(input, "NEXT cast card parameter")?;
    let mut owner_enhancements = [0; 3];
    let mut price = 0;
    let (level, uses, limit) = match kind {
        3 => {
            let second = number(input, "NEXT cast card parameter")?;
            price = i64::from(number(input, "NEXT cast item price")?);
            for bonus in &mut owner_enhancements {
                *bonus = signed_number(input, "NEXT cast item owner enhancement")?.clamp(-10, 10);
            }
            let uses = (first != 0
                || second != 0
                || effect.keycodes.iter().any(|key| key == RECYCLE_KEYCODE))
            .then_some(first);
            (0, uses, uses)
        }
        5 => {
            number(input, "NEXT cast card parameter")?;
            byte(input, "NEXT cast card end flag")?;
            let level = ((first >> 1) as i32) ^ -((first & 1) as i32);
            let uses = Some(u32::from(skill_use_limit(owner_level, level)));
            (level, uses, uses)
        }
        6 => {
            byte(input, "NEXT cast card end flag")?;
            owner_enhancements = effect.enhancements;
            (0, (first != 0).then_some(first), None)
        }
        _ => return Err("unsupported NEXT cast card kind".into()),
    };
    Ok(CombatCard {
        description,
        selection: CardSelection {
            wsn: None,
            effect,
            events,
            level,
            skill: kind == 5,
            name,
        },
        uses,
        limit,
        price,
        attached: false,
        saved_attachment: None,
        checkpoint_source: Some(CardSource::Cast {
            kind,
            data: Rc::from(&start[..start.len() - input.len()]),
        }),
        premium: false,
        rarity: Some(rarity),
        owner_enhancements,
    })
}

#[derive(Clone)]
struct Frame {
    roots: Roots,
    next: Option<Continuation>,
    depth: usize,
    package_path: Option<Rc<Path>>,
    scenario_ignition: bool,
}

#[derive(Clone)]
enum Continuation {
    Node(Rc<Node>),
    Children(Rc<Node>),
    Effect(Box<event_effect::EffectIgnition>),
}

impl Frame {
    fn entry(roots: Roots) -> Self {
        Self {
            next: roots.first().cloned().map(Continuation::Node),
            roots,
            depth: 0,
            package_path: None,
            scenario_ignition: false,
        }
    }
}

#[derive(Clone)]
struct Choice {
    id: usize,
    next: Option<Rc<Node>>,
}

#[derive(Clone)]
struct Pending {
    input: PendingInput,
    frames: Vec<Frame>,
}

#[derive(Clone)]
enum PendingInput {
    Message(Vec<Choice>),
    SkillLearning(SkillLearning),
    MemberSelection(Vec<u8>, Rc<Node>),
}

#[derive(Clone)]
pub(crate) struct SkillLearning {
    card: BackpackSkill,
    level: i32,
    description: String,
    pub(crate) remaining: u32,
}

impl SkillLearning {
    pub(crate) fn view<'a>(
        &self,
        status: &[MemberStatus],
        member_name: impl Fn(usize) -> Option<&'a str>,
    ) -> Value {
        let choices: Vec<_> = status
            .iter()
            .enumerate()
            .filter(|(_, status)| !status.vanished)
            .map(|(slot, status)| {
                let name = member_name(slot)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("冒険者 {}", slot + 1));
                json!({"id": slot, "label": format!("{name}（Lv{}）", status.level)})
            })
            .collect();
        let mut message = format!(
            "技能習得『{}』 Lv{}\n{}",
            self.card.name, self.level, self.description,
        );
        if self.remaining > 1 {
            message.push_str(&format!(
                "\n習得先を選ぶカードが残り{}枚あります。",
                self.remaining
            ));
        }
        json!({
            "phase": "skill_learning",
            "finished": false,
            "message": message,
            "skill": {"name": self.card.name, "level": self.level, "description": self.description},
            "choices": choices,
        })
    }

    pub(crate) fn teach(
        &self,
        members: &mut [Member],
        status: &[MemberStatus],
        slot: usize,
    ) -> Result<(), String> {
        let member = members.get_mut(slot).ok_or("unknown party member")?;
        let status = status
            .get(slot)
            .filter(|status| !status.vanished)
            .ok_or("unknown party member")?;
        teach_skill(member, status.level, &self.card, self.level, 1)
    }
}

enum Outcome {
    Message(Vec<Choice>, Value),
    SkillLearning(SkillLearning),
    MemberSelection(Vec<u8>, Rc<Node>),
    AreaChange(u32),
    ClassicAreaChange(i32),
    BattleStart(u32),
    Complete,
    Defeat,
    ScenarioEnd { complete: bool },
    GameOver,
}

pub fn open_next(
    summary: &Path,
    scenario: &crate::scenario::Summary,
    party_size: Option<u8>,
    member_coupons: Option<&[Vec<String>]>,
    member_names: Option<Vec<String>>,
    member_levels: Option<Vec<u8>>,
    (inn, mut inn_state): (Option<Inn>, InnState),
    visual_playback: bool,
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
                    classic_slot_coupons: Default::default(),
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
    let mut session = Session {
        state,
        area,
        pending: None,
        inn,
        finished: false,
        camp_open: false,
    };
    let view = session.advance(session.state.clone(), vec![Frame::entry(nodes)])?;
    Ok((session, view))
}

impl Session {
    pub(crate) fn summary_path(&self) -> &Path {
        &self.state.summary
    }

    pub(crate) fn camp_inventory_party(&self) -> Result<&Party, String> {
        if !self.camp_open || self.pending.is_some() || self.finished || self.state.battle.is_some()
        {
            return Err("camp is not open".into());
        }
        if self.state.restrictions.backpack() {
            return Err("the scenario has disabled backpack access".into());
        }
        Ok(&self.state.inn_state.party)
    }

    pub(crate) fn set_camp(&mut self, open: bool) -> Result<Value, String> {
        if self.pending.is_some() || self.finished || self.state.battle.is_some() {
            return Err("not in area".into());
        }
        if open && self.state.restrictions.camp() {
            return Err("the scenario has disabled camp access".into());
        }
        let mut view = self.advance(self.state.clone(), Vec::new())?;
        self.camp_open = open;
        view["camp_open"] = json!(open);
        Ok(view)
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

    pub fn selected_name(&self) -> Option<&str> {
        match self.state.selected? {
            Selected::Party(slot) => self.member_name(usize::from(slot)),
            Selected::Enemy(index) => self.enemy_name(index),
            Selected::Companion(id) => self.companion_name(id),
        }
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

    pub fn choose(&mut self, id: usize) -> Result<Value, String> {
        let pending = self.pending.as_ref().ok_or("no pending choice")?;
        let mut state = self.state.clone();
        let mut frames = pending.frames.clone();
        match &pending.input {
            PendingInput::Message(choices) => {
                let choice = choices
                    .iter()
                    .find(|choice| choice.id == id)
                    .ok_or("unknown choice")?;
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
                    state.selected = Some(Selected::Party(slot));
                }
                frames.last_mut().unwrap().next = state.boolean_branch(node, confirmed)?;
            }
        }
        self.advance(state, frames)
    }

    pub(crate) fn skill_action(
        &mut self,
        slot: usize,
        index: usize,
        action: PocketAction,
        target: Option<Selected>,
    ) -> Result<Value, String> {
        let mut state = self.pocket_action_state(slot)?;
        state.restrictions.check_pocket_action(action)?;
        if action == PocketAction::Use {
            return self.play_field_card(state, slot, index, false, target);
        }
        if action == PocketAction::Equip {
            state.register_members();
        }
        let healed = state.status[slot].apply_skill_action(
            &mut state.inn_state.party,
            slot,
            index,
            action,
            false,
        )?;
        let mut view = self.advance(state, Vec::new())?;
        if let Some(healed) = healed {
            view["skill_used"] =
                json!({"member_slot": slot, "skill_index": index, "hp_recovered": healed});
        }
        Ok(view)
    }

    pub(crate) fn item_action(
        &mut self,
        slot: usize,
        index: usize,
        action: PocketAction,
        target: Option<Selected>,
    ) -> Result<Value, String> {
        let mut state = self.pocket_action_state(slot)?;
        state.restrictions.check_pocket_action(action)?;
        let healed = match action {
            PocketAction::Equip => {
                state.equip_item(slot, index)?;
                None
            }
            PocketAction::Unequip => {
                let items = &mut state.register_members()[slot].items;
                if index >= items.len() {
                    return Err("unknown equipped NEXT item".into());
                }
                let item = items.remove(index);
                match item {
                    EquippedItem::Next(card) => state.store_shared_card(card, Header::Item)?,
                    EquippedItem::Classic(card) => {
                        state.inn_state.party.store_classic_item(card)?
                    }
                }
                None
            }
            PocketAction::Use => return self.play_field_card(state, slot, index, true, target),
        };
        let _: Option<u32> = healed;
        self.advance(state, Vec::new())
    }

    fn pocket_action_state(&self, slot: usize) -> Result<EventState, String> {
        if self.pending.is_some() || self.finished || self.state.battle.is_some() {
            return Err("not in area".into());
        }
        if !self
            .state
            .status
            .get(slot)
            .is_some_and(|status| !status.vanished)
        {
            return Err("unknown party member".into());
        }
        Ok(self.state.clone())
    }

    fn advance(&mut self, mut state: EventState, mut frames: Vec<Frame>) -> Result<Value, String> {
        let mut area = self.area.clone();
        let mut scene_changes = 0;
        let (pending, mut view, finished) = loop {
            match state.walk(&mut frames, &area).map_err(|error| {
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
            })? {
                Outcome::AreaChange(id) => {
                    state.leave_card_event(true)?;
                    let (destination, entry) =
                        Area::load(&state.directory, id).map_err(|error| at(&area.path, error))?;
                    area = destination;
                    state.leave_battle();
                    state.battle_round.ending_defeat = false;
                    state.battle_round.result_battle_id = None;
                    state.backgrounds = area.backgrounds.clone();
                    state.moved_menu_cards.clear();
                    state.selected = None;
                    // Area entry replaces the current event, including its callers.
                    frames = vec![Frame::entry(entry)];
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
                    let (battle, opening) = Battle::load(&state.directory, id)?;
                    let previous_music = state.battle_round.previous_music.take();
                    state.leave_battle();
                    state.begin_battle_music(&battle, previous_music);
                    state.initialize_death_events(&battle);
                    state.battle = Some(battle);
                    state.battle_decks = vec![BattleDeck::default(); state.status.len()];
                    state.battle_round.ending_defeat = false;
                    state.battle_round.result_battle_id = None;
                    frames = vec![Frame::entry(opening)];
                }
                Outcome::Message(choices, view) => {
                    let input = PendingInput::Message(choices);
                    break (Some(Pending { input, frames }), view, false);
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
                    break (Some(Pending { input, frames }), view, false);
                }
                Outcome::SkillLearning(learning) => {
                    let mut view = learning.view(&state.status, |slot| self.member_name(slot));
                    view["bgm"] = json!(state.bgm);
                    view["sounds"] = json!(state.sounds);
                    let input = PendingInput::SkillLearning(learning);
                    break (Some(Pending { input, frames }), view, false);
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
                            frames = vec![Frame::entry(roots)];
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
                            && state.wsn_path.is_some()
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
                                let event = if state.wsn_path.is_some() && !won && opening {
                                    None
                                } else {
                                    battle.result_event(won)
                                };
                                state.leave_battle();
                                if won && !state.classic {
                                    state.elapse_party_time();
                                }
                                state.selected = None;
                                state.battle_round.result = Some(won);
                                state.battle_round.ending_defeat = !won;
                                if let Some(roots) = event {
                                    state.battle_round.result_battle_id = Some(battle.id);
                                    frames = vec![Frame::entry(roots)];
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
                    state.battle_round.ending_defeat = false;
                    state.battle_round.result_battle_id = None;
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
                    if let (Some(path), Some(identity)) = (&state.wsn_path, &state.wsn_identity) {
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
            scene_changes += 1;
            if scene_changes > 64 {
                return Err(at(&area.path, "NEXT scene changes exceed supported depth"));
            }
        };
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
            if !state.classic && view["phase"] == "area" && self.inn.is_some() {
                view["can_save"] = json!(!state.restrictions.save());
            }
        }
        view["party_visible"] = json!(state.party_visible);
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
        if finished {
            if self.inn.is_some() && has_backpack_skill {
                state.register_members();
            }
            state.inn_state.party.remove_timed_coupons();
            if !state.classic
                && !matches!(view["phase"].as_str(), Some("battle_defeat" | "game_over"))
            {
                save_party_beasts(&mut state.inn_state.party, &state.party_beasts);
                crate::wsn_variables::reset_party_cards(&mut state.inn_state.party)?;
                state.inn_state.party.remove_vanished_members(&state.status);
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
        if self.inn.is_some() || state.wsn_path.is_some() || show_inventory {
            if state.classic {
                let mut party = state.inn_state.party.clone();
                if finished {
                    party.remove_vanished_members(&state.status);
                    party.write_view(&mut view);
                } else {
                    party.write_classic_view(&mut view, &state.status);
                }
            } else {
                state.inn_state.party.write_view(&mut view);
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
            inn.save(&state.inn_state)?;
            view["inn_saved"] = json!(true);
        }
        // A failed action leaves the previous interaction available for retry.
        // Audio effects in the response have already been delivered to the client.
        state.bgm.clear();
        state.sounds.clear();
        self.state = state;
        self.area = area;
        self.pending = pending;
        self.finished = finished;
        self.camp_open = camp_open;
        Ok(view)
    }
}

fn at(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

#[derive(Clone, Copy)]
enum Header {
    Area,
    Battle,
    Package,
    Cast,
    Skill,
    Item,
    Beast,
    Info,
}

impl Header {
    fn marker(self) -> &'static [u8] {
        match self {
            Self::Area | Self::Battle => &[0xff, 7],
            Self::Package => &[7, 0, 0, 0],
            Self::Cast => &[0x80, 7, 2],
            Self::Skill => &[0x80, 7, 5],
            Self::Item => &[0x80, 7, 3],
            Self::Beast => &[0x80, 7, 6],
            Self::Info => &[0x80, 7, 4],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Battle => "battle",
            Self::Package => "package",
            Self::Cast => "cast",
            Self::Skill => "skill",
            Self::Item => "item",
            Self::Beast => "beast",
            Self::Info => "info card",
        }
    }

    fn identity(self, input: &mut &[u8]) -> Result<(String, u32), String> {
        if matches!(
            self,
            Self::Cast | Self::Skill | Self::Item | Self::Beast | Self::Info
        ) {
            read_field(input, "NEXT card image")?;
        }
        let name = text(input, "WID name")?;
        let id = number(input, "WID ID")?;
        Ok((name, id))
    }
}

struct Wid {
    name: String,
    path: PathBuf,
    bytes: Vec<u8>,
    offset: usize,
}

fn unpack_wid(mut bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(b"WDP\0") {
        return Ok(bytes);
    }
    if bytes.len() < 12 {
        return Err("truncated NEXT WDP header".into());
    }

    // CWXEditor core/cwx/cwl.d: decodeWDP and decodeRC4OfWDP.
    let (header, payload) = bytes.split_at_mut(8);
    let key = &header[4..];
    let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0_u8;
    for i in 0..state.len() {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let mut i = 1_u8;
    j = 0;
    let mut keystream = std::iter::repeat_with(|| {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(usize::from(i), usize::from(j));
        let index = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        state[usize::from(index)]
    })
    .skip(256);
    for byte in payload.iter_mut() {
        *byte ^= keystream.next().unwrap();
    }

    const MAX_WID_SIZE: usize = 64 * 1024 * 1024;
    let size = u32::from_le_bytes(payload[..4].try_into().unwrap()) as usize;
    if size > MAX_WID_SIZE {
        return Err(format!(
            "NEXT WDP expanded size exceeds {MAX_WID_SIZE} bytes"
        ));
    }

    let mut plain = Vec::new();
    let mut compressed = &payload[4..];
    let mut inflater = Decompress::new(false);
    let mut chunk = [0; 8192];
    loop {
        let (before_in, before_out) = (inflater.total_in(), inflater.total_out());
        let status = inflater
            .decompress(compressed, &mut chunk, FlushDecompress::None)
            .map_err(|error| format!("invalid NEXT WDP DEFLATE stream: {error}"))?;
        let consumed = (inflater.total_in() - before_in) as usize;
        let produced = (inflater.total_out() - before_out) as usize;
        if plain.len() + produced > size {
            return Err("NEXT WDP expanded size does not match header".into());
        }
        plain.extend_from_slice(&chunk[..produced]);
        if status == Status::StreamEnd {
            return if plain.len() == size {
                Ok(plain)
            } else {
                Err("NEXT WDP expanded size does not match header".into())
            };
        }
        if consumed == 0 && produced == 0 {
            return Err("truncated NEXT WDP DEFLATE stream".into());
        }
        compressed = &compressed[consumed..];
    }
}

fn find_wid(directory: &Path, id: u32, header: Header) -> Result<Wid, String> {
    find_wid_optional(directory, id, header)?
        .ok_or_else(|| format!("no readable NEXT v7 {} with ID {id}", header.label()))
}

fn find_wid_optional(directory: &Path, id: u32, header: Header) -> Result<Option<Wid>, String> {
    let mut found = None;
    let mut invalid_candidate = None;
    for entry in fs::read_dir(directory).map_err(|error| at(directory, error))? {
        let path = entry.map_err(|error| at(directory, error))?.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            || !path.is_file()
        {
            continue;
        }
        // NEXT uses the same header for areas and battles. CWXEditor
        // distinguishes the two by their numbered filenames.
        let numbered = |prefix: &str| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.split_at_checked(prefix.len()))
                .is_some_and(|(kind, suffix)| {
                    kind.eq_ignore_ascii_case(prefix)
                        && !suffix.is_empty()
                        && suffix.bytes().all(|byte| byte.is_ascii_digit())
                })
        };
        if match header {
            Header::Area => numbered("Battle"),
            Header::Battle => !numbered("Battle"),
            Header::Cast => !numbered("Mate"),
            _ => false,
        } {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| at(&path, error))?;
        let bytes = match unpack_wid(bytes) {
            Ok(bytes) => bytes,
            Err(error) => {
                invalid_candidate.get_or_insert_with(|| at(&path, error));
                continue;
            }
        };
        let Some(mut input) = bytes.strip_prefix(header.marker()) else {
            continue;
        };
        let (name, file_id) = match header.identity(&mut input) {
            Ok(identity) => identity,
            Err(error) => {
                invalid_candidate.get_or_insert_with(|| at(&path, error));
                continue;
            }
        };
        if file_id == id {
            if found.is_some() {
                return Err(format!("duplicate NEXT {} ID {id}", header.label()));
            }
            found = Some(Wid {
                name,
                offset: bytes.len() - input.len(),
                path,
                bytes,
            });
        }
    }
    if let (None, Some(error)) = (&found, invalid_candidate) {
        return Err(format!(
            "no readable NEXT v7 {} with ID {id}; {error}",
            header.label()
        ));
    }
    Ok(found)
}

// CWXEditor core/cwx/cwl.d readEventTree and readCEventTree.
fn read_area_events(input: &mut &[u8]) -> Result<Vec<TriggeredEvent>, String> {
    (0..number(input, "area event count")?)
        .map(|_| read_event(input))
        .collect()
}

#[cfg(test)]
fn entry(mut input: &[u8]) -> Result<(Roots, &[u8]), String> {
    let events = read_area_events(&mut input)?;
    let nodes = numeric_event(&events, 1).unwrap_or_default();
    Ok((nodes, input))
}

fn read_triggered(input: &mut &[u8], count: u32, ignition: u32) -> Result<Option<Roots>, String> {
    let mut triggered = None;
    for _ in 0..count {
        let event = read_event(input)?;
        if event.triggers.contains(&(ignition as i32)) && triggered.is_none() {
            triggered = Some(event.roots);
        }
    }
    Ok(triggered)
}

struct TriggeredEvent {
    roots: Roots,
    triggers: Vec<i32>,
    all: bool,
    keycodes: Vec<String>,
}

fn numeric_event(events: &[TriggeredEvent], ignition: i32) -> Option<Roots> {
    events
        .iter()
        .find(|event| event.triggers.contains(&ignition))
        .map(|event| event.roots.clone())
}

fn keycode_event(events: &[TriggeredEvent], keycodes: &[String], outcome: bool) -> Option<Roots> {
    events
        .iter()
        .find(|event| {
            if event.keycodes.is_empty() {
                return false;
            }
            let matches = |code: &String| match code.strip_prefix('！') {
                Some(code) => !outcome && !keycodes.iter().any(|key| key == code),
                None => keycodes.contains(code),
            };
            if event.all {
                event.keycodes.iter().all(matches)
            } else {
                event.keycodes.iter().any(matches)
            }
        })
        .map(|event| event.roots.clone())
}

fn read_event(input: &mut &[u8]) -> Result<TriggeredEvent, String> {
    let roots = tree(input)?;
    let mut triggers = Vec::new();
    for _ in 0..number(input, "ignition count")? {
        triggers.push(number(input, "ignition")? as i32);
    }
    let all = byte(input, "keycode matching mode")? != 0;
    let keycodes = text(input, "keycodes")?
        .lines()
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(TriggeredEvent {
        roots,
        triggers,
        all,
        keycodes,
    })
}

fn package(wid: &Wid) -> Result<Roots, String> {
    let mut input = &wid.bytes[wid.offset..];
    if number(&mut input, "package event count")? != 1 {
        return Err("unsupported NEXT package event count (expected one)".into());
    }
    tree(&mut input)
}

fn tree(input: &mut &[u8]) -> Result<Roots, String> {
    tree_at_depth(input, 0)
}

fn tree_at_depth(input: &mut &[u8], embedded_depth: u8) -> Result<Roots, String> {
    let count = u32::from_le_bytes(take(input, 4, "NEXT event root count")?.try_into().unwrap());
    let count = count
        .checked_sub(0x0700_0000)
        .ok_or("unsupported NEXT event root version")?;
    (0..count).map(|_| node(input, embedded_depth)).collect()
}

pub(crate) struct SkillDefinition {
    pub id: u32,
    pub name: String,
    description: String,
    keycodes: Vec<String>,
    pub backpack_compatible: bool,
    premium: bool,
    rarity: Option<u8>,
    pub(crate) level: i32,
    pub(crate) self_heal: Option<u32>,
    effect: CardEffect,
    events: Vec<Roots>,
}

impl SkillDefinition {
    fn cast_card(&self, data: std::sync::Arc<[u8]>, owner_level: u8) -> CombatCard {
        let uses = Some(u32::from(skill_use_limit(owner_level, self.level)));
        CombatCard {
            selection: CardSelection {
                wsn: None,
                effect: self.effect.clone(),
                events: self.events.clone(),
                level: self.level,
                skill: true,
                name: self.name.clone(),
            },
            description: self.description.clone(),
            uses,
            limit: uses,
            price: 0,
            attached: false,
            saved_attachment: None,
            checkpoint_source: Some(CardSource::Skill(data)),
            premium: self.premium,
            rarity: self.rarity,
            owner_enhancements: self.effect.enhancements,
        }
    }
}

pub(crate) fn validate_wsn_beast(item: &BackpackItem) -> Result<(), String> {
    let data = item.wsn.as_ref().ok_or("missing WSN beast data")?;
    let (id, name) = wsn_content::stored_card_identity(&data.xml, "BeastCard")?;
    if item.quantity != 1
        || id != item.id
        || name != item.name
        || !item.origin.is_absolute()
        || !item.classic_wid.is_empty()
        || data.image.len() > scenario::MAX_IMAGE_BYTES
    {
        return Err("inn has an invalid WSN beast".into());
    }
    let card = wsn_content::read_owned_beast(item, 1)?;
    if item
        .remaining_uses
        .is_some_and(|uses| card.limit.is_some_and(|limit| uses > limit))
    {
        return Err("inn has invalid WSN beast uses".into());
    }
    Ok(())
}

pub(crate) fn read_owned_skill(skill: &BackpackSkill) -> Result<SkillDefinition, String> {
    let Some(wsn) = &skill.wsn else {
        return read_skill(&skill.wid);
    };
    let id = wsn_content::stored_card_identity(&wsn.xml, "SkillCard")?.0;
    let card = wsn_content::read_owned_card(wsn, &skill.origin, "SkillCard", 1)?;
    Ok(SkillDefinition {
        id: u32::try_from(id).map_err(|_| "invalid WSN skill ID")?,
        name: card.selection.name,
        description: card.description,
        keycodes: card.selection.effect.keycodes.clone(),
        backpack_compatible: true,
        premium: card.premium,
        rarity: card.rarity,
        level: card.selection.level,
        self_heal: card.selection.effect.self_heal,
        effect: card.selection.effect,
        events: card.selection.events,
    })
}

pub(crate) fn read_skill(bytes: &[u8]) -> Result<SkillDefinition, String> {
    if bytes.first() == Some(&5) {
        let mut input = bytes;
        let (id, _, _) = crate::cards::read_classic_card_header(&mut input, 5)?
            .ok_or("invalid classic skill header")?;
        let mut input = bytes;
        let card = classic_binary::read_card(&mut input, 5, 1, 0, 0)?;
        if !input.is_empty() || card.selection.name.is_empty() {
            return Err("invalid classic skill record".into());
        }
        let CardSelection {
            effect,
            events,
            level,
            name,
            ..
        } = card.selection;
        return Ok(SkillDefinition {
            id: id as u32,
            name,
            description: card.description,
            keycodes: effect.keycodes.clone(),
            backpack_compatible: false,
            premium: card.premium,
            rarity: card.rarity,
            level,
            self_heal: effect.self_heal,
            effect,
            events,
        });
    }
    // NEXT v7 SkillCard, CWXEditor readEffCard/loadSkill.
    let mut input = bytes
        .strip_prefix(Header::Skill.marker())
        .ok_or("unsupported NEXT skill header")?;
    let (name, id) = Header::Skill.identity(&mut input)?;
    if name.is_empty() {
        return Err("NEXT skill name is empty".into());
    }
    let description = text(&mut input, "NEXT skill description")?.replace("\r\n", "\n");
    let effect = read_card_effect(&mut input, 0)?;
    let keycodes = effect.keycodes.clone();
    let mut self_heal = effect.self_heal;
    if !keycodes.is_empty() {
        self_heal = None;
    }
    let rarity = take(&mut input, 2, "NEXT skill rarity and options")?[0];
    text(&mut input, "NEXT skill scenario")?;
    text(&mut input, "NEXT skill author")?;
    let events = read_card_events(&mut input)?;
    if !events.is_empty() {
        self_heal = None;
    }
    byte(&mut input, "NEXT skill hold flag")?;
    let level = signed_number(&mut input, "NEXT skill level")?;
    number(&mut input, "NEXT skill use limit")?;
    let backpack_compatible = byte(&mut input, "NEXT skill backpack compatibility")? != 0;
    if !input.is_empty() {
        return Err("unexpected data after NEXT skill".into());
    }
    Ok(SkillDefinition {
        id,
        name,
        description,
        keycodes,
        backpack_compatible,
        premium: false,
        rarity: Some(rarity),
        level,
        self_heal,
        effect,
        events,
    })
}

fn read_item_header(input: &mut &[u8]) -> Result<(String, u32, String), String> {
    *input = input
        .strip_prefix(Header::Item.marker())
        .ok_or("unsupported NEXT item header")?;
    let (name, id) = Header::Item.identity(input)?;
    if name.is_empty() {
        return Err("NEXT item name is empty".into());
    }
    let description = text(input, "NEXT item description")?.replace("\r\n", "\n");
    Ok((name, id, description))
}

pub(crate) fn read_item(mut input: &[u8]) -> Result<(String, u32, Vec<String>), String> {
    let (name, id, _) = read_item_header(&mut input)?;
    let effect = read_card_effect(&mut input, 0)?;
    Ok((name, id, effect.keycodes))
}

const RECYCLE_KEYCODE: &str = "リサイクル";

fn read_stored_item(item: &BackpackItem) -> Result<CombatCard, String> {
    if let Some(wsn) = &item.wsn {
        return wsn_content::read_owned_card(wsn, &item.origin, "ItemCard", 1);
    }
    let mut input = item.classic_wid.as_ref();
    let card = classic_binary::read_card(&mut input, 3, 1, 0, 0)?;
    if !input.is_empty() {
        return Err("unexpected data after classic item".into());
    }
    Ok(card)
}

pub(crate) fn stored_item_identity(item: &BackpackItem) -> Result<Option<(i32, String)>, String> {
    match &item.wsn {
        Some(wsn)
            if item.classic_wid.is_empty() && wsn.image.len() <= scenario::MAX_IMAGE_BYTES =>
        {
            wsn_content::item_identity(&wsn.xml).map(Some)
        }
        Some(_) => Err("inn has an invalid WSN item".into()),
        None => crate::cards::read_item_identity(&item.classic_wid),
    }
}

fn stored_item_matches(item: &BackpackItem, name: &str, description: &str) -> Result<bool, String> {
    if item.wsn.is_some() {
        return Ok(read_stored_item(item)?.matches_identity(name, description));
    }
    crate::cards::classic_item_matches(&item.classic_wid, name, description)
}

fn stored_item_has_keycode(item: &BackpackItem, keycode: &str) -> Result<bool, String> {
    if item.wsn.is_some() {
        return Ok(read_stored_item(item)?.has_keycode(keycode));
    }
    crate::cards::classic_item_has_keycode(&item.classic_wid, keycode)
}

#[derive(Clone)]
struct ItemUse {
    initial_uses: Option<u32>,
    max_uses: u32,
    price: i64,
    recycle: bool,
    premium: bool,
    rarity: Option<u8>,
    effect: CardEffect,
    events: Vec<Roots>,
    owner_enhancements: [i32; 3],
}

impl ItemUse {
    fn remaining(&self, remaining_uses: Option<u32>) -> Option<u32> {
        remaining_uses.or(self.initial_uses)
    }

    fn check_available(&self, remaining_uses: Option<u32>) -> Result<(), String> {
        if self.remaining(remaining_uses) == Some(0) {
            return Err("the item has no uses left".into());
        }
        self.effect.check_supported()
    }

    fn for_equipped(item: &EquippedItem) -> Result<Self, String> {
        match item {
            EquippedItem::Next(item) => Self::read(&item.next_wid),
            EquippedItem::Classic(item) => Self::read_stored(item),
        }
    }

    fn read_stored(item: &BackpackItem) -> Result<Self, String> {
        let card = read_stored_item(item)?;
        let recycle = card
            .selection
            .effect
            .keycodes
            .iter()
            .any(|code| code == RECYCLE_KEYCODE);
        Ok(Self {
            initial_uses: card.uses,
            max_uses: card.limit.unwrap_or(0),
            price: card.price,
            recycle,
            premium: card.premium,
            rarity: card.rarity,
            effect: card.selection.effect,
            events: card.selection.events,
            owner_enhancements: card.owner_enhancements,
        })
    }

    fn read(mut input: &[u8]) -> Result<Self, String> {
        read_item_header(&mut input)?;
        let effect = read_card_effect(&mut input, 0)?;
        let rarity = take(&mut input, 2, "NEXT item rarity and options")?[0];
        text(&mut input, "NEXT item scenario")?;
        text(&mut input, "NEXT item author")?;
        let events = read_card_events(&mut input)?;
        byte(&mut input, "NEXT item hold flag")?;
        let uses = number(&mut input, "NEXT item uses")?;
        let max_uses = number(&mut input, "NEXT item maximum uses")?;
        let price = i64::from(number(&mut input, "NEXT item price")?);
        let mut owner_enhancements = [0; 3];
        for bonus in &mut owner_enhancements {
            *bonus = signed_number(&mut input, "NEXT item owner enhancement")?.clamp(-10, 10);
        }
        if !input.is_empty() {
            return Err("unexpected data after NEXT item".into());
        }
        let recycle = effect.keycodes.iter().any(|code| code == RECYCLE_KEYCODE);
        Ok(Self {
            initial_uses: (uses != 0 || max_uses != 0 || recycle).then_some(uses),
            max_uses,
            price,
            recycle,
            premium: rarity == 2,
            rarity: Some(rarity),
            effect,
            events,
            owner_enhancements,
        })
    }
}

fn store_shared_card(
    party: &mut Party,
    incoming: NextCardStack,
    header: Header,
) -> Result<(), String> {
    for card in &mut party.backpack {
        let stack = match (header, card) {
            (Header::Item, BackpackCard::NextItem(stack))
            | (Header::Beast, BackpackCard::NextBeast(stack)) => stack,
            _ => continue,
        };
        if stack.id == incoming.id
            && stack.origin == incoming.origin
            && stack.next_wid == incoming.next_wid
            && stack.remaining_uses == incoming.remaining_uses
        {
            stack.quantity = stack
                .quantity
                .checked_add(incoming.quantity)
                .ok_or_else(|| format!("{} quantity overflow", header.label()))?;
            return Ok(());
        }
    }
    party.backpack.push(match header {
        Header::Item => BackpackCard::NextItem(incoming),
        Header::Beast => BackpackCard::NextBeast(incoming),
        _ => unreachable!("only NEXT item and beast stacks are granted"),
    });
    Ok(())
}

pub(crate) fn commit_pending_vanish(
    party: &mut Party,
    status: &mut [MemberStatus],
) -> Result<(), String> {
    for (slot, status) in status.iter_mut().enumerate() {
        if std::mem::take(&mut status.vanish_pending) {
            recover_vanished_items(party, slot)?;
        }
    }
    Ok(())
}

pub(crate) fn recover_vanished_items(party: &mut Party, slot: usize) -> Result<(), String> {
    let Some(member) = party
        .members
        .as_mut()
        .and_then(|members| members.get_mut(slot))
    else {
        return Ok(());
    };
    for item in std::mem::take(&mut member.items) {
        if !ItemUse::for_equipped(&item).is_ok_and(|definition| definition.premium) {
            continue;
        }
        match item {
            EquippedItem::Classic(card) => party.store_classic_item(card)?,
            EquippedItem::Next(card) => store_shared_card(party, card, Header::Item)?,
        }
    }
    Ok(())
}

pub(crate) fn validate_item_uses(item: &NextCardStack) -> Result<(), String> {
    if let Some(remaining) = item.remaining_uses {
        let definition = ItemUse::read(&item.next_wid)?;
        if !definition
            .initial_uses
            .is_some_and(|initial| remaining < initial)
            || (remaining == 0 && !definition.recycle)
        {
            return Err("inn has invalid NEXT item uses".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_classic_item_uses(item: &BackpackItem) -> Result<(), String> {
    if let Some(remaining) = item.remaining_uses {
        let definition = ItemUse::read_stored(item)?;
        if !definition
            .initial_uses
            .is_some_and(|initial| remaining < initial)
            || (remaining == 0 && !definition.recycle)
        {
            return Err("inn has invalid classic item uses".into());
        }
    }
    Ok(())
}

pub(crate) fn item_view(item: &NextCardStack) -> Value {
    let mut view = json!({"kind": "item", "id": item.id, "name": item.name});
    if let Ok(definition) = ItemUse::read(&item.next_wid) {
        write_item_use_view(&mut view, definition, item.remaining_uses);
    }
    view
}

fn teach_skill(
    member: &mut Member,
    owner_level: u8,
    card: &BackpackSkill,
    level: i32,
    quantity: u32,
) -> Result<(), String> {
    let mut card = card.clone();
    card.remaining_uses = Some(skill_use_limit(owner_level, level));
    member
        .skills
        .try_reserve(quantity as usize)
        .map_err(|error| error.to_string())?;
    member
        .skills
        .extend(std::iter::repeat_n(card, quantity as usize));
    Ok(())
}

pub(crate) fn skill_status_view(
    status: &MemberStatus,
    member: Option<&Member>,
    fallback_name: Option<&str>,
) -> Value {
    let mut view = status.view(member, fallback_name);
    if let Some(member) = member.filter(|_| !status.vanished) {
        for (index, card) in member.skills.iter().enumerate() {
            let target = read_owned_skill(card).and_then(|skill| skill.effect.target(false));
            if !matches!(target, Ok("none")) {
                view["skills"][index]["target"] = json!(target.ok());
            }
        }
    }
    view
}

pub(crate) fn equipped_item_view(item: &EquippedItem) -> Value {
    match item {
        EquippedItem::Next(item) => item_view(item),
        EquippedItem::Classic(item) => {
            let mut view = classic_item_view(item);
            view.as_object_mut().unwrap().remove("quantity");
            view
        }
    }
}

pub(crate) fn classic_item_view(item: &BackpackItem) -> Value {
    let mut view = json!({"id": item.id, "name": item.name, "quantity": item.quantity});
    if let Ok(definition) = ItemUse::read_stored(item) {
        view["kind"] = json!("item");
        write_item_use_view(&mut view, definition, item.remaining_uses);
    }
    view
}

fn write_item_use_view(view: &mut Value, definition: ItemUse, remaining_uses: Option<u32>) {
    view["remaining_uses"] = json!(definition.remaining(remaining_uses));
    view["max_uses"] = json!(definition.max_uses);
    let usable = definition.effect.check_supported().is_ok()
        && (!definition.effect.motions.as_ref().unwrap().is_empty()
            || !definition.events.is_empty());
    view["usable"] = json!(usable);
    if let Ok(target @ "ally") = definition.effect.target(false) {
        view["target"] = json!(target);
    } else if usable && definition.effect.target(false).is_err() {
        view["target"] = Value::Null;
    }
}

fn read_beast_header(input: &mut &[u8]) -> Result<(String, u32, String), String> {
    *input = input
        .strip_prefix(Header::Beast.marker())
        .ok_or("unsupported NEXT beast header")?;
    let (name, id) = Header::Beast.identity(input)?;
    if name.is_empty() {
        return Err("NEXT beast name is empty".into());
    }
    let description = text(input, "NEXT beast description")?.replace("\r\n", "\n");
    Ok((name, id, description))
}

pub(crate) fn read_beast(input: &[u8]) -> Result<(String, u32), String> {
    let (name, id, _) = read_beast_with_keycodes(input)?;
    Ok((name, id))
}

fn read_beast_with_keycodes(mut input: &[u8]) -> Result<(String, u32, Vec<String>), String> {
    let (id, card) = read_beast_record(&mut input, 0)?;
    if !input.is_empty() {
        return Err("unexpected data after NEXT beast".into());
    }
    Ok((card.selection.name, id, card.selection.effect.keycodes))
}

fn read_beast_record(input: &mut &[u8], embedded_depth: u8) -> Result<(u32, CombatCard), String> {
    let start = *input;
    let (name, id, description) = read_beast_header(input)?;
    let effect = read_card_effect(input, embedded_depth)?;
    let rarity = take(input, 2, "NEXT beast rarity and options")?[0];
    text(input, "NEXT beast scenario")?;
    text(input, "NEXT beast author")?;
    let events = (0..number(input, "NEXT beast event count")?)
        .map(|_| tree_at_depth(input, embedded_depth))
        .collect::<Result<Vec<_>, _>>()?;
    byte(input, "NEXT beast hold flag")?;
    let uses = number(input, "NEXT beast use limit")?;
    byte(input, "NEXT beast end flag")?;
    let attached = embedded_depth == 0 && uses == 0;
    let uses = (!attached).then_some(uses.max(1));
    let owner_enhancements = effect.enhancements;
    Ok((
        id,
        CombatCard {
            description,
            selection: CardSelection {
                wsn: None,
                effect,
                events,
                level: 0,
                skill: false,
                name,
            },
            uses,
            limit: uses,
            price: 0,
            attached,
            saved_attachment: attached
                .then(|| SavedAttachment::Next(Rc::from(&start[..start.len() - input.len()]))),
            checkpoint_source: Some(CardSource::Beast {
                data: Rc::from(&start[..start.len() - input.len()]),
                depth: embedded_depth,
            }),
            premium: false,
            rarity: Some(rarity),
            owner_enhancements,
        },
    ))
}

fn matching_item_quantity(
    card: &BackpackCard,
    name: &str,
    description: &str,
) -> Result<u32, String> {
    match card {
        BackpackCard::ClassicItem(item)
            if item.name == name && stored_item_matches(item, name, description)? =>
        {
            Ok(item.quantity)
        }
        BackpackCard::NextItem(item) if item.name == name => {
            Ok(if next_item_matches(item, name, description)? {
                item.quantity
            } else {
                0
            })
        }
        _ => Ok(0),
    }
}

fn next_item_matches(item: &NextCardStack, name: &str, description: &str) -> Result<bool, String> {
    if item.name != name {
        return Ok(false);
    }
    let (_, _, stored_description) = read_item_header(&mut item.next_wid.as_ref())?;
    Ok(stored_description == description)
}

fn next_item_has_keycode(item: &NextCardStack, keycode: &str) -> Result<bool, String> {
    let (name, _, keycodes) = read_item(&item.next_wid)?;
    Ok(name == keycode || keycodes.iter().any(|code| code == keycode))
}

fn equipped_item_matches(
    item: &EquippedItem,
    name: &str,
    description: &str,
) -> Result<bool, String> {
    match item {
        EquippedItem::Next(item) => next_item_matches(item, name, description),
        EquippedItem::Classic(item) => stored_item_matches(item, name, description),
    }
}

fn equipped_item_has_keycode(item: &EquippedItem, keycode: &str) -> Result<bool, String> {
    match item {
        EquippedItem::Next(item) => next_item_has_keycode(item, keycode),
        EquippedItem::Classic(item) => stored_item_has_keycode(item, keycode),
    }
}

fn matching_beast_quantity(
    card: &BackpackCard,
    name: &str,
    description: &str,
) -> Result<u32, String> {
    if let BackpackCard::ClassicBeast(beast) = card {
        if beast.name != name {
            return Ok(0);
        }
        let stored = if beast.wsn.is_some() {
            wsn_content::read_owned_beast(beast, 1)?
        } else {
            read_classic_beast(&beast.classic_wid)?
        };
        return Ok(if stored.matches_identity(name, description) {
            beast.quantity
        } else {
            0
        });
    }
    let BackpackCard::NextBeast(beast) = card else {
        return Ok(0);
    };
    if beast.name != name {
        return Ok(0);
    }
    let (_, _, stored_description) = read_beast_header(&mut beast.next_wid.as_ref())?;
    Ok(if stored_description == description {
        beast.quantity
    } else {
        0
    })
}

// NEXT v7 effect-card fields shared by skills, items and beasts through their keycodes.
fn read_card_events(input: &mut &[u8]) -> Result<Vec<Roots>, String> {
    (0..number(input, "NEXT card event count")?)
        .map(|_| tree(input))
        .collect()
}

#[derive(Clone)]
struct CardEffect {
    target: u8,
    all: bool,
    spell: bool,
    attribute: Option<EffectAttribute>,
    check: u8,
    success_rate: i32,
    physical: i32,
    mental: i32,
    enhancements: [i32; 3],
    motions: Option<Vec<AttributedMotion>>,
    sound: Option<EffectSound>,
    effect_sound: Option<EffectSound>,
    keycodes: Vec<String>,
    self_heal: Option<u32>,
}

impl CardEffect {
    fn check_supported(&self) -> Result<(), String> {
        if self.target <= 4 && self.attribute.is_some() && self.check <= 2 && self.motions.is_some()
        {
            Ok(())
        } else {
            Err("unsupported NEXT card effect".into())
        }
    }

    fn target(&self, battle: bool) -> Result<&'static str, String> {
        self.check_supported()?;
        match (self.target, self.all) {
            (0 | 1, _) | (2 | 4, true) => Ok("none"),
            (3, _) if !battle => Err("card requires an enemy".into()),
            (3, true) => Ok("none"),
            (2 | 4, false) if !battle => Ok("ally"),
            (2, false) => Ok("ally"),
            (3, false) => Ok("enemy"),
            (4, false) => Ok("either"),
            _ => unreachable!(),
        }
    }
}

fn read_card_effect(input: &mut &[u8], embedded_depth: u8) -> Result<CardEffect, String> {
    let physical = signed_number(input, "NEXT card physical aptitude")?;
    let mental = signed_number(input, "NEXT card mental aptitude")?;
    let options: [u8; 5] = take(input, 5, "NEXT card target and effect options")?
        .try_into()
        .unwrap();
    let success_rate = signed_number(input, "NEXT card success rate")?;
    byte(input, "NEXT card visual")?;
    let motions = read_motions(input, embedded_depth)?;
    let mut self_heal = match (options, motions.as_slice()) {
        // Non-spell, single target (user), untyped effect, guaranteed success.
        (
            [0, 0, 1, 4, 2],
            [Some(AttributedMotion {
                element: MotionElement::All,
                motion: CharacterMotion::Heal(amount),
            })],
        ) => Some(*amount),
        _ => None,
    };
    let mut enhancements = [0; 3];
    for bonus in &mut enhancements {
        *bonus = signed_number(input, "NEXT card enhancement")?.clamp(-10, 10);
        if *bonus != 0 {
            self_heal = None;
        }
    }
    let sound = read_effect_sound(input)?;
    let effect_sound = read_effect_sound(input)?;
    let mut keycodes = Vec::new();
    for _ in 0..number(input, "NEXT card keycode count")? {
        let keycode = text(input, "NEXT card keycode")?;
        if !keycode.is_empty() {
            keycodes.push(keycode);
        }
    }
    Ok(CardEffect {
        target: options[2],
        all: options[1] != 0,
        spell: options[0] != 0,
        attribute: EffectAttribute::ALL.get(options[3] as usize).copied(),
        check: options[4],
        success_rate,
        physical,
        mental,
        enhancements,
        motions: motions.into_iter().collect(),
        sound,
        effect_sound,
        keycodes,
        self_heal,
    })
}

// CWXEditor core/cwx/cwl.d readContent: node properties follow the children.
fn node(input: &mut &[u8], embedded_depth: u8) -> Result<Rc<Node>, String> {
    struct PendingNode {
        opcode: u8,
        name: String,
        remaining: u32,
        children: Vec<Rc<Node>>,
    }

    let mut pending = Vec::<PendingNode>::new();
    loop {
        if let Some(parent) = pending.last_mut().filter(|parent| parent.remaining == 0) {
            let action = read_action(input, parent.opcode, &parent.name, embedded_depth)?;
            let finished = pending.pop().unwrap();
            let node = Rc::new(Node {
                name: finished.name,
                children: finished.children,
                action,
            });
            if let Some(parent) = pending.last_mut() {
                parent.children.push(node);
            } else {
                return Ok(node);
            }
            continue;
        }

        if pending.len() >= 128 {
            return Err("NEXT content tree exceeds supported depth".into());
        }
        let opcode = byte(input, "NEXT content opcode")?;
        let name = decode(read_field(input, "NEXT content name")?)?;
        let count = u32::from_le_bytes(take(input, 4, "NEXT child count")?.try_into().unwrap());
        let remaining = count
            .checked_sub(70_000)
            .ok_or("unsupported NEXT content version")?;
        if let Some(parent) = pending.last_mut() {
            parent.remaining -= 1;
        }
        pending.push(PendingNode {
            opcode,
            name,
            remaining,
            children: Vec::new(),
        });
    }
}

fn read_action(
    input: &mut &[u8],
    opcode: u8,
    name: &str,
    embedded_depth: u8,
) -> Result<Action, String> {
    let action = match opcode {
        0 => Action::Start,
        1 | 52 => Action::Local {
            target: text(input, "start name")?,
            call: opcode == 52,
            classic: false,
        },
        2 => Action::StartBattle(number(input, "battle ID")?),
        3 => Action::End {
            complete: byte(input, "scenario completion flag")? != 0,
        },
        4 => Action::BadEnd,
        6 => {
            let options = byte(input, "message options")?;
            if options & !0x81 != 0 {
                return Err(format!("unsupported NEXT message options 0x{options:02x}"));
            }
            let portrait = if options & 1 != 0 {
                text(input, "message portrait")?
            } else {
                String::new()
            };
            let message = text(input, "message text")?.replace("\r\n", "\n");
            let columns = if options & 0x80 != 0 {
                number(input, "selection columns")?
            } else {
                1
            };
            Action::Message {
                text: message,
                portrait,
                columns,
            }
        }
        7 => Action::Music(text(input, "BGM path")?),
        8 => Action::ChangeBackground(read_backgrounds(input)?),
        9 => Action::Sound(text(input, "sound path")?),
        10 => Action::Wait(signed_number(input, "wait duration")?),
        11 => read_effect(input, embedded_depth)?,
        12 => Action::SelectMember {
            all: byte(input, "member selection includes inactive members")? != 0,
            random: byte(input, "random member selection")? != 0,
            classic: false,
        },
        13 => {
            let level = signed_number(input, "ability check level")?;
            let target = byte(input, "ability check target")?;
            let physical = signed_number(input, "ability check physical trait")?;
            let mental = signed_number(input, "ability check mental trait")?;
            if target <= 6
                && (0..=5).contains(&physical)
                && (1..=5).contains(&mental.unsigned_abs())
            {
                Action::BranchAbility(event::AbilityCheck::new(level, target, physical, mental))
            } else {
                Action::Unsupported("ability check options")
            }
        }
        5 => Action::ChangeArea(number(input, "area ID")?),
        14 => Action::BranchRandom(number(input, "random branch percentage")?),
        15 => Action::BranchFlag(text(input, "flag name")?),
        16 => Action::SetFlag(text(input, "flag name")?, byte(input, "flag value")? != 0),
        17 => Action::BranchStep(text(input, "step name")?),
        18 => Action::SetStep(
            text(input, "step name")?,
            signed_number(input, "step value")?,
        ),
        19 => Action::BranchCast(Some(number(input, "NEXT companion ID")?)),
        20 => Action::BranchItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item branch scope")?,
        },
        22 => Action::BranchInfo(number(input, "NEXT info card ID")?),
        29 => Action::GiveInfo(number(input, "NEXT info card ID")?),
        36 => Action::RemoveInfo(number(input, "NEXT info card ID")?),
        21 => Action::BranchSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill branch scope")?,
        },
        23 | 30 | 37 => Action::BeastCard {
            operation: match opcode {
                23 => CardOperation::Branch,
                30 => CardOperation::Grant,
                _ => CardOperation::Remove,
            },
            id: number(input, "NEXT beast ID")?,
            quantity: number(input, "NEXT beast quantity")?,
            scope: byte(input, "NEXT beast scope")?,
        },
        24 => Action::BranchMoney(number(input, "money threshold")?),
        25 => {
            let name = text(input, "coupon name")?;
            signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            let invert = byte(input, "coupon inversion")? != 0;
            Action::Coupon {
                name,
                scope,
                invert,
            }
        }
        26 | 33 => Action::ChangeCast {
            id: Some(number(input, "NEXT companion ID")?),
            join: opcode == 26,
        },
        27 => Action::GiveItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item grant scope")?,
        },
        28 => Action::GiveSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill grant scope")?,
        },
        31 => Action::ChangeMoney(i64::from(number(input, "money grant")?)),
        32 => {
            let name = text(input, "coupon name")?;
            let value = signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            let invert = byte(input, "coupon condition")? != 0;
            Action::GiveCoupon {
                name,
                value,
                scope,
                invert,
            }
        }
        34 => Action::RemoveItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item removal scope")?,
        },
        35 => Action::RemoveSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill removal scope")?,
        },
        38 => Action::ChangeMoney(-i64::from(number(input, "money deduction")?)),
        39 => {
            let name = text(input, "coupon name")?;
            signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            byte(input, "coupon condition")?;
            Action::RemoveCoupon { name, scope }
        }
        40 => read_dialogue(input)?,
        41 => Action::StepUp(text(input, "step name")?),
        42 => Action::StepDown(text(input, "step name")?),
        43 => Action::ToggleFlag(text(input, "flag name")?),
        44 => Action::BranchStepThreshold(
            text(input, "step name")?,
            signed_number(input, "step threshold")?,
        ),
        45 => Action::ElapseTime,
        46 => Action::BranchLevel {
            average: byte(input, "party average level")? != 0,
            minimum: number(input, "level threshold")?,
        },
        47 => Action::BranchStatus {
            status: byte(input, "NEXT branch status")?,
            scope: byte(input, "NEXT status scope")?,
        },
        48 => Action::PartySize(number(input, "party-size threshold")?),
        49 | 50 => Action::PartyVisibility(opcode == 49),
        51 => Action::BreakEffect,
        53 | 54 => Action::Package {
            id: number(input, "package ID")?,
            call: opcode == 54,
        },
        55 => Action::BranchArea,
        56 => Action::BranchBattle,
        57 => Action::BranchCompletionStamp(text(input, "completion stamp title")?),
        58 | 59 => Action::ChangeCompletionStamp {
            title: text(input, "completion stamp title")?,
            add: opcode == 58,
        },
        60 => Action::BranchGossip(text(input, "gossip name")?),
        61 | 62 => Action::ChangeGossip {
            name: text(input, "gossip name")?,
            add: opcode == 61,
        },
        63 => Action::BranchIsBattle,
        64 => Action::Redisplay,
        65 => Action::CheckFlag(text(input, "flag name")?),
        66 => Action::SubstituteStep {
            source: text(input, "source step name")?,
            destination: text(input, "destination step name")?,
        },
        67 => Action::SubstituteFlag {
            source: text(input, "source flag name")?,
            destination: text(input, "destination flag name")?,
        },
        68 => Action::CompareSteps(
            text(input, "first step name")?,
            text(input, "second step name")?,
        ),
        69 => Action::CompareFlags(
            text(input, "first flag name")?,
            text(input, "second flag name")?,
        ),
        70 => {
            let ranges = byte(input, "NEXT random cast ranges")?;
            let style = byte(input, "NEXT random cast conditions")?;
            let levels = if style & 1 != 0 {
                Some((
                    number(input, "NEXT random cast minimum level")?,
                    number(input, "NEXT random cast maximum level")?,
                ))
            } else {
                None
            };
            let status = (style & 2 != 0)
                .then(|| byte(input, "NEXT random cast status"))
                .transpose()?;
            Action::SelectRandomCast {
                ranges,
                levels,
                status,
            }
        }
        71 => {
            let scope = byte(input, "NEXT keycode scope")?;
            let category = byte(input, "NEXT keycode card category")?;
            let keycode = text(input, "NEXT keycode")?;
            match category {
                0..=3 => Action::BranchKeycode {
                    keycode,
                    scope,
                    category: [
                        KeycodeCategory::All,
                        KeycodeCategory::Skill,
                        KeycodeCategory::Item,
                        KeycodeCategory::Beast,
                    ][usize::from(category)],
                },
                _ => Action::Unsupported("NEXT keycode card category"),
            }
        }
        72 => {
            let name = text(input, "step name")?;
            let value = signed_number(input, "step value")?;
            let comparison = event::StepComparison::read(byte(input, "step comparison")?)?;
            Action::CheckStep {
                name,
                value,
                comparison,
            }
        }
        73 => {
            let comparison = event::read_round_comparison(byte(input, "round comparison")?)?;
            Action::BranchRound {
                reference: i64::from(number(input, "reference round")?),
                comparison,
            }
        }
        74 => {
            let name = text(input, "background cell name")?;
            let options = byte(input, "NEXT background movement options")?;
            let position = (options & 1 != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            let size = (options & 2 != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            Action::MoveBackground {
                name,
                position,
                size,
            }
        }
        75 => Action::RemoveBackground(text(input, "background cell name")?),
        76 => Action::ReplaceBackground(
            text(input, "background cell name")?,
            read_backgrounds(input)?,
        ),
        77 => {
            let group = text(input, "NEXT menu movement group")?;
            let flip = byte(input, "NEXT menu movement animation")? != 0;
            let position = (byte(input, "NEXT menu movement position flag")? != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            Action::MoveMenuCards {
                group,
                position,
                flip,
            }
        }
        78 => Action::RestrictOperations(Restrictions(byte(input, "NEXT restrictions")?)),
        _ => return Err(format!("unsupported NEXT content opcode {opcode} ({name})")),
    };
    Ok(action)
}

#[derive(Clone)]
struct EventState {
    wsn_path: Option<PathBuf>,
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
    classic_companions: Companions,
    music: String,
    wsn_music: crate::wsn_audio::Music,
    audio: Vec<crate::wsn_audio::Audio>,
    bgm: Vec<String>,
    sounds: Vec<String>,
    embedded_sounds: Vec<Value>,
    movements: Vec<Value>,
    visual_playback: Option<Vec<Value>>,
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
    effect_targets: Option<event_effect::EffectTargets>,
    party_beasts: PartyBeasts,
    field_card_report: Option<(&'static str, Value)>,
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Restrictions(u8);

impl Restrictions {
    fn backpack(self) -> bool {
        self.0 & 1 != 0
    }

    fn camp(self) -> bool {
        self.0 & 4 != 0
    }

    fn save(self) -> bool {
        self.0 & 2 != 0
    }

    fn check_pocket_action(self, action: PocketAction) -> Result<(), String> {
        if self.backpack() && action != PocketAction::Use {
            return Err("the scenario has disabled backpack access".into());
        }
        Ok(())
    }

    fn view(self) -> Value {
        json!({
            "backpack": self.backpack(),
            "save": self.save(),
            "camp": self.camp(),
        })
    }
}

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
        wsn_path: Option<&Path>,
    ) -> Result<(), String> {
        if let Some(path) = wsn_path {
            if let Some((name, description)) = crate::wsn::read_info_card(path, id)? {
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

impl NextVariables {
    fn expand_text(&self, text: &str, expand_step_labels: bool) -> String {
        scenario::expand_variables(text, &['%', '$'], |marker, name| match marker {
            '%' => self.flags.get(name).map(|flag| Cow::Borrowed(flag.label())),
            _ => self.steps.get(name).and_then(|step| match &step.labels {
                None => Some(Cow::Owned(step.value.to_string())),
                Some(labels) => labels.get(step.value as usize).map(|label| {
                    if expand_step_labels && step.expand_label {
                        Cow::Owned(self.expand_text(label, false))
                    } else {
                        Cow::Borrowed(label.as_str())
                    }
                }),
            }),
        })
    }
}

impl EventState {
    fn next_area(
        summary: &Path,
        title: &str,
        area: &Area,
        inn_state: InnState,
        status: Vec<MemberStatus>,
        member_names: Option<Vec<String>>,
    ) -> Self {
        Self {
            wsn_path: None,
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
            classic_companions: Companions::default(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            waits_ms: Vec::new(),
            backgrounds: area.backgrounds.clone(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state,
            status,
        }
    }

    fn change_classic_coupon(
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
                    event::change_classic_coupon(self.enemy_coupons(index)?, name, value);
                }
                Some(Selected::Companion(id)) => {
                    let cast = self.classic_companions.state_mut(id)?;
                    event::change_classic_coupon(&mut cast.coupons, name, value);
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
                            event::change_classic_coupon(self.enemy_coupons(index)?, name, value);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn change_coupon(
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
                    let coupons = &mut self.cast_state(target)?.coupons;
                    if !invert || !coupons.contains_key(name) {
                        event::change_classic_coupon(coupons, name, value);
                    }
                }
            }
        }
        Ok(())
    }

    fn register_members(&mut self) -> &mut [Member] {
        self.inn_state.party.members.get_or_insert_with(|| {
            (0..usize::from(self.party_size))
                .map(|slot| Member {
                    classic_slot_coupons: Default::default(),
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

    fn walk(&mut self, frames: &mut Vec<Frame>, area: &Area) -> Result<Outcome, String> {
        let wsn = self.wsn_path.is_some()
            || self
                .card_activation
                .as_ref()
                .is_some_and(|card| card.wsn_scope.is_some());
        let mut visited = 0;
        while let Some((frame, callers)) = frames.split_last_mut() {
            self.scenario_ignition = frame.scenario_ignition;
            let has_caller = !callers.is_empty();
            if frame.depth >= 64 {
                return Err("NEXT event jumps exceed supported depth".into());
            }
            let next = match frame.next.take() {
                Some(Continuation::Node(node)) => Some(node),
                Some(Continuation::Children(parent)) => self.child(&parent, |_| true)?,
                Some(Continuation::Effect(mut ignition)) => {
                    if let Some(roots) = self.resume_effect_ignition(&mut ignition, area)? {
                        frame.next = Some(Continuation::Effect(ignition));
                        let depth = frame.depth + 1;
                        frames.push(Frame {
                            depth,
                            scenario_ignition: true,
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
            visited += 1;
            if wsn && visited > crate::wsn::EVENT_ACTION_LIMIT {
                return Err("WSN event exceeds supported action count".into());
            }
            frame.next = Some(Continuation::Children(node.clone()));
            match &node.action {
                Action::Start => {}
                Action::End { complete } => {
                    if *complete {
                        self.inn_state.change_completion_stamp(&self.title, true);
                    }
                    return Ok(Outcome::ScenarioEnd {
                        complete: *complete,
                    });
                }
                Action::BreakEffect => {
                    self.effect_targets = None;
                    if let Some(card) = &mut self.card_activation {
                        card.interrupted = true;
                    }
                    return Ok(Outcome::Complete);
                }
                Action::Music(track) => self.play_music(track),
                Action::Sound(sound) => self.play_sound(sound),
                Action::WsnAudio(audio) => self.emit_wsn_audio(audio),
                Action::Wait(value) => {
                    // NEXT v7 uses tenths of a second or negative milliseconds.
                    let millis = u64::from(value.unsigned_abs()) * if *value < 0 { 1 } else { 100 };
                    self.waits_ms.push(millis);
                    if self.visual_playback.is_some() {
                        self.record_visual_event(
                            area,
                            json!({ "kind": "wait", "millis": millis }),
                        )?;
                    }
                }
                Action::ClassicWait(value) => self.waits_ms.push(event::classic_wait_ms(*value)),
                Action::ElapseTime => {
                    self.elapse_party_time();
                    if !self.status.is_empty() && self.party_defeated() {
                        if self.battle.is_none() {
                            return Ok(Outcome::GameOver);
                        }
                        if let Some(card) = &mut self.card_activation {
                            card.interrupted = true;
                        }
                        self.battle_round.resolving = true;
                        return Ok(Outcome::Complete);
                    }
                }
                Action::ChangeArea(id) => return Ok(Outcome::AreaChange(*id)),
                Action::ChangeClassicArea(id) => return Ok(Outcome::ClassicAreaChange(*id)),
                Action::StartBattle(id) => return Ok(Outcome::BattleStart(*id)),
                Action::BadEnd => {
                    return Ok(if self.classic && self.battle.is_some() {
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
                        return Ok(Outcome::MemberSelection(candidates, node));
                    }
                    self.selected = random_slot(&candidates).map(Selected::Party);
                    frame.next = self.boolean_branch(&node, self.selected.is_some())?;
                }
                Action::SelectRatedMember(selection) => {
                    let slot =
                        selection.select(&self.status, self.inn_state.party.members.as_deref());
                    if let Some(slot) = slot {
                        self.selected = Some(Selected::Party(slot));
                    }
                    frame.next = self.boolean_branch(&node, slot.is_some())?;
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
                Action::ChangeBackground(cells) => self.change_background(cells),
                Action::ChangeWsnBackground(cells) => {
                    let path = self
                        .wsn_path
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    self.backgrounds = crate::wsn::read_backgrounds(path, cells, false)?;
                    self.redisplay_classic()?;
                }
                Action::ReplaceWsnBackground {
                    name,
                    cells,
                    ignore_effect_booster,
                } => {
                    let path = self
                        .wsn_path
                        .as_deref()
                        .ok_or("missing WSN scenario path")?;
                    if replace_wsn_background(
                        &mut self.backgrounds,
                        path,
                        name,
                        cells,
                        *ignore_effect_booster,
                    )? {
                        self.redisplay_classic()?;
                    }
                }
                Action::WsnUnsupported(kind) => {
                    return Err(format!("unsupported WSN event content: {kind}"))
                }
                Action::ChangeClassicBackground(cells) => {
                    change_classic_background(&mut self.backgrounds, cells);
                    self.redisplay_classic()?;
                }
                Action::RedisplayClassic => self.redisplay_classic()?,
                Action::ChangeClassicFlag(name, value) => {
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = value.unwrap_or(!flag.value);
                    }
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
                    frame.next = self.boolean_branch(&node, found)?;
                }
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
                                event::change_classic_coupon(&mut cast.coupons, name, *value);
                            }
                        }
                    }
                }
                Action::RemoveCoupon { name, scope } => {
                    self.change_coupon(name, *scope, false, None)?;
                }
                Action::BranchGossip(name) => {
                    frame.next =
                        self.boolean_branch(&node, self.inn_state.gossips.contains(name))?;
                }
                Action::BranchCompletionStamp(title) => {
                    frame.next = self
                        .boolean_branch(&node, self.inn_state.completion_stamps.contains(title))?;
                }
                Action::ChangeCompletionStamp { title, add } => {
                    self.inn_state.change_completion_stamp(title, *add);
                }
                Action::ChangeGossip { name, add } => {
                    self.inn_state.change_gossip(name, *add);
                }
                Action::CharacterEffect {
                    target,
                    motions,
                    sound,
                    check,
                    attribute,
                } => {
                    if self.apply_character_effect(*target, motions, *check, *attribute)? {
                        if let Some(sound) = sound {
                            self.play_effect_sound(sound);
                        }
                    }
                    if self.status.iter().any(|status| status.vanished) && self.party_defeated() {
                        return Ok(if self.battle.is_some() {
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
                        continue;
                    }
                    self.apply_event_effect(effect)?;
                    if self.status.iter().any(|status| status.vanished)
                        && self.party_environment.can_game_over(&self.status)
                        && self.inn_state.party.classic_game_over(&self.status)
                    {
                        return Ok(if self.battle.is_some() {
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
                    let path = self.wsn_path.as_deref().ok_or("no WSN scenario path")?;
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
                        return Ok(Outcome::SkillLearning(learning));
                    }
                }
                Action::WsnItemBranch(branch) => {
                    let found = self.wsn_item_branch(*branch)?;
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchItem {
                    id,
                    quantity,
                    scope,
                } => {
                    let found = self.has_item(*id, *quantity, *scope)?;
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
                        self.wsn_path.as_deref(),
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
                    frame.next = self.boolean_branch(&node, found)?;
                }
                Action::BranchStatus { status, scope } => {
                    let result = self.branch_status(*status, *scope)?;
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::BranchClassicStatus(condition, target) => {
                    let condition = self.classic_compatibility.status(*condition);
                    let result = if matches!(target, event::StatusTarget::Selected) {
                        if let Some(fighter) = self.classic_selected_member() {
                            let reversed = self.fighter_reversed(fighter);
                            let status = match fighter {
                                Selected::Party(slot) => &self.status[usize::from(slot)],
                                cast => &self.cast_state(cast)?.status,
                            };
                            status.matches_classic_life_status(condition, reversed)
                        } else {
                            false
                        }
                    } else {
                        let (result, decisive) = target.party_result(
                            condition,
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                        );
                        self.selected = decisive.map(Selected::Party).or(self.selected);
                        result
                    };
                    frame.next = self.boolean_branch(&node, result)?;
                }
                Action::BranchRandom(percent) => {
                    frame.next = self.boolean_branch(&node, random_below(100) < *percent)?;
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
                    if let Some(step) = self.event_step(name)? {
                        let value = step.value;
                        let selected = self.child(&node, |name| {
                            event::classic_value_label(name) == Some(value)
                        })?;
                        frame.next = match selected {
                            Some(child) => Some(Continuation::Node(child)),
                            None => self
                                .child(&node, |name| event::classic_value_label(name) == Some(-1))?
                                .map(Continuation::Node),
                        };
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
                    if let Some(step) = self.event_step(name)? {
                        frame.next = self.boolean_branch(&node, step.value >= *minimum)?;
                    }
                }
                Action::SubstituteClassicStep(source, destination) => {
                    let selected = match self.selected {
                        Some(Selected::Party(slot)) => Some(slot),
                        _ => None,
                    };
                    if self.wsn_path.is_some() {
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
                    let label = self.event_step(first)?.zip(self.event_step(second)?).map(
                        |(first, second)| match first.value.cmp(&second.value) {
                            std::cmp::Ordering::Less => "<",
                            std::cmp::Ordering::Equal => "=",
                            std::cmp::Ordering::Greater => ">",
                        },
                    );
                    frame.next = self
                        .child(&node, |name| Some(name) == label)?
                        .map(Continuation::Node);
                }
                Action::BranchStepThreshold(name, minimum) => {
                    if let Some(step) = self.variables()?.steps.get(name) {
                        let meets_threshold = i64::from(step.value) >= i64::from(*minimum);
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
                    frame.next = if let (Some(first), Some(second)) =
                        (steps.get(first), steps.get(second))
                    {
                        let branch = match first.value.cmp(&second.value) {
                            std::cmp::Ordering::Less => "<",
                            std::cmp::Ordering::Equal => "=",
                            std::cmp::Ordering::Greater => ">",
                        };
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
                Action::CompareFlags(first, second) => {
                    let flags = &self.variables()?.flags;
                    frame.next = if let (Some(first), Some(second)) =
                        (flags.get(first), flags.get(second))
                    {
                        let equal = first.value == second.value;
                        self.boolean_branch(&node, equal)?
                    } else {
                        None
                    };
                }
                Action::BranchFlag(name) => {
                    // Reboot follows the first child when the flag is undefined.
                    if let Some(flag) = self.event_flag(name)? {
                        let found = flag.value;
                        frame.next = self.boolean_branch(&node, found)?;
                    }
                }
                Action::SetWsnVariable(assignment) => self.assign_wsn(assignment)?,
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
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = *value;
                    } else if self.wsn_path.is_none() {
                        return Err(format!("undefined NEXT flag {name:?}"));
                    }
                }
                Action::ToggleFlag(name) => {
                    if let Some(flag) = self.event_flag_mut(name)? {
                        flag.value = !flag.value;
                    } else if self.wsn_path.is_none() {
                        return Err(format!("undefined NEXT flag {name:?}"));
                    }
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
                            continue;
                        }
                        return Err(format!("undefined NEXT event start {target:?}"));
                    };
                    let returns = *call && (!classic || !node.children.is_empty());
                    let target_frame = Frame {
                        next: Some(Continuation::Node(start)),
                        depth: frame.depth + usize::from(returns || !wsn),
                        ..frame.clone()
                    };
                    if returns {
                        frames.push(target_frame);
                    } else {
                        *frame = target_frame;
                    }
                }
                Action::ClassicPackage { id, call } => {
                    let package = match &self.wsn_path {
                        Some(_) if self.foreign_card() => None,
                        Some(path) => crate::wsn::read_package(path, *id)?,
                        None => event::read_classic_package(&self.directory, *id)?,
                    };
                    if let Some(package) = package {
                        let returns = (*call || has_caller) && !node.children.is_empty();
                        let target_frame = Frame {
                            depth: frame.depth + usize::from(returns || !wsn),
                            scenario_ignition: wsn || frame.scenario_ignition,
                            ..Frame::entry(event_actions::event_roots(&package))
                        };
                        if returns {
                            frames.push(target_frame);
                        } else {
                            *frame = target_frame;
                        }
                    }
                }
                Action::Package { id, call } => {
                    let wid = find_wid(&self.directory, *id, Header::Package)?;
                    let roots = package(&wid).map_err(|error| at(&wid.path, error))?;
                    let target_frame = Frame {
                        depth: frame.depth + 1,
                        package_path: Some(Rc::from(wid.path.as_path())),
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
                    columns,
                } => {
                    let portrait = self.message_portrait(portrait);
                    if let Some(outcome) = self.message(&node, text, portrait, *columns)? {
                        return Ok(outcome);
                    }
                }
                Action::Dialogue {
                    speaker,
                    lines,
                    columns,
                    select_speaker,
                } => {
                    let slot = match speaker {
                        DialogueSpeaker::Selected => self.selected_or_random()?,
                        DialogueSpeaker::Random | DialogueSpeaker::Unselected => {
                            let except = match speaker {
                                DialogueSpeaker::Unselected => self.selected,
                                _ => None,
                            };
                            match self.random_party_member(except) {
                                Some(Selected::Party(slot)) => Some(slot),
                                _ => None,
                            }
                        }
                        DialogueSpeaker::Rated { initial, weights } => {
                            self.rated_speaker(*initial, weights)?
                        }
                    };
                    if let Some(slot) = slot {
                        let text = self.dialogue_text(lines, slot)?;
                        if *select_speaker {
                            self.selected = Some(Selected::Party(slot));
                        }
                        let Some(text) = text else { continue };
                        if let Some(outcome) =
                            self.message(&node, text, Portrait::PartyMember(slot), *columns)?
                        {
                            return Ok(outcome);
                        }
                    }
                }
                Action::Unsupported(label) => {
                    return Err(format!("unsupported NEXT content: {label} ({})", node.name));
                }
            }
        }
        Ok(Outcome::Complete)
    }

    // Check contents gate a child before it contributes a branch or reply.
    fn check(&mut self, action: &Action) -> Result<bool, String> {
        match action {
            Action::CheckFlag(name) => Ok(self.event_flag(name)?.is_some_and(|flag| flag.value)),
            Action::CheckStep {
                name,
                value,
                comparison,
            } => Ok(self
                .variables()?
                .steps
                .get(name)
                .is_some_and(|step| comparison.matches(*value, step.value))),
            Action::CheckClassicStep(name, value, comparison) => Ok(self
                .event_step(name)?
                .is_some_and(|step| comparison.matches(*value, step.value))),
            Action::CheckWsnVariable(expression) => Ok(self.wsn_condition(expression)),
            _ => Ok(true),
        }
    }

    fn wsn_round(&self) -> i64 {
        self.battle
            .as_ref()
            .map_or(-1, |_| i64::from(self.battle_round.number))
    }

    fn wsn_condition(&self, expression: &str) -> bool {
        self.evaluate_wsn(expression) == Ok(crate::wsn_expression::Value::Boolean(true))
    }

    fn child(
        &mut self,
        node: &Node,
        matches: impl Fn(&str) -> bool,
    ) -> Result<Option<Rc<Node>>, String> {
        for child in &node.children {
            if matches(&child.name) && self.check(&child.action)? {
                return Ok(Some(child.clone()));
            }
        }
        Ok(None)
    }

    fn boolean_branch(
        &mut self,
        node: &Node,
        result: bool,
    ) -> Result<Option<Continuation>, String> {
        let branch = if result { "○" } else { "×" };
        Ok(self
            .child(node, |name| name == branch)?
            .map(Continuation::Node))
    }

    fn message_portrait<'a>(&mut self, path: &'a str) -> Portrait<'a> {
        let speaker = match path {
            "??Selected" => {
                if self.selected.is_none() {
                    self.selected = self.random_party_member(None);
                }
                self.selected
            }
            "??Random" if self.wsn_path.is_some() => {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            }
            "??Random" => self.random_party_member(None),
            "??Unselected" => self.random_party_member(self.selected),
            _ => return Portrait::Image(path),
        };
        match speaker {
            Some(Selected::Party(slot)) => Portrait::PartyMember(slot),
            Some(Selected::Enemy(index)) => Portrait::Enemy(index),
            Some(Selected::Companion(id)) => Portrait::Companion(id),
            None => Portrait::Image(""),
        }
    }

    fn message(
        &mut self,
        node: &Node,
        text: &str,
        portrait: Portrait<'_>,
        columns: u32,
    ) -> Result<Option<Outcome>, String> {
        let wsn = self.wsn_path.is_some() || self.foreign_card();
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
        let mut replies = Vec::new();
        let mut first = None;
        for (id, child) in node.children.iter().enumerate() {
            if !self.check(&child.action)? {
                continue;
            }
            first.get_or_insert_with(|| child.clone());
            if !child.name.is_empty() {
                replies.push((
                    Choice {
                        id,
                        next: Some(child.clone()),
                    },
                    child.name.as_str(),
                ));
            }
        }
        if text.is_empty() && replies.len() <= 1 {
            return Ok(None);
        }
        if replies.is_empty() {
            replies.push((Choice { id: 0, next: first }, "OK"));
        }
        let choices: Vec<_> = replies
            .iter()
            .map(|(choice, label)| json!({"id": choice.id, "label": label}))
            .collect();
        let mut view = json!({
            "phase": "message",
            "finished": false,
            "message": text,
            "portrait": "",
            "choices": choices,
            "selection_columns": columns.max(1),
            "bgm": self.bgm,
            "sounds": self.sounds,
        });
        match portrait {
            Portrait::Image(path) => {
                view["portrait"] = json!(path);
                if let Some(scenario) = self.wsn_path.as_deref().filter(|_| !path.is_empty()) {
                    let image = crate::wsn::read_portrait(scenario, path)?;
                    if !image.is_empty() {
                        view["portrait_image"] = json!(image);
                    }
                }
            }
            Portrait::PartyMember(slot) => view["speaker_slot"] = json!(slot),
            Portrait::Enemy(index) => view["speaker_enemy_id"] = json!(index),
            Portrait::Companion(id) => view["speaker_companion_id"] = json!(id),
        }
        Ok(Some(Outcome::Message(
            replies.into_iter().map(|(choice, _)| choice).collect(),
            view,
        )))
    }

    fn rated_speaker(&self, initial: i32, weights: &[(String, i32)]) -> Result<Option<u8>, String> {
        let mut best = 0;
        let mut candidates = Vec::new();
        for (slot, member) in (0..self.party_size).zip(&self.status) {
            if !member.matches_life_status(LifeStatus::Active)
                || member.condition_turns(TimedCondition::Silence) > 0
            {
                continue;
            }
            let mut score = if weights.is_empty() {
                1
            } else {
                i64::from(initial)
            };
            for (coupon, weight) in weights {
                if self.has_coupon(slot, coupon)? {
                    score += i64::from(*weight);
                }
            }
            if score > best {
                candidates.clear();
                best = score;
            }
            if score == best && score > 0 {
                candidates.push(slot);
            }
        }
        Ok(random_slot(&candidates))
    }

    fn dialogue_text<'a>(
        &self,
        lines: &'a [DialogueLine],
        slot: u8,
    ) -> Result<Option<&'a str>, String> {
        'line: for line in lines {
            for coupon in &line.coupons {
                if !self.has_coupon(slot, coupon)? {
                    continue 'line;
                }
            }
            return Ok(Some(&line.text));
        }
        Ok(None)
    }

    fn variables(&mut self) -> Result<&mut NextVariables, String> {
        if self.variables.is_none() {
            self.variables = Some(crate::scenario::inspect(&self.summary)?.next_variables?);
        }
        Ok(self.variables.as_mut().unwrap())
    }

    fn load_shared_card(&self, id: u32, header: Header) -> Result<NextCardStack, String> {
        let wid = find_wid(&self.directory, id, header)?;
        let name = match header {
            Header::Item => read_item(&wid.bytes).map(|(name, _, _)| name),
            Header::Beast => read_beast(&wid.bytes).map(|(name, _)| name),
            _ => unreachable!("only NEXT item and beast stacks are granted"),
        }
        .map_err(|error| at(&wid.path, error))?;
        let origin = self
            .directory
            .canonicalize()
            .map_err(|error| at(&self.directory, error))?;
        Ok(NextCardStack {
            id,
            name,
            quantity: 1,
            origin,
            next_wid: wid.bytes.into(),
            remaining_uses: None,
        })
    }

    fn give_shared_card(&mut self, id: u32, quantity: u32, header: Header) -> Result<(), String> {
        let mut stack = self.load_shared_card(id, header)?;
        stack.quantity = quantity;
        self.store_shared_card(stack, header)
    }

    fn store_shared_card(&mut self, incoming: NextCardStack, header: Header) -> Result<(), String> {
        store_shared_card(&mut self.inn_state.party, incoming, header)
    }

    fn equip_item(&mut self, slot: usize, index: usize) -> Result<(), String> {
        let member = &self.register_members()[slot];
        if member.items.len() >= member.pocket_capacity() {
            return Err("member's item pocket is full".into());
        }
        let backpack = &mut self.inn_state.party.backpack;
        let (item, remaining) = match backpack.get_mut(index) {
            Some(BackpackCard::NextItem(stack)) => {
                let mut item = stack.clone();
                item.quantity = 1;
                stack.quantity -= 1;
                (EquippedItem::Next(item), stack.quantity)
            }
            Some(BackpackCard::ClassicItem(stack)) => {
                ItemUse::read_stored(stack)?;
                let mut item = stack.clone();
                item.quantity = 1;
                stack.quantity -= 1;
                (EquippedItem::Classic(item), stack.quantity)
            }
            _ => return Err("unknown item in the backpack".into()),
        };
        if remaining == 0 {
            backpack.remove(index);
        }
        self.register_members()[slot].items.push(item);
        Ok(())
    }

    fn spend_item(&mut self, slot: usize, index: usize) -> Result<(), String> {
        let items = self
            .inn_state
            .party
            .members
            .as_mut()
            .map(|members| &mut members[slot].items)
            .ok_or("unknown equipped NEXT item")?;
        let item = items.get_mut(index).ok_or("unknown equipped NEXT item")?;
        let definition = ItemUse::for_equipped(item)?;
        let uses = definition.remaining(item.remaining_uses());
        match uses {
            Some(1) if !definition.recycle => {
                items.remove(index);
                if let Some(deck) = self.battle_decks.get_mut(slot) {
                    self.battle_round.remove_item(deck, slot, index);
                }
            }
            Some(uses) => item.set_remaining_uses(uses.saturating_sub(1)),
            None => {}
        }
        Ok(())
    }

    fn selected_party_for_item(&mut self) -> Option<u8> {
        if self.selected.is_none() {
            self.selected = self.random_party_member(None);
        }
        match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        }
    }

    fn card_search_selection(&mut self) -> Option<Selected> {
        if self.selected.is_none() {
            self.selected = self.random_party_member(None);
        }
        self.selected
            .filter(|&target| !self.fighter_vanished(target))
    }

    fn visible_card_search_enemies(&mut self) -> Result<Vec<usize>, String> {
        let mut enemies = Vec::new();
        if let Some(battle) = self.battle.clone() {
            for (index, enemy) in battle.enemies.iter().enumerate() {
                if self.enemy_visible(index, enemy)? {
                    enemies.push(index);
                }
            }
        }
        Ok(enemies)
    }

    fn give_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > 7 {
            return Err(format!("unsupported NEXT item grant scope {scope}"));
        }
        if quantity == 0 {
            return Ok(());
        }
        if scope >= 3 {
            return self.give_shared_card(id, quantity, Header::Item);
        }
        let slots: Vec<_> = if scope == 0 {
            self.selected_party_for_item().into_iter().collect()
        } else if scope == 1 {
            let active = self.member_candidates(false);
            if active.is_empty() {
                self.member_candidates(true)
            } else {
                active
            }
        } else {
            (0..self.party_size).collect()
        };
        if slots.is_empty() {
            return Ok(());
        }
        let mut item = self.load_shared_card(id, Header::Item)?;
        let mut overflow = 0_u32;
        let members = self.register_members();
        if scope == 1 {
            let mut remaining = quantity;
            let mut free: usize = slots
                .iter()
                .map(|slot| {
                    let member = &members[usize::from(*slot)];
                    member.pocket_capacity() - member.items.len()
                })
                .sum();
            while remaining > 0 && free > 0 {
                let slot = random_slot(&slots).expect("random item grant has eligible members");
                let member = &mut members[usize::from(slot)];
                if member.items.len() < member.pocket_capacity() {
                    member.items.push(EquippedItem::Next(item.clone()));
                    free -= 1;
                } else {
                    overflow += 1;
                }
                remaining -= 1;
            }
            overflow += remaining;
        } else {
            for slot in slots {
                let member = &mut members[usize::from(slot)];
                let equipped = quantity.min((member.pocket_capacity() - member.items.len()) as u32);
                member.items.extend(std::iter::repeat_n(
                    EquippedItem::Next(item.clone()),
                    equipped as usize,
                ));
                overflow = overflow
                    .checked_add(quantity - equipped)
                    .ok_or("NEXT item quantity overflow")?;
            }
        }
        if overflow > 0 {
            item.quantity = overflow;
            self.store_shared_card(item, Header::Item)?;
        }
        Ok(())
    }

    fn wsn_item_branch(&mut self, branch: WsnItemBranch) -> Result<bool, String> {
        use WsnItemScope::{
            Backpack, Companions, Enemy, Field, FieldCasts, Party, PartyAndBackpack, Random,
        };
        let WsnItemBranch {
            id,
            quantity,
            scope,
            invert,
        } = branch;
        let Some((name, description)) = self.item_identity(id)? else {
            return Ok(false);
        };
        if scope == WsnItemScope::Selected {
            let Some(target) = self.classic_selected_member() else {
                return Ok(false);
            };
            let count = self.count_wsn_items(Some(target), &name, &description)?;
            return Ok((count >= quantity) != invert);
        }
        // None represents the backpack. Field tests each holder separately.
        let mut holders: Vec<_> = match scope {
            Party | Random | PartyAndBackpack | Field | FieldCasts => self
                .classic_card_candidates()
                .into_iter()
                .map(Selected::Party)
                .map(Some)
                .collect(),
            _ => Vec::new(),
        };
        if matches!(scope, Backpack | PartyAndBackpack | Field) {
            holders.push(None);
        }
        if matches!(scope, Enemy | Field | FieldCasts) {
            holders.extend(
                self.visible_card_search_enemies()?
                    .into_iter()
                    .map(Selected::Enemy)
                    .filter(|&enemy| !self.fighter_reversed(enemy))
                    .map(Some),
            );
        }
        if scope == Companions {
            holders.extend(
                self.classic_companions
                    .0
                    .iter()
                    .map(|cast| Selected::Companion(cast.id))
                    .filter(|&cast| !self.fighter_vanished(cast) && !self.fighter_reversed(cast))
                    .map(Some),
            );
        }

        let mut total = 0_u32;
        let mut first_member = None;
        for holder in holders {
            let count = self.count_wsn_items(holder, &name, &description)?;
            let found = (count >= quantity) != invert;
            match scope {
                Party if !found => {
                    self.selected = holder;
                    return Ok(false);
                }
                Party => {}
                PartyAndBackpack => {
                    total = total.saturating_add(count);
                    if first_member.is_none() && found {
                        first_member = holder;
                    }
                }
                _ if found => {
                    self.selected = holder.or(self.selected);
                    return Ok(true);
                }
                _ => {}
            }
        }
        match scope {
            Party => {
                self.selected = event::classic_random_member(
                    &self.status,
                    self.inn_state.party.members.as_deref(),
                )
                .map(Selected::Party)
                .or(self.selected);
                Ok(true)
            }
            PartyAndBackpack => {
                self.selected = first_member.or(self.selected);
                Ok((total >= quantity) != invert)
            }
            _ => Ok(false),
        }
    }

    fn count_wsn_items(
        &mut self,
        holder: Option<Selected>,
        name: &str,
        description: &str,
    ) -> Result<u32, String> {
        match holder {
            None => self
                .inn_state
                .party
                .backpack
                .iter()
                .try_fold(0_u32, |count, card| {
                    Ok(count.saturating_add(matching_item_quantity(card, name, description)?))
                }),
            Some(Selected::Party(slot)) => self
                .inn_state
                .party
                .members
                .as_ref()
                .and_then(|members| members.get(usize::from(slot)))
                .into_iter()
                .flat_map(|member| &member.items)
                .try_fold(0, |count, card| {
                    Ok(count + u32::from(equipped_item_matches(card, name, description)?))
                }),
            Some(cast) => Ok(self
                .cast_state(cast)?
                .item_cards
                .iter()
                .filter(|card| card.matches_identity(name, description))
                .count() as u32),
        }
    }

    fn has_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported item branch scope {scope}"));
        }
        let Some((name, description)) = self.item_identity(id)? else {
            return Ok(false);
        };
        let selected = if scope == 0 {
            let target = if self.classic {
                self.classic_selected_member()
            } else {
                self.card_search_selection()
            };
            match target {
                Some(Selected::Party(slot)) => Some(slot),
                Some(cast) if self.classic || matches!(cast, Selected::Enemy(_)) => {
                    return Ok(self
                        .cast_state(cast)?
                        .item_cards
                        .iter()
                        .filter(|card| card.matches_identity(&name, &description))
                        .take(quantity as usize)
                        .count()
                        == quantity as usize);
                }
                _ => return Ok(false),
            }
        } else {
            None
        };
        let mut remaining = quantity;
        if matches!(scope, 0..=2 | 4 | 5) {
            let mut first_holder = None;
            let candidates = if self.classic {
                selected.map_or_else(
                    || {
                        event::classic_member_candidates(
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                            true,
                        )
                    },
                    |slot| vec![slot],
                )
            } else {
                self.member_candidates(true)
            };
            for slot in candidates {
                if selected.is_some_and(|selected| selected != slot) {
                    continue;
                }
                let mut count = 0;
                if let Some(members) = &self.inn_state.party.members {
                    for item in &members[usize::from(slot)].items {
                        if equipped_item_matches(item, &name, &description)? {
                            count += 1;
                        }
                    }
                }
                match scope {
                    0 => return Ok(count >= quantity),
                    2 if count < quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(false);
                    }
                    1 | 5 if count >= quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(true);
                    }
                    4 => {
                        if count >= quantity && first_holder.is_none() {
                            first_holder = Some(Selected::Party(slot));
                        }
                        remaining = remaining.saturating_sub(count);
                    }
                    _ => {}
                }
            }
            if scope == 2 {
                self.selected = if self.classic {
                    event::classic_random_member(
                        &self.status,
                        self.inn_state.party.members.as_deref(),
                    )
                    .map(Selected::Party)
                    .or(self.selected)
                } else {
                    self.random_party_member(None)
                };
                return Ok(true);
            }
            if let Some(holder) = first_holder {
                self.selected = Some(holder);
            }
        }
        if scope == 1 {
            return Ok(false);
        }
        if !matches!(scope, 3..=7) {
            return Err(format!("unsupported NEXT item branch scope {scope}"));
        }
        for card in &self.inn_state.party.backpack {
            if remaining == 0 {
                break;
            }
            remaining =
                remaining.saturating_sub(matching_item_quantity(card, &name, &description)?);
        }
        if scope == 5 && remaining != 0 {
            for index in self.visible_card_search_enemies()? {
                if self.classic && self.fighter_reversed(Selected::Enemy(index)) {
                    continue;
                }
                if self
                    .enemy_state(index)?
                    .item_cards
                    .iter()
                    .filter(|card| card.matches_identity(&name, &description))
                    .take(quantity as usize)
                    .count()
                    == quantity as usize
                {
                    self.selected = Some(Selected::Enemy(index));
                    return Ok(true);
                }
            }
        }
        Ok(remaining == 0)
    }

    fn give_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if let Some(path) = &self.wsn_path {
            if quantity != 0 {
                if let Some(card) = wsn_content::load_granted_beast(path, id)? {
                    if let Some(target) = self.card_search_selection() {
                        self.grant_beasts_to(target, &card, quantity)?;
                    }
                }
            }
            return Ok(());
        }
        if self.classic {
            return self.give_classic_beast(id, quantity, scope);
        }
        if scope > 7 {
            return Err(format!("unsupported NEXT beast grant scope {scope}"));
        }
        if quantity == 0 {
            return Ok(());
        }
        if scope >= 3 {
            return self.give_shared_card(id, quantity, Header::Beast);
        }
        let wid = find_wid(&self.directory, id, Header::Beast)?;
        let (_, card) = read_beast_record(&mut wid.bytes.as_slice(), 0)
            .map_err(|error| at(&wid.path, error))?;
        let mut overflow = 0_u32;
        if scope == 1 {
            let mut slots = self.member_candidates(false);
            if slots.is_empty() {
                slots = self.member_candidates(true);
            }
            let mut remaining = quantity;
            while remaining != 0 {
                let Some(slot) = random_slot(&slots) else {
                    break;
                };
                overflow += self.grant_beasts_to(Selected::Party(slot), &card, 1)?;
                remaining -= 1;
                if slots.iter().all(|&slot| {
                    beast_pocket_free(
                        self.party_beasts.get(&slot).map_or(&[], Vec::as_slice),
                        &self.status[usize::from(slot)],
                        false,
                    ) == 0
                }) {
                    overflow += remaining;
                    break;
                }
            }
        } else {
            let targets: Vec<_> = if scope == 0 {
                self.card_search_selection().into_iter().collect()
            } else {
                self.member_candidates(true)
                    .into_iter()
                    .map(Selected::Party)
                    .collect()
            };
            for target in targets {
                overflow = overflow
                    .checked_add(self.grant_beasts_to(target, &card, quantity)?)
                    .ok_or("NEXT beast quantity overflow")?;
            }
        }
        if overflow > 0 {
            self.give_shared_card(id, overflow, Header::Beast)?;
        }
        Ok(())
    }

    fn give_classic_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > 5 {
            return Err(format!("unsupported classic beast grant scope {scope}"));
        }
        if quantity == 0 {
            return Ok(());
        }
        let Some((name, bytes)) = crate::cards::find_classic_card(&self.directory, id as i32, 6)?
        else {
            return Ok(());
        };
        read_classic_beast(&bytes)?;
        let card = classic_binary::classic_granted_beast(&bytes)?;
        // For Classic acquisition, scopes 4 and 5 also give to the shared backpack.
        let mut overflow = if scope >= 3 { quantity } else { 0 };
        let mut grant = |state: &mut Self, target, count| -> Result<(), String> {
            overflow = overflow
                .checked_add(state.grant_beasts_to(target, &card, count)?)
                .ok_or("classic beast quantity overflow")?;
            Ok(())
        };
        match scope {
            0 => {
                if let Some(target) = self.classic_selected_member() {
                    grant(self, target, quantity)?;
                }
            }
            1 => {
                let mut slots = event::classic_member_candidates(
                    &self.status,
                    self.inn_state.party.members.as_deref(),
                    false,
                );
                if slots.is_empty() {
                    slots = self.classic_card_candidates();
                }
                let mut remaining = quantity;
                while remaining > 0 {
                    let Some(slot) = random_slot(&slots) else {
                        break;
                    };
                    grant(self, Selected::Party(slot), 1)?;
                    remaining -= 1;
                    if slots.iter().all(|slot| {
                        let beasts: &[_] = self.party_beasts.get(slot).map_or(&[], Vec::as_slice);
                        classic_beast_grant_free(beasts, self.status[usize::from(*slot)].level) == 0
                    }) {
                        overflow = overflow
                            .checked_add(remaining)
                            .ok_or("classic beast quantity overflow")?;
                        break;
                    }
                }
            }
            2 => {
                for slot in self.classic_card_candidates() {
                    grant(self, Selected::Party(slot), quantity)?;
                }
            }
            _ => {}
        }
        if overflow == 0 {
            return Ok(());
        }
        let origin = self
            .directory
            .canonicalize()
            .map_err(|error| at(&self.directory, error))?;
        let backpack = &mut self.inn_state.party.backpack;
        if let Some(stack) = backpack.iter_mut().find_map(|entry| match entry {
            BackpackCard::ClassicBeast(stack)
                if stack.id == id as i32
                    && stack.origin == origin
                    && stack.classic_wid.as_ref() == bytes =>
            {
                Some(stack)
            }
            _ => None,
        }) {
            stack.quantity = stack
                .quantity
                .checked_add(overflow)
                .ok_or("classic beast quantity overflow")?;
        } else {
            backpack.push(BackpackCard::ClassicBeast(BackpackItem {
                id: id as i32,
                name,
                quantity: overflow,
                origin,
                classic_wid: bytes.into(),
                wsn: None,
                remaining_uses: None,
            }));
        }
        Ok(())
    }

    fn classic_card_candidates(&self) -> Vec<u8> {
        event::classic_member_candidates(
            &self.status,
            self.inn_state.party.members.as_deref(),
            true,
        )
    }

    fn grant_beasts_to(
        &mut self,
        target: Selected,
        card: &CombatCard,
        quantity: u32,
    ) -> Result<u32, String> {
        let use_classic_capacity = self.classic || self.wsn_path.is_some();
        let (beasts, status) = match target {
            Selected::Party(slot) => (
                self.party_beasts.entry(slot).or_default(),
                &self.status[usize::from(slot)],
            ),
            _ => {
                let cast = self.cast_state(target)?;
                (&mut cast.beasts, &cast.status)
            }
        };
        let free = if use_classic_capacity {
            classic_beast_grant_free(beasts, status.level)
        } else {
            beast_pocket_free(beasts, status, false)
        };
        let count = quantity.min(free as u32);
        beasts.extend((0..count).map(|_| card.new_instance()));
        Ok(quantity - count)
    }

    fn has_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported beast branch scope {scope}"));
        }
        let Some((name, description)) = self.beast_identity(id)? else {
            return Ok(false);
        };
        let count = |beasts: &[CombatCard]| {
            beasts
                .iter()
                .filter(|card| {
                    !card.exhausted_beast() && card.matches_identity(&name, &description)
                })
                .take(quantity as usize)
                .count() as u32
        };
        if scope == 0 {
            let target = if self.classic {
                self.classic_selected_member()
            } else {
                self.card_search_selection()
            };
            return Ok(match target {
                Some(Selected::Party(slot)) => {
                    count(self.party_beasts.get(&slot).map_or(&[], Vec::as_slice)) == quantity
                }
                Some(target) => count(&self.cast_state(target)?.beasts) == quantity,
                None => false,
            });
        }
        let mut remaining = quantity;
        let mut holder = None;
        if matches!(scope, 1 | 2 | 4 | 5) {
            let slots = if self.classic {
                self.classic_card_candidates()
            } else {
                self.member_candidates(true)
            };
            for slot in slots {
                let found = count(self.party_beasts.get(&slot).map_or(&[], Vec::as_slice));
                match scope {
                    2 if found < quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(false);
                    }
                    1 | 5 if found == quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(true);
                    }
                    4 => {
                        remaining = remaining.saturating_sub(found);
                        if found == quantity && holder.is_none() {
                            holder = Some(Selected::Party(slot));
                        }
                    }
                    _ => {}
                }
            }
            if scope == 2 {
                self.selected = if self.classic {
                    event::classic_random_member(
                        &self.status,
                        self.inn_state.party.members.as_deref(),
                    )
                    .map(Selected::Party)
                    .or(self.selected)
                } else {
                    self.random_party_member(None)
                };
                return Ok(true);
            }
            if scope == 1 {
                return Ok(false);
            }
        }
        for card in &self.inn_state.party.backpack {
            if remaining == 0 {
                break;
            }
            remaining =
                remaining.saturating_sub(matching_beast_quantity(card, &name, &description)?);
        }
        if scope == 5 && remaining > 0 {
            for index in self.visible_card_search_enemies()? {
                if self.classic && self.fighter_reversed(Selected::Enemy(index)) {
                    continue;
                }
                if count(&self.enemy_state(index)?.beasts) == quantity {
                    self.selected = Some(Selected::Enemy(index));
                    return Ok(true);
                }
            }
        }
        if remaining == 0 {
            if let Some(holder) = holder {
                self.selected = Some(holder);
            }
        }
        Ok(remaining == 0)
    }

    fn remove_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported beast removal scope {scope}"));
        }
        let Some((name, description)) = self.beast_identity(id)? else {
            return Ok(());
        };
        let mut remaining = (quantity != 0).then_some(quantity);
        let remove = |beasts: &mut [CombatCard], remaining: &mut Option<u32>| {
            for card in beasts {
                if *remaining == Some(0) {
                    break;
                }
                if !card.exhausted_beast() && card.matches_identity(&name, &description) {
                    // Queued beast actions refer to pocket indices until the round ends.
                    card.attached = false;
                    card.uses = Some(0);
                    card.saved_attachment = None;
                    *remaining = remaining.map(|count| count - 1);
                }
            }
        };
        let target = match scope {
            0 if self.classic => self.classic_selected_member(),
            0 => self.card_search_selection(),
            1 if self.classic => {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            }
            1 => self.random_party_member(None),
            _ => None,
        };
        if matches!(scope, 2 | 4 | 5) {
            let slots = if self.classic && scope != 5 {
                self.classic_card_candidates()
            } else {
                self.member_candidates(true)
            };
            for slot in slots {
                if let Some(beasts) = self.party_beasts.get_mut(&slot) {
                    remove(beasts, &mut remaining);
                }
            }
        } else if let Some(Selected::Party(slot)) = target {
            if let Some(beasts) = self.party_beasts.get_mut(&slot) {
                remove(beasts, &mut remaining);
            }
        }
        if scope >= 3 && remaining != Some(0) {
            remaining =
                self.remove_from_shared_bag(&name, &description, remaining, Header::Beast)?;
        }
        let casts = match (scope, target) {
            (5, _) if remaining != Some(0) => self
                .visible_card_search_enemies()?
                .into_iter()
                .map(Selected::Enemy)
                .collect(),
            (0, Some(target @ (Selected::Enemy(_) | Selected::Companion(_)))) => vec![target],
            _ => Vec::new(),
        };
        for target in casts {
            remove(&mut self.cast_state(target)?.beasts, &mut remaining);
            if remaining == Some(0) {
                break;
            }
        }
        if self.battle.is_none() {
            self.party_beasts.retain(|_, beasts| {
                beasts.retain(|card| !card.exhausted_beast());
                !beasts.is_empty()
            });
        }
        Ok(())
    }

    fn beast_identity(&self, id: u32) -> Result<Option<(String, String)>, String> {
        if let Some(path) = &self.wsn_path {
            return wsn_content::card_identity(path, "BeastCard", id);
        }
        if !self.classic {
            return self.shared_card_identity(id, Header::Beast).map(Some);
        }
        crate::cards::find_classic_card(&self.directory, id as i32, 6)?
            .map(|(name, bytes)| Ok((name, read_classic_beast(&bytes)?.description)))
            .transpose()
    }

    fn shared_card_identity(&self, id: u32, header: Header) -> Result<(String, String), String> {
        let wid = find_wid(&self.directory, id, header)?;
        let input = &mut wid.bytes.as_slice();
        let (name, _, description) = match header {
            Header::Item => read_item_header(input),
            Header::Beast => read_beast_header(input),
            _ => unreachable!("only NEXT items and beasts are checked in the shared bag"),
        }
        .map_err(|error| at(&wid.path, error))?;
        Ok((name, description))
    }

    fn item_identity(&self, id: u32) -> Result<Option<(String, String)>, String> {
        if let Some(path) = &self.wsn_path {
            wsn_content::card_identity(path, "ItemCard", id)
        } else if self.classic {
            crate::cards::find_item_optional(&self.directory, id as i32)?
                .map(|(name, bytes)| Ok((name, crate::cards::classic_item_description(&bytes)?)))
                .transpose()
        } else {
            self.shared_card_identity(id, Header::Item).map(Some)
        }
    }

    fn remove_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported item removal scope {scope}"));
        }
        let Some((name, description)) = self.item_identity(id)? else {
            return Ok(());
        };
        let target = match scope {
            0 if self.classic => self.classic_selected_member(),
            0 => self.card_search_selection(),
            1 if self.classic => {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            }
            1 => self.random_party_member(None),
            _ => None,
        };
        let mut remaining = (quantity != 0).then_some(quantity);
        if matches!(scope, 2 | 4 | 5) || matches!(target, Some(Selected::Party(_))) {
            for (slot, member) in self
                .inn_state
                .party
                .members
                .iter_mut()
                .flatten()
                .enumerate()
            {
                if target.is_some_and(|target| target != Selected::Party(slot as u8)) {
                    continue;
                }
                if self.classic
                    && (self.status.get(slot).is_none_or(|member| member.vanished)
                        || (target.is_none() && scope != 5 && member.coupons.contains_key("：Ｒ")))
                {
                    continue;
                }
                let mut index = 0;
                while index < member.items.len() && remaining != Some(0) {
                    if equipped_item_matches(&member.items[index], &name, &description)? {
                        member.items.remove(index);
                        if let Some(activation) = &mut self.card_activation {
                            activation.item_removed(slot, index);
                        }
                        if let Some(deck) = self.battle_decks.get_mut(slot) {
                            self.battle_round.remove_item(deck, slot, index);
                        }
                        remaining = remaining.map(|count| count - 1);
                    } else {
                        index += 1;
                    }
                }
            }
        }
        if scope >= 3 && remaining != Some(0) {
            remaining =
                self.remove_from_shared_bag(&name, &description, remaining, Header::Item)?;
        }
        if remaining != Some(0) {
            let casts: Vec<_> = match (scope, target) {
                (5, _) => self
                    .visible_card_search_enemies()?
                    .into_iter()
                    .map(Selected::Enemy)
                    .collect(),
                (0, Some(target @ Selected::Enemy(_))) => vec![target],
                (0, Some(target @ Selected::Companion(_))) if self.classic => vec![target],
                _ => Vec::new(),
            };
            for target in casts {
                let matches: Vec<_> = self
                    .cast_state(target)?
                    .item_cards
                    .iter()
                    .enumerate()
                    .filter(|(_, card)| card.matches_identity(&name, &description))
                    .map(|(slot, _)| slot)
                    .take(remaining.unwrap_or(u32::MAX) as usize)
                    .collect();
                remaining = remaining.map(|count| count - matches.len() as u32);
                let cast = match target {
                    Selected::Enemy(index) => self
                        .enemy_states
                        .get_mut(&index)
                        .expect("enemy state was loaded"),
                    Selected::Companion(id) => self.classic_companions.state_mut(id)?,
                    Selected::Party(_) => unreachable!("adventurers have separate storage"),
                };
                for slot in matches.into_iter().rev() {
                    self.battle_round.remove_cast_item(cast, target, slot);
                }
                if remaining == Some(0) {
                    break;
                }
            }
        }
        Ok(())
    }

    fn remove_from_shared_bag(
        &mut self,
        name: &str,
        description: &str,
        mut remaining: Option<u32>,
        header: Header,
    ) -> Result<Option<u32>, String> {
        let backpack = &mut self.inn_state.party.backpack;
        // Validate the affected stacks before changing the backpack.
        let mut updates = Vec::new();
        for (index, card) in backpack.iter().enumerate() {
            if remaining == Some(0) {
                break;
            }
            let count = match header {
                Header::Item => matching_item_quantity(card, name, description)?,
                Header::Beast => matching_beast_quantity(card, name, description)?,
                _ => unreachable!("only NEXT items and beasts are removed from the shared bag"),
            };
            if count == 0 {
                continue;
            }
            let removed = count.min(remaining.unwrap_or(count));
            updates.push((index, count - removed));
            remaining = remaining.map(|remaining| remaining - removed);
        }
        let mut updates = updates.into_iter().peekable();
        let mut index = 0;
        backpack.retain_mut(|card| {
            let update = updates.next_if(|(slot, _)| *slot == index);
            index += 1;
            let Some((_, count)) = update else {
                return true;
            };
            match card {
                BackpackCard::ClassicItem(item) | BackpackCard::ClassicBeast(item) => {
                    item.quantity = count
                }
                BackpackCard::NextItem(stack) | BackpackCard::NextBeast(stack) => {
                    stack.quantity = count;
                }
                BackpackCard::NextSkill(_) => {
                    unreachable!("only item and beast stacks are updated")
                }
            }
            count != 0
        });
        Ok(remaining)
    }

    fn has_keycode(
        &mut self,
        scope: u8,
        category: KeycodeCategory,
        keycode: &str,
    ) -> Result<bool, String> {
        if scope > if self.classic { 3 } else { 5 } {
            return Err(format!("unsupported keycode scope {scope}"));
        }
        if keycode.is_empty() {
            return Ok(false);
        }
        let search_items = matches!(category, KeycodeCategory::All | KeycodeCategory::Item);
        let search_beasts = matches!(category, KeycodeCategory::All | KeycodeCategory::Beast);
        let search_skills = matches!(category, KeycodeCategory::All | KeycodeCategory::Skill);
        let matches_skill = |skill: &SkillDefinition| {
            skill.name == keycode || skill.keycodes.iter().any(|code| code == keycode)
        };
        let selected = if scope == 0 {
            let selection = if self.classic {
                self.classic_selected_member()
            } else {
                self.card_search_selection()
            };
            match selection {
                Some(Selected::Party(slot)) => Some(slot),
                Some(target) if self.classic || matches!(target, Selected::Enemy(_)) => {
                    let cast = self.cast_state(target)?;
                    return Ok((search_items
                        && cast.item_cards.iter().any(|card| card.has_keycode(keycode)))
                        || (search_skills
                            && cast
                                .skill_cards
                                .iter()
                                .any(|card| card.has_keycode(keycode)))
                        || (search_beasts
                            && cast.beasts.iter().any(|card| {
                                !card.exhausted_beast() && card.has_keycode(keycode)
                            })));
                }
                _ => return Ok(false),
            }
        } else {
            None
        };
        let candidates = if self.classic {
            event::classic_member_candidates(
                &self.status,
                self.inn_state.party.members.as_deref(),
                true,
            )
        } else {
            self.member_candidates(true)
        };
        if matches!(scope, 0 | 1 | 3) {
            let slots = if let Some(slot) = selected.as_ref().filter(|_| self.classic) {
                std::slice::from_ref(slot)
            } else {
                &candidates
            };
            for &slot in slots {
                if selected.is_some_and(|selected| selected != slot) {
                    continue;
                }
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_ref()
                    .and_then(|members| members.get(usize::from(slot)));
                let mut found =
                    search_skills && self.party_skill_count(slot, 1, &matches_skill)? != 0;
                if search_items && !found {
                    for item in member.into_iter().flat_map(|member| &member.items) {
                        if equipped_item_has_keycode(item, keycode)? {
                            found = true;
                            break;
                        }
                    }
                }
                found |= search_beasts
                    && self.party_beasts.get(&slot).is_some_and(|beasts| {
                        beasts
                            .iter()
                            .any(|card| !card.exhausted_beast() && card.has_keycode(keycode))
                    });
                if found {
                    self.selected = Some(Selected::Party(slot));
                    return Ok(true);
                }
            }
        }
        if scope < 2 {
            return Ok(false);
        }
        // The personal backpack shares the party inventory in Reiwa.
        for card in &self.inn_state.party.backpack {
            let found = match card {
                BackpackCard::ClassicItem(item) if search_items => {
                    stored_item_has_keycode(item, keycode)?
                }
                BackpackCard::NextItem(item) if search_items => {
                    next_item_has_keycode(item, keycode)?
                }
                BackpackCard::ClassicBeast(beast) if search_beasts => {
                    if beast.wsn.is_some() {
                        wsn_content::read_owned_beast(beast, 1)?.has_keycode(keycode)
                    } else {
                        read_classic_beast(&beast.classic_wid)?.has_keycode(keycode)
                    }
                }
                BackpackCard::NextBeast(beast) if search_beasts => {
                    let (name, _, keycodes) = read_beast_with_keycodes(&beast.next_wid)?;
                    name == keycode || keycodes.iter().any(|code| code == keycode)
                }
                BackpackCard::NextSkill(skill) if search_skills => {
                    matches_skill(&read_owned_skill(skill)?)
                }
                _ => false,
            };
            if found {
                return Ok(true);
            }
        }
        if search_skills && scope != 3 {
            // Learned skills can satisfy legacy backpack searches.
            for slot in candidates {
                if self.party_skill_count(slot, 1, &matches_skill)? != 0 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn teach_skill(
        &mut self,
        slot: u8,
        card: &BackpackSkill,
        level: i32,
        quantity: u32,
    ) -> Result<(), String> {
        let slot = usize::from(slot);
        let owner_level = self
            .status
            .get(slot)
            .filter(|status| !status.vanished)
            .ok_or("unknown party member")?
            .level;
        teach_skill(
            &mut self.register_members()[slot],
            owner_level,
            card,
            level,
            quantity,
        )
    }

    fn scenario_skill(&self, id: u32) -> Result<Option<(SkillDefinition, Vec<u8>)>, String> {
        if self.classic {
            return crate::cards::find_classic_card(&self.directory, id as i32, 5)?
                .map(|(_, bytes)| Ok((read_skill(&bytes)?, bytes)))
                .transpose();
        }
        find_wid_optional(&self.directory, id, Header::Skill)?
            .map(|wid| {
                Ok((
                    read_skill(&wid.bytes).map_err(|error| at(&wid.path, error))?,
                    wid.bytes,
                ))
            })
            .transpose()
    }

    fn give_skill(
        &mut self,
        id: u32,
        quantity: u32,
        scope: u8,
    ) -> Result<Option<SkillLearning>, String> {
        if self.wsn_path.is_some() {
            self.give_wsn_skill(id, quantity)?;
            return Ok(None);
        }
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill grant scope {scope}"));
        }
        if quantity == 0 {
            return Ok(None);
        }
        let Some((skill, bytes)) = self.scenario_skill(id)? else {
            return if self.classic {
                Ok(None)
            } else {
                Err(format!("no NEXT skill with ID {id}"))
            };
        };
        let origin = self
            .directory
            .canonicalize()
            .map_err(|error| at(&self.directory, error))?;
        let card = BackpackSkill {
            id,
            name: skill.name.clone(),
            origin,
            wid: bytes.into(),
            wsn: None,
            learned: true,
            remaining_uses: None,
            return_uses: None,
        };
        // Classic's combined and field scopes are backpack grants, so they use the learning prompt.
        let mut unassigned = if scope >= 3 { quantity } else { 0 };
        match scope {
            0 => {
                let target = if self.classic {
                    self.classic_selected_member()
                } else {
                    self.card_search_selection()
                };
                match target {
                    Some(Selected::Party(slot)) => {
                        self.teach_skill(slot, &card, skill.level, quantity)?
                    }
                    Some(target) => {
                        unassigned = self.grant_cast_skills(target, &card, &skill, quantity)?;
                    }
                    None => {}
                }
            }
            1 => {
                for _ in 0..quantity {
                    let slot = if self.classic {
                        event::classic_random_member(
                            &self.status,
                            self.inn_state.party.members.as_deref(),
                        )
                    } else {
                        match self.random_party_member(None) {
                            Some(Selected::Party(slot)) => Some(slot),
                            _ => None,
                        }
                    };
                    let Some(slot) = slot else { break };
                    self.teach_skill(slot, &card, skill.level, 1)?;
                }
            }
            2 => {
                let slots = if self.classic {
                    self.classic_card_candidates()
                } else {
                    self.member_candidates(true)
                };
                for slot in slots {
                    self.teach_skill(slot, &card, skill.level, quantity)?;
                }
            }
            _ => {}
        }
        Ok(
            (unassigned > 0 && !self.member_candidates(true).is_empty()).then_some(SkillLearning {
                card,
                level: skill.level,
                description: skill.description,
                remaining: unassigned,
            }),
        )
    }

    fn give_wsn_skill(&mut self, id: u32, quantity: u32) -> Result<(), String> {
        if quantity == 0 {
            return Ok(());
        }
        let Some(target) = self
            .card_search_selection()
            .or_else(|| self.classic_selected_member())
        else {
            return Ok(());
        };
        let path = self.wsn_path.clone().ok_or("no WSN scenario path")?;
        let Selected::Party(slot) = target else {
            let level = self.cast_state(target)?.status.level;
            if let Some(card) = wsn_content::load_combat_card(&path, "SkillCard", id, level)? {
                let cast = self.cast_state(target)?;
                let free =
                    event::item_pocket_capacity(level).saturating_sub(cast.skill_cards.len());
                cast.skill_cards
                    .extend((0..free.min(quantity as usize)).map(|_| card.new_instance()));
            }
            return Ok(());
        };
        let Some(stored) = wsn_content::load_owned_card(&path, "SkillCard", id as i32)? else {
            return Ok(());
        };
        let mut skill = BackpackSkill {
            id,
            name: stored.name,
            origin: stored.origin,
            wid: Default::default(),
            wsn: stored.wsn,
            learned: false,
            remaining_uses: None,
            return_uses: None,
        };
        let definition = read_owned_skill(&skill)?;
        let member = &mut self.register_members()[usize::from(slot)];
        let free = member
            .pocket_capacity()
            .saturating_sub(member.equipped_card_count());
        let count = quantity.min(free as u32);
        let overflow = quantity - count;
        skill.remaining_uses = Some(skill_use_limit(member.level, definition.level));
        member
            .skills
            .extend(std::iter::repeat_n(skill.clone(), count as usize));
        skill.remaining_uses = None;
        if overflow > crate::wsn::EVENT_ACTION_LIMIT as u32 {
            return Err("WSN skill grant exceeds supported quantity".into());
        }
        self.inn_state.party.backpack.extend(std::iter::repeat_n(
            BackpackCard::NextSkill(skill),
            overflow as usize,
        ));
        Ok(())
    }

    fn grant_cast_skills(
        &mut self,
        target: Selected,
        card: &BackpackSkill,
        skill: &SkillDefinition,
        quantity: u32,
    ) -> Result<u32, String> {
        let cast = self.cast_state(target)?;
        let free =
            event::item_pocket_capacity(cast.status.level).saturating_sub(cast.skill_cards.len());
        let count = quantity.min(free as u32);
        if count != 0 {
            let combat_card = skill.cast_card(card.wid.clone(), cast.status.level);
            cast.skill_cards
                .extend(std::iter::repeat_n(combat_card, count as usize));
        }
        Ok(quantity - count)
    }

    fn branch_skill(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
        let Some((skill, _)) = self.scenario_skill(id)? else {
            return if self.classic {
                Ok(false)
            } else {
                Err(format!("no NEXT skill with ID {id}"))
            };
        };
        self.has_skill(scope, quantity, &skill)
    }

    fn has_skill(
        &mut self,
        scope: u8,
        quantity: u32,
        target: &SkillDefinition,
    ) -> Result<bool, String> {
        let matches = |skill: &SkillDefinition| {
            skill.name == target.name && skill.description == target.description
        };
        let cast_has_skill = |cast: &CastState| {
            cast.skill_cards
                .iter()
                .filter(|card| card.matches_identity(&target.name, &target.description))
                .take(quantity as usize)
                .count()
                == quantity as usize
        };
        if scope == 0 {
            let target = if self.classic {
                self.classic_selected_member()
            } else {
                self.card_search_selection()
            };
            return match target {
                Some(Selected::Party(slot)) => {
                    Ok(self.party_skill_count(slot, quantity, &matches)? == quantity)
                }
                Some(cast) if self.classic || matches!(cast, Selected::Enemy(_)) => {
                    Ok(cast_has_skill(self.cast_state(cast)?))
                }
                _ => Ok(false),
            };
        }
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill branch scope {scope}"));
        }
        let mut remaining = quantity;
        let mut holder = None;
        if matches!(scope, 1 | 2 | 4 | 5) {
            let slots = if self.classic {
                self.classic_card_candidates()
            } else {
                self.member_candidates(true)
            };
            for slot in slots {
                let count = self.party_skill_count(slot, quantity, &matches)?;
                match scope {
                    2 if count < quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(false);
                    }
                    1 | 5 if count == quantity => {
                        self.selected = Some(Selected::Party(slot));
                        return Ok(true);
                    }
                    4 => {
                        remaining = remaining.saturating_sub(count);
                        if self.classic && count == quantity && holder.is_none() {
                            holder = Some(Selected::Party(slot));
                        }
                    }
                    _ => {}
                }
            }
            if scope == 2 {
                self.selected = if self.classic {
                    event::classic_random_member(
                        &self.status,
                        self.inn_state.party.members.as_deref(),
                    )
                    .map(Selected::Party)
                    .or(self.selected)
                } else {
                    self.random_party_member(None)
                };
                return Ok(true);
            }
            if scope == 1 {
                return Ok(false);
            }
            if let Some(holder) = holder {
                self.selected = Some(holder);
            }
        }
        let shared = self
            .inn_state
            .party
            .backpack
            .iter()
            .filter_map(|card| match card {
                BackpackCard::NextSkill(skill) => Some(skill),
                _ => None,
            });
        remaining -= Self::count_skill_matches(shared, remaining, &matches)?;
        if matches!(scope, 3 | 6 | 7) {
            // Skills now belong to their learner, including legacy backpack searches.
            let slots = if self.classic {
                self.classic_card_candidates()
            } else {
                self.member_candidates(true)
            };
            for slot in slots {
                remaining -= self.party_skill_count(slot, remaining, &matches)?;
            }
        } else if scope == 5 && remaining != 0 {
            for index in self.visible_card_search_enemies()? {
                if self.classic && self.fighter_reversed(Selected::Enemy(index)) {
                    continue;
                }
                if cast_has_skill(self.enemy_state(index)?) {
                    self.selected = Some(Selected::Enemy(index));
                    return Ok(true);
                }
            }
        }
        Ok(remaining == 0)
    }

    fn remove_skill(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill removal scope {scope}"));
        }
        let identity = match &self.wsn_path {
            Some(path) => wsn_content::card_identity(path, "SkillCard", id)?,
            None => self
                .scenario_skill(id)?
                .map(|(skill, _)| (skill.name, skill.description)),
        };
        let Some((name, description)) = identity else {
            return Ok(());
        };
        let matches = |card: &BackpackSkill| -> Result<bool, String> {
            let card = read_owned_skill(card)?;
            Ok(card.name == name && card.description == description)
        };
        let target = match scope {
            0 if self.classic => self.classic_selected_member(),
            0 => self.card_search_selection(),
            1 if self.classic => {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            }
            1 => self.random_party_member(None),
            _ => None,
        };
        let limit = if quantity == 0 {
            usize::MAX
        } else {
            quantity as usize
        };
        let mut remaining = limit;
        let remove_shared = |backpack: &mut Vec<BackpackCard>, remaining: &mut usize| {
            let mut positions = Vec::new();
            for (index, card) in backpack.iter().enumerate() {
                if positions.len() == *remaining {
                    break;
                }
                if let BackpackCard::NextSkill(card) = card {
                    if matches(card)? {
                        positions.push(index);
                    }
                }
            }
            *remaining -= positions.len();
            for index in positions.into_iter().rev() {
                backpack.remove(index);
            }
            Ok::<(), String>(())
        };
        let shared_first = matches!(scope, 3 | 6 | 7);
        if shared_first {
            remove_shared(&mut self.inn_state.party.backpack, &mut remaining)?;
        }
        let members = match target {
            Some(Selected::Party(slot)) => vec![slot],
            _ if scope >= 2 => self.member_candidates(true),
            _ => Vec::new(),
        };
        for slot in members {
            // NEXT applies the all-members skill loss count to each member.
            let per_member = scope == 2 && !self.classic;
            let member_limit = if per_member { limit } else { remaining };
            if member_limit == 0 {
                break;
            }
            if scope != 5
                && !(self.classic && scope == 0)
                && self.fighter_reversed(Selected::Party(slot))
            {
                continue;
            }
            let index = usize::from(slot);
            let Some(member) = self
                .inn_state
                .party
                .members
                .as_mut()
                .and_then(|members| members.get_mut(index))
            else {
                continue;
            };
            let mut positions = Vec::new();
            for (position, card) in member.skills.iter().enumerate() {
                if positions.len() == member_limit {
                    break;
                }
                if matches(card)? {
                    positions.push(position);
                }
            }
            if !per_member {
                remaining -= positions.len();
            }
            for position in positions.into_iter().rev() {
                member.skills.remove(position);
                if let Some(card) = &mut self.card_activation {
                    card.pocket_card_removed(index, position, false);
                }
                if let Some(deck) = self.battle_decks.get_mut(index) {
                    self.battle_round
                        .remove_party_pocket_card(deck, index, position, false);
                }
            }
        }
        if matches!(scope, 4 | 5) {
            remove_shared(&mut self.inn_state.party.backpack, &mut remaining)?;
        }
        if remaining == 0 {
            return Ok(());
        }
        let casts = match (scope, target) {
            (5, _) => self
                .visible_card_search_enemies()?
                .into_iter()
                .map(Selected::Enemy)
                .collect(),
            (0, Some(target @ (Selected::Enemy(_) | Selected::Companion(_)))) => vec![target],
            _ => Vec::new(),
        };
        for target in casts {
            // Load the cast before borrowing its pocket and the round independently.
            self.cast_state(target)?;
            let cast = match target {
                Selected::Enemy(index) => self.enemy_states.get_mut(&index).unwrap(),
                Selected::Companion(id) => self.classic_companions.state_mut(id)?,
                Selected::Party(_) => unreachable!(),
            };
            let positions: Vec<_> = cast
                .skill_cards
                .iter()
                .enumerate()
                .filter(|(_, card)| card.matches_identity(&name, &description))
                .map(|(index, _)| index)
                .take(remaining)
                .collect();
            remaining -= positions.len();
            for index in positions.into_iter().rev() {
                cast.skill_cards.remove(index);
                self.battle_round
                    .remove_cast_pocket_card(cast, target, index, false);
            }
            if remaining == 0 {
                break;
            }
        }
        Ok(())
    }

    fn party_skill_count(
        &self,
        slot: u8,
        quantity: u32,
        matches: &impl Fn(&SkillDefinition) -> bool,
    ) -> Result<u32, String> {
        let cards = self
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members.get(usize::from(slot)))
            .into_iter()
            .flat_map(|member| &member.skills);
        Self::count_skill_matches(cards, quantity, matches)
    }

    fn count_skill_matches<'a>(
        cards: impl Iterator<Item = &'a BackpackSkill>,
        quantity: u32,
        matches: &impl Fn(&SkillDefinition) -> bool,
    ) -> Result<u32, String> {
        let mut count = 0;
        for card in cards {
            if count == quantity {
                break;
            }
            if matches(&read_owned_skill(card)?) {
                count += 1;
            }
        }
        Ok(count)
    }

    fn branch_coupon(&mut self, name: &str, scope: u8, invert: bool) -> Result<bool, String> {
        self.branch_coupon_in_format(name, scope, invert, false)
    }

    fn branch_coupon_in_format(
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

    fn branch_status(&mut self, status: u8, scope: u8) -> Result<bool, String> {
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

    fn classic_selected_member(&mut self) -> Option<Selected> {
        self.selected = self
            .selected
            .filter(|&fighter| !self.fighter_vanished(fighter))
            .or_else(|| {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            });
        self.selected
    }

    fn selected_or_random(&mut self) -> Result<Option<u8>, String> {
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

    fn random_party_member(&self, except: Option<Selected>) -> Option<Selected> {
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

    fn select_random_cast(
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

    fn member_candidates(&self, all: bool) -> Vec<u8> {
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
            None => {
                Err("NEXT event requires random member selection with no selected member".into())
            }
        }
    }

    fn fighter_vanished(&self, fighter: Selected) -> bool {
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

    fn fighter_reversed(&self, fighter: Selected) -> bool {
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

    fn enemy_coupons(&mut self, index: usize) -> Result<&mut BTreeMap<String, i32>, String> {
        Ok(&mut self.enemy_state(index)?.coupons)
    }

    fn enemy_state(&mut self, index: usize) -> Result<&mut CastState, String> {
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

    fn cast_state(&mut self, fighter: Selected) -> Result<&mut CastState, String> {
        match fighter {
            Selected::Enemy(index) => self.enemy_state(index),
            Selected::Companion(id) => self.classic_companions.state_mut(id),
            Selected::Party(_) => unreachable!("adventurers have separate storage"),
        }
    }

    fn has_coupon(&self, slot: u8, name: &str) -> Result<bool, String> {
        if SLOT_COUPONS.contains(&name) {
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

    fn card_visible(&mut self, card: &MenuCard) -> Result<bool, String> {
        if card.flag.is_empty() {
            return Ok(true);
        }
        self.variables()?
            .flags
            .get(&card.flag)
            .map(|flag| flag.value)
            .ok_or_else(|| format!("undefined NEXT menu card flag {:?}", card.flag))
    }

    fn change_background(&mut self, cells: &[Rc<BackgroundCell>]) {
        if cells
            .first()
            .is_some_and(|cell| cell.flag.is_empty() && replaces_background(cell))
        {
            self.backgrounds.clear();
        }
        self.backgrounds.extend(cells.iter().cloned());
    }

    fn move_background(
        &mut self,
        area: &Area,
        name: &str,
        position: Option<&CoordinateTransform>,
        size: Option<&CoordinateTransform>,
    ) -> Result<(), String> {
        if name.is_empty() || (position.is_none() && size.is_none()) {
            return Ok(());
        }
        if self.backgrounds.iter().any(|cell| !cell.flag.is_empty()) {
            let _ = self.variables();
        }
        let mut visible_index = 0;
        let mut layers = Vec::new();
        for cell in &mut self.backgrounds {
            let visible = cell.is_visible(|name| {
                self.variables
                    .as_ref()
                    .and_then(|variables| variables.flags.get(name))
                    .is_some_and(|flag| flag.value)
            });
            let index = visible_index;
            visible_index += usize::from(visible);
            if cell.name != name {
                continue;
            }
            let Some(layer) = Rc::make_mut(cell).layer.as_mut() else {
                continue;
            };
            let from = visible.then(|| layer.bounds_view());
            let clamp_position =
                |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            if let Some(position) = position {
                let (x, y) = position.apply(i64::from(layer.x), i64::from(layer.y));
                layer.x = clamp_position(x);
                layer.y = clamp_position(y);
            }
            if let Some(size) = size {
                let (width, height) = size.apply(i64::from(layer.width), i64::from(layer.height));
                layer.width = width.clamp(0, i64::from(u32::MAX)) as u32;
                layer.height = height.clamp(0, i64::from(i32::MAX)) as i32;
            }
            if let Some(from) = from {
                let to = layer.bounds_view();
                if from != to {
                    layers.push(json!({ "index": index, "from": from, "to": to }));
                }
            }
        }
        if !layers.is_empty() {
            self.record_movement(area, json!({ "kind": "background", "layers": layers }))?;
        }
        Ok(())
    }

    fn replace_background(&mut self, name: &str, cells: &[Rc<BackgroundCell>]) {
        if !name.is_empty() {
            if let Some(index) = self.backgrounds.iter().position(|cell| cell.name == name) {
                self.backgrounds.retain(|cell| cell.name != name);
                self.backgrounds.splice(index..index, cells.iter().cloned());
            }
        }
    }

    fn write_background_view(&mut self, view: &mut Value) {
        if self.backgrounds.iter().any(|cell| !cell.flag.is_empty()) {
            let _ = self.variables();
        }
        let variables = BackgroundVariables {
            flags: self.variables.as_ref().map(|variables| &variables.flags),
            steps: self.classic_steps.as_ref().ok(),
            common: self.wsn_path.as_ref().map(|_| &self.wsn_variables),
        };
        write_background_view(
            view,
            &self.backgrounds,
            |name| {
                variables
                    .flags
                    .and_then(|flags| flags.get(name))
                    .is_some_and(|flag| flag.value)
            },
            &variables,
        );
    }

    fn redisplay_classic(&mut self) -> Result<(), String> {
        self.variables()?;
        let flags = &self.variables.as_ref().unwrap().flags;
        let slot = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let selected = match self.selected {
            Some(Selected::Party(slot)) => self.inn_state.party.member_name(slot),
            Some(Selected::Enemy(index)) => self
                .battle
                .as_ref()
                .and_then(|battle| battle.enemies.get(index))
                .map(|enemy| enemy.name.as_str()),
            Some(Selected::Companion(id)) => self
                .classic_companions
                .get(id)
                .map(|companion| companion.name.as_str()),
            None => None,
        };
        let card = self.card_activation.as_ref().and_then(CardActivation::name);
        let inn = &self.inn_state;
        let status = &self.status;
        redisplay_backgrounds(
            &mut self.backgrounds,
            &BackgroundVariables {
                flags: Some(flags),
                steps: self.classic_steps.as_ref().ok(),
                common: self.wsn_path.as_ref().map(|_| &self.wsn_variables),
            },
            |text| classic_background_names(text, inn, status, slot, selected, card),
        );
        Ok(())
    }

    fn apply_character_effect(
        &mut self,
        target: EffectTarget,
        motions: &[AttributedMotion],
        check: Option<EffectCheck>,
        attribute: EffectAttribute,
    ) -> Result<bool, String> {
        let selected_enemy = if let Some(Selected::Enemy(index)) = self.selected {
            let battle = self.battle.clone().ok_or("no NEXT battle")?;
            let visible = self.enemy_visible(index, &battle.enemies[index])?;
            if !visible {
                self.selected = None;
            }
            Some(visible.then_some(Selected::Enemy(index)))
        } else {
            None
        };
        let targets: Vec<_> = match target {
            EffectTarget::Selected => {
                if let Some(enemy) = selected_enemy {
                    enemy.into_iter().collect()
                } else if let Some(companion @ Selected::Companion(_)) = self.selected {
                    vec![companion]
                } else {
                    self.selected_or_random()?
                        .map(Selected::Party)
                        .into_iter()
                        .collect()
                }
            }
            EffectTarget::Random => self.random_party_member(None).into_iter().collect(),
            EffectTarget::Party => (0..self.party_size).map(Selected::Party).collect(),
            EffectTarget::CardTarget => self
                .card_activation
                .as_ref()
                .into_iter()
                .flat_map(CardActivation::targets)
                .collect(),
        };
        let mut play_sound = !matches!(target, EffectTarget::CardTarget);
        for fighter in targets {
            if self.fighter_vanished(fighter) || self.fighter_reversed(fighter) {
                continue;
            }
            if matches!(target, EffectTarget::CardTarget) {
                if let Selected::Enemy(index) = fighter {
                    let Some(battle) = self.battle.clone() else {
                        continue;
                    };
                    if !self.enemy_visible(index, &battle.enemies[index])? {
                        continue;
                    }
                }
                play_sound = true;
            }
            self.apply_target_effect(fighter, motions, check, attribute, 0, 6)?;
            if let Selected::Party(slot) = fighter {
                if self.status[usize::from(slot)].vanished {
                    self.recover_vanished_card_owner(slot, false)?;
                }
            }
        }
        Ok(play_sound)
    }

    fn play_effect_sound(&mut self, sound: &EffectSound) {
        match sound {
            EffectSound::Path(path) => self.play_sound(path),
            EffectSound::Embedded(data) => self.embedded_sounds.push(json!({
                "before_sound_index": self.sounds.len(), "sound_bytes": data,
            })),
        }
    }

    fn apply_target_effect(
        &mut self,
        target: Selected,
        motions: &[AttributedMotion],
        check: Option<EffectCheck>,
        attribute: EffectAttribute,
        caster_level: i32,
        aptitude: i32,
    ) -> Result<Option<AppliedEffect>, String> {
        let bonuses = self.defense_cards(target)?;
        let classic = self.classic;
        let compatibility = self.classic_compatibility;
        let reversed = self.fighter_reversed(target);
        let profile = self.fighter_profile(target);
        let (status, deck, party_member, enemy_skills, beasts) = match target {
            Selected::Party(slot) => {
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_mut()
                    .and_then(|members| members.get_mut(usize::from(slot)));
                (
                    &mut self.status[usize::from(slot)],
                    self.battle_decks.get_mut(usize::from(slot)),
                    member,
                    None,
                    self.party_beasts.entry(slot).or_default(),
                )
            }
            Selected::Enemy(_) | Selected::Companion(_) => {
                let cast = self.cast_state(target)?;
                (
                    &mut cast.status,
                    Some(&mut cast.deck),
                    None,
                    Some(&mut cast.skill_cards),
                    &mut cast.beasts,
                )
            }
        };
        if profile.blocks_effect(attribute, status) {
            return Ok((!check.is_some_and(|check| !check.resistance)).then(AppliedEffect::default));
        }
        let resisted = match checked_effect(check, profile, status, &bonuses) {
            EffectOutcome::Avoided => return Ok(None),
            EffectOutcome::Resisted => true,
            EffectOutcome::Applied => false,
        };
        let mut party_member = party_member;
        let mut enemy_skills = enemy_skills;
        let mut deck = deck;
        let mut changed = false;
        let mut absorbed: u32 = 0;
        let mut cancelled = false;
        let mut vanished = false;
        for motion in motions {
            if classic && !event_effect::can_apply_motion(&motion.motion, status) {
                continue;
            }
            let Some(motion) = motion.against(profile, resisted, caster_level, aptitude) else {
                continue;
            };
            let defense = profile.defense(status, &bonuses);
            match motion {
                CharacterMotion::DealCard(_) | CharacterMotion::DiscardHand => {
                    if let Some(deck) = &mut deck {
                        if !reversed && status.matches_life_status(LifeStatus::Active) {
                            deck.apply(motion);
                            changed = true;
                        }
                    }
                }
                CharacterMotion::CancelAction => {
                    if deck.is_some() && !reversed && status.matches_life_status(LifeStatus::Active)
                    {
                        cancelled = true;
                        changed = true;
                    }
                }
                CharacterMotion::Summon(cards) => {
                    let previous = beasts.len();
                    add_summons(beasts, cards, status, classic);
                    changed |= previous != beasts.len();
                }
                CharacterMotion::DismissSummons => {
                    changed |= dismiss_summons(beasts);
                }
                CharacterMotion::VanishTarget => {
                    vanished = true;
                    changed = true;
                    if matches!(target, Selected::Companion(_)) && compatibility.keep_companions {
                        continue;
                    }
                    let pending = matches!(target, Selected::Party(_))
                        && compatibility.cancel_before_redisposition;
                    status.vanish(pending);
                    break;
                }
                CharacterMotion::RestoreSkills | CharacterMotion::LoseSkills => {
                    let restore = matches!(motion, CharacterMotion::RestoreSkills);
                    if let Some(member) = &mut party_member {
                        update_skill_uses(status, member, restore)?;
                        changed = true;
                    }
                    if let Some(cards) = &mut enemy_skills {
                        for card in cards.iter_mut() {
                            let uses = if restore { card.limit } else { Some(0) };
                            changed |= card.uses != uses;
                            card.uses = uses;
                        }
                    }
                }
                motion => {
                    let (applied, drain) = motion.apply_status(status, defense, resisted);
                    changed |= applied;
                    absorbed = absorbed.saturating_add(drain);
                    if classic {
                        changed |= dismiss_unconscious_summons(beasts, status);
                    }
                }
            }
        }
        if cancelled {
            self.battle_round.cancel_action(target);
        }
        if vanished {
            self.vanish_fighter(target)?;
        }
        let passed = !resisted
            || motions.iter().any(|motion| {
                matches!(
                    motion.motion,
                    CharacterMotion::Damage(_)
                        | CharacterMotion::Absorb(_)
                        | CharacterMotion::FullDamage { .. }
                        | CharacterMotion::WsnLifeRoll { action: 1 | 2, .. }
                        | CharacterMotion::LevelRatio { action: 1 | 2, .. }
                )
            });
        Ok(Some(AppliedEffect {
            changed,
            absorbed,
            passed,
        }))
    }

    fn prepare_battle_hands(&mut self) -> Result<(), String> {
        let battle = self.battle.clone().ok_or("no NEXT battle")?;
        for (slot, (deck, status)) in self.battle_decks.iter_mut().zip(&self.status).enumerate() {
            let mut skills = Vec::new();
            let member = self
                .inn_state
                .party
                .members
                .as_ref()
                .map(|members| &members[slot]);
            if let Some(member) = member {
                for (index, skill) in member.skills.iter().enumerate() {
                    let card = BattleCard::Skill {
                        slot: index as u32,
                        name: skill.name.as_str().into(),
                    };
                    skills.extend(std::iter::repeat_n(
                        card,
                        usize::from(skill.remaining_uses.unwrap_or(0)),
                    ));
                }
            }
            deck.prepare(status.level, &equipped_battle_items(member), skills);
            if !status.matches_life_status(LifeStatus::Active) {
                deck.discard_hand = true;
            }
        }
        for (index, enemy) in battle.enemies.iter().enumerate() {
            if self.enemy_visible(index, enemy)? {
                // Other enemies are loaded when their first round starts.
                if let Some(state) = self.enemy_states.get_mut(&index) {
                    if state.status.matches_life_status(LifeStatus::Active) {
                        state
                            .deck
                            .prepare(state.status.level, &state.items, state.deck_skills());
                    }
                }
            }
        }
        Ok(())
    }

    fn visible_menu<'a>(&mut self, area: &'a Area) -> Result<Vec<(usize, &'a MenuCard)>, String> {
        let mut visible = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            if self.card_visible(card)? {
                visible.push((id, card));
            }
        }
        Ok(visible)
    }

    fn move_menu_cards(
        &mut self,
        area: &Area,
        group: &str,
        transform: &CoordinateTransform,
        flip: bool,
    ) -> Result<(), String> {
        let layout = self.menu_layout(area)?;
        let mut cards = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            if card.group != group {
                continue;
            }
            let position = layout.get(&id).copied().unwrap_or_else(|| {
                self.moved_menu_cards
                    .get(&id)
                    .copied()
                    .unwrap_or(card.position)
            });
            let x = i64::from(position.x);
            let y = i64::from(position.y);
            let (x, y) = match *transform {
                CoordinateTransform::Percentage(a, b) => (
                    (x * i64::from(a)).div_euclid(100),
                    (y * i64::from(b)).div_euclid(100),
                ),
                _ => transform.apply(x, y),
            };
            let clamp = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            let next = MenuPosition {
                x: clamp(x),
                y: clamp(y),
                scale: position.scale,
            };
            self.moved_menu_cards.insert(id, next);
            if layout.contains_key(&id) && (position.x, position.y) != (next.x, next.y) {
                cards.push(json!({
                    "id": id,
                    "from": { "x": position.x, "y": position.y },
                    "to": { "x": next.x, "y": next.y },
                }));
            }
        }
        if !cards.is_empty() {
            self.record_movement(
                area,
                json!({
                    "kind": "menu_cards",
                    "animation": if flip { "flip" } else { "slide" },
                    "cards": cards,
                }),
            )?;
        }
        Ok(())
    }

    fn record_movement(&mut self, area: &Area, movement: Value) -> Result<(), String> {
        if self.visual_playback.is_some() {
            self.record_visual_event(area, movement.clone())?;
        }
        self.movements.push(movement);
        Ok(())
    }

    fn record_visual_event(&mut self, area: &Area, mut event: Value) -> Result<(), String> {
        let mut scene = json!({});
        if self.battle.is_none() {
            scene["cards"] = json!(self.area_cards_view(area)?);
        }
        self.write_background_view(&mut scene);
        event["scene"] = scene;
        self.visual_playback.as_mut().unwrap().push(event);
        Ok(())
    }

    fn menu_layout(&mut self, area: &Area) -> Result<HashMap<usize, MenuPosition>, String> {
        let visible = self.visible_menu(area)?;
        let mut layout = HashMap::new();
        for (index, &(id, card)) in visible.iter().enumerate() {
            let position = self.moved_menu_cards.get(&id).copied().unwrap_or_else(|| {
                if area.auto_arrange {
                    MenuPosition::auto(index, visible.len())
                } else {
                    card.position
                }
            });
            layout.insert(id, position);
        }
        Ok(layout)
    }

    fn area_cards_view(&mut self, area: &Area) -> Result<Vec<Value>, String> {
        let layout = self.menu_layout(area)?;
        let mut cards = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            let Some(position) = layout.get(&id) else {
                continue;
            };
            let label = if card.expand_variables {
                self.variables()?.expand_text(&card.name, true)
            } else {
                card.name.clone()
            };
            cards.push(json!({
                "id": id, "label": label, "description": card.description,
                "image_path": card.image_path,
                "x": position.x, "y": position.y, "scale": position.scale,
            }));
        }
        Ok(cards)
    }

    fn area_view(&mut self, area: &Area) -> Result<Value, String> {
        Ok(json!({
            "phase": "area", "finished": false, "cards": self.area_cards_view(area)?,
            "bgm": self.bgm, "sounds": self.sounds,
        }))
    }

    fn battle_view(&mut self, battle: &Battle) -> Result<Value, String> {
        let mut enemies = Vec::new();
        for (id, enemy) in battle.enemies.iter().enumerate() {
            if !self.enemy_visible(id, enemy)? {
                continue;
            }
            let name = if enemy.name.contains(['%', '$']) {
                self.variables()?.expand_text(&enemy.name, true)
            } else {
                enemy.name.clone()
            };
            let mut view = json!({
                "id": id, "cast_id": enemy.cast_id, "name": name,
                "x": enemy.x, "y": enemy.y, "scale": enemy.scale,
                "portrait_slot": enemy.portrait_slot,
            });
            if !enemy.image.is_empty() {
                view["image"] = json!(enemy.image);
            }
            let status = self
                .enemy_states
                .get(&id)
                .map_or(&enemy.initial_status, |state| &state.status);
            let turns = status.condition_turns(TimedCondition::FaceUp);
            let reversed = self.fighter_reversed(Selected::Enemy(id));
            if reversed {
                view["reversed"] = json!(true);
            }
            if self.battle_round.number > 0 {
                view["active"] = json!(!reversed && status.matches_life_status(LifeStatus::Active));
                view["targetable"] =
                    json!(!reversed && status.matches_life_status(LifeStatus::Alive));
            }
            if turns > 0 {
                status.write_life_view(&mut view);
            }
            enemies.push(view);
        }
        Ok(json!({
            "id": battle.id, "name": battle.name, "auto_arrange": battle.auto_arrange,
            "enemies": enemies,
        }))
    }

    fn enemy_visible(&mut self, index: usize, enemy: &Enemy) -> Result<bool, String> {
        Ok(!self.fighter_vanished(Selected::Enemy(index))
            && (enemy.flag.is_empty()
                || self
                    .variables()?
                    .flags
                    .get(&enemy.flag)
                    .is_some_and(|flag| flag.value)))
    }
}

fn game_over_view(state: &EventState) -> Value {
    json!({
        "phase": "game_over", "finished": true,
        "message": "パーティーは全滅しました。",
        "bgm": state.bgm, "sounds": state.sounds,
    })
}

struct MenuCard {
    name: String,
    description: String,
    flag: String,
    image_path: String,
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

impl MenuPosition {
    // Reboot set_autospread for normal 80×110 menu cards.
    fn auto(index: usize, count: usize) -> Self {
        let (index, count, y) = if count <= 6 {
            (index, count, 85)
        } else {
            let first_row = count.div_ceil(2);
            if index < first_row {
                (index, first_row, 27)
            } else {
                (index - first_row, count - first_row, 142)
            }
        };
        Self {
            x: (637 - 85 * count as i32).div_euclid(2) + 85 * index as i32,
            y,
            scale: 100,
        }
    }
}

fn menu_cards(input: &mut &[u8]) -> Result<Vec<MenuCard>, String> {
    byte(input, "NEXT card arrangement")?;
    let count = number(input, "NEXT menu card count")?;
    (0..count).map(|_| menu_card(input)).collect()
}

// CWXEditor loadArea and CardWirthPy-Reboot MenuCard.lclick_event (ignition 1).
fn menu_card(input: &mut &[u8]) -> Result<MenuCard, String> {
    if take(input, 3, "NEXT menu card header")? != [0x80, 7, 0] {
        return Err("unsupported NEXT menu card header".into());
    }
    read_field(input, "NEXT embedded menu card image")?;
    let name = text(input, "NEXT menu card name")?;
    byte(input, "NEXT menu card options")?;
    let description = text(input, "NEXT menu card description")?.replace("\r\n", "\n");
    let count = number(input, "NEXT menu card event count")?;
    let click = read_triggered(input, count, 1)?.unwrap_or_default();
    let flag = text(input, "NEXT menu card flag")?;
    let scale = number(input, "NEXT menu card scale")?;
    let x = signed_number(input, "NEXT menu card x")?;
    let y = signed_number(input, "NEXT menu card y")?;
    let options = byte(input, "NEXT menu card image options")?;
    let image_path = match options & 0x0f {
        0 => String::new(),
        1 => text(input, "NEXT menu card image path")?,
        2 => {
            byte(input, "NEXT menu card portrait slot")?;
            String::new()
        }
        kind => return Err(format!("unsupported NEXT menu card image type {kind}")),
    };
    let group = text(input, "NEXT menu card group")?;
    Ok(MenuCard {
        name,
        description,
        flag,
        image_path,
        position: MenuPosition { x, y, scale },
        group,
        expand_variables: options & 0x20 != 0,
        click,
    })
}

// CWXEditor readBgImage and convInheritCellsR. Support the whole-area image
// replacement, while reading the other cells so unrelated events can still run.
pub(crate) fn read_classic_backgrounds(
    input: &mut &[u8],
) -> Result<Vec<Rc<BackgroundCell>>, String> {
    let count = read_i32(input, "classic background count")?;
    if count < 0 {
        return Err("invalid classic background count".into());
    }
    let classic_text = |input: &mut &[u8], label| decode(read_field(input, label)?);
    let classic_number = |input: &mut &[u8], label| {
        u32::try_from(read_i32(input, label)?).map_err(|_| format!("invalid {label}"))
    };
    let mut cells = Vec::new();
    for _ in 0..count {
        let x = read_i32(input, "classic background x")?;
        let y = read_i32(input, "classic background y")?;
        let raw_width = read_i32(input, "classic background width")?;
        let height = read_i32(input, "classic background height")?;
        let mut foreground = false;
        let mut named_image = false;
        let (width, mask, content) = match raw_width {
            0..=59_999 => {
                let path = classic_text(input, "classic image cell path")?;
                let mask = byte(input, "classic image cell mask")? != 0;
                let content = (!path.is_empty()).then_some(BackgroundContent::Image(path));
                let width = if raw_width >= 40_000 {
                    raw_width % 10_000
                } else {
                    raw_width
                };
                (width, mask, content)
            }
            60_000..=69_999 => {
                let (mask, content) = match byte(input, "classic background cell kind")? {
                    0 => {
                        named_image = true;
                        let mask = byte(input, "classic image cell mask")? != 0;
                        foreground = byte(input, "classic image cell layer")? != 0;
                        let embedded = byte(input, "classic image cell source")? != 0;
                        let content = if embedded {
                            let length = number(input, "classic embedded image length")? as usize;
                            let image = take(input, length, "classic embedded image")?;
                            BackgroundContent::embedded_image(image)
                        } else {
                            let path = classic_text(input, "classic image cell path")?;
                            (!path.is_empty()).then_some(BackgroundContent::Image(path))
                        };
                        (mask, content)
                    }
                    2 => {
                        let mask = byte(input, "classic text cell mask")? != 0;
                        let text =
                            classic_text(input, "classic text cell text")?.replace("\r\n", "\n");
                        let font = classic_text(input, "classic text cell font")?;
                        let size = classic_number(input, "classic text cell font size")?;
                        let rgba = take(input, 4, "classic text cell color")?
                            .try_into()
                            .unwrap();
                        let style = byte(input, "classic text cell style")?;
                        let border = if style & 0x10 != 0 {
                            let kind = byte(input, "classic text cell border kind")?;
                            let rgba = take(input, 4, "classic text cell border color")?
                                .try_into()
                                .unwrap();
                            let width = classic_number(input, "classic text cell border width")?;
                            Some((kind, rgba, width))
                        } else {
                            None
                        };
                        take(input, 10, "classic text cell additional options")?;
                        (
                            mask,
                            Some(BackgroundContent::Text {
                                text,
                                font,
                                size,
                                rgba,
                                style,
                                border,
                                antialias: false,
                            }),
                        )
                    }
                    3 => {
                        let blend = byte(input, "classic color cell blend")?;
                        let gradient = byte(input, "classic color cell gradient")?;
                        let rgba = read_color_cell_rgba(input)?;
                        let end_rgba = (gradient != 0)
                            .then(|| read_color_cell_rgba(input))
                            .transpose()?;
                        (
                            blend == 1,
                            Some(BackgroundContent::Color {
                                blend,
                                gradient,
                                rgba,
                                end_rgba,
                            }),
                        )
                    }
                    4 => {
                        let mask = byte(input, "classic party portrait cell mask")? != 0;
                        let number = byte(input, "classic party portrait number")?;
                        let content = (1..=6)
                            .contains(&number)
                            .then_some(BackgroundContent::PartyPortrait(number));
                        (mask, content)
                    }
                    kind => return Err(format!("unsupported classic background cell kind {kind}")),
                };
                (raw_width - 60_000, mask, content)
            }
            _ => {
                return Err(format!(
                    "unsupported classic background width/version {raw_width}"
                ))
            }
        };
        let flag = if raw_width >= 40_000 {
            let flag = classic_text(input, "classic background flag")?;
            byte(input, "classic background options")?;
            flag
        } else {
            String::new()
        };
        let name = if named_image {
            let length = number(input, "classic image cell name length")? as usize;
            decode(take(input, length, "classic image cell name")?)?
        } else {
            String::new()
        };
        let layer = content.map(|content| BackgroundLayer {
            x,
            y,
            width: width as u32,
            height,
            mask,
            foreground,
            content,
        });
        cells.push(Rc::new(BackgroundCell {
            flag,
            name,
            layer,
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text: None,
        }));
    }
    Ok(cells)
}

fn read_backgrounds(input: &mut &[u8]) -> Result<Vec<Rc<BackgroundCell>>, String> {
    let count = number(input, "NEXT background count")?;
    let mut cells = Vec::new();
    for _ in 0..count {
        let x = read_i32(input, "NEXT background x")?;
        let y = read_i32(input, "NEXT background y")?;
        let width =
            u32::from_le_bytes(take(input, 4, "NEXT background width")?.try_into().unwrap());
        let width = width
            .checked_sub(70_000)
            .ok_or("unsupported NEXT background cell version")?;
        let height = read_i32(input, "NEXT background height")?;
        let (mask, foreground, content) = match byte(input, "NEXT background cell kind")? {
            0 => {
                let mask = byte(input, "NEXT image cell mask")? != 0;
                let foreground = byte(input, "NEXT image cell foreground")? != 0;
                let content = if byte(input, "NEXT embedded image flag")? != 0 {
                    let length = number(input, "NEXT embedded image size")? as usize;
                    BackgroundContent::embedded_image(take(input, length, "NEXT embedded image")?)
                } else {
                    let path = text(input, "NEXT image cell path")?;
                    (!path.is_empty()).then_some(BackgroundContent::Image(path))
                };
                (mask, foreground, content)
            }
            2 => {
                let mask = byte(input, "NEXT text cell mask")? != 0;
                let foreground = byte(input, "NEXT text cell foreground")? != 0;
                let body = text(input, "NEXT text cell text")?.replace('\r', "");
                let font = text(input, "NEXT text cell font")?;
                let size = number(input, "NEXT text cell font size")?;
                let rgba = take(input, 4, "NEXT text cell color")?.try_into().unwrap();
                let style = byte(input, "NEXT text cell style")?;
                let border = if style & 0x10 != 0 {
                    let kind = byte(input, "NEXT text cell border kind")?;
                    let rgba = take(input, 4, "NEXT text cell border color")?
                        .try_into()
                        .unwrap();
                    Some((kind, rgba, number(input, "NEXT text cell border width")?))
                } else {
                    None
                };
                take(input, 5, "NEXT text cell additional options")?;
                (
                    mask,
                    foreground,
                    Some(BackgroundContent::Text {
                        text: body,
                        font,
                        size,
                        rgba,
                        style,
                        border,
                        antialias: false,
                    }),
                )
            }
            3 => {
                let blend = byte(input, "NEXT color cell blend")?;
                let foreground = byte(input, "NEXT color cell foreground")? != 0;
                let gradient = byte(input, "NEXT color cell gradient")?;
                let rgba = read_color_cell_rgba(input)?;
                let end_rgba = if gradient != 0 {
                    Some(read_color_cell_rgba(input)?)
                } else {
                    None
                };
                (
                    blend == 1,
                    foreground,
                    Some(BackgroundContent::Color {
                        blend,
                        gradient,
                        rgba,
                        end_rgba,
                    }),
                )
            }
            4 => {
                let mask = byte(input, "NEXT party portrait cell mask")? != 0;
                let foreground = byte(input, "NEXT party portrait cell foreground")? != 0;
                let number = byte(input, "NEXT party portrait cell member number")?;
                (
                    mask,
                    foreground,
                    Some(BackgroundContent::PartyPortrait(number)),
                )
            }
            kind => return Err(format!("unsupported NEXT background cell kind {kind}")),
        };
        let flag = text(input, "NEXT background flag")?;
        let options = byte(input, "NEXT background options")?;
        let name = text(input, "NEXT background cell name")?;
        let layer = content
            .filter(|_| options == 0)
            .map(|content| BackgroundLayer {
                x,
                y,
                width,
                height,
                mask,
                foreground,
                content,
            });
        cells.push(Rc::new(BackgroundCell {
            flag,
            name,
            layer,
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text: None,
        }));
    }
    Ok(cells)
}

fn read_color_cell_rgba(input: &mut &[u8]) -> Result<[u8; 4], String> {
    let [blue, green, red, alpha] = take(input, 4, "NEXT color cell color")? else {
        unreachable!()
    };
    Ok([*red, *green, *blue, *alpha])
}

fn read_effect(input: &mut &[u8], embedded_depth: u8) -> Result<Action, String> {
    let level = signed_number(input, "NEXT effect level")?;
    let options = take(input, 3, "NEXT effect options")?;
    let success_rate = signed_number(input, "NEXT effect success rate")?;
    let sound = read_effect_sound(input)?;
    byte(input, "NEXT effect visual")?;
    let motions = read_motions(input, embedded_depth)?;
    if matches!(options, [0..=3, 0..=4, 0..=2]) && !motions.is_empty() {
        if let Some(motions) = motions.into_iter().collect() {
            let check = (options[2] != 2).then_some(EffectCheck {
                resistance: options[2] == 1,
                level,
                success_rate,
                aptitude: 6,
            });
            return Ok(Action::CharacterEffect {
                target: EffectTarget::ALL[options[0] as usize],
                motions,
                sound,
                check,
                attribute: EffectAttribute::ALL[options[1] as usize],
            });
        }
    }
    Ok(Action::Unsupported("character effect"))
}

#[derive(Clone)]
enum EffectSound {
    Path(String),
    Embedded(Rc<[u8]>),
}

fn read_effect_sound(input: &mut &[u8]) -> Result<Option<EffectSound>, String> {
    match byte(input, "NEXT effect sound type")? {
        0 => {}
        1 => {
            let path = text(input, "NEXT effect sound path")?;
            if !matches!(path.as_str(), "" | "（なし）" | "（なし）.wav") {
                return Ok(Some(EffectSound::Path(path)));
            }
        }
        2 => {
            let length = number(input, "NEXT embedded sound size")? as usize;
            let data = take(input, length, "NEXT embedded sound")?;
            if !data.is_empty() {
                return Ok(Some(EffectSound::Embedded(Rc::from(data))));
            }
        }
        kind => return Err(format!("unsupported NEXT effect sound type {kind}")),
    }
    Ok(None)
}

#[derive(Clone, Copy)]
enum EffectTarget {
    Selected,
    Random,
    Party,
    CardTarget,
}

#[derive(Default)]
struct AppliedEffect {
    changed: bool,
    absorbed: u32,
    passed: bool,
}

impl EffectTarget {
    const ALL: [Self; 4] = [Self::Selected, Self::Random, Self::Party, Self::CardTarget];
}

#[derive(Clone, Copy)]
enum EffectAttribute {
    Physical,
    Magic,
    MagicalPhysical,
    PhysicalMagic,
    None,
}

impl EffectAttribute {
    const ALL: [Self; 5] = [
        Self::Physical,
        Self::Magic,
        Self::MagicalPhysical,
        Self::PhysicalMagic,
        Self::None,
    ];
}

#[derive(Clone, Copy)]
enum MotionElement {
    All,
    Health,
    Mind,
    Miracle,
    Arcane,
    Fire,
    Ice,
}

impl MotionElement {
    const ALL: [Self; 7] = [
        Self::All,
        Self::Health,
        Self::Mind,
        Self::Miracle,
        Self::Arcane,
        Self::Fire,
        Self::Ice,
    ];
}

#[derive(Clone)]
struct AttributedMotion {
    element: MotionElement,
    motion: CharacterMotion,
}

impl AttributedMotion {
    fn against(
        &self,
        profile: BattleProfile,
        resisted: bool,
        level: i32,
        aptitude: i32,
    ) -> Option<CharacterMotion> {
        use CharacterMotion::{Absorb, Damage, Enhance, FullDamage, Heal, LevelRatio, Status};

        if let CharacterMotion::WsnLifeRoll {
            action,
            amount,
            scale_by_level,
        } = self.motion
        {
            if profile.blocks_element(self.element) || (resisted && action == 0) {
                return None;
            }
            let scale = i64::from((level.max(1) + (aptitude + 1).div_euclid(2)).max(0));
            let amount = if scale_by_level {
                (i64::from(amount) * scale + 1) / 2
            } else {
                i64::from(amount)
            };
            let amount = (amount + if profile.weak_to(self.element) { 10 } else { 0 })
                .clamp(0, 1_000_000) as u32;
            let dice = (0..amount / 5).map(|_| random_below(10) + 1).sum::<u32>();
            let sides = amount % 5 * 2;
            let remainder = if sides == 0 {
                0
            } else {
                random_below(sides) + 1
            };
            return Some(life_motion(action, (dice + remainder).max(1)));
        }
        let motion = match self.motion.clone() {
            LevelRatio { action, amount } => {
                let scale = i64::from((level.max(1) + (aptitude + 1).div_euclid(2)).max(0));
                let amount =
                    ((i64::from(amount) * scale + 1) / 2).clamp(1, i64::from(u32::MAX)) as u32;
                life_motion(action, amount)
            }
            CharacterMotion::LevelRatioCondition { action, amount } => {
                scaled_condition_motion(action, level.max(1) + (aptitude + 1).div_euclid(2), amount)
            }
            motion => motion,
        };
        if profile.blocks_element(self.element)
            || (resisted && !matches!(motion, Damage(_) | Absorb(_) | FullDamage { .. }))
        {
            return None;
        }
        let weak = profile.weak_to(self.element);
        let duration_rank = match aptitude {
            _ if level == 0 => 2,
            ..=2 => 0,
            3..=8 => 1,
            9..=14 => 2,
            15..=20 => 3,
            _ => 4,
        };
        let duration_scale = [50, 80, 100, 120, 150][(duration_rank + usize::from(weak)).min(4)];
        let longer =
            |turns: u32| (turns.min(999) * duration_scale / 100).clamp(u32::from(turns > 0), 999);
        let stronger = |amount: u32| {
            if weak && amount > 0 {
                amount.saturating_add(10)
            } else {
                amount
            }
        };
        let stronger_delta =
            |delta: i32| delta.signum() * stronger(delta.unsigned_abs()).min(40) as i32;
        Some(match motion {
            Heal(amount) => Heal(stronger(amount)),
            Damage(amount) => Damage(stronger(amount)),
            Absorb(amount) => Absorb(stronger(amount)),
            Enhance(kind, value, turns) => Enhance(kind, value, longer(turns)),
            Status(StatusMotion::Poison(delta)) => {
                Status(StatusMotion::Poison(stronger_delta(delta)))
            }
            Status(StatusMotion::Paralysis(delta)) => {
                Status(StatusMotion::Paralysis(stronger_delta(delta)))
            }
            Status(StatusMotion::Mentality(kind, turns)) => Status(StatusMotion::Mentality(
                kind,
                longer(u32::from(turns)) as u16,
            )),
            Status(StatusMotion::Timed(kind, turns)) => {
                Status(StatusMotion::Timed(kind, longer(u32::from(turns)) as u16))
            }
            CharacterMotion::Summon(cards) if duration_scale != 100 => CharacterMotion::Summon(
                cards
                    .iter()
                    .cloned()
                    .map(|mut card| {
                        card.uses = card.uses.map(longer);
                        card
                    })
                    .collect(),
            ),
            motion => motion,
        })
    }
}

#[derive(Clone)]
enum CharacterMotion {
    Heal(u32),
    FullHeal,
    Damage(u32),
    Absorb(u32),
    FullDamage {
        absorb: bool,
    },
    LevelRatio {
        action: u8,
        amount: u32,
    },
    WsnLifeRoll {
        action: u8,
        amount: u32,
        scale_by_level: bool,
    },
    LevelRatioCondition {
        action: u8,
        amount: i32,
    },
    Enhance(Enhancement, i32, u32),
    Status(StatusMotion),
    DealCard(NextDraw),
    DiscardHand,
    RestoreSkills,
    LoseSkills,
    Summon(Rc<[CombatCard]>),
    DismissSummons,
    VanishTarget,
    CancelAction,
}

impl CharacterMotion {
    fn apply_status(self, status: &mut MemberStatus, defense: f64, resisted: bool) -> (bool, u32) {
        let changed = match self {
            Self::Heal(amount) => status.heal(amount) > 0,
            Self::FullHeal => {
                let changed = status.hp() < status.max_hp();
                status.full_heal();
                changed
            }
            Self::Damage(amount) => status.damage_with_defense(amount, defense, resisted) > 0,
            Self::Absorb(amount) => {
                let damage = status.damage_with_defense(amount, defense, resisted);
                return (damage > 0, damage);
            }
            Self::FullDamage { absorb } => {
                let damage = status.damage_fixed_with_defense(status.max_hp(), defense, resisted);
                return (damage > 0, if absorb { damage } else { 0 });
            }
            Self::Enhance(kind, value, turns) => {
                status.set_enhancement(kind, value, turns);
                true
            }
            Self::Status(motion) => {
                motion.apply(status);
                true
            }
            _ => unreachable!("expected a status motion"),
        };
        (changed, 0)
    }
}

fn update_skill_uses(
    status: &MemberStatus,
    member: &mut Member,
    restore: bool,
) -> Result<(), String> {
    if restore {
        status.restore_skill_uses(member)?;
    } else {
        for card in &mut member.skills {
            card.remaining_uses = Some(0);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum StatusMotion {
    Poison(i32),
    Paralysis(i32),
    Mentality(Option<Mentality>, u16),
    Timed(TimedCondition, u16),
}

impl StatusMotion {
    fn apply(self, status: &mut MemberStatus) {
        match self {
            Self::Poison(delta) => status.change_poison(delta),
            Self::Paralysis(delta) => status.change_paralysis(delta),
            Self::Mentality(mentality, turns) => status.set_mentality(mentality, turns),
            Self::Timed(condition, turns) => status.set_condition(condition, turns),
        }
    }
}

fn read_mentality(kind: u8) -> Option<Mentality> {
    Some(match kind {
        0 => Mentality::Sleep,
        1 => Mentality::Confuse,
        2 => Mentality::Overheat,
        3 => Mentality::Brave,
        4 => Mentality::Panic,
        _ => return None,
    })
}

fn read_motions(
    input: &mut &[u8],
    embedded_depth: u8,
) -> Result<Vec<Option<AttributedMotion>>, String> {
    let count = number(input, "NEXT effect motion count")?;
    read_motion_records(input, count, embedded_depth, None, false)
}

fn read_motion_records(
    input: &mut &[u8],
    count: u32,
    embedded_depth: u8,
    classic_tree_depth: Option<usize>,
    legacy_classic: bool,
) -> Result<Vec<Option<AttributedMotion>>, String> {
    let mut motions = Vec::new();
    for _ in 0..count {
        let kind = byte(input, "NEXT motion kind")?;
        if kind == 8 {
            let size = if legacy_classic { 1 } else { 6 };
            let options = take(input, size, "summon motion options")?;
            let element = MotionElement::ALL.get(options[size - 1] as usize).copied();
            let count = u32::from_le_bytes(
                take(input, 4, "NEXT embedded beast count")?
                    .try_into()
                    .unwrap(),
            );
            let mut cards = Vec::new();
            for _ in 0..count {
                if embedded_depth >= 16 {
                    return Err("NEXT embedded beast cards exceed supported depth".into());
                }
                let card = if let Some(tree_depth) = classic_tree_depth {
                    classic_binary::read_card(input, 6, 1, embedded_depth + 1, tree_depth)?
                } else {
                    read_beast_record(input, embedded_depth + 1)?.1
                };
                cards.push(card);
            }
            motions.push(element.map(|element| AttributedMotion {
                element,
                motion: CharacterMotion::Summon(cards.into()),
            }));
            continue;
        }
        let size = if legacy_classic { 2 } else { 7 };
        let options = take(input, size, "motion options")?;
        let [element_index, subtype] = options[size - 2..] else {
            unreachable!()
        };
        let size = match kind {
            0 | 1 => 5,
            2 | 6 | 7 => 0,
            3 | 4 => 4,
            5 => 8,
            _ => return Err(format!("unsupported NEXT motion kind {kind}")),
        };
        let mut legacy_properties = [0; 8];
        let properties = if legacy_classic && matches!(kind, 3..=5) {
            let stored = take(input, size - 4, "classic motion properties")?;
            legacy_properties[..size - 4].copy_from_slice(stored);
            legacy_properties[size - 4..size].copy_from_slice(&10_u32.to_le_bytes());
            &legacy_properties[..size]
        } else {
            take(input, size, "motion properties")?
        };
        let motion = match (kind, subtype, properties) {
            (0, action @ 0..=2, [mode @ (0 | 1), amount @ ..]) => {
                let amount = u32::from_le_bytes(amount.try_into().unwrap());
                Some(if *mode == 0 {
                    CharacterMotion::LevelRatio { action, amount }
                } else {
                    life_motion(action, amount)
                })
            }
            (0, 0, [2, ..]) => Some(CharacterMotion::FullHeal),
            (0, action @ 1..=2, [2, ..]) => Some(CharacterMotion::FullDamage {
                absorb: action == 2,
            }),
            (1, action @ 0..=3, [0, amount @ ..]) => Some(CharacterMotion::LevelRatioCondition {
                action,
                amount: i32::from_le_bytes(amount.try_into().unwrap()),
            }),
            (1, action @ 0..=3, [mode @ (1 | 2), amount @ ..]) => {
                let amount = if *mode == 2 {
                    40
                } else {
                    i32::from_le_bytes(amount.try_into().unwrap()).clamp(0, 40)
                };
                Some(condition_motion(action, amount))
            }
            (2, 0, _) => Some(CharacterMotion::RestoreSkills),
            (2, 1, _) => Some(CharacterMotion::LoseSkills),
            (3, kind @ 0..=4, turns) => Some(CharacterMotion::Status(StatusMotion::Mentality(
                read_mentality(kind),
                i32::from_le_bytes(turns.try_into().unwrap()).clamp(1, 999) as u16,
            ))),
            (3, 5, _) => Some(CharacterMotion::Status(StatusMotion::Mentality(None, 0))),
            (4, action @ 0..=7, turns) => {
                let condition = match action / 2 {
                    0 => TimedCondition::Bind,
                    1 => TimedCondition::Silence,
                    2 => TimedCondition::FaceUp,
                    _ => TimedCondition::AntiMagic,
                };
                let turns = if action % 2 == 0 {
                    i32::from_le_bytes(turns.try_into().unwrap()).clamp(1, 999) as u16
                } else {
                    0
                };
                Some(CharacterMotion::Status(StatusMotion::Timed(
                    condition, turns,
                )))
            }
            (5, kind @ 0..=3, bytes) => Some(CharacterMotion::Enhance(
                Enhancement::ALL[kind as usize],
                i32::from_le_bytes(bytes[..4].try_into().unwrap()),
                u32::from_le_bytes(bytes[4..].try_into().unwrap()),
            )),
            (6, 0, _) => Some(CharacterMotion::VanishTarget),
            (6, 1, _) => Some(CharacterMotion::DiscardHand),
            (7, card @ 0..=6, _) => {
                Some(CharacterMotion::DealCard(NextDraw::Action(if card == 6 {
                    -1
                } else {
                    card as i8 + 1
                })))
            }
            (7, 7, _) => Some(CharacterMotion::DealCard(NextDraw::Skill)),
            (7, 8, _) => Some(CharacterMotion::CancelAction),
            (6, 2, _) => Some(CharacterMotion::DismissSummons),
            _ => None,
        };
        let element = MotionElement::ALL.get(element_index as usize).copied();
        motions.push(
            element
                .zip(motion)
                .map(|(element, motion)| AttributedMotion { element, motion }),
        );
    }
    Ok(motions)
}

fn life_motion(action: u8, amount: u32) -> CharacterMotion {
    match action {
        0 => CharacterMotion::Heal(amount),
        1 => CharacterMotion::Damage(amount),
        2 => CharacterMotion::Absorb(amount),
        _ => unreachable!("only life motions can be scaled"),
    }
}

fn scaled_condition_motion(action: u8, scale: i32, amount: i32) -> CharacterMotion {
    let scaled = i64::from(amount.max(0)) * i64::from(scale.max(0));
    condition_motion(action, ((scaled + 1) / 2).min(40) as i32)
}

fn condition_motion(action: u8, amount: i32) -> CharacterMotion {
    let delta = if action % 2 == 0 { amount } else { -amount };
    CharacterMotion::Status(if action < 2 {
        StatusMotion::Paralysis(delta)
    } else {
        StatusMotion::Poison(delta)
    })
}

fn add_summons(
    beasts: &mut Vec<CombatCard>,
    cards: Rc<[CombatCard]>,
    status: &MemberStatus,
    classic: bool,
) {
    let wsn = cards
        .first()
        .is_some_and(|card| card.selection.wsn.is_some());
    let free = if wsn {
        classic_beast_grant_free(beasts, status.level)
    } else {
        beast_pocket_free(beasts, status, classic)
    };
    beasts.extend(
        cards
            .iter()
            .filter(|card| !wsn || !card.beast_removes(status))
            .take(free)
            .map(CombatCard::new_instance),
    );
}

fn classic_beast_grant_free(beasts: &[CombatCard], level: u8) -> usize {
    let capacity = (usize::from(level) + 2).div_ceil(4).clamp(1, 10);
    capacity.saturating_sub(
        beasts
            .iter()
            .filter(|beast| !beast.exhausted_beast())
            .count(),
    )
}

fn beast_pocket_free(beasts: &[CombatCard], status: &MemberStatus, classic: bool) -> usize {
    let level = usize::from(status.level);
    let (eligible, capacity) = if classic {
        (
            !status.matches_life_status(LifeStatus::Unconscious),
            (level + 2).div_ceil(4).clamp(1, 10),
        )
    } else {
        (
            status.matches_life_status(LifeStatus::Alive),
            level.div_ceil(2).clamp(1, 6),
        )
    };
    if !eligible {
        return 0;
    }
    capacity.saturating_sub(
        beasts
            .iter()
            .filter(|beast| !beast.exhausted_beast())
            .count(),
    )
}

pub(crate) fn dismiss_unconscious_summons(
    beasts: &mut [CombatCard],
    status: &MemberStatus,
) -> bool {
    dismiss_summons_matching(beasts, |card| card.beast_removes(status))
}

fn dismiss_summons(beasts: &mut [CombatCard]) -> bool {
    dismiss_summons_matching(beasts, |_| true)
}

fn dismiss_summons_matching(
    beasts: &mut [CombatCard],
    predicate: impl Fn(&CombatCard) -> bool,
) -> bool {
    let mut changed = false;
    for card in beasts
        .iter_mut()
        .filter(|card| card.limit.is_some() && !card.attached && predicate(card))
    {
        changed |= card.uses != Some(0);
        card.uses = Some(0);
    }
    changed
}

pub(crate) fn write_summons(view: &mut Value, party_beasts: &PartyBeasts, slot: u8) {
    if view["vanished"] == true {
        return;
    }
    let active: Vec<_> = party_beasts
        .get(&slot)
        .into_iter()
        .flatten()
        .filter(|card| !card.exhausted_beast())
        .map(|card| json!({"name": card.selection.name, "remaining_uses": card.uses}))
        .collect();
    if !active.is_empty() {
        view["beasts"] = json!(active);
    }
}

pub(crate) fn random_below(limit: u32) -> u32 {
    (RandomState::new().hash_one(0u8) % u64::from(limit)) as u32
}

pub(crate) fn random_slot(candidates: &[u8]) -> Option<u8> {
    (!candidates.is_empty()).then(|| candidates[random_below(candidates.len() as u32) as usize])
}

// CWXEditor readContent (40): candidate lines are stored in priority order.
fn read_dialogue(input: &mut &[u8]) -> Result<Action, String> {
    let speaker = byte(input, "NEXT dialogue speaker")?;
    let speaker = match speaker {
        0 | 255 => Some(DialogueSpeaker::Selected),
        1 => Some(DialogueSpeaker::Random),
        2 => Some(DialogueSpeaker::Unselected),
        3 => {
            let mut initial = 0;
            let mut weights = Vec::new();
            for index in 0..number(input, "NEXT dialogue speaker coupon count")? {
                let name = text(input, "NEXT dialogue speaker coupon")?;
                let value = signed_number(input, "NEXT dialogue speaker coupon value")?;
                if index == 0 && name.is_empty() {
                    initial = value;
                } else {
                    weights.push((name, value));
                }
            }
            Some(DialogueSpeaker::Rated { initial, weights })
        }
        _ => None,
    };
    let mut lines = Vec::new();
    for _ in 0..number(input, "NEXT dialogue count")? {
        let coupons = text(input, "NEXT dialogue required coupons")?;
        let text = text(input, "NEXT dialogue text")?;
        lines.push(DialogueLine::new(&coupons, text));
    }
    let options = byte(input, "NEXT dialogue options")?;
    let columns = if options & 2 != 0 {
        u32::from(byte(input, "NEXT dialogue choice columns")?)
    } else {
        1
    };
    Ok(match speaker {
        Some(speaker) if options & !3 == 0 => Action::Dialogue {
            speaker,
            lines,
            columns,
            select_speaker: options & 1 != 0,
        },
        Some(_) => Action::Unsupported("character dialogue options"),
        None => Action::Unsupported("character dialogue speaker"),
    })
}

fn byte(input: &mut &[u8], label: &str) -> Result<u8, String> {
    Ok(take(input, 1, label)?[0])
}

fn fixed_number(input: &mut &[u8], label: &str) -> Result<u32, String> {
    Ok(u32::from_le_bytes(
        take(input, 4, label)?.try_into().unwrap(),
    ))
}

// NEXT compact integer (CWXEditor core/cwx/binary.d readExInt).
pub(crate) fn number(input: &mut &[u8], label: &str) -> Result<u32, String> {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let b = byte(input, label)?;
        if shift == 28 && b > 0x0f {
            return Err(format!("invalid NEXT compact integer for {label}"));
        }
        value |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(format!("invalid NEXT compact integer for {label}"))
}

fn signed_number(input: &mut &[u8], label: &str) -> Result<i32, String> {
    let bits = number(input, label)?;
    Ok(((bits >> 1) as i32) ^ -((bits & 1) as i32))
}

pub(crate) fn text(input: &mut &[u8], label: &str) -> Result<String, String> {
    let len = number(input, label)? as usize;
    decode(take(input, len, label)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn discarding_a_hand_preserves_items_and_pending_draws() {
        let item = BattleCard::Item {
            slot: 0,
            name: "試験用".into(),
        };
        let mut deck = BattleDeck {
            hand: vec![
                BattleCard::Action(0),
                item.clone(),
                BattleCard::Action(-1),
                BattleCard::Action(1),
                BattleCard::Action(3),
            ],
            ..BattleDeck::default()
        };
        deck.apply(CharacterMotion::DealCard(NextDraw::Action(2)));
        deck.apply(CharacterMotion::DiscardHand);
        deck.apply(CharacterMotion::DealCard(NextDraw::Action(4)));
        deck.draw(1, &[item.clone()]);
        assert!(
            deck.hand[..4]
                == [
                    BattleCard::Action(0),
                    item,
                    BattleCard::Action(2),
                    BattleCard::Action(4)
                ]
        );
        assert!(!deck.hand.contains(&BattleCard::Action(-1)));
        assert!(!deck.discard_hand && deck.next_cards.is_empty());
    }

    #[test]
    fn expands_wdp_and_rejects_incomplete_streams_or_wrong_sizes() {
        // Raw DEFLATE of the synthetic payload below, wrapped in WDP with key Test.
        let packed = [
            0x57, 0x44, 0x50, 0x00, 0x54, 0x65, 0x73, 0x74, 0x51, 0x4d, 0xa3, 0xc5, 0x4e, 0x91,
            0xf7, 0xa8, 0x6b, 0xe7, 0x2c, 0x29, 0xfa, 0xf7, 0xa9, 0xb5, 0xc2, 0xc4, 0x76, 0xd8,
            0xdd, 0x68, 0xeb, 0x96, 0x79, 0x78,
        ];
        let plain = b"\x07\x00\x00\x00\x0dSyntheticCase\x01\x00";
        assert_eq!(unpack_wid(packed.to_vec()).unwrap(), plain);
        assert_eq!(unpack_wid(plain.to_vec()).unwrap(), plain);
        for length in 4..packed.len() {
            assert!(unpack_wid(packed[..length].to_vec()).is_err(), "{length}");
        }
        for changed_bit in [0, 7, 31] {
            let mut altered = packed;
            altered[8 + changed_bit / 8] ^= 1 << (changed_bit % 8);
            assert!(unpack_wid(altered.to_vec()).is_err());
        }
    }

    fn test_node(name: &str, action: Action, children: Vec<Rc<Node>>) -> Rc<Node> {
        Rc::new(Node {
            name: name.into(),
            action,
            children,
        })
    }

    #[test]
    fn reads_deep_content_without_exceeding_the_depth_limit() {
        let header = |children: u32| {
            let mut bytes = vec![0];
            bytes.extend(0_u32.to_le_bytes());
            bytes.extend((70_000 + children).to_le_bytes());
            bytes
        };
        let mut bytes = header(1).repeat(127);
        bytes.extend(header(0));
        let mut input = bytes.as_slice();
        node(&mut input, 0).unwrap();
        assert!(input.is_empty());

        let too_deep = [header(1), bytes].concat();
        assert_eq!(
            node(&mut too_deep.as_slice(), 0).err().as_deref(),
            Some("NEXT content tree exceeds supported depth")
        );
    }

    #[test]
    fn reads_background_layers_and_distinguishes_masked_images() {
        let mut cell = vec![1];
        cell.extend(0_i32.to_le_bytes()); // x
        cell.extend(0_i32.to_le_bytes()); // y
        cell.extend(70_632_u32.to_le_bytes());
        cell.extend(420_i32.to_le_bytes());
        cell.extend([0, 0, 0, 0]); // External unmasked background image.
        cell.extend([9]);
        cell.extend(b"Scene.bmp");
        cell.extend([0, 0, 0]);

        let mut input = cell.as_slice();
        let cells = read_backgrounds(&mut input).unwrap();
        let image = cells[0].layer.as_ref().unwrap();
        assert_eq!(image.view(None)["image_path"], "Scene.bmp");
        assert!(image.covers_area());
        assert!(input.is_empty());
        assert!(read_backgrounds(&mut &cell[..cell.len() - 1]).is_err());

        cell[18] = 1; // Masked images may retain prior layers.
        let cells = read_backgrounds(&mut cell.as_slice()).unwrap();
        assert!(!cells[0].layer.as_ref().unwrap().covers_area());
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
                status: MemberStatus::for_cast(1, 8, 8, 0),
                withdrawn: false,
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
            columns: 1,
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
                wsn_path: None,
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
                effect_targets: None,
                party_beasts: HashMap::new(),
                field_card_report: None,
                music: String::new(),
                wsn_music: Default::default(),
                audio: Vec::new(),
                classic: false,
                classic_steps: Ok(HashMap::new()),
                classic_compatibility: event::ClassicCompatibility::default(),
                classic_companions: Companions::default(),
                variables: Some(crate::scenario::NextVariables {
                    flags: HashMap::from([(
                        "changed".into(),
                        crate::scenario::Flag {
                            value: false,
                            on: String::new(),
                            off: String::new(),
                        },
                    )]),
                    steps: HashMap::new(),
                }),
                bgm: Vec::new(),
                sounds: Vec::new(),
                embedded_sounds: Vec::new(),
                movements: Vec::new(),
                visual_playback: None,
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
                auto_arrange: true,
                backgrounds: Vec::new(),
                events: Vec::new(),
            }),
            pending: None,
            inn: None,
            finished: false,
            camp_open: false,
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
    fn reads_next_entry_message_and_matching_ignition() {
        let mut bytes = vec![1, 1, 0, 0, 7, 6, 0, 0, 0, 0];
        bytes.extend(70_000_u32.to_le_bytes());
        bytes.extend([0, 4, b'a', b'\r', b'\n', b'b', 1, 1, 0, 0]);
        let (nodes, _) = entry(&bytes).unwrap();
        let mut preview = EventState {
            wsn_path: None,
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
            classic_companions: Companions::default(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            waits_ms: Vec::new(),
            backgrounds: Vec::new(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state: InnState::new(0),
            status: Vec::new(),
        };
        let area = Area {
            id: 1,
            path: PathBuf::from("Area1.wid"),
            cards: Ok(Vec::new()),
            auto_arrange: true,
            backgrounds: Vec::new(),
            events: Vec::new(),
        };
        let Outcome::Message(_, message) =
            preview.walk(&mut vec![Frame::entry(nodes)], &area).unwrap()
        else {
            panic!("expected an opening message");
        };
        assert_eq!(message["message"], "a\nb");
        assert_eq!(message["choices"][0]["label"], "OK");
        for length in 0..bytes.len() {
            assert!(entry(&bytes[..length]).is_err());
        }
    }

    #[test]
    fn reads_bounded_compact_unsigned_integers() {
        assert_eq!(number(&mut [0xe6, 0x01].as_slice(), "test").unwrap(), 230);
        assert_eq!(
            number(&mut [0xff, 0xff, 0xff, 0xff, 0x0f].as_slice(), "test").unwrap(),
            u32::MAX
        );
        assert!(number(&mut [0xff, 0xff, 0xff, 0xff, 0x10].as_slice(), "test").is_err());
    }

    #[test]
    fn selected_coupon_branch_uses_the_slot_selected_by_the_party_branch() {
        let mut preview = EventState {
            wsn_path: None,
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
            classic_companions: Companions::default(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            waits_ms: Vec::new(),
            backgrounds: Vec::new(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state: InnState::new(0),
            status: vec![MemberStatus::new(1); 2],
        };
        assert!(preview.branch_coupon("＿２", 0, false).is_err());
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
                classic_slot_coupons: Default::default(),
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
                classic_slot_coupons: Default::default(),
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
