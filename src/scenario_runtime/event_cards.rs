//! Event commands that grant, find, or remove scenario cards.

use super::*;

#[derive(Clone)]
pub(crate) struct SkillLearning {
    pub(super) card: BackpackSkill,
    pub(super) level: i32,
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

pub(super) fn add_summons(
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

pub(super) fn dismiss_summons(beasts: &mut [CombatCard]) -> bool {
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

impl EventState {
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

    pub(super) fn store_shared_card(
        &mut self,
        incoming: NextCardStack,
        header: Header,
    ) -> Result<(), String> {
        store_shared_card(&mut self.inn_state.party, incoming, header)
    }

    pub(super) fn equip_item(&mut self, slot: usize, index: usize) -> Result<(), String> {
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

    pub(super) fn spend_item(&mut self, slot: usize, index: usize) -> Result<(), String> {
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

    pub(super) fn card_search_selection(&mut self) -> Option<Selected> {
        if self.selected.is_none() {
            self.selected = self.random_party_member(None);
        }
        self.selected
            .filter(|&target| !self.fighter_vanished(target))
    }

    pub(super) fn visible_card_search_enemies(&mut self) -> Result<Vec<usize>, String> {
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

    pub(super) fn give_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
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

    pub(super) fn wsn_item_branch(&mut self, branch: WsnItemBranch) -> Result<bool, String> {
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

    pub(super) fn has_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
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

    pub(super) fn give_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if let Some(path) = &self.wsn_files {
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

    pub(super) fn classic_card_candidates(&self) -> Vec<u8> {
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
        let use_classic_capacity = self.classic || self.wsn_files.is_some();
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

    pub(super) fn has_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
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

    pub(super) fn remove_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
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
        if let Some(path) = &self.wsn_files {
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
        if let Some(path) = &self.wsn_files {
            wsn_content::card_identity(path, "ItemCard", id)
        } else if self.classic {
            crate::cards::find_item_optional(&self.directory, id as i32)?
                .map(|(name, bytes)| Ok((name, crate::cards::classic_item_description(&bytes)?)))
                .transpose()
        } else {
            self.shared_card_identity(id, Header::Item).map(Some)
        }
    }

    pub(super) fn remove_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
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

    pub(super) fn has_keycode(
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

    pub(super) fn teach_skill(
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

    pub(super) fn give_skill(
        &mut self,
        id: u32,
        quantity: u32,
        scope: u8,
    ) -> Result<Option<SkillLearning>, String> {
        if self.wsn_files.is_some() {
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
        let path = self.wsn_files.clone().ok_or("no WSN scenario path")?;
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

    pub(super) fn branch_skill(
        &mut self,
        id: u32,
        quantity: u32,
        scope: u8,
    ) -> Result<bool, String> {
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

    pub(super) fn remove_skill(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill removal scope {scope}"));
        }
        let identity = match &self.wsn_files {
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
}
