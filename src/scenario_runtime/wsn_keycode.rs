use super::*;

#[derive(Clone, Copy)]
pub(crate) enum WsnKeycodeScope {
    Selected,
    Party,
    Backpack,
    PartyAndBackpack,
    SelectedCard,
}

#[derive(Clone)]
pub(crate) struct WsnKeycodeBranch {
    pub(crate) scope: WsnKeycodeScope,
    pub(crate) keycode: String,
    pub(crate) skill: bool,
    pub(crate) item: bool,
    pub(crate) beast: bool,
    pub(crate) hand: bool,
    pub(crate) select_card: bool,
    pub(crate) invert: bool,
    pub(crate) has_not: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) enum Kind {
    Action,
    Skill,
    Item,
    Beast,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(crate) struct WsnSelectedCard {
    pub(crate) name: String,
    pub(super) codes: Vec<String>,
    pub(super) kind: Kind,
    pub(super) owner: Option<Selected>,
    pub(super) source: Option<BattleCard>,
    pub(super) backpack_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) portrait: Option<std::sync::Arc<[u8]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) portrait_layers: Vec<crate::wsn_art::Layer>,
}

#[derive(Default)]
pub(crate) struct PortraitArt {
    pub(crate) image: Option<Vec<u8>>,
    pub(crate) layers: Vec<crate::wsn_art::Layer>,
}

impl WsnSelectedCard {
    fn new(name: String, codes: Vec<String>, kind: Kind) -> Self {
        Self {
            name,
            codes,
            kind,
            owner: None,
            source: None,
            backpack_index: None,
            portrait: None,
            portrait_layers: Vec::new(),
        }
    }

    pub(super) fn from_selection(card: &CardSelection, kind: Kind) -> Self {
        Self::new(card.name.clone(), card.effect.keycodes.clone(), kind)
    }

    pub(super) fn held(mut self, owner: Selected, source: Option<&BattleCard>) -> Self {
        self.owner = Some(owner);
        self.source = source.cloned();
        self
    }

    pub(super) fn action(id: i8) -> Self {
        if let Some(action)=crate::material::skin_action(id){return Self::new(action.name,action.keycodes,Kind::Action);}
        let codes: &[_] = match id {
            -1 => &["ペナルティ"],
            0 => &["手札の交換"],
            1 => &["一撃"],
            2 | 3 => &["攻撃"],
            4 => &["攻撃", "撹乱"],
            5 => &["守備"],
            6 => &["防御"],
            _ => &[],
        };
        Self::new(
            BattleCard::action_name(id).to_owned(),
            codes.iter().map(|&code| code.to_owned()).collect(),
            Kind::Action,
        )
    }

    /// Resolve the selected header, not the currently selected adventurer
    /// or a card with the same name in the running scenario.
    pub(crate) fn area_portrait(&self, scene: &event::Scene, party: &Party) -> Option<PortraitArt> {
        if let Some(art) = self.cached_portrait() {
            return Some(art);
        }
        if let Some(BattleCard::Action(id)) = &self.source {
            return action_portrait(*id);
        }
        let files = scene.wsn_files.as_deref();
        if let Some(Selected::Companion(id)) = self.owner {
            let cast = &scene.companions.get(id)?.state;
            return self.cast_portrait(cast, files);
        }
        self.party_portrait(party, &scene.party_beasts, files)
    }

    pub(super) fn party_portrait(
        &self,
        party: &Party,
        beasts: &PartyBeasts,
        files: Option<&crate::wsn::Files>,
    ) -> Option<PortraitArt> {
        if let Some(index) = self.backpack_index {
            return match party.backpack.get(index)? {
                BackpackCard::ClassicItem(card) | BackpackCard::ClassicBeast(card)
                    if card.name == self.name =>
                {
                    stored_portrait(card.wsn.as_ref(), &card.classic_wid)
                }
                BackpackCard::NextSkill(card) if card.name == self.name => {
                    stored_portrait(card.wsn.as_ref(), &card.wid)
                }
                BackpackCard::NextItem(card) | BackpackCard::NextBeast(card)
                    if card.name == self.name =>
                {
                    stored_portrait(None, &card.next_wid)
                }
                _ => None,
            };
        }
        let Some(Selected::Party(owner)) = self.owner else {
            return None;
        };
        let member = party.members.as_ref()?.get(usize::from(owner))?;
        match self.source.as_ref()? {
            BattleCard::Skill { slot, .. } => {
                let card = member.skills.get(*slot as usize)?;
                (card.name == self.name)
                    .then(|| stored_portrait(card.wsn.as_ref(), &card.wid))
                    .flatten()
            }
            BattleCard::Item { slot, .. } => {
                let card = member.items.get(*slot as usize)?;
                if card.name() != self.name {
                    return None;
                }
                match card {
                    EquippedItem::Classic(card) => {
                        stored_portrait(card.wsn.as_ref(), &card.classic_wid)
                    }
                    EquippedItem::Next(card) => stored_portrait(None, &card.next_wid),
                }
            }
            BattleCard::Beast { slot, .. } => {
                let card = beasts.get(&owner)?.get(*slot as usize)?;
                combat_portrait(card, &self.name, files)
            }
            BattleCard::Action(_) => None,
        }
    }

    fn cast_portrait(
        &self,
        cast: &CastState,
        files: Option<&crate::wsn::Files>,
    ) -> Option<PortraitArt> {
        let source = self.source.as_ref()?;
        let card = match source {
            BattleCard::Beast { slot, .. } => cast.beasts.get(*slot as usize)?,
            _ => cast.card(source)?,
        };
        combat_portrait(card, &self.name, files)
    }

    fn cached_portrait(&self) -> Option<PortraitArt> {
        if self.portrait.is_none() && self.portrait_layers.is_empty() { return None; }
        Some(PortraitArt {
            image: self.portrait.as_ref().map(|bytes| bytes.to_vec()),
            layers: self.portrait_layers.clone(),
        })
    }

    pub(super) fn remember_portrait(&mut self, art: Option<PortraitArt>) {
        if let Some(art) = art {
            // Once selected, the image belongs to that exact header even if its
            // pocket index changes or the item is consumed during this event.
            self.portrait = art.image.map(Into::into);
            self.portrait_layers = art.layers;
        }
    }
}

fn action_portrait(id: i8) -> Option<PortraitArt> {
    let (image, variants) = crate::material::read_shared_action_card_variants(id)?;
    let layers = if variants.is_empty() { Vec::new() } else {
        vec![crate::wsn_art::Layer { path: format!("ACTION{id}"), pc_number: None,
            position: crate::wsn_art::Position::Default, image: image.clone().into(),
            density: 1, variants }]
    };
    Some(PortraitArt { image: Some(image), layers })
}

fn stored_portrait(wsn: Option<&event::WsnItem>, raw: &[u8]) -> Option<PortraitArt> {
    if let Some(wsn) = wsn {
        let image = (!wsn.image.is_empty() && wsn.image.len() <= scenario::MAX_IMAGE_BYTES)
            .then(|| wsn.image.to_vec());
        return Some(PortraitArt { image, layers: crate::wsn_art::stored_card_layers(wsn) });
    }
    let mut fields = raw.get(if raw.starts_with(&[0x80, 7]) { 3 } else { 1 }..)?;
    let bytes = read_field(&mut fields, "selected card portrait").ok()?;
    (!bytes.is_empty() && bytes.len() <= scenario::MAX_IMAGE_BYTES)
        .then(|| PortraitArt { image: Some(bytes.to_vec()), ..Default::default() })
}

fn combat_portrait(
    card: &CombatCard,
    name: &str,
    files: Option<&crate::wsn::Files>,
) -> Option<PortraitArt> {
    if card.selection.name != name {
        return None;
    }
    if let Some(SavedAttachment::Wsn(item)) = &card.saved_attachment {
        return stored_portrait(item.wsn.as_ref(), &item.classic_wid);
    }
    match card.checkpoint_source.as_ref()? {
        CardSource::Wsn { xml, .. } => {
            let doc = crate::wsn::parse(xml, "selected card portrait").ok()?;
            let property = crate::wsn::child(doc.root_element(), "Property")?;
            let scaled = crate::wsn_art::scaled_enabled(doc.root_element());
            let (image, layers) = if let Some(materials) = card.selection.materials.as_ref() {
                let load = |path: &str| -> Result<Vec<u8>, String> {
                    if path.is_empty() { return Ok(Vec::new()); }
                    if let Some(bytes) = materials.get(path) { return Ok(bytes.to_vec()); }
                    // The card's original local content is retained in the inn. Do
                    // not read the current scenario's same-name image on miss.
                    Ok(crate::material::read_shared_image(path, scenario::MAX_IMAGE_BYTES)?.unwrap_or_default())
                };
                let image = load(&crate::wsn::image_path(property)).ok()?;
                let layers = crate::wsn_art::read_layers_scaled(property, false, scaled, load,
                    |path, density| Ok(crate::wsn_art::scaled_path_for(path, density)
                        .and_then(|name| materials.get(&name)).map(|bytes| bytes.to_vec()))).ok()?;
                (image, layers)
            } else {
                let files = files?;
                (crate::wsn::image(files, &crate::wsn::image_path(property)).ok()?,
                 crate::wsn::image_layers(files, property, false, scaled).ok()?)
            };
            Some(PortraitArt { image: (!image.is_empty()).then_some(image), layers })
        }
        CardSource::Cast { data, .. }
        | CardSource::Beast { data, .. }
        | CardSource::ClassicCard { data, .. }
        | CardSource::ClassicAttachment(data) => stored_portrait(None, data),
        CardSource::Skill(data) => stored_portrait(None, data),
    }
}

impl EventState {
    pub(super) fn selected_card_portrait(&mut self) -> Option<PortraitArt> {
        let card = self.wsn_selected_card.clone()?;
        self.card_portrait(&card)
    }

    pub(super) fn card_portrait(&mut self, card: &WsnSelectedCard) -> Option<PortraitArt> {
        if let Some(art) = card.cached_portrait() {
            return Some(art);
        }
        if let Some(BattleCard::Action(id)) = &card.source {
            return action_portrait(*id);
        }
        let files = self.wsn_files.clone();
        match card.owner {
            Some(owner @ (Selected::Companion(_) | Selected::Enemy(_))) => {
                card.cast_portrait(self.cast_state(owner).ok()?, files.as_deref())
            }
            _ => card.party_portrait(&self.inn_state.party, &self.party_beasts, files.as_deref()),
        }
    }
}

impl WsnKeycodeBranch {
    fn includes(&self, kind: Kind) -> bool {
        match kind {
            Kind::Action => false,
            Kind::Skill => self.skill,
            Kind::Item => self.item,
            Kind::Beast => self.beast,
        }
    }

    fn matches(&self, card: &WsnSelectedCard) -> bool {
        (card.name == self.keycode || card.codes.contains(&self.keycode)) != self.has_not
    }
}

pub(super) trait KeycodeSearch {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected>;
    fn party_candidates(&self) -> Vec<u8>;
    fn member_keycode(
        &mut self,
        owner: Selected,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String>;
    fn backpack_keycode(
        &self,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String>;
    fn card_is_in_hand(&mut self, card: &WsnSelectedCard) -> Result<bool, String>;
}

pub(super) struct KeycodeResult {
    pub(super) found: bool,
    pub(super) member: SelectionUpdate<Selected>,
    // A successful search can replace the selected card. Other outcomes keep it.
    pub(super) card: Option<WsnSelectedCard>,
}

pub(super) fn keycode_branch(
    search: &mut impl KeycodeSearch,
    branch: &WsnKeycodeBranch,
    initial: Option<Selected>,
    selected_card: Option<&WsnSelectedCard>,
) -> Result<KeycodeResult, String> {
    use WsnKeycodeScope::*;

    let mut selected = initial;
    let result = |found, selected, card| KeycodeResult {
        found,
        member: SelectionUpdate::between(initial, selected),
        card,
    };
    if branch.keycode.is_empty() {
        return Ok(result(false, selected, None));
    }
    let mut targets = match branch.scope {
        Selected => {
            selected = search.selected_target(selected);
            selected.into_iter().map(Some).collect()
        }
        Party | PartyAndBackpack => search
            .party_candidates()
            .into_iter()
            .map(super::Selected::Party)
            .map(Some)
            .collect(),
        Backpack => Vec::new(),
        SelectedCard => {
            let card = selected_card.filter(|card| branch.matches(card));
            let eligible = if let Some(card) = card {
                branch.includes(card.kind) || (branch.hand && search.card_is_in_hand(card)?)
            } else {
                false
            };
            if eligible && !branch.invert {
                selected = card.and_then(|card| card.owner).or(selected);
            }
            return Ok(result(eligible != branch.invert, selected, None));
        }
    };
    if matches!(branch.scope, Backpack | PartyAndBackpack) {
        targets.push(None);
    }
    for owner in targets {
        let found = match owner {
            Some(owner) => search.member_keycode(owner, branch)?,
            None => search.backpack_keycode(branch)?,
        };
        if crate::debug_trace::recording_decisions() {
            crate::debug_trace::decision("owned_keycode_target",serde_json::json!(found.is_some()),serde_json::json!({
                "keycode":crate::debug_trace::short(&branch.keycode),
                "owner":owner.map(battle_round::fighter_view),"backpack":owner.is_none(),
                "matched_card":found.as_ref().map(|c|crate::debug_trace::short(&c.name)),
                "hand":branch.hand,"invert":branch.invert,
            }));
        }
        if found.is_some() != branch.invert {
            return Ok(result(
                true,
                owner.or(selected),
                found.filter(|_| branch.select_card),
            ));
        }
    }
    Ok(result(false, selected, None))
}

impl KeycodeSearch for EventState {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.resolve_classic_member(selected)
    }

    fn party_candidates(&self) -> Vec<u8> {
        self.classic_card_candidates()
    }

    fn member_keycode(
        &mut self,
        owner: Selected,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        self.find_member_keycode(owner, branch)
    }

    fn backpack_keycode(
        &self,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        find_backpack_keycode(&self.inn_state.party, branch)
    }

    fn card_is_in_hand(&mut self, card: &WsnSelectedCard) -> Result<bool, String> {
        self.selected_card_is_in_hand(card)
    }
}

impl EventState {
    pub(super) fn wsn_keycode_branch(&mut self, branch: &WsnKeycodeBranch) -> Result<bool, String> {
        let selected = self.selected;
        let card = matches!(branch.scope, WsnKeycodeScope::SelectedCard)
            .then(|| self.wsn_selected_card.clone())
            .flatten();
        let result = keycode_branch(self, branch, selected, card.as_ref())?;
        result.member.apply_to(&mut self.selected);
        if let Some(mut card) = result.card {
            if card.cached_portrait().is_none() {
                let art = self.card_portrait(&card);
                card.remember_portrait(art);
            }
            self.wsn_selected_card = Some(card);
        }
        Ok(result.found)
    }

    fn selected_card_is_in_hand(&mut self, card: &WsnSelectedCard) -> Result<bool, String> {
        let (Some(owner), Some(source)) = (card.owner, &card.source) else {
            return Ok(false);
        };
        if self.battle.is_none() || self.fighter_vanished(owner) {
            return Ok(false);
        }
        let deck = match owner {
            Selected::Party(slot) => self.battle_decks.get(usize::from(slot)),
            cast => Some(&self.cast_state(cast)?.deck),
        };
        Ok(deck.is_some_and(|deck| deck.hand.contains(source)))
    }

    fn find_member_keycode(
        &mut self,
        owner: Selected,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        if branch.hand && self.battle.is_some() {
            let (hand, used) = match owner {
                Selected::Party(slot) => self
                    .battle_decks
                    .get(usize::from(slot))
                    .map(|deck| {
                        (
                            hand_for_search(deck, &self.status[usize::from(slot)]),
                            deck.used.clone(),
                        )
                    })
                    .unwrap_or_default(),
                cast => {
                    let state = self.cast_state(cast)?;
                    (
                        hand_for_search(&state.deck, &state.status),
                        state.deck.used.clone(),
                    )
                }
            };
            for card in hand {
                if let Some(found) = self
                    .keycode_battle_card(owner, &card)?
                    .filter(|card| branch.matches(card))
                {
                    return Ok(Some(found));
                }
            }
            // Reboot's get_hand appends the used card before find_keycode checks actiondata.
            if let Some(found) = used.filter(|card| branch.matches(card)) {
                return Ok(Some(found));
            }
            if let Some(card) = self.planned_keycode_card(owner) {
                if let Some(found) = self
                    .keycode_battle_card(owner, &card)?
                    .filter(|card| branch.matches(card))
                {
                    return Ok(Some(found));
                }
            }
        }
        match owner {
            Selected::Party(_) => {
                find_party_keycode(&self.inn_state.party, &self.party_beasts, owner, branch)
            }
            cast => find_cast_keycode(self.cast_state(cast)?, owner, branch),
        }
    }

    fn keycode_battle_card(
        &mut self,
        owner: Selected,
        card: &BattleCard,
    ) -> Result<Option<WsnSelectedCard>, String> {
        let found = match (owner, card) {
            (_, BattleCard::Action(id)) => Some(WsnSelectedCard::action(*id)),
            (Selected::Party(slot), card) => {
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_ref()
                    .and_then(|members| members.get(usize::from(slot)));
                match card {
                    BattleCard::Skill { slot, .. } => member
                        .and_then(|member| member.skills.get(*slot as usize))
                        .map(skill_keycodes)
                        .transpose()?,
                    BattleCard::Item { slot, .. } => member
                        .and_then(|member| member.items.get(*slot as usize))
                        .map(item_keycodes)
                        .transpose()?,
                    _ => None,
                }
            }
            (cast, card) => self.cast_state(cast)?.card(card).map(|found| {
                let kind = match card {
                    BattleCard::Skill { .. } => Kind::Skill,
                    BattleCard::Item { .. } => Kind::Item,
                    BattleCard::Beast { .. } => Kind::Beast,
                    BattleCard::Action(_) => unreachable!(),
                };
                WsnSelectedCard::from_selection(&found.selection, kind)
            }),
        };
        Ok(found.map(|found| found.held(owner, Some(card))))
    }
}

pub(super) fn find_party_keycode(
    party: &Party,
    party_beasts: &PartyBeasts,
    owner: Selected,
    branch: &WsnKeycodeBranch,
) -> Result<Option<WsnSelectedCard>, String> {
    let Selected::Party(slot) = owner else {
        unreachable!("party member required")
    };
    let member = party
        .members
        .as_ref()
        .and_then(|members| members.get(usize::from(slot)));
    if branch.skill {
        for (index, skill) in member
            .into_iter()
            .flat_map(|member| &member.skills)
            .enumerate()
        {
            let source = BattleCard::Skill {
                slot: index as u32,
                name: skill.name.as_str().into(),
            };
            let card = skill_keycodes(skill)?.held(owner, Some(&source));
            if branch.matches(&card) {
                return Ok(Some(card));
            }
        }
    }
    if branch.item {
        for (index, item) in member
            .into_iter()
            .flat_map(|member| &member.items)
            .enumerate()
        {
            let source = BattleCard::Item {
                slot: index as u32,
                name: item.name().into(),
            };
            let card = item_keycodes(item)?.held(owner, Some(&source));
            if branch.matches(&card) {
                return Ok(Some(card));
            }
        }
    }
    if branch.beast {
        for (index, beast) in party_beasts.get(&slot).into_iter().flatten().enumerate() {
            if beast.exhausted_beast() { continue; }
            let source = BattleCard::Beast {
                slot: index as u32,
                name: beast.selection.name.as_str().into(),
            };
            let card = WsnSelectedCard::from_selection(&beast.selection, Kind::Beast)
                .held(owner, Some(&source));
            if branch.matches(&card) {
                return Ok(Some(card));
            }
        }
    }
    Ok(None)
}

pub(super) fn find_cast_keycode(
    cast: &CastState,
    owner: Selected,
    branch: &WsnKeycodeBranch,
) -> Result<Option<WsnSelectedCard>, String> {
    for (kind, cards) in [
        (Kind::Skill, &cast.skill_cards),
        (Kind::Item, &cast.item_cards),
        (Kind::Beast, &cast.beasts),
    ] {
        if !branch.includes(kind) {
            continue;
        }
        for (index, card) in cards.iter().enumerate() {
            if kind == Kind::Beast && card.exhausted_beast() { continue; }
            let slot = index as u32;
            let name = card.selection.name.as_str().into();
            let source = match kind {
                Kind::Skill => BattleCard::Skill { slot, name },
                Kind::Item => BattleCard::Item { slot, name },
                _ => BattleCard::Beast { slot, name },
            };
            let card =
                WsnSelectedCard::from_selection(&card.selection, kind).held(owner, Some(&source));
            if branch.matches(&card) {
                return Ok(Some(card));
            }
        }
    }
    Ok(None)
}

pub(super) fn find_backpack_keycode(
    party: &Party,
    branch: &WsnKeycodeBranch,
) -> Result<Option<WsnSelectedCard>, String> {
    for (index, card) in party.backpack.iter().enumerate() {
        let mut card = match card {
            BackpackCard::NextSkill(card) if branch.skill => skill_keycodes(card)?,
            BackpackCard::ClassicItem(card) if branch.item => {
                WsnSelectedCard::from_selection(&read_stored_item(card)?.selection, Kind::Item)
            }
            BackpackCard::NextItem(card) if branch.item => next_item_keycodes(card)?,
            BackpackCard::ClassicBeast(card) if branch.beast => {
                let card = if card.wsn.is_some() {
                    wsn_content::read_owned_beast(card, 1)?
                } else {
                    read_classic_beast(&card.classic_wid)?
                };
                WsnSelectedCard::from_selection(&card.selection, Kind::Beast)
            }
            BackpackCard::NextBeast(card) if branch.beast => {
                let (name, _, codes) = read_beast_with_keycodes(&card.next_wid)?;
                WsnSelectedCard::new(name, codes, Kind::Beast)
            }
            _ => continue,
        };
        if branch.matches(&card) {
            card.backpack_index = Some(index);
            return Ok(Some(card));
        }
    }
    Ok(None)
}

fn hand_for_search(deck: &BattleDeck, status: &MemberStatus) -> Vec<BattleCard> {
    if deck.discard_hand || !status.matches_life_status(LifeStatus::Active) {
        Vec::new()
    } else {
        deck.hand.clone()
    }
}

fn skill_keycodes(card: &BackpackSkill) -> Result<WsnSelectedCard, String> {
    let card = read_owned_skill(card)?;
    Ok(WsnSelectedCard::new(card.name, card.keycodes, Kind::Skill))
}

fn item_keycodes(card: &EquippedItem) -> Result<WsnSelectedCard, String> {
    match card {
        EquippedItem::Classic(card) => Ok(WsnSelectedCard::from_selection(
            &read_stored_item(card)?.selection,
            Kind::Item,
        )),
        EquippedItem::Next(card) => next_item_keycodes(card),
    }
}

fn next_item_keycodes(card: &NextCardStack) -> Result<WsnSelectedCard, String> {
    let (name, _, codes) = read_item(&card.next_wid)?;
    Ok(WsnSelectedCard::new(name, codes, Kind::Item))
}
