use super::wsn_keycode::Kind;
use super::*;
use crate::wsn_expression::{Tables, Value as VariableValue};

struct ReferenceCard {
    name: String,
    kind: Kind,
    rarity: u8,
    price: i64,
    level: i64,
    uses: u32,
    keycodes: Vec<String>,
}

impl ReferenceCard {
    fn into_keycodes(self) -> impl DoubleEndedIterator<Item = String> {
        self.keycodes
            .into_iter()
            .chain(std::iter::once(self.name))
            .filter(|code| !code.is_empty())
    }

    fn from_combat(card: &CombatCard, kind: Kind) -> Self {
        Self {
            name: card.selection.name.clone(),
            kind,
            rarity: card.rarity.unwrap_or_default(),
            price: card.price,
            level: card.selection.level.into(),
            uses: card.uses.unwrap_or_default(),
            keycodes: card.selection.effect.keycodes.clone(),
        }
    }

    fn from_skill(card: &BackpackSkill) -> Option<Self> {
        let definition = read_owned_skill(card).ok()?;
        Some(Self {
            name: definition.name,
            kind: Kind::Skill,
            rarity: definition.rarity.unwrap_or_default(),
            price: 0,
            level: definition.level.into(),
            uses: u32::from(card.remaining_uses.unwrap_or_default()),
            keycodes: definition.keycodes,
        })
    }

    fn from_item(card: &EquippedItem) -> Option<Self> {
        let definition = ItemUse::for_equipped(card).ok()?;
        Some(Self {
            name: card.name().into(),
            kind: Kind::Item,
            rarity: definition.rarity.unwrap_or_default(),
            price: definition.price,
            level: 0,
            uses: definition
                .remaining(card.remaining_uses())
                .unwrap_or_default(),
            keycodes: definition.effect.keycodes,
        })
    }
}

pub(crate) type AreaParty<'a> = (&'a InnState, &'a [MemberStatus]);

pub(crate) struct WsnReferences<'a> {
    inn_state: &'a InnState,
    status: &'a [MemberStatus],
    selected: Option<Selected>,
    classic_companions: &'a Companions,
    party_beasts: &'a PartyBeasts,
    wsn_selected_card: Option<&'a WsnSelectedCard>,
    battle: Option<&'a Battle>,
    enemy_states: Option<&'a HashMap<usize, CastState>>,
    flags: Option<&'a HashMap<String, Flag>>,
    member_names: Option<&'a [String]>,
}

impl<'a> WsnReferences<'a> {
    pub(crate) fn area(
        party: AreaParty<'a>,
        selected: Option<Selected>,
        classic_companions: &'a Companions,
        party_beasts: &'a PartyBeasts,
        wsn_selected_card: Option<&'a WsnSelectedCard>,
    ) -> Self {
        Self {
            inn_state: party.0,
            status: party.1,
            selected,
            classic_companions,
            party_beasts,
            wsn_selected_card,
            battle: None,
            enemy_states: None,
            flags: None,
            member_names: None,
        }
    }

    pub(super) fn for_event(state: &'a EventState) -> Self {
        Self {
            battle: state.battle.as_deref(),
            enemy_states: Some(&state.enemy_states),
            flags: state.variables.as_ref().map(|variables| &variables.flags),
            member_names: state.member_names.as_deref(),
            ..Self::area(
                (&state.inn_state, &state.status),
                state.selected,
                &state.classic_companions,
                &state.party_beasts,
                state.wsn_selected_card.as_ref(),
            )
        }
    }

    pub(crate) fn get_scoped(
        &self,
        name: &str,
        args: &[VariableValue],
        local: Tables<'_>,
        scenario: Tables<'_>,
    ) -> Option<VariableValue> {
        if matches!(name, "steptext" | "stepmax" | "flagtext") {
            return Tables::metadata(local, scenario, name, args, |text| {
                let slot = match self.selected {
                    Some(Selected::Party(slot)) => Some(slot),
                    _ => None,
                };
                let selected = self.selected.and_then(|cast| self.wsn_cast_name(cast));
                let card = self.wsn_selected_card.map(|card| card.name.as_str());
                let names = classic_background_names(
                    text,
                    self.inn_state,
                    self.status,
                    slot,
                    selected,
                    card,
                );
                variable_scope::expand_wsn_text(text, Some(&names), local, scenario)
            });
        }
        self.get(name, args)
    }

    pub(crate) fn get(&self, name: &str, args: &[VariableValue]) -> Option<VariableValue> {
        use VariableValue::{CardInfo, Number, Text};
        let integer = VariableValue::integer::<i64>;

        let party = &self.inn_state.party;
        match (name, args) {
            ("skintype", []) => Some(Text(self.inn_state.skin_type().into())),
            ("partyname", []) => Some(Text(party.name.clone().unwrap_or_default())),
            ("partymoney", []) => Some(integer(party.money.into())),
            ("partynumber", []) => Some(integer(self.wsn_party_fighters().count() as i64)),
            ("yadoname", []) => Some(Text(self.inn_state.name.clone().unwrap_or_default())),
            ("selected", []) => Some(integer(
                self.selected
                    .map_or(0, |fighter| self.wsn_cast_index(fighter)),
            )),
            ("selectedcard", []) => Some(CardInfo(
                self.wsn_selected_card_info().unwrap_or([0, 0, -2]),
            )),
            (
                "cardname" | "cardtype" | "cardrarity" | "cardprice" | "cardlevel" | "cardcount",
                [CardInfo(info)],
            ) => {
                let card = self.wsn_reference_card(*info);
                match name {
                    "cardname" => Some(Text(card.map_or_else(String::new, |card| card.name))),
                    "cardtype" => Some(integer(card.map_or(0, |card| match card.kind {
                        Kind::Action => -1,
                        Kind::Skill => 1,
                        Kind::Item => 2,
                        Kind::Beast => 3,
                    }))),
                    "cardrarity" => Some(integer(card.map_or(-1, |card| i64::from(card.rarity)))),
                    "cardprice" => Some(integer(card.map_or(-1, |card| card.price))),
                    "cardlevel" => Some(integer(
                        card.filter(|card| card.kind == Kind::Skill)
                            .map_or(-1, |card| card.level),
                    )),
                    _ => Some(integer(card.map_or(-1, |card| i64::from(card.uses)))),
                }
            }
            ("keycodetext", [CardInfo(info), index]) => {
                let index = index.truncated_index(0)?;
                let code = self
                    .wsn_reference_card(*info)
                    .and_then(|card| {
                        let mut codes = card.into_keycodes();
                        if index == 0 {
                            // The evaluator passes -1 to Reboot's list indexing.
                            codes.last()
                        } else {
                            codes.nth(usize::try_from(index - 1).ok()?)
                        }
                    })
                    .unwrap_or_default();
                Some(Text(code))
            }
            ("findkeycode", [CardInfo(info), Text(pattern), start @ ..]) if start.len() <= 1 => {
                let start = start
                    .first()
                    .map_or(Some(1), |value| value.truncated_index(0))?;
                let Some(card) = self.wsn_reference_card(*info) else {
                    return Some(integer(0));
                };
                let Ok(start) = usize::try_from(start - 1) else {
                    return Some(integer(0));
                };
                let pattern = keycode_pattern(pattern)?;
                let index = card
                    .into_keycodes()
                    .enumerate()
                    .skip(start)
                    .find(|(_, code)| pattern.matches(code))
                    .map_or(0, |(index, _)| index as i64 + 1);
                Some(integer(index))
            }
            ("casttype" | "castname" | "castlevel" | "liferatio", [index]) => {
                let fighter = self.wsn_cast_at(index.truncated_index(0)?);
                match name {
                    "casttype" => Some(integer(match fighter {
                        Some(Selected::Party(_)) => 1,
                        Some(Selected::Enemy(_)) => 2,
                        Some(Selected::Companion(_)) => 3,
                        None => 0,
                    })),
                    "castname" => Some(Text(
                        fighter
                            .and_then(|fighter| self.wsn_cast_name(fighter))
                            .unwrap_or_default()
                            .into(),
                    )),
                    "castlevel" => Some(integer(
                        fighter
                            .and_then(|fighter| self.wsn_cast_status(fighter))
                            .map_or(0, |status| i64::from(status.level)),
                    )),
                    _ => Some(
                        fighter
                            .and_then(|fighter| self.wsn_cast_status(fighter))
                            .map_or_else(
                                || integer(-1),
                                |status| VariableValue::life_ratio(status.hp(), status.max_hp()),
                            ),
                    ),
                }
            }
            ("couponvalue", [index, Text(coupon)]) => {
                let fighter = self.wsn_cast_at(index.truncated_index(0)?);
                let coupons = fighter.and_then(|fighter| match fighter {
                    Selected::Party(slot) => {
                        Some(&party.members.as_ref()?.get(usize::from(slot))?.coupons)
                    }
                    _ => Some(&self.wsn_cast_state(fighter)?.coupons),
                });
                Some(integer(
                    coupons
                        .and_then(|coupons| coupons.get(coupon))
                        .copied()
                        .unwrap_or_default()
                        .into(),
                ))
            }
            ("findcoupon", [cast, Text(pattern), start @ ..]) if start.len() <= 1 => {
                let cast = cast.truncated_index(0)?;
                let start = start
                    .first()
                    .map_or(Some(1), |value| value.truncated_index(0))?;
                let names = self.wsn_coupon_names(cast).unwrap_or_default();
                Some(integer(find_name(&names, pattern, start)?))
            }
            ("coupontext", [cast, index]) => {
                let cast = cast.truncated_index(0)?;
                let index = index.truncated_index(0)?;
                let names = self.wsn_coupon_names(cast).unwrap_or_default();
                Some(Text(name_at(&names, index).to_owned()))
            }
            ("findgossip", [Text(pattern), start @ ..]) if start.len() <= 1 => {
                let start = start
                    .first()
                    .map_or(Some(1), |value| value.truncated_index(0))?;
                let names: Vec<_> = self.inn_state.gossips.iter().map(String::as_str).collect();
                Some(integer(find_name(&names, pattern, start)?))
            }
            ("gossiptext", [index]) => {
                let index = index.truncated_index(0)?;
                let names: Vec<_> = self.inn_state.gossips.iter().map(String::as_str).collect();
                Some(Text(name_at(&names, index).to_owned()))
            }
            ("statusvalue" | "statusround", [index, status @ Number(_)]) => {
                let fighter = self.wsn_cast_at(index.truncated_index(0)?);
                let amount = fighter
                    .and_then(|fighter| self.wsn_cast_status(fighter))
                    .zip(status.exact_u8())
                    .map_or(0, |(fighter, status)| {
                        fighter.wsn_status_value(status, name == "statusround")
                    });
                Some(integer(amount))
            }
            _ => None,
        }
    }

    fn wsn_party_fighters(&self) -> impl Iterator<Item = Selected> + '_ {
        (0..self.status.len() as u8)
            .map(Selected::Party)
            .filter(|&fighter| {
                !self
                    .wsn_cast_status(fighter)
                    .is_some_and(|status| status.vanished)
            })
    }

    fn wsn_fighters(&self) -> impl Iterator<Item = Selected> + '_ {
        let enemies = self
            .battle
            .iter()
            .flat_map(|battle| battle.enemies.iter().enumerate())
            .filter_map(|(index, enemy)| {
                let fighter = Selected::Enemy(index);
                let visible = enemy.flag.is_empty()
                    || self
                        .flags
                        .and_then(|flags| flags.get(&enemy.flag))
                        .is_some_and(|flag| flag.value);
                (visible
                    && !self
                        .wsn_cast_status(fighter)
                        .is_some_and(|status| status.vanished))
                .then_some(fighter)
            });
        let friends = self
            .classic_companions
            .0
            .iter()
            .filter(|companion| !companion.state.status.vanished)
            .map(|companion| Selected::Companion(companion.id));
        self.wsn_party_fighters().chain(enemies).chain(friends)
    }

    fn wsn_cast_index(&self, fighter: Selected) -> i64 {
        self.wsn_fighters()
            .position(|candidate| candidate == fighter)
            .map_or(0, |index| (index + 1) as i64)
    }

    fn wsn_cast_at(&self, index: i64) -> Option<Selected> {
        self.wsn_fighters()
            .nth(usize::try_from(index.checked_sub(1)?).ok()?)
    }

    fn wsn_coupon_names(&self, index: i64) -> Option<Vec<&str>> {
        match self.wsn_cast_at(index)? {
            Selected::Party(slot) => Some(
                self.inn_state
                    .party
                    .members
                    .as_ref()?
                    .get(usize::from(slot))?
                    .ordered_coupon_names(),
            ),
            cast => Some(self.wsn_cast_state(cast)?.ordered_coupon_names()),
        }
    }

    fn wsn_cast_state(&self, fighter: Selected) -> Option<&CastState> {
        match fighter {
            Selected::Party(_) => None,
            Selected::Enemy(index) => self
                .enemy_states
                .and_then(|states| states.get(&index))
                .or_else(|| {
                    self.battle
                        .as_ref()?
                        .enemies
                        .get(index)?
                        .classic_state
                        .as_ref()
                }),
            Selected::Companion(id) => Some(&self.classic_companions.get(id)?.state),
        }
    }

    fn wsn_cast_status(&self, fighter: Selected) -> Option<&MemberStatus> {
        match fighter {
            Selected::Party(slot) => self.status.get(usize::from(slot)),
            _ => Some(&self.wsn_cast_state(fighter)?.status),
        }
    }

    fn wsn_cast_name(&self, fighter: Selected) -> Option<&str> {
        match fighter {
            Selected::Party(slot) => self.inn_state.party.member_name(slot).or_else(|| {
                self.member_names
                    .as_ref()?
                    .get(usize::from(slot))
                    .map(String::as_str)
            }),
            Selected::Enemy(index) => Some(&self.battle.as_ref()?.enemies.get(index)?.name),
            Selected::Companion(id) => Some(&self.classic_companions.get(id)?.name),
        }
    }

    fn wsn_selected_card_info(&self) -> Option<[i64; 3]> {
        let card = self.wsn_selected_card?;
        let info = if let Some(index) = card.backpack_index {
            let backpack = &self.inn_state.party.backpack;
            let index = backpack
                .get(..index)?
                .iter()
                .map(backpack_quantity)
                .sum::<i64>();
            [-1, index + 1, -2]
        } else {
            self.wsn_equipped_card_info(card)?
        };
        let found = self.wsn_reference_card(info)?;
        (found.kind == card.kind && found.name == card.name).then_some(info)
    }

    fn wsn_equipped_card_info(&self, card: &WsnSelectedCard) -> Option<[i64; 3]> {
        let source = card.source.as_ref()?;
        let owner = card.owner?;
        let cast = self.wsn_cast_index(owner);
        if let BattleCard::Action(id) = source {
            return Some([cast, 0, (*id).into()]);
        }
        if cast == 0 {
            return None;
        }
        let (skills, items) = match owner {
            Selected::Party(slot) => {
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_ref()?
                    .get(usize::from(slot))?;
                (member.skills.len(), member.items.len())
            }
            _ => {
                let state = self.wsn_cast_state(owner)?;
                (state.skill_cards.len(), state.item_cards.len())
            }
        };
        let index = match source {
            BattleCard::Skill { slot, .. } => *slot as usize,
            BattleCard::Item { slot, .. } => skills + *slot as usize,
            BattleCard::Beast { slot, .. } => skills + items + *slot as usize,
            BattleCard::Action(_) => unreachable!(),
        };
        Some([cast, (index + 1) as i64, -2])
    }

    fn wsn_reference_card(&self, [cast, index, action]: [i64; 3]) -> Option<ReferenceCard> {
        if cast == 0 || index == 0 {
            let id = i8::try_from(action)
                .ok()
                .filter(|id| (-1..=7).contains(id))?;
            let card = WsnSelectedCard::action(id);
            return Some(ReferenceCard {
                name: card.name,
                kind: card.kind,
                rarity: 0,
                price: 0,
                level: 0,
                uses: 0,
                keycodes: card.codes,
            });
        }
        let mut slot = usize::try_from(index.checked_sub(1)?).ok()?;
        if cast == -1 {
            for card in &self.inn_state.party.backpack {
                let quantity = backpack_quantity(card) as usize;
                if slot < quantity {
                    return backpack_reference_card(card);
                }
                slot -= quantity;
            }
            return None;
        }
        match self.wsn_cast_at(cast)? {
            Selected::Party(member_slot) => {
                let member = self
                    .inn_state
                    .party
                    .members
                    .as_ref()?
                    .get(usize::from(member_slot))?;
                if let Some(skill) = member.skills.get(slot) {
                    return ReferenceCard::from_skill(skill);
                }
                slot -= member.skills.len();
                if let Some(item) = member.items.get(slot) {
                    return ReferenceCard::from_item(item);
                }
                slot -= member.items.len();
                let card = self.party_beasts.get(&member_slot)?.get(slot)?;
                Some(ReferenceCard::from_combat(card, Kind::Beast))
            }
            fighter => {
                let state = self.wsn_cast_state(fighter)?;
                for (kind, cards) in [
                    (Kind::Skill, &state.skill_cards),
                    (Kind::Item, &state.item_cards),
                    (Kind::Beast, &state.beasts),
                ] {
                    if let Some(card) = cards.get(slot) {
                        return Some(ReferenceCard::from_combat(card, kind));
                    }
                    slot -= cards.len();
                }
                None
            }
        }
    }
}

fn find_name(names: &[&str], pattern: &str, start: i64) -> Option<i64> {
    let Ok(start) = usize::try_from(start - 1) else {
        return Some(0);
    };
    let pattern = keycode_pattern(pattern)?;
    Some(
        names
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, name)| pattern.matches(name))
            .map_or(0, |(index, _)| index as i64 + 1),
    )
}

fn name_at<'a>(names: &[&'a str], index: i64) -> &'a str {
    usize::try_from(index - 1)
        .ok()
        .and_then(|index| names.get(index).copied())
        .unwrap_or_default()
}

fn backpack_quantity(card: &BackpackCard) -> i64 {
    match card {
        BackpackCard::ClassicItem(card) | BackpackCard::ClassicBeast(card) => card.quantity.into(),
        BackpackCard::NextItem(card) | BackpackCard::NextBeast(card) => card.quantity.into(),
        BackpackCard::NextSkill(_) => 1,
    }
}

fn keycode_pattern(mut text: &str) -> Option<glob::Pattern> {
    let mut pattern = String::new();
    while let Some(first) = text.chars().next() {
        text = &text[first.len_utf8()..];
        match first {
            '*' => {
                // Python fnmatch treats consecutive stars as a single star.
                text = text.trim_start_matches('*');
                pattern.push('*');
            }
            '[' => {
                let members = text.strip_prefix('!').unwrap_or(text);
                let closing = members.strip_prefix(']').unwrap_or(members);
                if let Some(end) = closing.find(']') {
                    let length = text.len() - closing.len() + end + 1;
                    pattern.push('[');
                    pattern.push_str(&text[..length]);
                    text = &text[length..];
                } else {
                    pattern.push_str("[[]");
                }
            }
            character => pattern.push(character),
        }
    }
    glob::Pattern::new(&pattern).ok()
}

fn backpack_reference_card(card: &BackpackCard) -> Option<ReferenceCard> {
    match card {
        BackpackCard::NextSkill(skill) => ReferenceCard::from_skill(skill),
        BackpackCard::NextItem(item) => ReferenceCard::from_item(&EquippedItem::Next(item.clone())),
        BackpackCard::ClassicItem(item) => {
            ReferenceCard::from_item(&EquippedItem::Classic(item.clone()))
        }
        BackpackCard::ClassicBeast(beast) => {
            let mut card = if beast.wsn.is_some() {
                wsn_content::read_owned_beast(beast, 1)
            } else {
                read_classic_beast(&beast.classic_wid)
            }
            .ok()?;
            card.uses = beast.remaining_uses.or(card.uses);
            Some(ReferenceCard::from_combat(&card, Kind::Beast))
        }
        BackpackCard::NextBeast(beast) => {
            let (_, mut card) = read_beast_record(&mut beast.next_wid.as_ref(), 0).ok()?;
            card.uses = beast.remaining_uses.or(card.uses);
            Some(ReferenceCard::from_combat(&card, Kind::Beast))
        }
    }
}
