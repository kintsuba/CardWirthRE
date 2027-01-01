//! Saving and resuming an adventure in the NEXT format.

use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const VERSION: u32 = 2;
const CAPTURE_VERSION: u32 = 3;
const ORDERED_CAPTURE_VERSION: u32 = 4;
const PRESENTATION_VERSION: u32 = 5;

// Keep scenario card records, so resuming uses the same bounded binary
// parsers as normal play and does not deserialize an executable event tree.
#[derive(Clone, Deserialize, Serialize)]
pub(super) enum CardSource {
    Cast { kind: u8, data: Rc<[u8]> },
    Beast { data: Rc<[u8]>, depth: u8 },
    Skill(Arc<[u8]>),
    ClassicAttachment(Rc<[u8]>),
    ClassicCard { kind: u8, data: Rc<[u8]> },
    Wsn { xml: Rc<str>, depth: u8 },
}

#[derive(Deserialize, Serialize)]
struct SavedCard {
    source: CardSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    materials: Option<event::owned_materials::MaterialSet>,
    uses: Option<u32>,
    limit: Option<u32>,
    attached: bool,
    #[serde(
        default,
        skip_serializing_if = "crate::wsn_variables::SavedValues::is_empty"
    )]
    variables: crate::wsn_variables::SavedValues,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_attachment: Option<BackpackItem>,
}

impl SavedCard {
    fn capture(card: &CombatCard) -> Result<Self, String> {
        let source = match (&card.checkpoint_source, &card.saved_attachment) {
            (_, Some(SavedAttachment::Classic(data))) => {
                CardSource::ClassicAttachment(data.clone())
            }
            (Some(source), _) => source.clone(),
            _ => return Err("cannot save a card without its source record".into()),
        };
        Ok(Self {
            source,
            materials: card.selection.materials.clone(),
            uses: card.uses,
            limit: card.limit,
            attached: card.attached,
            variables: card
                .selection
                .wsn
                .as_ref()
                .and_then(|scope| scope.local.as_ref())
                .map_or_else(Default::default, |local| local.values()),
            wsn_attachment: wsn_content::stored_beast(card),
        })
    }

    fn restore(
        self,
        level: u8,
        wsn_files: Option<&crate::wsn::Files>,
    ) -> Result<CombatCard, String> {
        let mut card = if let Some(attachment) = self.wsn_attachment {
            wsn_content::read_owned_beast(&attachment, level)?
        } else {
            match &self.source {
                CardSource::Cast { kind, data } => {
                    let mut input = data.as_ref();
                    let card = read_next_cast_card(&mut input, *kind, level)?;
                    if !input.is_empty() {
                        return Err("unexpected data after saved cast card".into());
                    }
                    card
                }
                CardSource::Beast { data, depth } if *depth <= 16 => {
                    let mut input = data.as_ref();
                    let (_, card) = read_beast_record(&mut input, *depth)?;
                    if !input.is_empty() {
                        return Err("unexpected data after saved beast".into());
                    }
                    card
                }
                CardSource::Beast { .. } => return Err("invalid saved beast depth".into()),
                CardSource::Skill(data) => {
                    let skill = read_skill(data)?;
                    skill.cast_card(data.clone(), level)
                }
                CardSource::ClassicCard {
                    kind: kind @ 3 | kind @ 5 | kind @ 6,
                    data,
                } => {
                    let mut input = data.as_ref();
                    let card = classic_binary::read_card(&mut input, *kind, level)?;
                    if !input.is_empty() {
                        return Err("unexpected data after saved Classic card".into());
                    }
                    card
                }
                CardSource::ClassicCard { .. } => {
                    return Err("invalid saved Classic card kind".into())
                }
                CardSource::ClassicAttachment(data) => {
                    classic_binary::read_classic_attachment(data, level)?
                }
                CardSource::Wsn { xml, depth } => {
                    let doc = crate::wsn::parse(xml, "checkpoint WSN card")?;
                    wsn_content::read_card(doc.root_element(), wsn_files, level, *depth)?
                }
            }
        };
        if let Some(local) = card
            .selection
            .wsn
            .as_mut()
            .and_then(|scope| scope.local.as_mut())
        {
            local.apply(&self.variables);
        }
        if let Some(materials) = &self.materials {
            materials.validate()?;
            super::card_play::bind_owned_materials(&mut card.selection, materials);
        }
        card.uses = self.uses;
        card.limit = self.limit;
        card.attached = self.attached;
        Ok(card)
    }
}

pub(super) fn restore_activation_card(
    source: CardSource,
    level: u8,
    files: Option<&crate::wsn::Files>,
) -> Result<CombatCard, String> {
    SavedCard {
        source,
        materials: None,
        uses: None,
        limit: None,
        attached: false,
        variables: Default::default(),
        wsn_attachment: None,
    }
    .restore(level, files)
}

fn capture_cards(cards: &[CombatCard]) -> Result<Vec<SavedCard>, String> {
    cards.iter().map(SavedCard::capture).collect()
}

fn restore_cards(
    cards: Vec<SavedCard>,
    level: u8,
    wsn_files: Option<&crate::wsn::Files>,
) -> Result<Vec<CombatCard>, String> {
    cards
        .into_iter()
        .map(|card| card.restore(level, wsn_files))
        .collect()
}

#[derive(Deserialize, Serialize)]
struct SavedCompanion {
    id: u32,
    status: MemberStatus,
    coupons: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    coupon_order: Vec<String>,
    withdrawn: bool,
    #[serde(default, skip_serializing_if = "event::no_pocket_holds")]
    auto_hold_pockets: [bool; 2],
    items: Vec<SavedCard>,
    skills: Vec<SavedCard>,
    beasts: Vec<SavedCard>,
    #[serde(default)]
    deck: BattleDeck,
}

impl SavedCompanion {
    fn capture(companion: &companions::Companion) -> Result<Self, String> {
        Self::capture_state(companion.id, &companion.state)
    }

    fn capture_state(id: u32, state: &CastState) -> Result<Self, String> {
        Ok(Self {
            id,
            status: state.status.clone(),
            coupons: state.coupons.clone(),
            coupon_order: state.ordered_coupon_names().into_iter().map(str::to_owned).collect(),
            withdrawn: state.withdrawn,
            auto_hold_pockets: state.auto_hold_pockets,
            items: capture_cards(&state.item_cards)?,
            skills: capture_cards(&state.skill_cards)?,
            beasts: capture_cards(&state.beasts)?,
            deck: state.deck.clone(),
        })
    }

    fn restore(
        self,
        directory: &Path,
        wsn_files: Option<&crate::wsn::Files>,
        classic: bool,
    ) -> Result<companions::Companion, String> {
        let (name, profile, authored_holds) = if let Some(path) = wsn_files {
            let companion = wsn_content::load_companion(path, self.id)?
                .ok_or("missing WSN companion in checkpoint")?;
            (companion.name, companion.profile, Some(companion.state.auto_hold_pockets))
        } else if classic {
            let wid = classic_binary::find_wid_optional(directory, self.id, 2)?
                .ok_or("missing Classic companion in checkpoint")?;
            let (profile, _) = classic_binary::read_cast(&mut &wid.bytes[wid.offset..])?;
            (wid.name, profile, None)
        } else {
            let wid = find_wid(directory, self.id, Header::Cast)?;
            let (_, profile) = read_cast_status(&mut &wid.bytes[wid.offset..])?;
            (wid.name, profile, None)
        };
        let id = self.id;
        let mut state = self.restore_state(wsn_files)?;
        if let Some(holds) = authored_holds { state.auto_hold_pockets = holds; }
        Ok(companions::Companion {
            id,
            name,
            profile,
            state,
        })
    }

    fn restore_state(self, wsn_files: Option<&crate::wsn::Files>) -> Result<CastState, String> {
        if self.status.level == 0
            || self.status.hp() > self.status.max_hp()
            || !self.deck.valid_checkpoint()
        {
            return Err("invalid saved cast state".into());
        }
        let level = self.status.level;
        let item_cards = restore_cards(self.items, level, wsn_files)?;
        let items = item_cards
            .iter()
            .enumerate()
            .map(|(slot, card)| BattleCard::Item {
                slot: slot as u32,
                name: card.selection.name.as_str().into(),
            })
            .collect();
        Ok(CastState {
            coupons: self.coupons,
            coupon_order: self.coupon_order,
            status: self.status,
            withdrawn: self.withdrawn,
            auto_hold_pockets: self.auto_hold_pockets,
            deck: self.deck,
            items,
            item_cards,
            skill_cards: restore_cards(self.skills, level, wsn_files)?,
            beasts: restore_cards(self.beasts, level, wsn_files)?,
        })
    }
}

#[derive(Deserialize, Serialize)]
struct SavedBattle {
    id: u32,
    enemies: HashMap<usize, SavedCompanion>,
    party_decks: Vec<BattleDeck>,
    round: BattleRound,
}

impl SavedBattle {
    fn capture(state: &EventState, battle: &Battle) -> Result<Self, String> {
        Ok(Self {
            id: battle.id,
            enemies: state
                .enemy_states
                .iter()
                .map(|(&slot, cast)| {
                    let definition = battle
                        .enemies
                        .get(slot)
                        .ok_or("missing enemy in NEXT battle")?;
                    Ok((
                        slot,
                        SavedCompanion::capture_state(definition.cast_id, cast)?,
                    ))
                })
                .collect::<Result<_, String>>()?,
            party_decks: state.battle_decks.clone(),
            round: state.battle_round.clone(),
        })
    }

    fn restore(self, state: &mut EventState) -> Result<(), String> {
        let battle = load_saved_battle(state, self.id)?;
        if !self.round.valid_checkpoint(
            &self.party_decks,
            state.status.len(),
            battle.enemies.len(),
            |id| state.classic_companions.get(id).is_some(),
        ) {
            return Err("invalid NEXT battle round in checkpoint".into());
        }
        state.enemy_states = self
            .enemies
            .into_iter()
            .map(|(index, saved)| {
                if battle
                    .enemies
                    .get(index)
                    .is_none_or(|entry| entry.cast_id != saved.id)
                {
                    return Err("invalid NEXT enemy in checkpoint".into());
                }
                let mut cast = saved.restore_state(state.wsn_files.as_deref())?;
                if state.wsn_files.is_some() {
                    if let Some(initial) = battle.enemies[index].classic_state.as_ref() {
                        cast.auto_hold_pockets = initial.auto_hold_pockets;
                    }
                }
                Ok((index, cast))
            })
            .collect::<Result<_, String>>()?;
        state.battle_decks = self.party_decks;
        state.battle_round = self.round;
        state.battle = Some(battle);
        // Checkpoints written before the count was stored use their restored
        // visibility as the baseline, without replaying any moves.
        if state.battle_round.wsn_spread_count.is_none() {
            state.battle_round.wsn_spread_count = state.wsn_auto_enemy_count()?;
        }
        Ok(())
    }
}

// Only references to original bounded parser output are saved. In particular,
// opening an inn must not execute an event to reach a suspended dialogue.
#[derive(Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub(super) enum FrameSource {
    Area(usize),
    EmptyAreaEntry(u32),
    Menu(usize),
    FieldMenu(usize, usize),
    Battle(u32, usize),
    Enemy(u32, usize, usize),
    Package(u32),
    ClassicPackage(i32),
    ActiveCard,
    WsnPlayerArea(i32, usize),
    WsnPlayerBattle(u32, usize),
    Effect,
}

impl FrameSource {
    pub(super) fn battle_event(battle: &Battle, roots: &Roots) -> Option<Self> {
        battle
            .events
            .iter()
            .position(|event| Rc::ptr_eq(&event.roots, roots))
            .map(|index| Self::Battle(battle.id, index))
    }

    // The trace only inspects already parsed data; no checkpoint serialization or
    // material loading is involved. Area.cards() is a borrowed Result.
    pub(super) fn trace_source(area:&Area,state:&EventState,frame:&Frame)->Option<Self> {
        Self::capture(area,state,frame)
    }

    fn capture(area: &Area, state: &EventState, frame: &Frame) -> Option<Self> {
        if let Some(source) = &frame.checkpoint_source {
            return Some(source.clone());
        }
        if let Some(index) = area
            .events
            .iter()
            .position(|event| Rc::ptr_eq(&event.roots, &frame.roots))
        {
            return Some(Self::Area(index));
        }
        if let Ok(cards) = area.cards() {
            if let Some(index) = cards
                .iter()
                .position(|card| Rc::ptr_eq(&card.click, &frame.roots))
            {
                return Some(Self::Menu(index));
            }
        }
        if let Some(Ok(cards)) = area.field_menu_events.get() {
            if let Some(source) = cards.iter().enumerate().find_map(|(id, card)| {
                card.events.iter().position(|event| Rc::ptr_eq(&event.roots, &frame.roots))
                    .map(|index| Self::FieldMenu(id, index))
            }) { return Some(source); }
        }
        if state
            .card_activation
            .as_ref()
            .and_then(|card| card.next_roots.as_ref())
            .is_some_and(|roots| Rc::ptr_eq(roots, &frame.roots))
        {
            return Some(Self::ActiveCard);
        }
        let battle = state.battle.as_deref()?;
        Self::battle_event(battle, &frame.roots).or_else(|| {
            battle.enemies.iter().enumerate().find_map(|(slot, enemy)| {
                enemy
                    .events
                    .iter()
                    .position(|event| Rc::ptr_eq(&event.roots, &frame.roots))
                    .map(|index| Self::Enemy(battle.id, slot, index))
            })
        })
    }

    fn restore(
        &self,
        area: &Area,
        state: &EventState,
        package_work: &mut event::ClassicPackageWork,
    ) -> Result<(Roots, Option<Rc<Path>>), String> {
        let roots = match *self {
            Self::Area(index) => area.events.get(index).map(|event| event.roots.clone()),
            Self::EmptyAreaEntry(id) if area.id == id && numeric_event(&area.events, 1).is_none_or(|roots| roots.is_empty()) => Some(Roots::default()),
            Self::EmptyAreaEntry(_) => return Err("invalid empty area entry source".into()),
            Self::Menu(index) => area.cards()?.get(index).map(|card| card.click.clone()),
            Self::FieldMenu(id, index) => area.field_menu_events(state)?
                .get(id).and_then(|card| card.events.get(index)).map(|event| event.roots.clone()),
            Self::Battle(id, index) => {
                let battle = matching_battle(state, id)?;
                battle.events.get(index).map(|event| event.roots.clone())
            }
            Self::Enemy(id, slot, index) => {
                let battle = matching_battle(state, id)?;
                battle
                    .enemies
                    .get(slot)
                    .and_then(|enemy| enemy.events.get(index))
                    .map(|event| event.roots.clone())
            }
            Self::WsnPlayerArea(id, index) => {
                if area.id as i32 != id {
                    return Err("invalid effect player area source".into());
                }
                let files = state.wsn_files.as_deref().ok_or("missing WSN player event source")?;
                wsn_content::read_player_events(files, "Area", id)?.get(index)
                    .map(|event| event.roots.clone())
            }
            Self::WsnPlayerBattle(id, index) => {
                matching_battle(state, id)?;
                let files = state.wsn_files.as_deref().ok_or("missing WSN player event source")?;
                wsn_content::read_player_events(files, "Battle", id as i32)?.get(index)
                    .map(|event| event.roots.clone())
            }
            Self::Effect => return Err("synthetic effect frame has no event roots".into()),
            Self::ActiveCard => state
                .card_activation
                .as_ref()
                .and_then(|card| card.next_roots.clone()),
            Self::Package(id) => {
                let wid = find_wid(&state.directory, id, Header::Package)?;
                return Ok((package(&wid)?, Some(Rc::from(wid.path.as_path()))));
            }
            Self::ClassicPackage(id) => {
                let event = match state.wsn_files.as_deref() {
                    Some(files) => crate::wsn::read_package(files, id)?,
                    None => state.classic_packages.load(
                        &state.directory,
                        id,
                        package_work,
                    )?,
                }
                .ok_or("missing Classic or WSN checkpoint event package")?;
                return Ok((event_actions::event_roots(&event), None));
            }
        }
        .ok_or("missing NEXT checkpoint event source")?;
        Ok((roots, None))
    }
}

fn matching_battle(state: &EventState, id: u32) -> Result<Rc<Battle>, String> {
    if let Some(battle) = state.battle.as_ref().filter(|battle| battle.id == id) {
        return Ok(battle.clone());
    }
    if state.battle_round.result_battle_id != Some(id) {
        return Err("NEXT checkpoint battle event does not match the session".into());
    }
    load_saved_battle(state, id)
}

fn load_saved_battle(state: &EventState, id: u32) -> Result<Rc<Battle>, String> {
    if !state.classic {
        return Ok(Battle::load(&state.directory, id)?.0);
    }
    Ok(Rc::new(match state.wsn_files.as_deref() {
        Some(files) => wsn_content::read_battle(files, id)?,
        None => classic_binary::read_battle(&state.directory, id)?,
    }))
}

#[derive(Deserialize, Serialize)]
struct SavedFrame {
    source: FrameSource,
    depth: usize,
    scenario_ignition: bool,
    next: Option<(bool, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect: Option<event_effect::SavedIgnition>,
}

fn caller_effect<'a>(callers: &'a [Frame], outer: Option<&'a EventEffect>) -> Option<&'a EventEffect> {
    match callers.last() {
        None => outer,
        Some(frame) => match frame.next.as_ref() {
            Some(Continuation::Children(node)) => match &node.action {
                Action::EventEffect(effect) => Some(effect),
                _ => None,
            },
            _ => None,
        },
    }
}

fn nodes(roots: &Roots) -> impl Iterator<Item = &Rc<Node>> {
    let mut frontier: Vec<_> = roots.iter().rev().collect();
    std::iter::from_fn(move || {
        let next = frontier.pop()?;
        frontier.extend(next.children.iter().rev());
        Some(next)
    })
}

fn index_node(roots: &Roots, node: &Rc<Node>) -> Option<usize> {
    nodes(roots)
        .position(|candidate| Rc::ptr_eq(node, candidate))
        .or_else(|| {
            // Repeated learning choices use a synthetic copy of the grant with a
            // reduced remaining count. At the prompt only its children are used.
            let Action::GiveSkill { id, .. } = &node.action else {
                return None;
            };
            nodes(roots).position(|candidate| {
            matches!(&candidate.action, Action::GiveSkill { id: original, .. } if original == id)
                && candidate.children.len() == node.children.len()
                && candidate.children.iter().zip(&node.children).all(|(a,b)| Rc::ptr_eq(a,b))
        })
        })
}

#[derive(Deserialize, Serialize)]
enum SavedInput {
    Message(Vec<(usize, Option<usize>)>),
    Members(Vec<u8>, usize),
    Skill(SkillLearning),
    Capture(SavedCapture),
}

#[derive(Deserialize, Serialize)]
struct SavedCapture {
    plan: crate::jpdc::SavedPlan,
    backgrounds: Vec<Rc<BackgroundCell>>,
    redisplay: bool,
    #[serde(default)]
    initial: bool,
    work: crate::script_wait::SavedWork,
}

#[derive(Deserialize, Serialize)]
struct SavedPending {
    #[serde(default, skip_serializing_if = "actions_zero")]
    next_message_actions: usize,
    #[serde(default, skip_serializing_if = "actions_zero")]
    next_message_last_wait_actions: usize,
    #[serde(default, skip_serializing_if = "actions_zero")]
    message_scene_changes: usize,
    frames: Vec<SavedFrame>,
    input: SavedInput,
    view: Value,
}

fn validate_effect_context(frames: &[SavedFrame], state: &EventState) -> Result<(), String> {
    // Walk nested effects from innermost to outermost. The current target
    // context belongs to the innermost phase; each saved predecessor belongs
    // to its caller. Never derive a new target list or rerun an ignition.
    let mut targets = state.effect_targets.as_ref();
    for effect in frames.iter().rev().filter_map(|frame| frame.effect.as_ref()) {
        if !targets.is_some_and(|targets| effect.matches_targets(targets)) {
            return Err("saved effect phase does not match its target context".into());
        }
        targets = effect.previous();
    }
    if targets.is_some() {
        return Err("saved effect target context has no continuation".into());
    }
    Ok(())
}

fn actions_zero(actions: &usize) -> bool {
    *actions == 0
}

impl SavedPending {
    fn has_presentation(&self) -> bool { matches!(self.input, SavedInput::Capture(_)) }

    fn has_effects(&self) -> bool {
        self.frames.iter().any(|frame| {
            frame.effect.is_some() || matches!(frame.source,
                FrameSource::Effect | FrameSource::WsnPlayerArea(..) | FrameSource::WsnPlayerBattle(..))
        })
    }

    fn capture(
        state: &EventState, area: &Area, pending: &Pending, outer_effect: Option<&EventEffect>,
    ) -> Result<Self, String> {
        if matches!(pending.input, PendingInput::Wait(..))
            || matches!(pending.input, PendingInput::Capture(..)) && !state.captures.checkpoint_playback
        {
            return Err("cannot suspend during an active presentation boundary".into());
        }
        let mut effect_count = 0;
        let frames = pending
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                let (source, next, effect) = match &frame.next {
                    Some(Continuation::Effect(ignition)) => {
                        if state.wsn_files.is_none()
                            || !frame.roots.is_empty()
                            || !caller_effect(&pending.frames[..index], outer_effect)
                                .is_some_and(EventEffect::ignites)
                        {
                            return Err("invalid effect continuation source".into());
                        }
                        let effect = ignition.checkpoint(state)?;
                        if effect.has_previous() != (effect_count > 0) {
                            return Err("invalid nested effect continuation".into());
                        }
                        effect_count += 1;
                        (FrameSource::Effect, None, Some(effect))
                    }
                    next => {
                        let source = FrameSource::capture(area, state, frame)
                            .ok_or("the current NEXT event source cannot be suspended")?;
                        if source == FrameSource::Effect {
                            return Err("invalid synthetic effect frame".into());
                        }
                        let next = match next {
                            None => None,
                            Some(Continuation::Children(node) | Continuation::Node(node)) => {
                                let id = index_node(&frame.roots, node)
                                    .ok_or("invalid NEXT event continuation")?;
                                Some((matches!(frame.next, Some(Continuation::Children(_))), id))
                            }
                            Some(Continuation::Effect(_)) => unreachable!(),
                        };
                        (source, next, None)
                    }
                };
                Ok(SavedFrame {
                    source,
                    depth: frame.depth,
                    scenario_ignition: frame.scenario_ignition,
                    next,
                    effect,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if outer_effect.is_some() != frames.first().is_some_and(|frame| frame.effect.is_some())
            || state.effect_targets.is_some() != (effect_count > 0)
            || !state.effect_targets.as_ref().is_none_or(|targets| targets.valid_checkpoint(state))
            || frames.last().is_some_and(|frame| frame.effect.is_some())
        {
            return Err("inconsistent effect continuation stack".into());
        }
        validate_effect_context(&frames, state)?;
        let last = pending.frames.last().ok_or("missing pending NEXT frame")?;
        let input = match &pending.input {
            PendingInput::Message(choices) => SavedInput::Message(
                choices
                    .iter()
                    .map(|choice| {
                        let next = choice
                            .next
                            .as_ref()
                            .map(|node| {
                                index_node(&last.roots, node)
                                    .ok_or("missing NEXT message reply continuation")
                            })
                            .transpose()?;
                        Ok((choice.id, next))
                    })
                    .collect::<Result<_, String>>()?,
            ),
            PendingInput::MemberSelection(candidates, node) => SavedInput::Members(
                candidates.clone(),
                index_node(&last.roots, node).ok_or("missing NEXT member selection node")?,
            ),
            PendingInput::SkillLearning(learning) => SavedInput::Skill(learning.clone()),
            PendingInput::Capture(capture, work) => SavedInput::Capture(SavedCapture {
                plan: capture.plan.checkpoint(state.wsn_files.as_deref().map_or(state.summary.as_path(), |f| f.path()))?,
                backgrounds: capture.backgrounds.clone(), redisplay: capture.redisplay, initial: capture.initial,
                work: crate::script_wait::SavedWork::capture(work),
            }),
            PendingInput::Wait(..) => unreachable!("ordinary waits are not checkpointed"),
        };
        let mut view = pending.checkpoint_view.clone().ok_or("missing NEXT interaction view")?;
        if let PendingInput::Capture(capture, _) = &pending.input {
            view["phase"] = json!(if capture.plan.is_playback() { "effect_booster_playback" } else { "capture_stage" });
        }
        Ok(Self {
            next_message_actions: pending.next_message_actions,
            next_message_last_wait_actions: pending.next_message_last_wait_actions,
            message_scene_changes: pending.message_scene_changes,
            frames,
            input,
            view,
        })
    }

    fn restore(
        self, state: &EventState, area: &Area, outer_effect: Option<&EventEffect>,
    ) -> Result<Pending, String> {
        if self.frames.is_empty() || self.frames.len() > crate::script_wait::EVENT_CALL_DEPTH_LIMIT + 1 {
            return Err("invalid NEXT checkpoint frame count".into());
        }
        if outer_effect.is_some() != self.frames.first().is_some_and(|frame| frame.effect.is_some())
            || state.effect_targets.is_some() != self.has_effects()
            || !state.effect_targets.as_ref().is_none_or(|targets| targets.valid_checkpoint(state))
            || self.frames.last().is_some_and(|frame| frame.effect.is_some())
        {
            return Err("inconsistent saved effect continuation stack".into());
        }
        validate_effect_context(&self.frames, state)?;
        // Several callers may refer to the same (large) parsed definition.
        // Reuse immutable roots, never their continuation or execution state.
        let mut restored = std::collections::HashMap::<FrameSource, (Roots, Option<Rc<Path>>)>::new();
        let mut package_work = event::ClassicPackageWork::default();
        let mut frames = Vec::with_capacity(self.frames.len());
        let mut effect_count = 0;
        for frame in self.frames {
            if frame.depth > crate::script_wait::EVENT_CALL_DEPTH_LIMIT {
                return Err("invalid NEXT checkpoint frame depth".into());
            }
            let (roots, package_path, next) = if let Some(effect) = frame.effect {
                if frame.source != FrameSource::Effect || frame.next.is_some()
                    || effect.has_previous() != (effect_count > 0)
                {
                    return Err("invalid saved synthetic effect frame".into());
                }
                let original = caller_effect(&frames, outer_effect)
                    .ok_or("missing saved effect caller")?;
                let ignition = Box::new(effect.restore(state, area, original)?);
                effect_count += 1;
                (Roots::default(), None, Some(Continuation::Effect(ignition)))
            } else {
                let (roots, package_path) = if let Some(saved) = restored.get(&frame.source) {
                    saved.clone()
                } else {
                    let saved = frame.source.restore(area, state, &mut package_work)?;
                    restored.insert(frame.source.clone(), saved.clone());
                    saved
                };
                let next = frame.next.map(|(children, index)| {
                    let node = nodes(&roots)
                        .nth(index)
                        .ok_or("invalid NEXT event continuation")?
                        .clone();
                    Ok::<_, String>(if children {
                        Continuation::Children(node)
                    } else {
                        Continuation::Node(node)
                    })
                }).transpose()?;
                (roots, package_path, next)
            };
            frames.push(Frame {
                roots,
                next,
                depth: frame.depth,
                debug_id: crate::debug_step::frame_id(),
                package_path,
                scenario_ignition: frame.scenario_ignition,
                checkpoint_source: Some(frame.source),
            });
        }
        let last = &frames.last().expect("validated frame count").roots;
        let input = match self.input {
            SavedInput::Message(choices) => PendingInput::Message(
                choices
                    .into_iter()
                    .map(|(id, next)| {
                        let next = next
                            .map(|index| {
                                nodes(last)
                                    .nth(index)
                                    .cloned()
                                    .ok_or("invalid NEXT message reply node")
                            })
                            .transpose()?;
                        Ok(event_loop::Choice { id, next })
                    })
                    .collect::<Result<_, String>>()?,
            ),
            SavedInput::Members(candidates, index) => {
                if candidates
                    .iter()
                    .any(|slot| usize::from(*slot) >= state.status.len())
                {
                    return Err("invalid NEXT member selection slot".into());
                }
                PendingInput::MemberSelection(
                    candidates,
                    nodes(last)
                        .nth(index)
                        .cloned()
                        .ok_or("invalid NEXT member selection node")?,
                )
            }
            SavedInput::Skill(learning) => {
                if learning.remaining == 0 {
                    return Err("invalid NEXT skill learning count".into());
                }
                let node = frames.last().and_then(|frame| frame.next.as_ref());
                if !matches!(node, Some(Continuation::Children(node)) if matches!(&node.action, Action::GiveSkill { id, .. } if *id == learning.card.id))
                {
                    return Err("invalid NEXT skill learning node".into());
                }
                PendingInput::SkillLearning(learning)
            }
            SavedInput::Capture(saved) => {
                // Continue after the original source-backed background command.
                let node = frames.last().and_then(|frame| frame.next.as_ref());
                let valid_initial = saved.initial && !state.classic && frames.len() == 1
                    && matches!(frames[0].checkpoint_source, Some(FrameSource::Area(_) | FrameSource::EmptyAreaEntry(_)))
                    && match (frames[0].next.as_ref(), frames[0].roots.first()) {
                        (Some(Continuation::Node(next)), Some(first)) => Rc::ptr_eq(next, first),
                        (None, None) => true,
                        _ => false,
                    };
                if !valid_initial && (saved.initial || !matches!(node, Some(Continuation::Children(node)) if matches!(node.action,
                    Action::ChangeBackground(_) | Action::ChangeClassicBackground(_)
                    | Action::ChangeWsnBackground(_) | Action::ReplaceWsnBackground { .. }
                    | Action::RedisplayClassic)))
                {
                    return Err("invalid saved background presentation event".into());
                }
                let scenario = state.wsn_files.as_deref().map_or(state.summary.as_path(), |f| f.path());
                PendingInput::Capture(event_loop::DeferredCapture {
                    plan: saved.plan.restore(scenario)?, backgrounds: saved.backgrounds, redisplay: saved.redisplay, initial: saved.initial,
                }, saved.work.restore()?)
            }
        };
        let expected = match &input {
            PendingInput::Message(_) => "message",
            PendingInput::MemberSelection(..) => "member_selection",
            PendingInput::SkillLearning(_) => "skill_learning",
            PendingInput::Capture(capture, _) => if capture.plan.is_playback() {
                "effect_booster_playback"
            } else { "capture_stage" },
            PendingInput::Wait(..) => unreachable!("ordinary waits are not checkpointed"),
        };
        if self.view["phase"] != expected {
            return Err("invalid NEXT interaction display phase".into());
        }
        if !crate::script_wait::valid_event_budget(
            self.next_message_actions,
            self.next_message_last_wait_actions,
        ) {
            return Err("invalid NEXT checkpoint action count".into());
        }
        if self.message_scene_changes > crate::script_wait::SCENE_CHANGE_LIMIT {
            return Err("invalid NEXT checkpoint scene-change count".into());
        }
        Ok(Pending {
            next_message_actions: self.next_message_actions,
            next_message_last_wait_actions: self.next_message_last_wait_actions,
            message_scene_changes: self.message_scene_changes,
            input,
            frames,
            checkpoint_view: Some(checkpoint_view(&self.view)),
        })
    }
}

pub(super) fn checkpoint_view(view: &Value) -> Value {
    let mut result = view.clone();
    crate::clear_numeric_view(&mut result);
    if let Some(fields) = result.as_object_mut() {
        for key in [
            "bgm",
            "sounds",
            "audio",
            "embedded_sounds",
            "visual_events",
            "waits_ms",
            "battle_actions",
            "battle_result",
            "battle_escape",
            "movements",
            "inn_saved",
            "can_accept_defeat",
            "effect_booster_epoch",
            "effect_booster_aliases",
        ] {
            fields.remove(key);
        }
    }
    result
}

pub(super) fn source_revision(summary: &Path) -> Result<u64, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::io::Read;
    let directory = summary
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut records = fs::read_dir(directory)
        .map_err(|error| at(directory, error))?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| at(directory, error))
        })
        .collect::<Result<Vec<_>, String>>()?;
    records.retain(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            && path.is_file()
    });
    records.sort_unstable();
    records.push(summary.to_owned());
    if records.len() > 4096 {
        return Err("too many NEXT records to protect a checkpoint".into());
    }
    let mut hash = DefaultHasher::new();
    let mut remaining = 256 * 1024 * 1024;
    let mut buffer = [0; 16384];
    for path in records {
        path.file_name().hash(&mut hash);
        let mut file = fs::File::open(&path).map_err(|error| at(&path, error))?;
        let size = file.metadata().map_err(|error| at(&path, error))?.len();
        if size > remaining {
            return Err("NEXT checkpoint source exceeds size limit".into());
        }
        size.hash(&mut hash);
        let mut read = 0;
        loop {
            let count = file.read(&mut buffer).map_err(|error| at(&path, error))?;
            if count == 0 {
                break;
            }
            read += count as u64;
            if read > size {
                return Err("NEXT checkpoint source changed while being read".into());
            }
            hash.write(&buffer[..count]);
        }
        if read != size {
            return Err("NEXT checkpoint source changed while being read".into());
        }
        remaining -= read;
    }
    Ok(hash.finish())
}

#[derive(Deserialize, Serialize)]
struct MemberProgress {
    slot_coupons: [Option<bool>; 6],
    skill_uses: Vec<Option<u8>>,
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    version: u32,
    summary: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_revision: Option<String>,
    area: u32,
    inn_state: InnState,
    status: Vec<MemberStatus>,
    member_names: Option<Vec<String>>,
    member_progress: Vec<MemberProgress>,
    backpack_skill_uses: Vec<Option<u8>>,
    companions: Vec<SavedCompanion>,
    party_beasts: HashMap<u8, Vec<SavedCard>>,
    selected: Option<Selected>,
    variables: Option<NextVariables>,
    backgrounds: Vec<Rc<BackgroundCell>>,
    moved_menu_cards: HashMap<usize, MenuPosition>,
    info_cards: Vec<InfoCard>,
    restrictions: Restrictions,
    #[serde(default, skip_serializing_if = "crate::wsn::PartyEnvironment::is_default")]
    party_environment: crate::wsn::PartyEnvironment,
    party_visible: bool,
    music: String,
    camp_open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    battle: Option<SavedBattle>,
    #[serde(default)]
    visual_playback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<SavedPending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aftermath: Option<BattleRound>,
    #[serde(default)]
    source_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activation: Option<card_play::SavedActivation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected_card: Option<WsnSelectedCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    captures: Option<crate::jpdc::SavedCaptures>,
}

impl Session {
    pub(super) fn can_save_next(
        state: &EventState,
        area: &Area,
        pending: Option<&Pending>,
        finished: bool,
        has_inn: bool,
        has_source: bool,
    ) -> bool {
        has_inn
            && has_source
            && !finished
            && !state.classic
            && !state.restrictions.save()
            && state
                .card_activation
                .as_ref()
                .is_none_or(|card| card.next_source.is_some() && pending.is_some())
            && if let Some(pending) = pending {
                !matches!(pending.input, PendingInput::Wait(..))
                    && (!matches!(pending.input, PendingInput::Capture(..)) || state.captures.checkpoint_playback)
                    && pending.frames.iter().all(|frame| {
                    FrameSource::capture(area, state, frame).is_some()
                        && !matches!(frame.next, Some(Continuation::Effect(_)))
                })
            } else {
                state
                    .battle
                    .as_ref()
                    .is_none_or(|_| state.battle_round.number > 0 && !state.battle_round.resolving)
            }
    }

    pub(crate) fn save_adventure(&mut self) -> Result<(), String> {
        let data = self.debug_checkpoint_data()?;
        self.inn.as_mut().ok_or("saving an adventure requires inn_path")?.save_checkpoint(data)
    }

    pub(crate) fn debug_inn_bytes(&self) -> Result<Vec<u8>, String> {
        let data = self.debug_checkpoint_data()?;
        self.inn.as_ref().ok_or("debug checkpoint requires existing inn")?.debug_baseline(Some(&data))
    }

    pub(crate) fn debug_checkpoint_data(&self) -> Result<Value, String> {
        let state = &self.state;
        if state.restrictions.save() {
            return Err("the scenario has disabled saving and suspending".into());
        }
        if !Self::can_save_next(
            state,
            &self.area,
            self.pending.as_ref(),
            self.finished,
            self.inn.is_some(),
            self.next_source.is_some(),
        ) {
            return Err("NEXT cannot suspend at the current interaction".into());
        }
        let source = source_revision(&state.summary)?;
        if self.next_source != Some(source) {
            return Err("NEXT scenario records have changed since the adventure started".into());
        }
        let captures = state.captures.checkpoint(&state.summary)?;
        let checkpoint = Checkpoint {
            version: if self.pending.as_ref().is_some_and(|pending| matches!(pending.input, PendingInput::Capture(..))) || captures.as_ref().is_some_and(crate::jpdc::SavedCaptures::has_cell_occurrences) {
                PRESENTATION_VERSION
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
            summary: if let Some(work) = &self.archive { work.source().to_owned() } else {
                state.summary.canonicalize().map_err(|error| at(&state.summary, error))?
            },
            archive_member: self.archive.as_ref().map(|work| work.member().to_owned()),
            archive_revision: self.archive.as_ref().map(|work| work.revision().to_owned()),
            area: self.area.id,
            inn_state: state.inn_state.clone(),
            status: state.status.clone(),
            member_names: state.member_names.clone(),
            member_progress: state
                .inn_state
                .party
                .members
                .iter()
                .flatten()
                .map(|member| MemberProgress {
                    slot_coupons: member.classic_slot_coupons,
                    skill_uses: member
                        .skills
                        .iter()
                        .map(|skill| skill.remaining_uses)
                        .collect(),
                })
                .collect(),
            backpack_skill_uses: state
                .inn_state
                .party
                .backpack
                .iter()
                .filter_map(|card| match card {
                    BackpackCard::NextSkill(skill) => Some(skill.remaining_uses),
                    _ => None,
                })
                .collect(),
            companions: state
                .classic_companions
                .0
                .iter()
                .map(SavedCompanion::capture)
                .collect::<Result<_, _>>()?,
            party_beasts: state
                .party_beasts
                .iter()
                .map(|(&slot, cards)| Ok::<_, String>((slot, capture_cards(cards)?)))
                .collect::<Result<_, _>>()?,
            selected: state.selected,
            variables: state.variables.clone(),
            backgrounds: state.backgrounds.clone(),
            moved_menu_cards: state.moved_menu_cards.clone(),
            info_cards: state.info_cards.clone(),
            restrictions: state.restrictions,
            party_environment: state.party_environment,
            party_visible: state.party_visible,
            music: state.music.clone(),
            camp_open: self.camp_open,
            battle: state
                .battle
                .as_ref()
                .map(|battle| SavedBattle::capture(state, battle))
                .transpose()?,
            visual_playback: state.visual_playback.is_some(),
            pending: self
                .pending
                .as_ref()
                .map(|pending| SavedPending::capture(state, &self.area, pending, None))
                .transpose()?,
            aftermath: (state.battle.is_none() && state.battle_round.result_battle_id.is_some())
                .then(|| state.battle_round.clone()),
            source_revision: Some(source),
            activation: state
                .card_activation
                .as_ref()
                .map(|card| card_play::SavedActivation::capture(state, card))
                .transpose()?,
            selected_card: state.wsn_selected_card.clone(),
            captures,
        };
        serde_json::to_value(checkpoint).map_err(|error| error.to_string())
    }
}

fn validate_version(value: &Value) -> Result<(), String> {
    if value.get("format").is_some() && value["format"].as_str() != Some("next") {
        return Err("unsupported NEXT checkpoint version".into());
    }
    if !matches!(value["version"].as_u64(), Some(v) if v == 1 || v == u64::from(VERSION) || v == u64::from(CAPTURE_VERSION) || v == u64::from(ORDERED_CAPTURE_VERSION) || v == u64::from(PRESENTATION_VERSION))
    {
        return Err("unsupported NEXT checkpoint version".into());
    }
    Ok(())
}

pub(crate) fn inspect_next_checkpoint(value: &Value) -> Result<(), String> {
    validate_version(value)?;
    let saved: Checkpoint = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid NEXT checkpoint: {error}"))?;
    validate_presentation_version(&saved)?;
    crate::scenario_archive::validate_saved_reference(&saved.summary, saved.archive_member.as_deref(), saved.archive_revision.as_deref())
}

fn validate_presentation_version(saved: &Checkpoint) -> Result<(), String> {
    if (saved.version == PRESENTATION_VERSION) != (saved.pending.as_ref().is_some_and(SavedPending::has_presentation)
        || saved.captures.as_ref().is_some_and(crate::jpdc::SavedCaptures::has_cell_occurrences)) {
        return Err("invalid NEXT presentation checkpoint version".into());
    }
    Ok(())
}

pub(crate) fn resume_next(
    inn: Inn,
    enable_visual_playback: bool,
    checkpoint_playback: bool,
) -> Result<(Session, String, Value), String> {
    // Check the checkpoint version before decoding fields of this version.
    let value = inn
        .checkpoint()
        .ok_or("this inn has no saved NEXT adventure")?;
    validate_version(value)?;
    let mut checkpoint: Checkpoint = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid NEXT checkpoint: {error}"))?;
    validate_presentation_version(&checkpoint)?;
    let archive = crate::scenario_archive::saved(&checkpoint.summary, value.get("archive_member"), value.get("archive_revision"))?;
    if let Some(archive) = &archive { checkpoint.summary = archive.path().to_owned(); }
    checkpoint.inn_state.pin_skin_revision()?;
    if !checkpoint.summary.is_absolute() {
        return Err("expected an absolute scenario path in the NEXT checkpoint".into());
    }
    if checkpoint.version != PRESENTATION_VERSION && (matches!(
        checkpoint.version,
        CAPTURE_VERSION | ORDERED_CAPTURE_VERSION
    ) != checkpoint.captures.is_some()
        || (checkpoint.version == ORDERED_CAPTURE_VERSION)
            != checkpoint
                .captures
                .as_ref()
                .is_some_and(crate::jpdc::SavedCaptures::has_occurrences))
    {
        return Err("invalid JPDC NEXT checkpoint version".into());
    }
    let next_source = source_revision(&checkpoint.summary)?;
    if checkpoint.version >= VERSION && checkpoint.source_revision != Some(next_source) {
        return Err("NEXT scenario records have changed since the adventure was suspended".into());
    }
    let summary = scenario::inspect(&checkpoint.summary)?;
    if summary.format != crate::scenario::Format::Next {
        return Err("the saved scenario is not in NEXT format".into());
    }
    crate::inn::validate_party(&checkpoint.inn_state.party)?;
    checkpoint.inn_state.validate_adventurers()?;
    let party_size = checkpoint.status.len();
    if !(1..=6).contains(&party_size)
        || checkpoint
            .status
            .iter()
            .any(|status| status.level == 0 || status.hp() > status.max_hp())
        || checkpoint
            .member_names
            .as_ref()
            .is_some_and(|names| names.len() != party_size)
        || checkpoint
            .party_beasts
            .keys()
            .any(|&slot| usize::from(slot) >= party_size)
    {
        return Err("invalid party in NEXT checkpoint".into());
    }
    let members = checkpoint
        .inn_state
        .party
        .members
        .as_deref_mut()
        .unwrap_or_default();
    if members.len() != checkpoint.member_progress.len()
        || (!members.is_empty() && members.len() != party_size)
    {
        return Err("invalid member count in NEXT checkpoint".into());
    }
    for (member, progress) in members.iter_mut().zip(checkpoint.member_progress) {
        if member.skills.len() != progress.skill_uses.len() {
            return Err("invalid skill count in NEXT checkpoint".into());
        }
        member.classic_slot_coupons = progress.slot_coupons;
        for (skill, uses) in member.skills.iter_mut().zip(progress.skill_uses) {
            skill.remaining_uses = uses;
        }
    }
    let mut backpack_uses = checkpoint.backpack_skill_uses.into_iter();
    for card in &mut checkpoint.inn_state.party.backpack {
        if let BackpackCard::NextSkill(skill) = card {
            skill.remaining_uses = backpack_uses
                .next()
                .ok_or("invalid backpack skill count in NEXT checkpoint")?;
        }
    }
    if backpack_uses.next().is_some() {
        return Err("invalid backpack skill count in NEXT checkpoint".into());
    }
    let directory = checkpoint
        .summary
        .parent()
        .ok_or("missing NEXT scenario directory")?;
    let (area, _) = Area::load(directory, checkpoint.area)?;
    let mut state = EventState::next_area(
        &checkpoint.summary,
        &summary.title,
        &area,
        checkpoint.inn_state,
        checkpoint.status,
        checkpoint.member_names,
    );
    for (slot, cards) in checkpoint.party_beasts {
        let level = state.status[usize::from(slot)].level;
        state
            .party_beasts
            .insert(slot, restore_cards(cards, level, None)?);
    }
    for companion in checkpoint.companions {
        if companion.status.hp() > companion.status.max_hp() {
            return Err("invalid companion in NEXT checkpoint".into());
        }
        state
            .classic_companions
            .0
            .push(companion.restore(directory, None, false)?);
    }
    if let Some(battle) = checkpoint.battle {
        battle.restore(&mut state)?;
    }
    if let Some(aftermath) = checkpoint.aftermath {
        if state.battle.is_some() || aftermath.result_battle_id.is_none() {
            return Err("invalid NEXT checkpoint battle aftermath".into());
        }
        state.battle_round = aftermath;
    }
    state.visual_playback = (checkpoint.visual_playback || enable_visual_playback).then(Vec::new);
    if let Some(captures) = checkpoint.captures.take() {
        state.captures = captures.restore(&checkpoint.summary)?;
    }
    state.selected = match checkpoint.selected {
        Some(Selected::Party(slot)) if usize::from(slot) < party_size => checkpoint.selected,
        Some(Selected::Enemy(index))
            if state
                .battle
                .as_ref()
                .is_some_and(|battle| index < battle.enemies.len()) =>
        {
            checkpoint.selected
        }
        Some(Selected::Companion(id))
            if state.classic_companions.0.iter().any(|cast| cast.id == id) =>
        {
            checkpoint.selected
        }
        None => None,
        _ => return Err("invalid selection in NEXT checkpoint".into()),
    };
    // Only the idle-area resume corresponds to the legacy suspend semantics.
    // NEXT already evaluates saved background flags dynamically, so restoring
    // their initial values also rebuilds the visible menu/background on advance.
    if crate::debug_rng::get().is_none() && checkpoint.pending.is_none() && state.battle.is_none() && checkpoint.activation.is_none() {
        if let (Some(saved), Ok(defaults)) = (&mut checkpoint.variables, &summary.next_variables) {
            crate::scenario::reset_marked_resume_values(
                &mut saved.flags,
                &defaults.flags,
                |value, initial| value.value = initial.value,
            );
            crate::scenario::reset_marked_resume_values(
                &mut saved.steps,
                &defaults.steps,
                |value, initial| value.value = initial.value,
            );
        }
    }
    state.captures.checkpoint_playback = checkpoint_playback;
    state.variables = checkpoint.variables;
    state.backgrounds = checkpoint.backgrounds;
    state.moved_menu_cards = checkpoint.moved_menu_cards;
    state.info_cards = checkpoint.info_cards;
    state.restrictions = checkpoint.restrictions;
    state.party_environment = checkpoint.party_environment;
    state.party_visible = checkpoint.party_visible;
    state.play_music(&checkpoint.music);
    state.card_activation = checkpoint
        .activation
        .map(|card| card.restore(&mut state))
        .transpose()?;
    state.wsn_selected_card = checkpoint.selected_card;
    let pending = checkpoint
        .pending
        .map(|pending| pending.restore(&state, &area, None))
        .transpose()?;
    let mut session = Session {
        archive,
        state,
        next_source: Some(next_source),
        area,
        pending,
        inn: Some(inn),
        finished: false,
        camp_open: checkpoint.camp_open,
        party_wiped: false,
    };
    let result = if let Some(pending) = &session.pending {
        let mut view = pending
            .checkpoint_view
            .clone()
            .ok_or("missing NEXT interaction view")?;
        if let PendingInput::Capture(capture, _) = &pending.input {
            view.as_object_mut().unwrap().extend(capture.plan.view().as_object().unwrap().clone());
        }
        view["can_save"] = json!(!session.state.restrictions.save());
        session.state.captures.write_epoch(&mut view);
        if !checkpoint.music.is_empty() {
            view["bgm"] = json!([checkpoint.music]);
        }
        session.state.bgm.clear();
        view
    } else {
        session.advance(session.state.clone(), Vec::new())?
    };
    Ok((session, summary.title, result))
}

#[derive(Deserialize, Serialize)]
pub(crate) struct WsnFighters {
    companions: Vec<SavedCompanion>,
    party_beasts: HashMap<u8, Vec<SavedCard>>,
}

impl WsnFighters {
    pub(crate) fn capture(scene: &event::Scene) -> Result<Self, String> {
        Ok(Self {
            companions: scene
                .companions
                .0
                .iter()
                .map(SavedCompanion::capture)
                .collect::<Result<_, _>>()?,
            party_beasts: scene
                .party_beasts
                .iter()
                .map(|(&slot, beasts)| Ok::<_, String>((slot, capture_cards(beasts)?)))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(crate) fn restore(
        self,
        scene: &mut event::Scene,
        status: &[MemberStatus],
        directory: &Path,
    ) -> Result<(), String> {
        let path = scene.wsn_files.as_deref();
        scene.party_beasts = self
            .party_beasts
            .into_iter()
            .map(|(slot, beasts)| {
                let level = status
                    .get(usize::from(slot))
                    .ok_or("invalid WSN beast owner")?
                    .level;
                Ok::<_, String>((slot, restore_cards(beasts, level, path)?))
            })
            .collect::<Result<_, _>>()?;
        scene.companions.0 = self
            .companions
            .into_iter()
            .map(|companion| companion.restore(directory, path, true))
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}

/// The dialogue belongs to the battle runtime; the inn and area snapshot
/// beside this record carry the shared party and scene data.
#[derive(Deserialize, Serialize)]
pub(crate) struct AreaBattlePause {
    battle: Option<SavedBattle>,
    pending: Option<SavedPending>,
    aftermath: Option<BattleRound>,
    music: String,
    selection: Option<Selected>,
    scenario_ignition: bool,
    #[serde(default)]
    activation: Option<card_play::SavedActivation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect_targets: Option<event_effect::EffectTargets>,
}

impl Session {
    pub(crate) fn can_suspend_area_battle(&self, outer_effect: Option<&EventEffect>) -> bool {
        self.state.classic
            && !self.finished
            && !self.state.restrictions.save()
            && self.state.card_activation.as_ref().is_none_or(|card| {
                self.pending.is_some()
                    && card_play::SavedActivation::capture(&self.state, card).is_ok()
            })
            && (self.pending.is_some() || (self.state.effect_targets.is_none() && outer_effect.is_none()))
            && self
                .state
                .inn_state
                .party
                .members
                .as_ref()
                .is_some_and(|members| members.len() == self.state.status.len())
            && (self.state.battle.is_some()
                || (self.pending.is_some()
                    && (self.state.battle_round.result_battle_id.is_some()
                        || self.state.card_activation.is_some()
                        || self.state.effect_targets.is_some())))
            && self.pending.as_ref().is_none_or(|pending| {
                if matches!(pending.input, PendingInput::Capture(..)) {
                    self.state.captures.checkpoint_playback
                        && pending.frames.iter().all(|frame| {
                            FrameSource::capture(&self.area, &self.state, frame).is_some()
                                || matches!(frame.next, Some(Continuation::Effect(_)))
                        })
                } else { SavedPending::capture(&self.state, &self.area, pending, outer_effect).is_ok() }
            })
    }
}

impl AreaBattlePause {
    pub(crate) fn has_priority_history(&self) -> bool {
        self.battle.as_ref().is_some_and(|battle| battle.round.has_priority_history()) ||
            self.aftermath.as_ref().is_some_and(|round| round.has_priority_history())
    }

    pub(crate) fn has_field_policy(&self) -> bool {
        self.activation.as_ref().is_some_and(card_play::SavedActivation::has_field_policy)
    }
    pub(crate) fn has_runtime_charge(&self) -> bool {
        self.activation.as_ref().is_some_and(card_play::SavedActivation::has_runtime_charge)
    }

    pub(crate) fn has_presentation(&self) -> bool {
        self.pending.as_ref().is_some_and(SavedPending::has_presentation)
    }

    pub(crate) fn has_effects(&self) -> bool {
        self.effect_targets.is_some() || self.pending.as_ref().is_some_and(SavedPending::has_effects)
    }

    pub(crate) fn capture(session: &Session, outer_effect: Option<&EventEffect>) -> Result<Self, String> {
        if !session.can_suspend_area_battle(outer_effect) {
            return Err("the current battle interaction cannot be suspended safely".into());
        }
        let state = &session.state;
        Ok(Self {
            battle: state
                .battle
                .as_deref()
                .map(|battle| SavedBattle::capture(state, battle))
                .transpose()?,
            pending: session
                .pending
                .as_ref()
                .map(|pending| SavedPending::capture(state, &session.area, pending, outer_effect))
                .transpose()?,
            aftermath: (state.battle.is_none() && state.battle_round.result_battle_id.is_some())
                .then(|| state.battle_round.clone()),
            music: state.music.clone(),
            selection: state.selected,
            scenario_ignition: state.scenario_ignition,
            effect_targets: state.effect_targets.clone(),
            activation: state
                .card_activation
                .as_ref()
                .map(|card| card_play::SavedActivation::capture(state, card))
                .transpose()?,
        })
    }

    pub(crate) fn restore(
        self,
        path: &Path,
        title: &str,
        area_state: AreaState,
        outer_effect: Option<&EventEffect>,
    ) -> Result<(Session, Value), String> {
        // Creating an area card session only loads resources. Entering a battle
        // would execute its opening event and deal fresh hands; never do so.
        let mut session = Session::area_card_session(
            path,
            title,
            &area_state.scene,
            &self.music,
            area_state.inn_state,
            area_state.status,
        )?;
        let state = &mut session.state;
        if let Some(battle) = self.battle {
            battle.restore(state)?;
        }
        if let Some(aftermath) = self.aftermath {
            if state.battle.is_some()
                || aftermath.result_battle_id.is_none()
                || self.pending.is_none()
            {
                return Err("invalid battle aftermath in checkpoint".into());
            }
            state.battle_round = aftermath;
        } else if state.battle.is_none()
            && (self.pending.is_none() || (self.activation.is_none() && self.effect_targets.is_none()))
        {
            return Err("missing suspended battle or card event".into());
        }
        state.selected = match self.selection {
            Some(Selected::Party(slot)) if usize::from(slot) < state.status.len() => self.selection,
            Some(Selected::Enemy(slot))
                if state
                    .battle
                    .as_ref()
                    .is_some_and(|battle| slot < battle.enemies.len()) =>
            {
                self.selection
            }
            Some(Selected::Companion(id)) if state.classic_companions.get(id).is_some() => {
                self.selection
            }
            None => None,
            _ => return Err("invalid battle selection in checkpoint".into()),
        };
        state.scenario_ignition = self.scenario_ignition;
        if let Some(card) = &self.activation { card.validate_field_menu(&session.area, state)?; }
        state.card_activation = self
            .activation
            .map(|card| card.restore(state))
            .transpose()?;
        state.effect_targets = self.effect_targets;
        if state.effect_targets.is_some() && self.pending.is_none() {
            return Err("missing suspended effect event".into());
        }
        session.pending = self
            .pending
            .map(|pending| pending.restore(state, &session.area, outer_effect))
            .transpose()?;
        let mut view = if let Some(pending) = &session.pending {
            let mut view = pending.checkpoint_view.clone().ok_or("missing battle interaction view")?;
            if let PendingInput::Capture(capture, _) = &pending.input {
                view.as_object_mut().unwrap().extend(capture.plan.view().as_object().unwrap().clone());
            }
            view
        } else {
            session.advance(session.state.clone(), Vec::new())?
        };
        let state = &session.state;
        if state.wsn_files.is_some() || state.wsn_music.tracks().any(crate::wsn_audio::Playback::has_material) {
            view["audio"] = json!(state
                .wsn_music
                .tracks()
                .map(|track| crate::wsn_audio::Audio::bgm(track.clone()))
                .collect::<Vec<_>>());
        } else if !self.music.is_empty() {
            view["bgm"] = json!([self.music]);
        }
        view["can_save"] = json!(session.can_suspend_area_battle(outer_effect));
        Ok((session, view))
    }
}
