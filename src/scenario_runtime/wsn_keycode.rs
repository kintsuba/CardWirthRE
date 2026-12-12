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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Action,
    Skill,
    Item,
    Beast,
}

#[derive(Clone)]
pub(crate) struct WsnSelectedCard {
    pub(crate) name: String,
    pub(super) codes: Vec<String>,
    pub(super) kind: Kind,
    pub(super) owner: Option<Selected>,
    pub(super) source: Option<BattleCard>,
    pub(super) backpack_index: Option<usize>,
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

impl EventState {
    pub(super) fn wsn_keycode_branch(&mut self, branch: &WsnKeycodeBranch) -> Result<bool, String> {
        use WsnKeycodeScope::*;

        if branch.keycode.is_empty() {
            return Ok(false);
        }
        let mut targets = match branch.scope {
            WsnKeycodeScope::Selected => self
                .classic_selected_member()
                .into_iter()
                .map(Some)
                .collect(),
            Party | PartyAndBackpack => self
                .classic_card_candidates()
                .into_iter()
                .map(super::Selected::Party)
                .map(Some)
                .collect(),
            Backpack => Vec::new(),
            SelectedCard => {
                let found = self
                    .wsn_selected_card
                    .clone()
                    .filter(|card| branch.matches(card));
                let eligible = if let Some(card) = &found {
                    branch.includes(card.kind)
                        || (branch.hand && self.selected_card_is_in_hand(card)?)
                } else {
                    false
                };
                if eligible && !branch.invert {
                    if let Some(owner) = found.and_then(|card| card.owner) {
                        self.selected = Some(owner);
                    }
                }
                return Ok(eligible != branch.invert);
            }
        };
        if matches!(branch.scope, Backpack | PartyAndBackpack) {
            targets.push(None);
        }
        for owner in targets {
            let found = match owner {
                Some(owner) => self.find_member_keycode(owner, branch)?,
                None => self.find_backpack_keycode(branch)?,
            };
            if found.is_some() != branch.invert {
                self.selected = owner.or(self.selected);
                if branch.select_card {
                    if let Some(card) = found {
                        self.wsn_selected_card = Some(card);
                    }
                }
                return Ok(true);
            }
        }
        Ok(false)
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
        if let Selected::Party(slot) = owner {
            let member = self
                .inn_state
                .party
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
                for (index, beast) in self
                    .party_beasts
                    .get(&slot)
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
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
        } else {
            let cast = self.cast_state(owner)?;
            for (kind, cards) in [
                (Kind::Skill, &cast.skill_cards),
                (Kind::Item, &cast.item_cards),
                (Kind::Beast, &cast.beasts),
            ] {
                if !branch.includes(kind) {
                    continue;
                }
                for (index, card) in cards.iter().enumerate() {
                    let slot = index as u32;
                    let name = card.selection.name.as_str().into();
                    let source = match kind {
                        Kind::Skill => BattleCard::Skill { slot, name },
                        Kind::Item => BattleCard::Item { slot, name },
                        _ => BattleCard::Beast { slot, name },
                    };
                    let card = WsnSelectedCard::from_selection(&card.selection, kind)
                        .held(owner, Some(&source));
                    if branch.matches(&card) {
                        return Ok(Some(card));
                    }
                }
            }
        }
        Ok(None)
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

    fn find_backpack_keycode(
        &self,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        for (index, card) in self.inn_state.party.backpack.iter().enumerate() {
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
