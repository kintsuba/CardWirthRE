use super::event_cards::{PartyRemovalReason, PocketRemoval};
use super::*;

#[derive(Clone)]
pub(super) struct CardSelection {
    pub(super) materials: Option<event::owned_materials::MaterialSet>,
    pub(super) effect: CardEffect,
    pub(super) wsn: Option<WsnCardScope>,
    pub(super) events: Vec<Roots>,
    pub(super) level: i32,
    pub(super) skill: bool,
    pub(super) name: String,
}

#[derive(Clone)]
pub(super) struct WsnCardScope {
    pub(super) scenario: Option<[String; 2]>,
    pub(super) origin: Option<PathBuf>,
    pub(super) materials: Option<event::owned_materials::MaterialSet>,
    pub(super) local: Option<crate::wsn_variables::Local>,
    pub(super) invocation: Option<Rc<[LifeStatus]>>,
    pub(super) remove_unconscious: bool,
    pub(super) auto_noeffect: Vec<(usize, MotionElement)>,
    pub(super) scaled_images: bool,
}

pub(super) fn bind_owned_materials(card: &mut CardSelection, materials: &event::owned_materials::MaterialSet) {
    card.materials = Some(materials.clone());
    if let Some(scope) = &mut card.wsn {
        scope.materials = Some(materials.clone());
    }
    bind_effect_materials(&mut card.effect, materials);
}

fn bind_effect_materials(effect: &mut CardEffect, materials: &event::owned_materials::MaterialSet) {
    use event_effect::{CharacterMotion, EffectSound};
    for sound in [&mut effect.sound, &mut effect.effect_sound] {
        if let Some(EffectSound::Path(path)) = sound {
            *sound = Some(match materials.get(path) {
                Some(data) => EffectSound::Embedded(data.into()),
                None => EffectSound::Shared(path.clone()),
            });
        }
    }
    if let Some(motions) = &mut effect.motions {
        for motion in motions {
            if let CharacterMotion::Summon(beasts) = &mut motion.motion {
                for beast in Rc::make_mut(beasts) {
                    bind_owned_materials(&mut beast.selection, materials);
                }
            }
        }
    }
}

pub(crate) fn capture_binary_materials(directory: &Path, data: &[u8], kind: u8) -> Result<event::owned_materials::MaterialSet, String> {
    let mut materials = event::owned_materials::MaterialSet::default();
    let mut capture = |path: &str| materials.keep(path, |name, limit|
        event::owned_materials::read_local(directory, name, limit));
    if data.first() == Some(&kind) {
        let card = classic_binary::read_card(&mut &data[..], kind, 1)?;
        collect_card_materials(&card.selection.effect, &card.selection.events, &mut capture)?;
    } else {
        match kind {
            3 => {
                let definition = ItemUse::read(data)?;
                collect_card_materials(&definition.effect, &definition.events, &mut capture)?;
            }
            5 => {
                let definition = read_skill(data)?;
                collect_card_materials(&definition.effect, &definition.events, &mut capture)?;
            }
            6 => {
                let (_, card) = read_beast_record(&mut &data[..], 0)?;
                collect_card_materials(&card.selection.effect, &card.selection.events, &mut capture)?;
            }
            _ => return Err("unknown retained card type".into()),
        }
    }
    Ok(materials)
}

fn collect_card_materials(effect: &CardEffect, events: &[Roots], capture: &mut impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
    use event_effect::{CharacterMotion, EffectSound};
    fn sound(sound: &Option<EffectSound>, capture: &mut impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        if let Some(EffectSound::Path(path)) = sound { capture(path)?; }
        Ok(())
    }
    fn motions(motions: &[event_effect::AttributedMotion], capture: &mut impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        for motion in motions {
            if let CharacterMotion::Summon(beasts) = &motion.motion {
                for beast in beasts.iter() {
                    collect_card_materials(&beast.selection.effect, &beast.selection.events, capture)?;
                }
            }
        }
        Ok(())
    }
    sound(&effect.sound, capture)?;
    sound(&effect.effect_sound, capture)?;
    if let Some(owned_motions) = &effect.motions { motions(owned_motions, capture)?; }
    let mut stack: Vec<_> = events.iter().flat_map(|roots| roots.iter()).collect();
    while let Some(node) = stack.pop() {
        match &node.action {
            Action::Message { portrait, .. } => capture(portrait)?,
            Action::Music(path) | Action::Sound(path) => capture(path)?,
            Action::WsnAudio(audio) => capture(&audio.playback.path)?,
            Action::CharacterEffect { sound: cue, motions: embedded, .. } => {
                sound(cue, capture)?;
                motions(embedded, capture)?;
            },
            _ => (),
        }
        stack.extend(node.children.iter());
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct CombatCard {
    pub(super) identity: Rc<()>,
    pub(super) selection: CardSelection,
    pub(super) description: String,
    pub(super) uses: Option<u32>,
    pub(super) limit: Option<u32>,
    pub(super) price: i64,
    pub(super) attached: bool,
    pub(super) saved_attachment: Option<SavedAttachment>,
    pub(super) checkpoint_source: Option<CardSource>,
    pub(super) premium: bool,
    pub(super) rarity: Option<u8>,
    pub(super) owner_enhancements: [i32; 3],
    pub(super) authored_by: Option<[String; 2]>,
}

#[derive(Clone)]
pub(super) enum SavedAttachment {
    Classic(Rc<[u8]>),
    Next(Rc<[u8]>),
    Wsn(BackpackItem),
}

impl CombatCard {
    pub(super) fn numeric_view(&self) -> Value {
        let mut view = self.selection.effect.numeric_view();
        view["owner_enhancements"] = json!(self.owner_enhancements);
        view["price"] = json!(self.price);
        view["max_uses"] = json!(self.limit);
        view
    }

    pub(super) fn new_instance(&self) -> Self {
        let mut card = self.clone();
        card.identity = Rc::new(());
        if let Some(local) = card
            .selection
            .wsn
            .as_mut()
            .and_then(|scope| scope.local.as_mut())
        {
            local.identity = Rc::new(());
        }
        card
    }

    pub(super) fn matches_identity(&self, name: &str, description: &str) -> bool {
        self.selection.name == name && self.description == description
    }

    pub(super) fn has_keycode(&self, keycode: &str) -> bool {
        self.selection.name == keycode
            || self
                .selection
                .effect
                .keycodes
                .iter()
                .any(|code| code == keycode)
    }

    pub(super) fn available(&self) -> bool {
        self.uses != Some(0) && self.selection.effect.check_supported().is_ok()
    }

    pub(super) fn exhausted_beast(&self) -> bool {
        self.uses == Some(0)
            && !(self.attached
                && self
                    .selection
                    .effect
                    .keycodes
                    .iter()
                    .any(|keycode| keycode == RECYCLE_KEYCODE))
    }

    pub(super) fn beast_invokes(&self, status: &MemberStatus) -> bool {
        self.available()
            && self
                .selection
                .wsn
                .as_ref()
                .and_then(|wsn| wsn.invocation.as_deref())
                .map_or_else(
                    || status.matches_life_status(LifeStatus::Alive),
                    |conditions| {
                        conditions
                            .iter()
                            .any(|&condition| status.matches_life_status(condition))
                    },
                )
    }

    pub(super) fn beast_removes(&self, status: &MemberStatus) -> bool {
        self.selection
            .wsn
            .as_ref()
            .map_or(true, |wsn| wsn.remove_unconscious)
            && status.matches_life_status(LifeStatus::Unconscious)
    }

    pub(super) fn spend(&mut self) {
        if let Some(uses) = &mut self.uses {
            *uses = uses.saturating_sub(1);
        }
    }
}

// A runtime card can disappear or change pocket position while its event is
// running. A pending charge follows the instance, not its name or old index.
// Only the current pocket position is serialized; legacy saves have already paid.
#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) enum RuntimePocket {
    Item,
    Skill,
    Beast,
}

#[derive(Clone)]
pub(super) struct RuntimeCharge {
    pocket: RuntimePocket,
    identity: Rc<()>,
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
struct SavedRuntimeCharge {
    pocket: RuntimePocket,
    index: usize,
}

impl RuntimeCharge {
    pub(super) fn new(pocket: RuntimePocket, stored: &CombatCard) -> Self {
        Self { pocket, identity: stored.identity.clone() }
    }

    fn position(&self, state: &EventState, actor: Selected) -> Option<SavedRuntimeCharge> {
        let index = state.runtime_pocket(actor, self.pocket)?.iter().position(|card|
            Rc::ptr_eq(&card.identity, &self.identity) && card.uses != Some(0))?;
        Some(SavedRuntimeCharge { pocket: self.pocket, index })
    }
}

#[derive(Clone)]
pub(super) struct CardActivation {
    pub(super) in_use_card: Option<WsnSelectedCard>,
    pub(super) materials: Option<event::owned_materials::MaterialSet>,
    actor: Selected,
    pub(super) targets: event_effect::EffectTargets,
    effect: CardEffect,
    prior_selection: Option<Selected>,
    log: Value,
    field: Option<(&'static str, usize, usize)>,
    pub(super) interrupted: bool,
    skip_party_charge: bool,
    menu_target: Option<usize>,
    menu_checked: bool,
    // Some(false): Reboot's opt-out is active, no qualifying action yet.
    noeffect_changed: Option<bool>,
    misfire: bool,
    skill: bool,
    global_checked: bool,
    target_checked: Option<Selected>,
    keycodes: Vec<String>,
    outcomes: Vec<Value>,
    healed: u32,
    damage: u32,
    charge: Option<(usize, usize, bool)>,
    pub(super) runtime_charge: Option<RuntimeCharge>,
    pub(super) wsn_scope: Option<WsnCardScope>,
    pub(super) foreign_wsn: bool,
    pub(super) next_source: Option<CheckpointCard>,
    pub(super) next_roots: Option<Roots>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(super) enum CheckpointCard {
    Item(EquippedItem),
    Runtime(CardSource),
    Wsn {
        kind: SavedWsnKind,
        data: event::WsnItem,
        origin: PathBuf,
        linked_revision: Option<u64>,
    },
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) enum SavedWsnKind {
    Item,
    Skill,
    Beast,
}

impl SavedWsnKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Item => "ItemCard",
            Self::Skill => "SkillCard",
            Self::Beast => "BeastCard",
        }
    }
}

impl CheckpointCard {
    fn wsn(kind: SavedWsnKind, data: &event::WsnItem, origin: &Path) -> Result<Self, String> {
        Ok(Self::Wsn {
            kind,
            data: data.clone(),
            origin: origin.to_owned(),
            linked_revision: linked_wsn_revision(data, origin)?,
        })
    }

    fn verify_source(&self) -> Result<(), String> {
        if let Self::Wsn {
            data,
            origin,
            linked_revision,
            ..
        } = self
        {
            if linked_wsn_revision(data, origin)? != *linked_revision {
                return Err("linked WSN card records changed since the card was played".into());
            }
        }
        Ok(())
    }
}

fn linked_wsn_revision(data: &event::WsnItem, origin: &Path) -> Result<Option<u64>, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    fn linked_ids(xml: &str) -> Result<Vec<i32>, String> {
        let doc = crate::wsn::parse(xml, "linked WSN card")?;
        doc.root_element()
            .descendants()
            .filter_map(|node| {
                if !node.has_tag_name("LinkId") {
                    return None;
                }
                match node.text().unwrap_or_default().trim() {
                    "" | "0" => None,
                    id => Some(
                        id.parse::<i32>()
                            .map_err(|_| "invalid WSN card link in checkpoint".into()),
                    ),
                }
            })
            .collect()
    }
    let mut pending = linked_ids(&data.xml)?;
    if pending.is_empty() {
        return Ok(None);
    }
    // A card link inside a motion resolves a BeastCard. Lookup uses the
    // same bounded, path-checked resource index as the running adventure.
    let files = crate::wsn::Files::open(origin)?;
    let mut records = BTreeMap::new();
    let mut remaining = 128 * 1024 * 1024;
    while let Some(id) = pending.pop() {
        if records.contains_key(&id) {
            continue;
        }
        let (path, xml) = files
            .resource("BeastCard", id)?
            .ok_or("missing linked WSN checkpoint card")?;
        if xml.len() > remaining || records.len() >= 4096 {
            return Err("linked WSN records exceed checkpoint size limit".into());
        }
        remaining -= xml.len();
        pending.extend(linked_ids(&xml)?);
        records.insert(id, (path, xml));
    }
    let mut hasher = DefaultHasher::new();
    records.hash(&mut hasher);
    Ok(Some(hasher.finish()))
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct SavedActivation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    in_use_card: Option<WsnSelectedCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    materials: Option<event::owned_materials::MaterialSet>,
    source: CheckpointCard,
    actor: Selected,
    targets: event_effect::EffectTargets,
    prior_selection: Option<Selected>,
    log: Value,
    field: Option<(bool, usize, usize)>,
    interrupted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    skip_party_charge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_target: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    menu_checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    noeffect_changed: Option<bool>,
    misfire: bool,
    skill: bool,
    global_checked: bool,
    target_checked: Option<Selected>,
    keycodes: Vec<String>,
    outcomes: Vec<Value>,
    healed: u32,
    damage: u32,
    charge: Option<(usize, usize, bool)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime_charge: Option<SavedRuntimeCharge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_local: Option<crate::wsn_variables::SavedValues>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_beast_slot: Option<usize>,
    #[serde(default)]
    foreign_wsn: bool,
}

impl SavedActivation {
    pub(super) fn has_field_policy(&self) -> bool {
        self.menu_target.is_some() || self.noeffect_changed.is_some()
    }
    pub(super) fn validate_field_menu(&self, area: &Area, state: &EventState) -> Result<(), String> {
        if let Some(id) = self.menu_target {
            if area.field_menu_events(state)?.get(id).is_none() {
                return Err("invalid checkpoint menu card target".into());
            }
        }
        Ok(())
    }

    pub(super) fn has_runtime_charge(&self) -> bool {
        self.runtime_charge.is_some()
    }

    pub(super) fn capture(state: &EventState, card: &CardActivation) -> Result<Self, String> {
        let source = card
            .next_source
            .clone()
            .ok_or("missing NEXT source for active card")?;
        source.verify_source()?;
        let local = card
            .wsn_scope
            .as_ref()
            .and_then(|scope| scope.local.as_ref());
        let wsn_beast_slot =
            if let (Some(local), Selected::Party(slot), None) = (local, card.actor, card.charge) {
                state.party_beasts.get(&slot).and_then(|beasts| {
                    beasts
                        .iter()
                        .position(|candidate| !candidate.exhausted_beast() && same_local_card(candidate, local))
                })
            } else {
                None
            };
        let runtime_charge = card.runtime_charge.as_ref().and_then(|charge| charge.position(state, card.actor));
        let mut in_use_card = card.in_use_card.clone();
        if card.runtime_charge.is_some() {
            if let Some(used) = &mut in_use_card {
                used.source = runtime_charge.map(|position| {
                    let slot = position.index as u32;
                    let name = used.name.as_str().into();
                    match position.pocket {
                        RuntimePocket::Item => BattleCard::Item { slot, name },
                        RuntimePocket::Skill => BattleCard::Skill { slot, name },
                        RuntimePocket::Beast => BattleCard::Beast { slot, name },
                    }
                });
            }
        }
        if local.is_some() && card.charge.is_none() && wsn_beast_slot.is_none()
            && card.runtime_charge.is_none()
            && !in_use_card.as_ref().is_some_and(|card| card.source.is_none()) {
            return Err("cannot restore this card-local variable owner".into());
        }
        let field = match card.field {
            Some((kind, slot, index)) if matches!(kind, "item_used" | "skill_used") => {
                Some((kind == "item_used", slot, index))
            }
            Some(_) => return Err("unsupported NEXT card continuation".into()),
            None => None,
        };
        Ok(Self {
            source,
            in_use_card,
            materials: card.materials.clone(),
            actor: card.actor,
            targets: card.targets.clone(),
            prior_selection: card.prior_selection,
            log: card.log.clone(),
            field,
            interrupted: card.interrupted,
            skip_party_charge: card.skip_party_charge,
            menu_target: card.menu_target,
            menu_checked: card.menu_checked,
            noeffect_changed: card.noeffect_changed,
            misfire: card.misfire,
            skill: card.skill,
            global_checked: card.global_checked,
            target_checked: card.target_checked,
            keycodes: card.keycodes.clone(),
            outcomes: card.outcomes.clone(),
            healed: card.healed,
            damage: card.damage,
            charge: card.charge,
            runtime_charge,
            wsn_local: local.map(crate::wsn_variables::Local::values),
            wsn_beast_slot,
            foreign_wsn: card.foreign_wsn,
        })
    }

    pub(super) fn restore(self, state: &mut EventState) -> Result<CardActivation, String> {
        if self.has_field_policy() && (self.field.is_none() || state.battle.is_some())
            || self.menu_checked && self.menu_target.is_none()
            || self.menu_checked && !self.global_checked {
            return Err("invalid field card checkpoint policy".into());
        }
        if !matches!(self.actor, Selected::Enemy(_))
            && self.in_use_card.as_ref().is_some_and(|card| matches!(card.source, Some(BattleCard::Action(7))))
        {
            return Err("checkpoint contains a prohibited party runaway action".into());
        }

        let valid = |selected: Selected| match selected {
            Selected::Party(slot) => usize::from(slot) < state.status.len(),
            Selected::Enemy(index) => state
                .battle
                .as_ref()
                .is_some_and(|battle| index < battle.enemies.len()),
            Selected::Companion(id) => state.classic_companions.get(id).is_some(),
        };
        if !valid(self.actor)
            || !self.prior_selection.is_none_or(valid)
            || !self.target_checked.is_none_or(valid)
            || !self.targets.event_target.is_none_or(valid)
            || !self
                .targets
                .pending
                .iter()
                .chain(&self.targets.excluded)
                .copied()
                .all(valid)
        {
            return Err("invalid NEXT active card fighter".into());
        }
        if let Some((slot, index, item)) = self.charge {
            if !state
                .inn_state
                .party
                .members
                .as_ref()
                .and_then(|members| members.get(slot))
                .is_some_and(|member| {
                    index
                        < if item {
                            member.items.len()
                        } else {
                            member.skills.len()
                        }
                })
            {
                return Err("invalid NEXT active card pocket".into());
            }
        }
        self.source.verify_source()?;
        let level = state.card_status(self.actor)?.level;
        let (mut effect, roots, mut scope) = match &self.source {
            CheckpointCard::Item(item) => {
                let def = ItemUse::for_equipped(item)?;
                (def.effect, def.events.into_iter().next(), None)
            }
            CheckpointCard::Runtime(source) => {
                let card = next_checkpoint::restore_activation_card(
                    source.clone(),
                    level,
                    state.wsn_files.as_deref(),
                )?
                .selection;
                let mut effect=card.effect;
                if matches!(self.in_use_card.as_ref().map(|c|c.kind),Some(wsn_keycode::Kind::Action)){
                    for sound in [&mut effect.sound,&mut effect.effect_sound]{
                        if let Some(EffectSound::Path(path))=sound{*sound=Some(EffectSound::Shared(path.clone()));}
                    }
                }
                (effect, card.events.into_iter().next(), card.wsn)
            }
            CheckpointCard::Wsn {
                kind, data, origin, ..
            } => {
                let card = wsn_content::read_owned_card(data, origin, kind.tag(), level)?.selection;
                (card.effect, card.events.into_iter().next(), card.wsn)
            }
        };
        if let Some(materials) = &self.materials {
            materials.validate()?;
            bind_effect_materials(&mut effect, materials);
        }
        effect.check_supported()?;
        let runtime_card = if let Some(position) = self.runtime_charge {
            if state.wsn_files.is_none() {
                return Err("runtime charge requires a WSN battle".into());
            }
            let stored = state.runtime_pocket(self.actor, position.pocket)
                .and_then(|cards| cards.get(position.index))
                .filter(|card| card.uses != Some(0))
                .ok_or("invalid active runtime card pocket")?;
            let kind = match position.pocket {
                RuntimePocket::Item => wsn_keycode::Kind::Item,
                RuntimePocket::Skill => wsn_keycode::Kind::Skill,
                RuntimePocket::Beast => wsn_keycode::Kind::Beast,
            };
            if self.charge.is_some() || !self.in_use_card.as_ref().is_some_and(|card|
                card.owner == Some(self.actor) && card.kind == kind && card.name == stored.selection.name) {
                return Err("invalid active runtime card identity".into());
            }
            Some((position.pocket, stored))
        } else { None };
        let runtime_charge = runtime_card.map(|(pocket, stored)| RuntimeCharge::new(pocket, stored));
        // resume_card closes the card-local scope before the first global or
        // target ignition. A subsequent checkpoint may still have a pending
        // charge, but must not reopen or demand those already saved variables.
        if self.global_checked && self.wsn_local.is_none() {
            scope = None;
        }
        let local = scope.as_mut().and_then(|scope| scope.local.as_mut());
        match (local, self.wsn_local) {
            (Some(local), Some(values)) => {
                local.apply(&values);
                if let Some((_, stored)) = runtime_card {
                    let bound = stored.selection.wsn.as_ref().and_then(|scope| scope.local.as_ref())
                        .ok_or("missing active runtime card local variables")?;
                    local.identity = bound.identity.clone();
                } else if let Some(index) = self.wsn_beast_slot {
                    let Selected::Party(slot) = self.actor else {
                        return Err("invalid active WSN beast owner".into());
                    };
                    let bound = state
                        .party_beasts
                        .get(&slot)
                        .and_then(|beasts| beasts.get(index))
                        .and_then(|card| card.selection.wsn.as_ref())
                        .and_then(|scope| scope.local.as_ref())
                        .ok_or("missing active WSN beast instance")?;
                    local.identity = bound.identity.clone();
                }
            }
            (None, None) if self.wsn_beast_slot.is_none() => {}
            _ => return Err("invalid active WSN card local variables".into()),
        }
        if self.menu_target.is_some() && !matches!(effect.target, 3 | 4) {
            return Err("invalid checkpoint menu card effect target".into());
        }
        Ok(CardActivation {
            in_use_card: self.in_use_card,
            materials: self.materials.or_else(|| scope.as_ref().and_then(|scope| scope.materials.clone())),
            actor: self.actor,
            targets: self.targets,
            effect,
            prior_selection: self.prior_selection,
            log: self.log,
            field: self.field.map(|(item, slot, index)| {
                (if item { "item_used" } else { "skill_used" }, slot, index)
            }),
            interrupted: self.interrupted,
            skip_party_charge: self.skip_party_charge,
            menu_target: self.menu_target,
            menu_checked: self.menu_checked,
            noeffect_changed: self.noeffect_changed,
            misfire: self.misfire,
            skill: self.skill,
            global_checked: self.global_checked,
            target_checked: self.target_checked,
            keycodes: self.keycodes,
            outcomes: self.outcomes,
            healed: self.healed,
            damage: self.damage,
            charge: self.charge,
            runtime_charge,
            wsn_scope: scope,
            foreign_wsn: self.foreign_wsn,
            next_source: Some(self.source),
            next_roots: roots,
        })
    }
}

impl CardActivation {
    pub(super) fn mark_change(&mut self) {
        if let Some(changed) = &mut self.noeffect_changed { *changed = true; }
    }
    fn finish_target(&mut self, target: Selected) {
        self.targets.pending.retain(|&pending| pending != target);
        self.target_checked = None;
    }

    pub(super) fn targets(&self) -> impl Iterator<Item = Selected> + '_ {
        self.targets.pending.iter().copied()
    }

    pub(super) fn actor(&self) -> Selected {
        self.actor
    }

    pub(super) fn name(&self) -> Option<&str> {
        self.keycodes.last().map(String::as_str)
    }

    pub(super) fn fighter_left(&mut self, fighter: Selected) {
        self.interrupted |= self.actor == fighter;
        if self.prior_selection == Some(fighter) {
            self.prior_selection = None;
        }
    }

    pub(super) fn actor_is(&self, fighter: Selected) -> bool {
        self.actor == fighter
    }

    pub(super) fn break_effect(&mut self, consume: bool) {
        self.interrupted = true;
        self.skip_party_charge |= !consume;
    }

    pub(super) fn charge_to(&mut self, slot: usize, index: usize, item: bool) {
        self.charge = Some((slot, index, item));
    }

    // Match the active header separately from the pending charge. The event
    // may keep referring to its original card even after it has been lost.
    pub(super) fn runtime_pocket_removed(
        &mut self, owner: Selected, kind: wsn_keycode::Kind, index: usize, compact: bool,
    ) {
        if self.runtime_charge.is_none() { return; }
        let Some(card) = self.in_use_card.as_mut() else { return; };
        if card.owner != Some(owner) || card.kind != kind { return; }
        let slot = match card.source.as_mut() {
            Some(BattleCard::Item { slot, .. } | BattleCard::Skill { slot, .. } |
                BattleCard::Beast { slot, .. }) => slot,
            _ => return,
        };
        if *slot as usize == index {
            card.source = None;
        } else if compact && *slot as usize > index {
            *slot -= 1;
        }
    }

    pub(super) fn pocket_card_removed(
        &mut self,
        member: usize,
        removal: PocketRemoval,
        reason: PartyRemovalReason,
    ) {
        self.charge = reason.charge_after(removal, member, self.charge);
        if let Some(card) = &mut self.in_use_card {
            if card.owner == Some(Selected::Party(member as u8)) {
                let index = match card.source.as_mut() {
                    Some(BattleCard::Skill {slot,..}) => removal.rebase(super::event_cards::PocketKind::Skill, *slot as usize).map(|index| (slot,index)),
                    Some(BattleCard::Item {slot,..}) => removal.rebase(super::event_cards::PocketKind::Item, *slot as usize).map(|index| (slot,index)),
                    _ => return,
                };
                if let Some((slot,index)) = index { *slot = index as u32; }
                else { card.source = None; }
            }
        }
    }
}

impl Session {
    pub(super) fn play_field_card(
        &mut self,
        mut state: EventState,
        slot: usize,
        index: usize,
        item: bool,
        target: Option<Selected>,
        menu_target: Option<usize>,
        spend_noeffect: bool,
    ) -> Result<Value, String> {
        let actor = Selected::Party(slot as u8);
        if !state.status[slot].matches_life_status(LifeStatus::Active)
            || state.fighter_reversed(actor)
        {
            return Err("member cannot act".into());
        }
        let card = if item {
            state.item_card(slot, index)?
        } else {
            state.skill_card(slot, index)?
        };
        let targets = if let Some(id) = menu_target {
            if !state.classic || card.effect.check_supported().is_err() || !matches!(card.effect.target, 3 | 4)
                || !state.field_menu_visible(&self.area, id)? {
                return Err("invalid or hidden menu card target".into());
            }
            Vec::new()
        } else { state.card_targets(actor, &card.effect, target)? };
        let field = if item { "item_used" } else { "skill_used" };
        let roots = state.begin_card(
            actor,
            card,
            targets,
            json!({}),
            Some((field, slot, index)),
            None,
        )?;
        let activation = state.card_activation.as_mut().unwrap();
        activation.charge_to(slot, index, item);
        activation.menu_target = menu_target;
        if state.classic && !spend_noeffect { activation.noeffect_changed = Some(activation.misfire); }
        self.advance(state, vec![Frame::entry(roots)])
    }
}

impl EventState {
    pub(super) fn item_card(&self, member: usize, index: usize) -> Result<CardSelection, String> {
        let item = self
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members[member].items.get(index))
            .ok_or("unknown equipped NEXT item")?;
        if let EquippedItem::Classic(item) = item {
            if item.wsn.is_some() {
                let mut card = read_stored_item(item)?;
                card.uses = item.remaining_uses.or(card.uses);
                if !card.available() {
                    card.selection.effect.check_supported()?;
                    return Err("the item has no uses left".into());
                }
                return Ok(card.selection);
            }
        }
        let definition = ItemUse::for_equipped(item)?;
        definition.check_available(item.remaining_uses())?;
        let materials = match item {
            EquippedItem::Classic(item) => item.materials.clone(),
            EquippedItem::Next(item) => item.materials.clone(),
        };
        Ok(CardSelection {
            materials: Some(materials.unwrap_or_default()),
            wsn: None,
            effect: definition.effect,
            events: definition.events,
            level: 0,
            skill: false,
            name: item.name().to_owned(),
        })
    }

    pub(super) fn skill_card(&self, member: usize, index: usize) -> Result<CardSelection, String> {
        let skill = self
            .inn_state
            .party
            .members
            .as_ref()
            .and_then(|members| members[member].skills.get(index))
            .ok_or("unknown equipped NEXT skill")?;
        if skill.remaining_uses.unwrap_or(0) == 0 {
            return Err("the skill has no uses left".into());
        }
        if let Some(wsn) = &skill.wsn {
            let card = wsn_content::read_owned_card(
                wsn,
                &skill.origin,
                "SkillCard",
                self.status[member].level,
            )?;
            card.selection.effect.check_supported()?;
            return Ok(card.selection);
        }
        let mut definition = read_skill(&skill.wid)?;
        let materials = skill.materials.clone().unwrap_or_default();
        bind_effect_materials(&mut definition.effect, &materials);
        definition.effect.check_supported()?;
        Ok(CardSelection {
            materials: Some(materials),
            wsn: None,
            effect: definition.effect,
            events: definition.events,
            level: definition.level,
            skill: true,
            name: definition.name,
        })
    }

    fn spend_party_card(&mut self, slot: usize, index: usize, item: bool) -> Result<(), String> {
        if item {
            return self.spend_item(slot, index);
        }
        let skill = &mut self.inn_state.party.members.as_mut().unwrap()[slot].skills[index];
        if let Some(uses) = &mut skill.remaining_uses {
            *uses = uses.saturating_sub(1);
        }
        Ok(())
    }

    fn field_menu_visible(&mut self, area: &Area, id: usize) -> Result<bool, String> {
        let menu = area.field_menu_events(self)?.get(id).ok_or("unknown menu card target")?;
        Ok(menu.flag.is_empty() || self.variables()?.flags.get(&menu.flag).is_none_or(|flag| flag.value))
    }

    pub(super) fn card_targets(
        &mut self,
        actor: Selected,
        effect: &CardEffect,
        target: Option<Selected>,
    ) -> Result<Vec<Selected>, String> {
        let kind = effect.target(self.battle.is_some())?;
        match (effect.target, kind, target) {
            (0, _, None) => return Ok(Vec::new()),
            (1, _, None) => return Ok(vec![actor]),
            (_, "none", Some(_)) | (_, "ally" | "enemy" | "either", None) => {
                return Err("invalid card target".into())
            }
            _ => {}
        }
        let mut targets = self.card_candidates(actor, effect.target)?;
        if let Some(target) = target {
            if !targets.contains(&target) {
                return Err("invalid card target".into());
            }
            targets = vec![target];
        }
        Ok(targets)
    }

    pub(super) fn card_candidates(&mut self, actor: Selected, target: u8) -> Result<Vec<Selected>, String> {
        let same_side =
            |fighter| matches!(actor, Selected::Enemy(_)) == matches!(fighter, Selected::Enemy(_));
        let in_scope = |fighter| match target {
            2 => same_side(fighter),
            3 => !same_side(fighter),
            4 => true,
            _ => false,
        };
        let mut targets: Vec<_> = (0..self.party_size).map(Selected::Party).collect();
        if let Some(battle) = self.battle.clone() {
            for (index, enemy) in battle.enemies.iter().enumerate() {
                if self.enemy_visible(index, enemy)? {
                    targets.push(Selected::Enemy(index));
                }
            }
        }
        targets.retain(|&fighter| {
            in_scope(fighter) && !self.fighter_vanished(fighter) && !self.fighter_reversed(fighter)
        });
        Ok(targets)
    }

    pub(super) fn auto_card_target(
        &mut self,
        actor: Selected,
        card: &CardSelection,
    ) -> Result<Option<Option<Selected>>, String> {
        let effect = &card.effect;
        if effect.target == 0 {
            return Ok((!card.events.is_empty()).then_some(None));
        }
        let candidates = if effect.target == 1 {
            vec![actor]
        } else {
            self.card_candidates(actor, effect.target)?
        };
        let mut targets = Vec::new();
        let motions = effect.motions.as_deref().unwrap_or_default();
        for target in candidates {
            let status = self.card_status(target)?;
            let effective = motions.iter().any(|motion| match motion.motion {
                CharacterMotion::Heal(_)
                | CharacterMotion::FullHeal
                | CharacterMotion::WsnLifeRoll { action: 0, .. }
                | CharacterMotion::WsnResolvedLife { action: 0, .. }
                | CharacterMotion::LevelRatio { action: 0, .. } => status.hp() < status.max_hp(),
                CharacterMotion::Summon(_) if card.wsn.is_some() => {
                    event_effect::can_apply_motion(&motion.motion, status)
                }
                _ => status.matches_life_status(LifeStatus::Alive),
            });
            if effective {
                targets.push(target);
            }
        }
        if targets.is_empty() {
            return Ok(None);
        }
        if effect.all || effect.target == 1 {
            return Ok(Some(None));
        }
        Ok(Some(Some(
            targets[random_below(targets.len() as u32) as usize],
        )))
    }

    pub(super) fn card_status(&mut self, fighter: Selected) -> Result<&MemberStatus, String> {
        Ok(match fighter {
            Selected::Party(slot) => &self.status[usize::from(slot)],
            Selected::Enemy(_) | Selected::Companion(_) => &self.cast_state(fighter)?.status,
        })
    }

    pub(super) fn begin_card(
        &mut self,
        actor: Selected,
        card: CardSelection,
        targets: Vec<Selected>,
        log: Value,
        field: Option<(&'static str, usize, usize)>,
        battle_card: Option<&BattleCard>,
    ) -> Result<Roots, String> {
        let status = self.card_status(actor)?;
        let dice = 2 + random_below(6) + random_below(6);
        let misfire = (card.effect.spell && status.condition_turns(TimedCondition::Silence) > 0)
            || (matches!(
                card.effect.attribute,
                Some(EffectAttribute::Magic | EffectAttribute::PhysicalMagic)
            ) && status.condition_turns(TimedCondition::AntiMagic) > 0)
            || (card.level > 0
                && dice != 12
                && (dice as i32) < card.level - i32::from(status.level) - 1);
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("card_activation",json!({"actor":crate::debug_trace::target_id(Some(actor)),"card":card.name,"targets":targets.iter().map(|t|crate::debug_trace::target_id(Some(*t))).collect::<Vec<_>>(),"roll":dice,"misfire":misfire,"card_level":card.level,"actor_level":status.level}));}
        if let Some(sound) = &card.effect.sound {
            self.play_effect_sound(sound);
        }
        use wsn_keycode::Kind;

        let kind = if matches!(battle_card, Some(BattleCard::Action(_))) {
            Kind::Action
        } else if matches!(battle_card, Some(BattleCard::Beast { .. })) {
            Kind::Beast
        } else if card.skill {
            Kind::Skill
        } else {
            Kind::Item
        };
        let field_card = field.map(|(_, _, index)| {
            let slot = index as u32;
            let name = card.name.as_str().into();
            if card.skill {
                BattleCard::Skill { slot, name }
            } else {
                BattleCard::Item { slot, name }
            }
        });
        let mut selected_card = WsnSelectedCard::from_selection(&card, kind)
            .held(actor, battle_card.or(field_card.as_ref()));
        let remember = card.wsn.is_some() || self.wsn_files.is_some();
        let cue_visible = self.card_cue_visible(actor);
        let art = if remember || cue_visible { self.card_portrait(&selected_card) } else { None };
        if cue_visible {
            self.record_card_use(actor, &card.name, match kind {
                Kind::Action => "action", Kind::Beast => "beast", Kind::Skill => "skill", Kind::Item => "item",
            }, art.as_ref());
        }
        if remember {
            selected_card.remember_portrait(art);
        }
        if battle_card.is_some() && kind != Kind::Beast {
            self.fighter_mut(actor)?.1.used = Some(selected_card.clone());
        }
        self.wsn_selected_card = Some(selected_card.clone());
        let roots = if misfire {
            None
        } else {
            card.events.into_iter().next()
        };
        let mut keycodes = card.effect.keycodes.clone();
        keycodes.push(card.name);
        // A skin ActionCard belongs to the system, not the host scenario.
        let foreign_wsn = kind == Kind::Action || card.wsn.as_ref().is_some_and(|scope| {
            scope.scenario.as_ref().map_or_else(
                || {
                    scope.origin.as_ref().is_some_and(|path| {
                        self.wsn_files.as_deref().map(crate::wsn::Files::path)
                            != Some(path.as_path())
                    })
                },
                |identity| self.wsn_identity.as_ref() != Some(identity),
            )
        });
        let next_source = self.next_card_source(actor, battle_card.or(field_card.as_ref()));
        let next_roots = next_source.as_ref().and(roots.clone());
        self.card_activation = Some(CardActivation {
            in_use_card: Some(selected_card),
            materials: card.materials,
            wsn_scope: card.wsn,
            foreign_wsn,
            actor,
            targets: event_effect::EffectTargets {
                pending: targets.into(),
                ..event_effect::EffectTargets::default()
            },
            effect: card.effect,
            prior_selection: self.selected.replace(actor),
            log,
            field,
            interrupted: false,
            skip_party_charge: false,
            menu_target: None,
            menu_checked: false,
            noeffect_changed: None,
            misfire,
            skill: card.skill,
            global_checked: false,
            target_checked: None,
            keycodes,
            outcomes: Vec::new(),
            healed: 0,
            damage: 0,
            charge: None,
            runtime_charge: None,
            next_source,
            next_roots,
        });
        Ok(roots.unwrap_or_default())
    }

    fn next_card_source(
        &mut self,
        actor: Selected,
        card: Option<&BattleCard>,
    ) -> Option<CheckpointCard> {
        let card = card?;
        let source = match (actor, card) {
            (_, BattleCard::Action(id)) => {
                let xml = crate::material::skin_action(*id).map(|card| card.xml)
                    .or_else(|| (*id == 7 && self.wsn_files.is_some() && matches!(actor, Selected::Enemy(_)))
                        .then(|| Rc::from(wsn_content::DEFAULT_RUNAWAY)))?;
                CardSource::Wsn { xml, depth: 0 }
            },
            (Selected::Party(slot), BattleCard::Item { slot: index, .. }) => {
                let item = self
                    .inn_state
                    .party
                    .members
                    .as_ref()?
                    .get(usize::from(slot))?
                    .items
                    .get(*index as usize)?;
                if let EquippedItem::Classic(owned) = item {
                    if let Some(data) = &owned.wsn {
                        return CheckpointCard::wsn(SavedWsnKind::Item, data, &owned.origin).ok();
                    }
                }
                return Some(CheckpointCard::Item(item.clone()));
            }
            (Selected::Party(slot), BattleCard::Skill { slot: index, .. }) => {
                let skill = self
                    .inn_state
                    .party
                    .members
                    .as_ref()?
                    .get(usize::from(slot))?
                    .skills
                    .get(*index as usize)?;
                if let Some(data) = &skill.wsn {
                    return CheckpointCard::wsn(SavedWsnKind::Skill, data, &skill.origin).ok();
                }
                CardSource::Skill(skill.wid.clone())
            }
            (Selected::Party(slot), BattleCard::Beast { slot: index, .. }) => {
                let card = self.party_beasts.get(&slot)?.get(*index as usize)?;
                if let Some(SavedAttachment::Wsn(owned)) = &card.saved_attachment {
                    return CheckpointCard::wsn(
                        SavedWsnKind::Beast,
                        owned.wsn.as_ref()?,
                        &owned.origin,
                    )
                    .ok();
                }
                match card.checkpoint_source.clone()? {
                    CardSource::Wsn { xml, .. } => {
                        // A summon inline in the currently used card can lack an
                        // attachment record, but its original WSN scope remains.
                        let scope = card.selection.wsn.as_ref()?;
                        let origin = scope.origin.as_deref().unwrap_or(Path::new(""));
                        let data = event::WsnItem {
                            xml: std::sync::Arc::from(xml.as_ref()),
                            image: Default::default(),
                            materials: scope.materials.clone(),
                            image_layers: Vec::new(),
                            scenario: scope.scenario.clone(),
                            variables: Default::default(),
                        };
                        return CheckpointCard::wsn(SavedWsnKind::Beast, &data, origin).ok();
                    }
                    normal => normal,
                }
            }
            (actor, BattleCard::Beast { slot: index, .. }) => self
                .cast_state(actor)
                .ok()?
                .beasts
                .get(*index as usize)?
                .checkpoint_source
                .clone()?,
            (actor, card) => self
                .cast_state(actor)
                .ok()?
                .card(card)?
                .checkpoint_source
                .clone()?,
        };
        Some(CheckpointCard::Runtime(source))
    }

    pub(super) fn resume_card(&mut self, area: &Area) -> Result<Option<Roots>, String> {
        let Some(mut card) = self.card_activation.take() else {
            return Ok(None);
        };
        self.finish_card_variables(&mut card);
        if card.interrupted || card.misfire {
            if card.misfire {
                let visible = self.card_cue_visible(card.actor);
                self.record_card_result(card.actor, visible, "no_effect", None, None, None, None);
            }
            card.log["effect"] = json!(if card.misfire {
                "misfire"
            } else {
                "interrupted"
            });
        } else {
            if !std::mem::replace(&mut card.global_checked, true) {
                let events = self
                    .battle
                    .as_ref()
                    .map_or(area.events.as_slice(), |battle| &battle.events);
                if matches!(card.actor, Selected::Party(_)) {
                    if let Some(roots) = keycode_event(events, &card.keycodes, false, || json!({"source":"card","card_name":card.in_use_card.as_ref().map(|c|crate::debug_trace::short(&c.name)),"actor":battle_round::fighter_view(card.actor),"stage":"global","area_id":area.id,"battle_id":self.battle.as_ref().map(|b|b.id)})) {
                        self.selected = Some(card.actor);
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
            }
            if card.effect.target == 0 || card.menu_target.is_none() && card.targets.pending.is_empty() && !card.targets.applying {
                card.mark_change();
            }
            let actor = self.card_status(card.actor)?;
            let level = i32::from(actor.level);
            let action_bonus = if card.skill {
                actor.enhancement(Enhancement::Action)
            } else {
                0
            };
            let profile = self.fighter_profile(card.actor);
            let aptitude =
                profile.aptitude(card.effect.physical, card.effect.mental) + action_bonus;
            let check = (card.effect.check != 2).then_some(EffectCheck {
                resistance: card.effect.check == 1,
                level,
                success_rate: card.effect.success_rate,
                aptitude,
            });
            if let Some(sound) = card.effect.effect_sound.take() {
                self.play_effect_sound(&sound);
            }
            card.targets.applying = true;
            while let Some(target) = card
                .target_checked
                .filter(|target| card.targets.pending.contains(target))
                .or_else(|| card.targets.pending.front().copied())
            {
                // Reboot rebuilds WSN targets in party / menu / companion order.
                if card.menu_target.is_some() && !card.menu_checked && matches!(target, Selected::Companion(_)) {
                    break;
                }
                card.targets.event_target = Some(target);
                if self.fighter_vanished(target) || self.fighter_reversed(target) {
                    card.finish_target(target);
                    continue;
                }
                self.selected = Some(target);
                let battle = self.battle.clone();
                let mut enemy_events = None;
                if let (Some(battle), Selected::Enemy(index)) = (&battle, target) {
                    if !self.enemy_visible(index, &battle.enemies[index])? {
                        card.finish_target(target);
                        continue;
                    }
                    enemy_events = Some(&battle.enemies[index].events);
                }
                // Py excludes an unconscious enemy before its target keycode
                // event when none of the motions can affect that enemy. Check
                // again after an event which may have changed its condition.
                if self.wsn_files.is_some() && matches!(target, Selected::Enemy(_)) {
                    let status = self.card_status(target)?;
                    if status.matches_life_status(LifeStatus::Unconscious)
                        && card.effect.motions.as_deref().is_some_and(|motions|
                            !motions.iter().any(|motion|
                                event_effect::can_apply_motion(&motion.motion, status)))
                    {
                        card.outcomes.push(json!({
                            "target": battle_round::fighter_view(target),
                            "hp_recovered": 0, "damage": 0, "outcome": "no_effect",
                        }));
                        card.finish_target(target);
                        continue;
                    }
                }
                if card.target_checked.replace(target) != Some(target) {
                    if let Some(roots) =
                        enemy_events.and_then(|events| keycode_event(events, &card.keycodes, false, || json!({"source":"card","card_name":card.in_use_card.as_ref().map(|c|crate::debug_trace::short(&c.name)),"actor":battle_round::fighter_view(card.actor),"stage":"target","target":battle_round::fighter_view(target),"area_id":area.id,"battle_id":self.battle.as_ref().map(|b|b.id)})))
                    {
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
                let visible = self.card_cue_visible(target);
                let cue_before = if visible { self.cue_status(target) } else { None };
                let status = self.card_status(target)?;
                if !status.matches_life_status(LifeStatus::Unconscious) || card.effect.motions.as_deref().is_some_and(|motions|
                    motions.iter().any(|motion| event_effect::can_apply_motion(&motion.motion, status))) {
                    card.mark_change();
                }
                let hp = status.hp();
                let was_alive = status.matches_life_status(LifeStatus::Alive);
                let result = self.apply_target_effect(
                    target,
                    card.effect.motions.as_deref().unwrap(),
                    check,
                    card.effect.attribute.unwrap(),
                    level,
                    aptitude,
                )?;
                self.record_effect_visual(card.effect.visual, target, &result);
                let outcome = result.display_outcome();
                let reason = result.reason();
                let AppliedEffect {
                    changed: success,
                    absorbed,
                    ..
                } = result.applied();
                let vanished = self.fighter_vanished(target);
                if vanished {
                    if card.prior_selection == Some(target) {
                        card.prior_selection = None;
                    }
                    if let Selected::Party(slot) = target {
                        if card.actor == target {
                            self.charge_card(&card, true)?;
                            card.charge = None;
                            card.runtime_charge = None;
                        }
                        if !self.status[usize::from(slot)].vanish_pending {
                            recover_vanished_items(&mut self.inn_state.party, usize::from(slot))?;
                        }
                    }
                }
                let after = self.card_status(target)?.hp();
                let target_healed = after.saturating_sub(hp);
                let target_damage = hp.saturating_sub(after);
                card.healed += target_healed;
                self.record_card_result(target, visible, outcome,
                    if target_damage > 0 { Some("damage") }
                    else if target_healed > 0 { Some("heal") } else { None }, reason, card.effect.visual, cue_before);
                self.record_life_change(target, hp, after);
                if absorbed > 0 {
                    let actor_visible = self.card_cue_visible(card.actor);
                    let actor = match card.actor {
                        Selected::Party(slot) => &mut self.status[usize::from(slot)],
                        Selected::Enemy(_) | Selected::Companion(_) => {
                            &mut self.cast_state(card.actor)?.status
                        }
                    };
                    if actor.matches_life_status(LifeStatus::Alive) {
                        let before = actor.hp();
                        card.healed += actor.heal_fixed(absorbed);
                        let after = actor.hp();
                        if after > before {
                            self.record_card_result(card.actor, actor_visible, "applied", Some("absorb"), None, card.effect.visual, None);
                            if actor_visible && visible && target_damage > 0 {
                                if let Some(event) = self.visual_playback.as_mut().and_then(|events| events.last_mut()) {
                                    event["source"] = battle_round::fighter_view(target);
                                }
                            }
                        }
                        self.record_life_change(card.actor, before, after);
                    }
                }
                card.damage += target_damage;
                card.outcomes.push(json!({
                    "target": battle_round::fighter_view(target),
                    "hp_recovered": target_healed,
                    "damage": target_damage,
                    "outcome": outcome,
                }));
                card.finish_target(target);
                let suppress_death = card.effect.keycodes.iter().any(|code| code == "逃走")
                    || card.in_use_card.as_ref().is_some_and(|used| matches!(used.source, Some(BattleCard::Action(7))));
                let wsn = self.wsn_files.is_some();
                let died = if wsn {
                    self.update_effect_death(target, was_alive)?
                } else {
                    vanished && was_alive
                };
                let death_event = if died && !suppress_death {
                    enemy_events.and_then(|events| numeric_event(events, 1))
                } else {
                    None
                };
                if died&&crate::debug_diagnostics::active(){crate::debug_diagnostics::record("death_event",json!({"actor":crate::debug_trace::target_id(Some(target)),"adopted":death_event.is_some(),"suppressed":suppress_death}));}
                if let Some(roots) = death_event {
                    self.card_activation = Some(card);
                    return Ok(Some(roots));
                }
                if !wsn {
                    if let Some(roots) = self.enemy_death_event(suppress_death)? {
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
                if let Some(events) = enemy_events {
                    let suffix = if success { '○' } else { '×' };
                    let keys: Vec<_> = card
                        .keycodes
                        .iter()
                        .map(|key| format!("{key}{suffix}"))
                        .collect();
                    if let Some(roots) = keycode_event(events, &keys, true, || json!({"source":"card","card_name":card.in_use_card.as_ref().map(|c|crate::debug_trace::short(&c.name)),"actor":battle_round::fighter_view(card.actor),"stage":"outcome","target":battle_round::fighter_view(target),"area_id":area.id,"battle_id":self.battle.as_ref().map(|b|b.id)})) {
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                }
            }
            if let Some(id) = card.menu_target.filter(|_| !card.menu_checked) {
                card.menu_checked = true;
                card.targets.event_target = None;
                if self.field_menu_visible(area, id)? {
                    let roots = keycode_event(&area.field_menu_events(self)?[id].events, &card.keycodes, false, || json!({"source":"card","card_name":card.in_use_card.as_ref().map(|c|crate::debug_trace::short(&c.name)),"actor":battle_round::fighter_view(card.actor),"stage":"menu","id":id,"area_id":area.id}));
                    card.outcomes.push(json!({"target":{"side":"menu","id":id},"hp_recovered":0,
                        "damage":0,"outcome":if roots.is_some() {"applied"} else {"no_effect"}}));
                    if let Some(roots) = roots {
                        self.selected = Some(card.actor);
                        self.card_activation = Some(card);
                        return Ok(Some(roots));
                    }
                } else if card.targets.pending.is_empty() && card.outcomes.is_empty() {
                    card.mark_change();
                }
                if !card.targets.pending.is_empty() {
                    self.card_activation = Some(card);
                    return Ok(Some(Roots::default()));
                }
            }
        }
        self.charge_card(&card, true)?;
        self.report_card(card);
        Ok(None)
    }

    pub(super) fn recover_vanished_card_owner(
        &mut self,
        slot: u8,
        pending: bool,
    ) -> Result<(), String> {
        let fighter = Selected::Party(slot);
        if let Some(mut card) = self.card_activation.take() {
            if card.actor_is(fighter) {
                self.finish_card_variables(&mut card);
                self.charge_card(&card, true)?;
                card.charge = None;
                card.runtime_charge = None;
            }
            card.fighter_left(fighter);
            self.card_activation = Some(card);
        }
        if !pending {
            recover_vanished_items(&mut self.inn_state.party, usize::from(slot))?;
        }
        Ok(())
    }

    pub(super) fn leave_card_event(&mut self, spend_skill: bool) -> Result<(), String> {
        if let Some(mut card) = self.card_activation.take() {
            self.wsn_selected_card = None;
            self.finish_card_variables(&mut card);
            self.charge_card(&card, spend_skill)?;
        }
        Ok(())
    }

    fn finish_card_variables(&mut self, card: &mut CardActivation) {
        let Some(mut local) = card.wsn_scope.take().and_then(|scope| scope.local) else {
            return;
        };
        local.event_exit();
        if let Some((slot, index, item)) = card.charge {
            let member = &mut self.inn_state.party.members.as_mut().unwrap()[slot];
            let stored = if item {
                match member.items.get_mut(index) {
                    Some(EquippedItem::Classic(item)) => item.wsn.as_mut(),
                    _ => None,
                }
            } else {
                member
                    .skills
                    .get_mut(index)
                    .and_then(|skill| skill.wsn.as_mut())
            };
            if let Some(stored) = stored {
                stored.variables = local.values();
            }
        } else {
            let cards = match card.actor {
                Selected::Party(slot) => self
                    .party_beasts
                    .entry(slot)
                    .or_default()
                    .iter_mut()
                    .find(|candidate| same_local_card(candidate, &local)),
                actor => self.cast_state(actor).ok().and_then(|cast| {
                    cast.item_cards
                        .iter_mut()
                        .chain(&mut cast.skill_cards)
                        .chain(&mut cast.beasts)
                        .find(|candidate| same_local_card(candidate, &local))
                }),
            };
            if let Some(stored) = cards {
                stored.selection.wsn.as_mut().unwrap().local = Some(local);
            }
        }
    }

    fn runtime_pocket(&self, actor: Selected, pocket: RuntimePocket) -> Option<&[CombatCard]> {
        let cast = match actor {
            Selected::Party(slot) => return match pocket {
                RuntimePocket::Beast => self.party_beasts.get(&slot).map(Vec::as_slice),
                _ => None,
            },
            Selected::Enemy(index) => self.enemy_states.get(&index)?,
            Selected::Companion(id) => &self.classic_companions.get(id)?.state,
        };
        Some(match pocket {
            RuntimePocket::Item => &cast.item_cards,
            RuntimePocket::Skill => &cast.skill_cards,
            RuntimePocket::Beast => &cast.beasts,
        })
    }

    fn settle_runtime_charge(&mut self, card: &CardActivation, spend_skill: bool) -> Result<(), String> {
        let Some(position) = card.runtime_charge.as_ref().and_then(|charge| charge.position(self, card.actor)) else {
            return Ok(());
        };
        if matches!(position.pocket, RuntimePocket::Beast) {
            if !card.skip_party_charge {
                self.beasts_mut(card.actor)?[position.index].spend();
            }
            return Ok(());
        }
        let cast = self.cast_state(card.actor)?;
        match position.pocket {
            RuntimePocket::Item => {
                if !card.skip_party_charge {
                    let stored = &mut cast.item_cards[position.index];
                    stored.spend();
                    if stored.uses == Some(0) {
                        cast.deck.hand.retain(|draw| !matches!(draw,
                            BattleCard::Item { slot, .. } if *slot as usize == position.index));
                    }
                }
            }
            RuntimePocket::Skill => {
                let stored = &mut cast.skill_cards[position.index];
                if !card.skip_party_charge && spend_skill {
                    stored.spend();
                } else {
                    cast.deck.return_unspent_skill(BattleCard::Skill {
                        slot: position.index as u32, name: stored.selection.name.as_str().into(),
                    });
                }
            }
            RuntimePocket::Beast => unreachable!(),
        }
        Ok(())
    }

    fn charge_card(&mut self, card: &CardActivation, spend_skill: bool) -> Result<(), String> {
        self.settle_runtime_charge(card, spend_skill)?;
        if card.skip_party_charge || card.noeffect_changed == Some(false) {
            // A skill draw was removed at the beginning of a battle action.
            // Py returns the unspent draw to the bottom of the talon.
            if self.battle.is_some() {
                if let Some((slot, index, false)) = card.charge {
                    if let Some(BattleCard::Skill { name, .. }) =
                        card.in_use_card.as_ref().and_then(|used| used.source.as_ref())
                    {
                        if let Some(deck) = self.battle_decks.get_mut(slot) {
                            deck.return_unspent_skill(BattleCard::Skill {
                                slot: index as u32, name: name.clone(),
                            });
                        }
                    }
                }
            }
            return Ok(());
        }
        if let Some((slot, index, item)) = card.charge {
            if item || spend_skill {
                self.spend_party_card(slot, index, item)?;
            }
        }
        Ok(())
    }

    fn report_card(&mut self, mut card: CardActivation) {
        self.wsn_selected_card = None;
        self.selected = card.prior_selection;
        card.log["hp_recovered"] = json!(card.healed);
        if card.damage > 0 {
            card.log["damage"] = json!(card.damage);
        }
        if card.outcomes.len() == 1 {
            card.log["target"] = card.outcomes[0]["target"].clone();
        }
        card.log["targets"] = json!(card.outcomes);
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::record("action_result",card.log.clone());}
        if let Some((key, slot, index)) = card.field {
            card.log["member_slot"] = json!(slot);
            card.log[if key == "item_used" {
                "item_index"
            } else {
                "skill_index"
            }] = json!(index);
            self.field_card_report = Some((key, card.log));
        } else {
            self.battle_round.push_action(card.log);
        }
    }
}

fn same_local_card(card: &CombatCard, local: &crate::wsn_variables::Local) -> bool {
    card.selection
        .wsn
        .as_ref()
        .and_then(|scope| scope.local.as_ref())
        .is_some_and(|stored| Rc::ptr_eq(&stored.identity, &local.identity))
}

pub(crate) struct SkillDefinition {
    pub id: u32,
    pub name: String,
    pub(super) description: String,
    pub(super) keycodes: Vec<String>,
    pub backpack_compatible: bool,
    pub(super) premium: bool,
    pub(super) rarity: Option<u8>,
    pub(crate) level: i32,
    pub(crate) self_heal: Option<u32>,
    pub(super) effect: CardEffect,
    pub(super) events: Vec<Roots>,
}

impl SkillDefinition {
    pub(super) fn cast_card(&self, data: std::sync::Arc<[u8]>, owner_level: u8) -> CombatCard {
        let uses = Some(u32::from(skill_use_limit(owner_level, self.level)));
        CombatCard {
            identity: Rc::new(()),
            authored_by: None,
            selection: CardSelection {
                materials: None,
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

pub(super) const RECYCLE_KEYCODE: &str = "リサイクル";

pub(super) fn read_stored_item(item: &BackpackItem) -> Result<CombatCard, String> {
    if let Some(wsn) = &item.wsn {
        return wsn_content::read_owned_card(wsn, &item.origin, "ItemCard", 1);
    }
    let mut input = item.classic_wid.as_ref();
    let mut card = classic_binary::read_card(&mut input, 3, 1)?;
    let materials = item.materials.clone().unwrap_or_default();
    bind_owned_materials(&mut card.selection, &materials);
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

pub(super) fn stored_item_matches(
    item: &BackpackItem,
    name: &str,
    description: &str,
) -> Result<bool, String> {
    if item.wsn.is_some() {
        return Ok(read_stored_item(item)?.matches_identity(name, description));
    }
    crate::cards::classic_item_matches(&item.classic_wid, name, description)
}

pub(super) fn stored_item_has_keycode(item: &BackpackItem, keycode: &str) -> Result<bool, String> {
    if item.wsn.is_some() {
        return Ok(read_stored_item(item)?.has_keycode(keycode));
    }
    crate::cards::classic_item_has_keycode(&item.classic_wid, keycode)
}

#[derive(Clone)]
pub(super) struct ItemUse {
    pub(super) initial_uses: Option<u32>,
    pub(super) max_uses: u32,
    pub(super) price: i64,
    pub(super) recycle: bool,
    pub(super) premium: bool,
    pub(super) rarity: Option<u8>,
    pub(super) effect: CardEffect,
    pub(super) events: Vec<Roots>,
    pub(super) owner_enhancements: [i32; 3],
}

impl ItemUse {
    pub(super) fn remaining(&self, remaining_uses: Option<u32>) -> Option<u32> {
        remaining_uses.or(self.initial_uses)
    }

    fn check_available(&self, remaining_uses: Option<u32>) -> Result<(), String> {
        if self.remaining(remaining_uses) == Some(0) {
            return Err("the item has no uses left".into());
        }
        self.effect.check_supported()
    }

    pub(super) fn for_equipped(item: &EquippedItem) -> Result<Self, String> {
        match item {
            EquippedItem::Next(item) => {
                let mut definition = Self::read(&item.next_wid)?;
                let materials = item.materials.clone().unwrap_or_default();
                bind_effect_materials(&mut definition.effect, &materials);
                Ok(definition)
            },
            EquippedItem::Classic(item) => Self::read_stored(item),
        }
    }

    pub(super) fn read_stored(item: &BackpackItem) -> Result<Self, String> {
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
}

pub(crate) fn skill_status_view(
    status: &MemberStatus,
    member: Option<&Member>,
    fallback_name: Option<&str>,
) -> Value {
    let mut view = status.view(member, fallback_name);
    if let Some(member) = member.filter(|_| !status.vanished) {
        for (index, card) in member.skills.iter().enumerate() {
            let definition = read_owned_skill(card);
            if definition.as_ref().is_ok_and(|def| !def.backpack_compatible) {
                view["skills"][index]["learned"] = json!(true);
            }
            if crate::numeric_display() {
                if let Ok(skill) = &definition {
                    view["skills"][index]["numeric_details"] = skill.effect.numeric_view();
                }
            }
            if (card.wsn.is_some() || card.wid.first() == Some(&5))
                && definition.as_ref().is_ok_and(|skill| matches!(skill.effect.target, 3 | 4) && skill.effect.check_supported().is_ok()) {
                view["skills"][index]["menu_target"] = json!(true);
            }
            let target = definition.and_then(|skill| skill.effect.target(false));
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
        if definition.effect.check_supported().is_ok() && matches!(definition.effect.target, 3 | 4) {
            view["menu_target"] = json!(true);
        }
        write_item_use_view(&mut view, definition, item.remaining_uses);
    }
    view
}

pub(super) fn write_item_use_view(
    view: &mut Value,
    definition: ItemUse,
    remaining_uses: Option<u32>,
) {
    view["remaining_uses"] = json!(definition.remaining(remaining_uses));
    view["max_uses"] = json!(definition.max_uses);
    if crate::numeric_display() {
        let mut numeric = definition.effect.numeric_view();
        numeric["owner_enhancements"] = json!(definition.owner_enhancements);
        numeric["price"] = json!(definition.price);
        numeric["max_uses"] = json!(definition.max_uses);
        view["numeric_details"] = numeric;
    }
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

#[derive(Clone)]
pub(super) struct CardEffect {
    pub(super) auto_hold: bool,
    pub(super) target: u8,
    pub(super) all: bool,
    pub(super) spell: bool,
    pub(super) attribute: Option<EffectAttribute>,
    pub(super) check: u8,
    pub(super) success_rate: i32,
    pub(super) physical: i32,
    pub(super) mental: i32,
    pub(super) enhancements: [i32; 3],
    pub(super) motions: Option<Vec<AttributedMotion>>,
    pub(super) sound: Option<EffectSound>,
    pub(super) effect_sound: Option<EffectSound>,
    pub(super) keycodes: Vec<String>,
    pub(super) self_heal: Option<u32>,
    pub(super) visual: Option<event_effect::EffectVisual>,
}

impl CardEffect {
    pub(super) fn numeric_view(&self) -> Value {
        json!({
            "physical": self.physical, "mental": self.mental, "success_rate": self.success_rate,
            "attribute": self.attribute.map(|a| match a {
                EffectAttribute::Physical => "physical",
                EffectAttribute::Magic => "magic",
                EffectAttribute::MagicalPhysical => "magical_physical",
                EffectAttribute::PhysicalMagic => "physical_magic",
                EffectAttribute::None => "none",
            }),
            "check": self.check,
            "target": self.target,
            "all": self.all, "spell": self.spell, "enhancements": self.enhancements,
            "motions": self.motions.as_ref().map(|motions| motions.iter().map(AttributedMotion::numeric_view).collect::<Vec<_>>()),
        })
    }

    pub(super) fn check_supported(&self) -> Result<(), String> {
        if self.target <= 4 && self.attribute.is_some() && self.check <= 2 && self.motions.is_some()
        {
            Ok(())
        } else {
            Err("unsupported NEXT card effect".into())
        }
    }

    pub(super) fn target(&self, battle: bool) -> Result<&'static str, String> {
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

impl Session {
    pub(crate) fn skill_action(
        &mut self,
        slot: usize,
        index: usize,
        action: PocketAction,
        target: Option<Selected>,
        menu_target: Option<usize>,
        spend_noeffect: bool,
        camp_transfer: bool,
    ) -> Result<Value, String> {
        if camp_transfer { self.camp_inventory_party()?; }
        let mut state = self.pocket_action_state(slot)?;
        state.restrictions.check_pocket_action(action)?;
        state.party_environment.check_pocket_action(action)?;
        if action == PocketAction::Use {
            return self.play_field_card(state, slot, index, false, target, menu_target, spend_noeffect);
        }
        if action == PocketAction::Equip {
            state.register_members();
        }
        let healed = state.status[slot].apply_skill_action(
            &mut state.inn_state.party,
            slot,
            index,
            action,
            self.camp_inventory_party().is_ok(),
            camp_transfer,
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
        menu_target: Option<usize>,
        spend_noeffect: bool,
    ) -> Result<Value, String> {
        let mut state = self.pocket_action_state(slot)?;
        state.restrictions.check_pocket_action(action)?;
        state.party_environment.check_pocket_action(action)?;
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
            PocketAction::Use => return self.play_field_card(state, slot, index, true, target, menu_target, spend_noeffect),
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
}
