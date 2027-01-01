//! Event commands that grant, find, or remove scenario cards.

use super::*;

#[derive(Clone, Copy)]
enum EventCardKind {
    Item,
    Skill,
    Beast,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PocketKind {
    Item,
    Skill,
}

#[derive(Clone, Copy)]
pub(super) struct PocketRemoval {
    kind: PocketKind,
    index: usize,
}

impl PocketRemoval {
    pub(super) fn item(index: usize) -> Self {
        Self {
            kind: PocketKind::Item,
            index,
        }
    }

    pub(super) fn skill(index: usize) -> Self {
        Self {
            kind: PocketKind::Skill,
            index,
        }
    }

    pub(super) fn rebase(self, kind: PocketKind, index: usize) -> Option<usize> {
        if self.kind != kind || index < self.index {
            Some(index)
        } else if index == self.index {
            None
        } else {
            Some(index - 1)
        }
    }

    pub(super) fn update_charge(
        self,
        member: usize,
        charge: Option<(usize, usize, bool)>,
    ) -> Option<(usize, usize, bool)> {
        let (slot, index, item) = charge?;
        if slot != member {
            return charge;
        }
        let kind = if item {
            PocketKind::Item
        } else {
            PocketKind::Skill
        };
        self.rebase(kind, index).map(|index| (slot, index, item))
    }

    pub(super) fn remove_from_cast(self, cast: &mut CastState) {
        match self.kind {
            PocketKind::Item => {
                cast.item_cards.remove(self.index);
                cast.items.remove(self.index);
                for (index, card) in cast.items.iter_mut().enumerate() {
                    if let BattleCard::Item { slot, .. } = card {
                        *slot = index as u32;
                    }
                }
            }
            PocketKind::Skill => {
                cast.skill_cards.remove(self.index);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum PartyRemovalReason {
    Event,
    Consumed,
}

impl PartyRemovalReason {
    pub(super) fn charge_after(
        self,
        removal: PocketRemoval,
        slot: usize,
        charge: Option<(usize, usize, bool)>,
    ) -> Option<(usize, usize, bool)> {
        match self {
            Self::Event => removal.update_charge(slot, charge),
            // Consumption settles a charge, it is not another event deletion.
            Self::Consumed => charge,
        }
    }
}

// A selected WSN card is a pocket position, not a card name. Keep the position
// synchronized when another event removes a preceding card.
fn rebase_selected_pocket(selected: &mut Option<WsnSelectedCard>, owner: Selected,
    kind: wsn_keycode::Kind, index: usize, compact: bool) {
    let Some(card) = selected.as_mut() else { return; };
    if card.owner != Some(owner) || card.kind != kind { return; }
    let slot = match card.source.as_mut() {
        Some(BattleCard::Skill {slot,..} | BattleCard::Item {slot,..} | BattleCard::Beast {slot,..}) => slot,
        _ => return,
    };
    if *slot as usize == index {
        *selected = None;
    } else if compact && (*slot as usize) > index {
        *slot -= 1;
    }
}

fn rebase_selected_backpack(selected: &mut Option<WsnSelectedCard>, index: usize, compact: bool) {
    let Some(slot) = selected.as_mut().and_then(|card| card.backpack_index.as_mut()) else { return; };
    if *slot == index {
        *selected = None;
    } else if compact && *slot > index {
        *slot -= 1;
    }
}

fn finish_party_pocket_removal(
    removal: PocketRemoval,
    reason: PartyRemovalReason,
    slot: usize,
    activation: &mut Option<CardActivation>,
    round: &mut BattleRound,
    decks: &mut [BattleDeck],
) {
    if let Some(activation) = activation {
        activation.pocket_card_removed(slot, removal, reason);
    }
    if let Some(deck) = decks.get_mut(slot) {
        round.remove_party_pocket_card(deck, slot, removal);
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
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
        party: &mut Party,
        status: &[MemberStatus],
        slot: usize,
    ) -> Result<(), String> {
        let status = status
            .get(slot)
            .filter(|status| !status.vanished)
            .ok_or("unknown party member")?;
        teach_skill(party, slot, status.level, &self.card, self.level, 1)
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
        .map(|card| {
            let mut view = json!({"name": card.selection.name, "remaining_uses": card.uses});
            if crate::numeric_display() {
                view["numeric_details"] = card.numeric_view();
                view["max_uses"] = json!(card.limit);
            }
            view
        })
        .collect();
    if !active.is_empty() {
        view["beasts"] = json!(active);
    }
}

pub(super) trait WsnCardSearch {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected>;
    fn party_candidates(&self) -> Vec<u8>;
    fn random_party_member(&self) -> Option<Selected>;
    fn companions(&self) -> &Companions;
    fn item_enemies(&mut self) -> Result<Vec<Selected>, String>;
    fn card_identity(&self, kind: WsnCardKind, id: u32) -> Result<Option<(String, String)>, String>;
    fn party(&self) -> &Party;
    fn party_beasts(&self, slot: u8) -> &[CombatCard];
    fn cast(&mut self, target: Selected) -> Result<&CastState, String>;
}

impl WsnCardSearch for EventState {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.resolve_classic_member(selected)
    }

    fn party_candidates(&self) -> Vec<u8> {
        self.classic_card_candidates()
    }

    fn random_party_member(&self) -> Option<Selected> {
        event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
            .map(Selected::Party)
    }

    fn companions(&self) -> &Companions {
        &self.classic_companions
    }

    fn item_enemies(&mut self) -> Result<Vec<Selected>, String> {
        Ok(self
            .visible_card_search_enemies()?
            .into_iter()
            .map(Selected::Enemy)
            .filter(|&enemy| !self.fighter_reversed(enemy))
            .collect())
    }

    fn card_identity(&self, kind: WsnCardKind, id: u32) -> Result<Option<(String, String)>, String> {
        let files = self.wsn_files.as_ref().ok_or("missing WSN scenario")?;
        wsn_content::card_identity(files, kind.resource(), id)
    }

    fn party(&self) -> &Party {
        &self.inn_state.party
    }

    fn party_beasts(&self, slot: u8) -> &[CombatCard] {
        self.party_beasts.get(&slot).map_or(&[], Vec::as_slice)
    }

    fn cast(&mut self, target: Selected) -> Result<&CastState, String> {
        self.cast_state(target).map(|cast| &*cast)
    }
}

fn companion_item_targets(companions: &Companions) -> impl Iterator<Item = Selected> + '_ {
    companions
        .0
        .iter()
        .filter(|cast| !cast.state.status.vanished && !cast.state.coupons.contains_key("：Ｒ"))
        .map(|cast| Selected::Companion(cast.id))
}

pub(super) fn wsn_card_branch(
    search: &mut impl WsnCardSearch,
    branch: WsnCardBranch,
    initial: Option<Selected>,
) -> Result<(bool, SelectionUpdate<Selected>), String> {
    let mut selected = initial;
    use WsnCardScope::{
        Backpack, Companions, Enemy, Field, FieldCasts, Party, PartyAndBackpack, Random,
    };
    let WsnCardBranch {
        kind,
        id,
        quantity,
        scope,
        invert,
    } = branch;
    let recording=crate::debug_trace::recording_decisions();
    let mut observations=Vec::new();
    let mut evaluated=0usize;
    let mut holder_count=0usize;
    let mut total_count=None;
    let mut card_name=None;
    // Record only counts produced by the real search. For a short-circuited
    // search, retain the decisive holder as well as the first observations.
    macro_rules! observe {
        ($holder:expr,$count:expr,$decisive:expr) => {
            if recording {
                let holder:Option<Selected>=$holder;
                let count=$count;
                if evaluated<6 || $decisive {
                    let owner=holder.map_or_else(||json!({"kind":"backpack"}),|h|crate::debug_trace::target_id(Some(h)));
                    if observations.len()==6 {observations.pop();}
                    observations.push(json!({"index":evaluated,"holder":owner,"count":count,"matched":(count>=quantity)!=invert}));
                }
                evaluated+=1;
            }
        };
    }
    macro_rules! result {
        ($found:expr,$selected:expr,$reason:expr) => {{
            let found=$found;
            let selected=$selected;
            if recording {
                crate::debug_trace::decision("owned_card",json!(found),json!({
                    "card_kind":kind.resource(),"card_id":id,"card_name":card_name,
                    "scope":format!("{scope:?}"),"required":quantity,"invert":invert,
                    "holder_count":holder_count,"evaluated":evaluated,
                    "unevaluated":holder_count.saturating_sub(evaluated),
                    "holders_omitted":evaluated.saturating_sub(observations.len()),
                    "holders":observations,"actual_count":total_count,
                    "reason":$reason,"selected":crate::debug_trace::target_id(selected)
                }));
            }
            Ok((found,SelectionUpdate::between(initial,selected)))
        }};
    }
    let Some((name, description)) = search.card_identity(kind, id)? else {
        return result!(false, selected,"card_definition_missing");
    };
    if recording {card_name=Some(crate::debug_trace::short(&name));}
    if scope == WsnCardScope::Selected {
        selected = search.selected_target(selected);
        let Some(target) = selected else {
            return result!(false, selected,"no_selected_holder");
        };
        let count = count_wsn_cards(search, kind, Some(target), &name, &description)?;
        holder_count=1;
        total_count=Some(count);
        observe!(Some(target),count,true);
        return result!((count >= quantity) != invert, selected,"selected_holder");
    }
    // None represents the backpack. Field tests each holder separately.
    let mut holders: Vec<_> = match scope {
        Party | Random | PartyAndBackpack | Field | FieldCasts => search
            .party_candidates()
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
        holders.extend(search.item_enemies()?.into_iter().map(Some));
    }
    if scope == Companions {
        holders.extend(companion_item_targets(search.companions()).map(Some));
    }

    holder_count=holders.len();
    let mut total = 0_u32;
    let mut first_member = None;
    for holder in holders {
        let count = count_wsn_cards(search, kind, holder, &name, &description)?;
        let found = (count >= quantity) != invert;
        observe!(holder,count,(scope==Party&&!found)||(scope!=Party&&scope!=PartyAndBackpack&&found));
        match scope {
            Party if !found => {
                selected = holder;
                return result!(false, selected,"party_member_failed");
            }
            Party => {}
            PartyAndBackpack => {
                total = total.saturating_add(count);
                if first_member.is_none() && found {
                    first_member = holder;
                }
            }
            _ if found => {
                return result!(true, holder.or(selected),"holder_matched");
            }
            _ => {}
        }
    }
    match scope {
        Party => result!(true, search.random_party_member().or(selected),"all_party_members_passed"),
        PartyAndBackpack => {
            total_count=Some(total);
            result!((total >= quantity) != invert, first_member.or(selected),"combined_count")
        },
        _ => result!(false, selected,"no_holder_matched"),
    }
}

fn count_wsn_cards(
    search: &mut impl WsnCardSearch,
    kind: WsnCardKind,
    holder: Option<Selected>,
    name: &str,
    description: &str,
) -> Result<u32, String> {
    if kind == WsnCardKind::Beast {
        let count = |beasts: &[CombatCard]| beasts.iter()
            .filter(|card| !card.exhausted_beast() && card.matches_identity(name, description)).count() as u32;
        return match holder {
            None => search.party().backpack.iter().try_fold(0_u32, |count, card| {
                Ok(count.saturating_add(matching_beast_quantity(card, name, description)?))
            }),
            Some(Selected::Party(slot)) => Ok(count(search.party_beasts(slot))),
            Some(cast) => Ok(count(&search.cast(cast)?.beasts)),
        };
    }
    if kind == WsnCardKind::Skill {
        let matches = |skill: &SkillDefinition| skill.name == name && skill.description == description;
        return match holder {
            None => EventState::count_skill_matches(
                search.party().backpack.iter().filter_map(|card| {
                    if let BackpackCard::NextSkill(skill) = card { Some(skill) } else { None }
                }), u32::MAX, &matches),
            Some(Selected::Party(slot)) => EventState::count_skill_matches(
                search.party().members.as_ref().and_then(|members| members.get(usize::from(slot)))
                    .into_iter().flat_map(|member| &member.skills), u32::MAX, &matches),
            Some(cast) => Ok(search.cast(cast)?.skill_cards.iter()
                .filter(|card| card.matches_identity(name, description)).count() as u32),
        };
    }
    match holder {
        None => search
            .party()
            .backpack
            .iter()
            .try_fold(0_u32, |count, card| {
                Ok(count.saturating_add(matching_item_quantity(card, name, description)?))
            }),
        Some(Selected::Party(slot)) => search
            .party()
            .members
            .as_ref()
            .and_then(|members| members.get(usize::from(slot)))
            .into_iter()
            .flat_map(|member| &member.items)
            .try_fold(0, |count, card| {
                Ok(count + u32::from(equipped_item_matches(card, name, description)?))
            }),
        Some(cast) => Ok(search
            .cast(cast)?
            .item_cards
            .iter()
            .filter(|card| card.matches_identity(name, description))
            .count() as u32),
    }
}

pub(super) fn classic_item_identity(
    directory: &Path,
    wsn_files: Option<&crate::wsn::Files>,
    id: u32,
) -> Result<Option<(String, String)>, String> {
    if let Some(files) = wsn_files {
        wsn_content::card_identity(files, "ItemCard", id)
    } else {
        crate::cards::find_item_optional(directory, id as i32)?
            .map(|(name, bytes)| Ok((name, crate::cards::classic_item_description(&bytes)?)))
            .transpose()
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
        let materials = super::card_play::capture_binary_materials(&origin, &wid.bytes, if matches!(header, Header::Item) { 3 } else { 6 })?;
        let origin = crate::scenario_archive::persistent_origin(&origin);
        Ok(NextCardStack {
            materials: Some(materials),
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
                rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot as u8), wsn_keycode::Kind::Item, index, true);
                finish_party_pocket_removal(
                    PocketRemoval::item(index),
                    PartyRemovalReason::Consumed,
                    slot,
                    &mut self.card_activation,
                    &mut self.battle_round,
                    &mut self.battle_decks,
                );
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

    fn selected_card_target(&mut self) -> Option<Selected> {
        if self.classic {
            self.classic_selected_member()
        } else {
            self.card_search_selection()
        }
    }

    fn supports_selected_card_target(&self, kind: EventCardKind, target: Selected) -> bool {
        self.classic
            || matches!(kind, EventCardKind::Beast)
            || !matches!(target, Selected::Companion(_))
    }

    fn random_card_member(&self) -> Option<Selected> {
        if self.classic {
            event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                .map(Selected::Party)
        } else {
            self.random_party_member(None)
        }
    }

    fn party_card_candidates(&self) -> Vec<u8> {
        if self.classic {
            self.classic_card_candidates()
        } else {
            self.member_candidates(true)
        }
    }

    fn next_random_card_grant_candidates(&self) -> Vec<u8> {
        let active = self.member_candidates(false);
        if active.is_empty() {
            self.member_candidates(true)
        } else {
            active
        }
    }

    fn search_card_backpack(
        &self,
        mut remaining: u32,
        count: impl Fn(&BackpackCard) -> Result<u32, String>,
    ) -> Result<u32, String> {
        for card in &self.inn_state.party.backpack {
            if remaining == 0 {
                break;
            }
            remaining = remaining.saturating_sub(count(card)?);
        }
        Ok(remaining)
    }

    // Common branch order: party in slot order, backpack, then visible enemies for the field.
    // Scopes 1/2 test individual party pockets (any/all); scope 4 pools party and backpack.
    // Scope 5 tests individual holders, with the backpack as a separate holder.
    // Scopes 3/6/7 search the backpack, then learners for legacy skill searches.
    fn search_owned_cards(
        &mut self,
        kind: EventCardKind,
        scope: u8,
        quantity: u32,
        count: impl Fn(&mut Self, Selected, u32) -> Result<u32, String>,
        search_backpack: impl FnOnce(&Self, u32) -> Result<u32, String>,
    ) -> Result<bool, String> {
        let mut remaining = quantity;
        let mut first_holder = None;
        if matches!(scope, 1 | 2 | 4 | 5) {
            for slot in self.party_card_candidates() {
                let holder = Selected::Party(slot);
                let found = count(self, holder, quantity)?;
                match scope {
                    2 if found < quantity => {
                        self.selected = Some(holder);
                        return Ok(false);
                    }
                    1 | 5 if found >= quantity => {
                        self.selected = Some(holder);
                        return Ok(true);
                    }
                    4 => {
                        remaining = remaining.saturating_sub(found);
                        if found >= quantity
                            && (!matches!(kind, EventCardKind::Skill) || self.classic)
                        {
                            first_holder.get_or_insert(holder);
                        }
                    }
                    _ => {}
                }
            }
            if scope == 2 {
                let rolled = self.random_card_member();
                self.selected = if self.classic {
                    rolled.or(self.selected)
                } else {
                    rolled
                };
                return Ok(true);
            }
            if scope == 1 {
                return Ok(false);
            }
            // Beast branches publish a pooled-scope holder only after a successful search.
            if !matches!(kind, EventCardKind::Beast) {
                self.selected = first_holder.or(self.selected);
            }
        }
        remaining = search_backpack(self, remaining)?;
        if !self.classic && matches!(kind, EventCardKind::Skill) && matches!(scope, 3 | 6 | 7) {
            // Modern skills belong to their learners, including for legacy backpack searches.
            for slot in self.party_card_candidates() {
                remaining -= count(self, Selected::Party(slot), remaining)?;
            }
        }
        if scope == 5 && remaining != 0 {
            for index in self.visible_card_search_enemies()? {
                let holder = Selected::Enemy(index);
                if self.classic && self.fighter_reversed(holder) {
                    continue;
                }
                if count(self, holder, quantity)? >= quantity {
                    self.selected = Some(holder);
                    return Ok(true);
                }
            }
        }
        if remaining == 0 && matches!(kind, EventCardKind::Beast) {
            self.selected = first_holder.or(self.selected);
        }
        Ok(remaining == 0)
    }

    // Loss scopes 0/1 resolve one holder without changing the selection for a random loss.
    // Item and beast loss visit party pockets before the backpack. Skill loss starts in
    // the backpack for scopes 3/6/7. Field loss visits visible enemies last.
    fn card_loss_target(&mut self, scope: u8) -> Option<Selected> {
        match scope {
            0 => self.selected_card_target(),
            1 => self.random_card_member(),
            _ => None,
        }
    }

    fn card_loss_casts(
        &mut self,
        kind: EventCardKind,
        scope: u8,
        target: Option<Selected>,
    ) -> Result<Vec<Selected>, String> {
        if scope == 5 {
            return Ok(self
                .visible_card_search_enemies()?
                .into_iter()
                .map(Selected::Enemy)
                .collect());
        }
        Ok(target
            .filter(|target| scope == 0 && !matches!(target, Selected::Party(_)))
            // Only NEXT item loss excludes selected companions.
            .filter(|&target| {
                !matches!(kind, EventCardKind::Item)
                    || self.supports_selected_card_target(kind, target)
            })
            .into_iter()
            .collect())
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
            self.next_random_card_grant_candidates()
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

    pub(super) fn wsn_card_branch(&mut self, branch: WsnCardBranch) -> Result<bool, String> {
        let selected = self.selected;
        let (found, selection) = wsn_card_branch(self, branch, selected)?;
        selection.apply_to(&mut self.selected);
        Ok(found)
    }

    pub(super) fn has_item(&mut self, id: u32, quantity: u32, scope: u8) -> Result<bool, String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported item branch scope {scope}"));
        }
        let Some((name, description)) = self.item_identity(id)? else {
            return Ok(false);
        };
        let count = |state: &mut Self, target, limit| match target {
            Selected::Party(slot) => {
                let mut found = 0;
                if let Some(members) = &state.inn_state.party.members {
                    for item in &members[usize::from(slot)].items {
                        if equipped_item_matches(item, &name, &description)? {
                            found += 1;
                        }
                    }
                }
                Ok(found)
            }
            cast => Ok(state
                .cast_state(cast)?
                .item_cards
                .iter()
                .filter(|card| card.matches_identity(&name, &description))
                .take(limit as usize)
                .count() as u32),
        };
        if scope == 0 {
            return match self.selected_card_target() {
                Some(Selected::Party(slot))
                    if !self.classic && !self.member_candidates(true).contains(&slot) =>
                {
                    Err("unsupported NEXT item branch scope 0".into())
                }
                Some(target) if self.supports_selected_card_target(EventCardKind::Item, target) => {
                    Ok(count(self, target, quantity)? >= quantity)
                }
                _ => Ok(false),
            };
        }
        self.search_owned_cards(
            EventCardKind::Item,
            scope,
            quantity,
            count,
            |state, remaining| {
                state.search_card_backpack(remaining, |card| {
                    matching_item_quantity(card, &name, &description)
                })
            },
        )
    }

    pub(super) fn give_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if self.wsn_files.is_some() {
            return self.give_wsn_beast(id, quantity, scope);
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
        let (_, mut card) = read_beast_record(&mut wid.bytes.as_slice(), 0)
            .map_err(|error| at(&wid.path, error))?;
        let materials = super::card_play::capture_binary_materials(&self.directory, &wid.bytes, 6)?;
        super::card_play::bind_owned_materials(&mut card.selection, &materials);
        let mut overflow = 0_u32;
        if scope == 1 {
            let slots = self.next_random_card_grant_candidates();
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

    fn give_wsn_beast(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if quantity == 0 { return Ok(()); }
        if quantity > crate::wsn::MAX_CARD_OPERATION_QUANTITY as u32 {
            return Err("WSN beast grant exceeds supported quantity".into());
        }
        let files = self.wsn_files.clone().ok_or("missing WSN scenario")?;
        let Some(card) = wsn_content::load_granted_beast(&files, id)? else { return Ok(()); };
        let mut overflow = 0_u32;
        let mut grant = |state: &mut Self, target: Option<Selected>, count| -> Result<(), String> {
            let unassigned = match target {
                Some(target) => state.grant_beasts_to(target, &card, count)?,
                None => count,
            };
            overflow = overflow.checked_add(unassigned).ok_or("WSN beast quantity overflow")?;
            Ok(())
        };
        if scope == 1 {
            for _ in 0..quantity {
                for target in self.wsn_grant_targets(scope)? { grant(self, target, 1)?; }
            }
        } else {
            for target in self.wsn_grant_targets(scope)? { grant(self, target, quantity)?; }
        }
        if overflow != 0 {
            if overflow > crate::wsn::MAX_CARD_OPERATION_QUANTITY as u32 {
                return Err("WSN beast grant exceeds supported quantity".into());
            }
            let item = wsn_content::stored_beast(&card).ok_or("missing WSN beast attachment")?;
            // WSN card instances retain independent local variables and remaining uses.
            // Inn validation requires each stored attachment to have quantity 1.
            self.inn_state.party.backpack.extend(std::iter::repeat_n(
                BackpackCard::ClassicBeast(item), overflow as usize));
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
        let mut card = classic_binary::classic_granted_beast(&bytes)?;
        let materials = super::card_play::capture_binary_materials(&self.directory, &bytes, 6)?;
        super::card_play::bind_owned_materials(&mut card.selection, &materials);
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
                let slots = event::classic_card_grant_candidates(
                    &self.status,
                    self.inn_state.party.members.as_deref(),
                );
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
        let origin = crate::scenario_archive::persistent_origin(&origin);
        let backpack = &mut self.inn_state.party.backpack;
        if let Some(stack) = backpack.iter_mut().find_map(|entry| match entry {
            BackpackCard::ClassicBeast(stack)
                if stack.id == id as i32
                    && stack.origin == origin
                    && stack.classic_wid.as_ref() == bytes
                    && stack.materials.as_ref() == Some(&materials) =>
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
                materials: Some(materials),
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
        let count = |state: &mut Self, target, limit| {
            let beasts: &[CombatCard] = match target {
                Selected::Party(slot) => state.party_beasts.get(&slot).map_or(&[], Vec::as_slice),
                cast => &state.cast_state(cast)?.beasts,
            };
            Ok(beasts
                .iter()
                .filter(|card| {
                    !card.exhausted_beast() && card.matches_identity(&name, &description)
                })
                .take(limit as usize)
                .count() as u32)
        };
        if scope == 0 {
            return match self.selected_card_target() {
                Some(target) => Ok(count(self, target, quantity)? == quantity),
                None => Ok(false),
            };
        }
        self.search_owned_cards(
            EventCardKind::Beast,
            scope,
            quantity,
            count,
            |state, remaining| {
                state.search_card_backpack(remaining, |card| {
                    matching_beast_quantity(card, &name, &description)
                })
            },
        )
    }

    pub(super) fn lose_wsn_selected_card(&mut self, kind: WsnCardKind) -> Result<(), String> {
        use wsn_keycode::Kind;
        let expected = match kind {
            WsnCardKind::Item => Kind::Item,
            WsnCardKind::Skill => Kind::Skill,
            WsnCardKind::Beast => Kind::Beast,
        };
        let Some(card) = self.wsn_selected_card.clone().filter(|card| card.kind == expected) else {
            return Ok(());
        };
        if let Some(index) = card.backpack_index {
            let backpack = &mut self.inn_state.party.backpack;
            let Some(entry) = backpack.get_mut(index) else { return Ok(()); };
            let remove = match entry {
                BackpackCard::NextSkill(skill) if expected == Kind::Skill && skill.name == card.name => true,
                BackpackCard::ClassicItem(item) if expected == Kind::Item && item.name == card.name => {
                    item.quantity = item.quantity.saturating_sub(1); item.quantity == 0
                }
                BackpackCard::NextItem(item) if expected == Kind::Item && item.name == card.name => {
                    item.quantity = item.quantity.saturating_sub(1); item.quantity == 0
                }
                BackpackCard::ClassicBeast(item) if expected == Kind::Beast && item.name == card.name => {
                    item.quantity = item.quantity.saturating_sub(1); item.quantity == 0
                }
                BackpackCard::NextBeast(item) if expected == Kind::Beast && item.name == card.name => {
                    item.quantity = item.quantity.saturating_sub(1); item.quantity == 0
                }
                _ => return Ok(()),
            };
            if remove { backpack.remove(index); }
            self.wsn_selected_card = self.card_activation.as_ref().and_then(|active| active.in_use_card.clone());
            return Ok(());
        }
        let Some(owner) = card.owner else { return Ok(()); };
        let index = match (&card.source, expected) {
            (Some(BattleCard::Item {slot,..}), Kind::Item)
            | (Some(BattleCard::Skill {slot,..}), Kind::Skill)
            | (Some(BattleCard::Beast {slot,..}), Kind::Beast) => *slot as usize,
            _ => return Ok(()),
        };
        if expected == Kind::Beast {
            let compact = self.battle.is_none();
            let beasts = match owner {
                Selected::Party(slot) => self.party_beasts.entry(slot).or_default(),
                cast => &mut self.cast_state(cast)?.beasts,
            };
            if !beasts.get(index).is_some_and(|beast| !beast.exhausted_beast() && beast.selection.name == card.name) {
                return Ok(());
            }
            if compact {
                beasts.remove(index);
            } else {
                // Queued beast actions refer to these slots; disable just this one.
                let beast = &mut beasts[index];
                beast.attached = false; beast.uses = Some(0); beast.saved_attachment = None;
            }
        } else {
            let removal = if expected == Kind::Item { PocketRemoval::item(index) } else { PocketRemoval::skill(index) };
            match owner {
                Selected::Party(slot) => {
                    let slot = usize::from(slot);
                    let Some(member) = self.inn_state.party.members.as_mut().and_then(|members| members.get_mut(slot)) else {
                        return Ok(());
                    };
                    if expected == Kind::Item {
                        if !member.items.get(index).is_some_and(|item| item.name() == card.name) { return Ok(()); }
                        member.items.remove(index);
                    } else {
                        if !member.skills.get(index).is_some_and(|skill| skill.name == card.name) { return Ok(()); }
                        member.skills.remove(index);
                    }
                    finish_party_pocket_removal(removal, PartyRemovalReason::Event, slot,
                        &mut self.card_activation, &mut self.battle_round, &mut self.battle_decks);
                }
                target => {
                    let cast = self.cast_state(target)?;
                    let pocket = if expected == Kind::Item { &cast.item_cards } else { &cast.skill_cards };
                    if !pocket.get(index).is_some_and(|entry| entry.selection.name == card.name) {
                        return Ok(());
                    }
                    let cast = match target {
                        Selected::Enemy(index) => self.enemy_states.get_mut(&index).unwrap(),
                        Selected::Companion(id) => self.classic_companions.state_mut(id)?,
                        Selected::Party(_) => unreachable!(),
                    };
                    self.battle_round.remove_cast_pocket_card(cast, target, removal);
                }
            }
        }
        // An active card can still be referenced by the running event, but its
        // physical pocket position is no longer valid.
        if let Some(active) = &mut self.card_activation {
            if active.runtime_charge.is_some() {
                active.runtime_pocket_removed(owner, expected, index,
                    expected != Kind::Beast || self.battle.is_none());
            } else if let Some(in_use) = &mut active.in_use_card {
                if (expected == Kind::Beast || !matches!(owner, Selected::Party(_)))
                    && in_use.owner == Some(owner) && in_use.kind == expected
                    && in_use.source.as_ref() == card.source.as_ref() {
                    in_use.source = None;
                }
            }
        }
        self.wsn_selected_card = self.card_activation.as_ref().and_then(|active| active.in_use_card.clone());
        Ok(())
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
            let mut removed = Vec::new();
            for (index, card) in beasts.iter_mut().enumerate() {
                if *remaining == Some(0) {
                    break;
                }
                if !card.exhausted_beast() && card.matches_identity(&name, &description) {
                    // Queued beast actions refer to pocket indices until the round ends.
                    card.attached = false;
                    card.uses = Some(0);
                    card.saved_attachment = None;
                    *remaining = remaining.map(|count| count - 1);
                    removed.push(index);
                }
            }
            removed
        };
        let target = self.card_loss_target(scope);
        if matches!(scope, 2 | 4 | 5) {
            let slots = if self.classic && scope != 5 {
                self.classic_card_candidates()
            } else {
                self.member_candidates(true)
            };
            for slot in slots {
                if let Some(beasts) = self.party_beasts.get_mut(&slot) {
                    for index in remove(beasts, &mut remaining) {
                        rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot), wsn_keycode::Kind::Beast, index, false);
                        if let Some(active) = &mut self.card_activation {
                            active.runtime_pocket_removed(Selected::Party(slot), wsn_keycode::Kind::Beast, index, false);
                        }
                    }
                }
            }
        } else if let Some(Selected::Party(slot)) = target {
            if let Some(beasts) = self.party_beasts.get_mut(&slot) {
                for index in remove(beasts, &mut remaining) {
                    rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot), wsn_keycode::Kind::Beast, index, false);
                    if let Some(active) = &mut self.card_activation {
                        active.runtime_pocket_removed(Selected::Party(slot), wsn_keycode::Kind::Beast, index, false);
                    }
                }
            }
        }
        if scope >= 3 && remaining != Some(0) {
            remaining =
                self.remove_from_shared_bag(&name, &description, remaining, Header::Beast)?;
        }
        let casts = if remaining != Some(0) {
            self.card_loss_casts(EventCardKind::Beast, scope, target)?
        } else {
            Vec::new()
        };
        for target in casts {
            let positions = remove(&mut self.cast_state(target)?.beasts, &mut remaining);
            for index in positions {
                rebase_selected_pocket(&mut self.wsn_selected_card, target, wsn_keycode::Kind::Beast, index, false);
                if let Some(active) = &mut self.card_activation {
                    active.runtime_pocket_removed(target, wsn_keycode::Kind::Beast, index, false);
                }
            }
            if remaining == Some(0) {
                break;
            }
        }
        if self.battle.is_none() {
            self.party_beasts.retain(|&slot, beasts| {
                for (index, card) in beasts.iter().enumerate().rev() {
                    if card.exhausted_beast() {
                        rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot), wsn_keycode::Kind::Beast, index, true);
                        if let Some(active) = &mut self.card_activation {
                            active.runtime_pocket_removed(Selected::Party(slot), wsn_keycode::Kind::Beast, index, true);
                        }
                    }
                }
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
        if self.classic || self.wsn_files.is_some() {
            classic_item_identity(&self.directory, self.wsn_files.as_deref(), id)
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
        let target = self.card_loss_target(scope);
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
                        rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot as u8), wsn_keycode::Kind::Item, index, true);
                        finish_party_pocket_removal(
                            PocketRemoval::item(index),
                            PartyRemovalReason::Event,
                            slot,
                            &mut self.card_activation,
                            &mut self.battle_round,
                            &mut self.battle_decks,
                        );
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
            let casts = self.card_loss_casts(EventCardKind::Item, scope, target)?;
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
                    rebase_selected_pocket(&mut self.wsn_selected_card, target, wsn_keycode::Kind::Item, slot, true);
                    if let Some(active) = &mut self.card_activation {
                        active.runtime_pocket_removed(target, wsn_keycode::Kind::Item, slot, true);
                    }
                    self.battle_round.remove_cast_pocket_card(
                        cast,
                        target,
                        PocketRemoval::item(slot),
                    );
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
        for &(index, count) in updates.iter().rev() {
            rebase_selected_backpack(&mut self.wsn_selected_card, index, count == 0);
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
                if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("owned_keycode_target",json!(found),json!({"keycode":crate::debug_trace::short(keycode),"owner":"party","slot":slot}));}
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
        for (index,card) in self.inn_state.party.backpack.iter().enumerate() {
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
            if crate::debug_trace::recording_decisions(){crate::debug_trace::decision("owned_keycode_target",json!(found),json!({"keycode":crate::debug_trace::short(keycode),"owner":"backpack","index":index}));}
            if found {
                return Ok(true);
            }
        }
        if !self.classic && search_skills && scope != 3 {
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
        self.register_members();
        teach_skill(
            &mut self.inn_state.party, slot,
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
            self.give_wsn_skill(id, quantity, scope)?;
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
        let materials = super::card_play::capture_binary_materials(&origin, &bytes, 5)?;
        let origin = crate::scenario_archive::persistent_origin(&origin);
        let card = BackpackSkill {
            materials: Some(materials),
            id,
            name: skill.name.clone(),
            origin,
            wid: bytes.into(),
            wsn: None,
            learned: !skill.backpack_compatible,
            remaining_uses: None,
            return_uses: None,
        };
        // Classic/Py combined and field grants go to the backpack. Preserve
        // NEXT's existing learning prompt until native grant semantics have
        // been verified, including compatible definitions.
        let mut unassigned = if scope >= 3 { quantity } else { 0 };
        match scope {
            0 => {
                let target = self.selected_card_target();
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
                    let Some(Selected::Party(slot)) = self.random_card_member() else {
                        break;
                    };
                    self.teach_skill(slot, &card, skill.level, 1)?;
                }
            }
            2 => {
                for slot in self.party_card_candidates() {
                    self.teach_skill(slot, &card, skill.level, quantity)?;
                }
            }
            _ => {}
        }
        if self.classic && skill.backpack_compatible {
            let mut stored = card;
            stored.remaining_uses = Some(0);
            self.inn_state.party.backpack.try_reserve(unassigned as usize).map_err(|err| err.to_string())?;
            self.inn_state.party.backpack.extend(std::iter::repeat_n(BackpackCard::NextSkill(stored), unassigned as usize));
            return Ok(None);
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

    fn wsn_grant_targets(&mut self, scope: u8) -> Result<Vec<Option<Selected>>, String> {
        let mut targets = match scope {
            0 => self.resolve_classic_member(self.selected).into_iter().map(Some).collect(),
            1 => event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                .map(Selected::Party).into_iter().map(Some).collect(),
            2 | 4 | 5 | 8 => self.classic_card_candidates().into_iter()
                .map(|slot| Some(Selected::Party(slot))).collect(),
            3 | 6 | 7 => Vec::new(),
            _ => return Err(format!("unsupported WSN card grant scope {scope}")),
        };
        if scope == 0 && self.selected.is_none() { self.selected = targets.first().copied().flatten(); }
        if matches!(scope, 3 | 4 | 5) { targets.push(None); }
        if matches!(scope, 5 | 6 | 8) {
            targets.extend(self.visible_card_search_enemies()?.into_iter()
                .map(Selected::Enemy).filter(|&enemy| !self.fighter_reversed(enemy)).map(Some));
        }
        if scope == 7 { targets.extend(companion_item_targets(&self.classic_companions).map(Some)); }
        Ok(targets)
    }

    fn give_wsn_skill(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        // Reboot GetContent.get_cards treats Field/PartyAndBackpack grants
        // as backpack grants, unlike the corresponding possession branches.
        let scope = if matches!(scope, 4 | 5) { 3 } else { scope };
        if quantity == 0 { return Ok(()); }
        if quantity > crate::wsn::MAX_CARD_OPERATION_QUANTITY as u32 {
            return Err("WSN skill grant exceeds supported quantity".into());
        }
        let path = self.wsn_files.clone().ok_or("no WSN scenario path")?;
        let Some(stored) = wsn_content::load_owned_card(&path, "SkillCard", id as i32)? else {
            return Ok(());
        };
        let skill = BackpackSkill {
            materials: None, id, name: stored.name, origin: stored.origin,
            wid: Default::default(), wsn: stored.wsn, learned: false,
            remaining_uses: None, return_uses: None,
        };
        let definition = read_owned_skill(&skill)?;
        let mut overflow = 0_u32;
        let mut grant = |state: &mut Self, target: Option<Selected>, count: u32| -> Result<(), String> {
            let unassigned = match target {
                None => count,
                Some(Selected::Party(slot)) => {
                    let member = &mut state.register_members()[usize::from(slot)];
                    let free = member.pocket_capacity().saturating_sub(member.equipped_card_count());
                    let equipped = count.min(free as u32);
                    let mut equipped_skill = skill.clone();
                    equipped_skill.remaining_uses = Some(skill_use_limit(member.level, definition.level));
                    member.skills.extend(std::iter::repeat_n(equipped_skill, equipped as usize));
                    count - equipped
                }
                Some(cast) => {
                    let level = state.cast_state(cast)?.status.level;
                    let card = wsn_content::load_combat_card(&path, "SkillCard", id, level)?
                        .ok_or("missing WSN skill")?;
                    let cast = state.cast_state(cast)?;
                    let free = event::item_pocket_capacity(level).saturating_sub(cast.skill_cards.len());
                    let equipped = count.min(free as u32);
                    cast.skill_cards.extend((0..equipped).map(|_| card.new_instance()));
                    count - equipped
                }
            };
            overflow = overflow.checked_add(unassigned).ok_or("WSN skill grant exceeds supported quantity")?;
            if overflow > crate::wsn::MAX_CARD_OPERATION_QUANTITY as u32 {
                return Err("WSN skill grant exceeds supported quantity".into());
            }
            Ok(())
        };
        if scope == 1 {
            for _ in 0..quantity {
                for target in self.wsn_grant_targets(scope)? { grant(self, target, 1)?; }
            }
        } else {
            for target in self.wsn_grant_targets(scope)? { grant(self, target, quantity)?; }
        }
        let mut skill = skill;
        skill.remaining_uses = Some(0);
        self.inn_state.party.backpack.extend(std::iter::repeat_n(BackpackCard::NextSkill(skill), overflow as usize));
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
        let Some((name, description)) = self.skill_identity(id)? else {
            return if self.classic {
                Ok(false)
            } else {
                Err(format!("no NEXT skill with ID {id}"))
            };
        };
        self.has_skill(scope, quantity, &name, &description)
    }

    fn skill_identity(&self, id: u32) -> Result<Option<(String, String)>, String> {
        match &self.wsn_files {
            Some(path) => wsn_content::card_identity(path, "SkillCard", id),
            None => Ok(self
                .scenario_skill(id)?
                .map(|(skill, _)| (skill.name, skill.description))),
        }
    }

    fn has_skill(
        &mut self,
        scope: u8,
        quantity: u32,
        name: &str,
        description: &str,
    ) -> Result<bool, String> {
        let matches =
            |skill: &SkillDefinition| skill.name == name && skill.description == description;
        let count = |state: &mut Self, holder, limit| match holder {
            Selected::Party(slot) => state.party_skill_count(slot, limit, &matches),
            cast => Ok(state
                .cast_state(cast)?
                .skill_cards
                .iter()
                .filter(|card| card.matches_identity(name, description))
                .take(limit as usize)
                .count() as u32),
        };
        if scope == 0 {
            return match self.selected_card_target() {
                Some(target)
                    if self.supports_selected_card_target(EventCardKind::Skill, target) =>
                {
                    Ok(count(self, target, quantity)? == quantity)
                }
                _ => Ok(false),
            };
        }
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill branch scope {scope}"));
        }
        self.search_owned_cards(
            EventCardKind::Skill,
            scope,
            quantity,
            count,
            |state, remaining| {
                let skills = state
                    .inn_state
                    .party
                    .backpack
                    .iter()
                    .filter_map(|card| match card {
                        BackpackCard::NextSkill(skill) => Some(skill),
                        _ => None,
                    });
                Ok(remaining - Self::count_skill_matches(skills, remaining, &matches)?)
            },
        )
    }

    pub(super) fn remove_skill(&mut self, id: u32, quantity: u32, scope: u8) -> Result<(), String> {
        if scope > if self.classic { 5 } else { 7 } {
            return Err(format!("unsupported skill removal scope {scope}"));
        }
        let Some((name, description)) = self.skill_identity(id)? else {
            return Ok(());
        };
        let matches = |card: &BackpackSkill| -> Result<bool, String> {
            let card = read_owned_skill(card)?;
            Ok(card.name == name && card.description == description)
        };
        let target = self.card_loss_target(scope);
        let limit = if quantity == 0 {
            usize::MAX
        } else {
            quantity as usize
        };
        let mut remaining = limit;
        let remove_shared = |backpack: &mut Vec<BackpackCard>, selected: &mut Option<WsnSelectedCard>, remaining: &mut usize| {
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
                rebase_selected_backpack(selected, index, true);
            }
            Ok::<(), String>(())
        };
        let shared_first = matches!(scope, 3 | 6 | 7);
        if shared_first {
            remove_shared(&mut self.inn_state.party.backpack, &mut self.wsn_selected_card, &mut remaining)?;
        }
        let members = match target {
            Some(Selected::Party(slot)) => vec![slot],
            _ if scope >= 2 => self.member_candidates(true),
            _ => Vec::new(),
        };
        for slot in members {
            if self.classic && scope == 3 { break; }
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
                rebase_selected_pocket(&mut self.wsn_selected_card, Selected::Party(slot), wsn_keycode::Kind::Skill, position, true);
                finish_party_pocket_removal(
                    PocketRemoval::skill(position),
                    PartyRemovalReason::Event,
                    index,
                    &mut self.card_activation,
                    &mut self.battle_round,
                    &mut self.battle_decks,
                );
            }
        }
        if matches!(scope, 4 | 5) {
            remove_shared(&mut self.inn_state.party.backpack, &mut self.wsn_selected_card, &mut remaining)?;
        }
        if remaining == 0 {
            return Ok(());
        }
        let casts = self.card_loss_casts(EventCardKind::Skill, scope, target)?;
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
                rebase_selected_pocket(&mut self.wsn_selected_card, target, wsn_keycode::Kind::Skill, index, true);
                if let Some(active) = &mut self.card_activation {
                    active.runtime_pocket_removed(target, wsn_keycode::Kind::Skill, index, true);
                }
                self.battle_round.remove_cast_pocket_card(
                    cast,
                    target,
                    PocketRemoval::skill(index),
                );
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

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn removal_rebases_only_the_charged_members_matching_pocket() {
        let charge = Some((1, 2, true));
        let event = PartyRemovalReason::Event;
        assert_eq!(event.charge_after(PocketRemoval::item(2), 1, charge), None);
        assert_eq!(
            event.charge_after(PocketRemoval::item(0), 1, charge),
            Some((1, 1, true))
        );
        assert_eq!(
            event.charge_after(PocketRemoval::item(3), 1, charge),
            charge
        );
        assert_eq!(
            event.charge_after(PocketRemoval::skill(2), 1, charge),
            charge
        );
        assert_eq!(
            event.charge_after(PocketRemoval::item(2), 0, charge),
            charge
        );
        let skill = Some((1, 2, false));
        assert_eq!(event.charge_after(PocketRemoval::skill(2), 1, skill), None);
        assert_eq!(
            event.charge_after(PocketRemoval::skill(1), 1, skill),
            Some((1, 1, false))
        );
        let consumed = PartyRemovalReason::Consumed;
        assert_eq!(
            consumed.charge_after(PocketRemoval::item(2), 1, charge),
            charge
        );
        assert_eq!(
            consumed.charge_after(PocketRemoval::item(0), 1, charge),
            charge
        );
    }
}
