use super::*;

pub(crate) mod disposal;

#[derive(Default)]
struct Metadata {
    uses: Option<u32>,
    recycle: bool,
    level: Option<i32>,
    rarity: Option<u8>,
    numeric: Option<Value>,
    keycodes: Option<Vec<String>>,
}

impl Metadata {
    fn item(definition: Result<ItemUse, String>, remaining: Option<u32>) -> Self {
        definition.map_or_else(
            |_| Self::default(),
            |item| Self {
                uses: item.remaining(remaining),
                rarity: item.rarity,
                recycle: item.recycle,
                keycodes: Some(item.effect.keycodes.clone()),
                numeric: crate::numeric_display().then(|| {
                    let mut view = item.effect.numeric_view();
                    view["owner_enhancements"] = json!(item.owner_enhancements);
                    view["price"] = json!(item.price);
                    view["max_uses"] = json!(item.max_uses);
                    view
                }),
                ..Self::default()
            },
        )
    }

    fn skill(definition: Option<&SkillDefinition>, uses: Option<u32>) -> Self {
        Self {
            uses,
            recycle: false,
            level: definition.map(|skill| skill.level),
            rarity: definition.and_then(|skill| skill.rarity),
            keycodes: definition.map(|skill| skill.effect.keycodes.clone()),
            numeric: if crate::numeric_display() { definition.map(|skill| skill.effect.numeric_view()) } else { None },
        }
    }

    fn beast(card: Option<&CombatCard>) -> Self {
        Self {
            recycle: card.is_some_and(|c| {
                c.selection
                    .effect
                    .keycodes
                    .iter()
                    .any(|k| k == RECYCLE_KEYCODE)
            }),
            uses: card.and_then(|beast| beast.uses),
            rarity: card.and_then(|beast| beast.rarity),
            keycodes: card.map(|beast| beast.selection.effect.keycodes.clone()),
            numeric: if crate::numeric_display() { card.map(CombatCard::numeric_view) } else { None },
            ..Self::default()
        }
    }
}

fn card_view(
    kind: &str,
    index: usize,
    name: &str,
    quantity: u32,
    data: &[u8],
    metadata: Metadata,
    movable: bool,
) -> Value {
    let (art, description, fields, next) = authored_fields(data);
    let mut view = json!({"kind":kind,"index":index,"name":name,"quantity":quantity,
        "description":description,"remaining_uses":metadata.uses,"movable":movable,
        "rarity":match metadata.rarity { Some(0) => Some("normal"), Some(1) => Some("rare"), Some(2) => Some("premium"), _ => None }});
    if let Some(numeric) = metadata.numeric {
        view["numeric_details"] = numeric;
    }
    if let Some(keycodes) = metadata.keycodes {
        view["keycodes"] = json!(keycodes);
    }
    if metadata.recycle {
        view["recycle"] = json!(true);
    }
    if kind == "skill" {
        view["skill_level"] = json!(metadata.level);
    }
    if !art.is_empty() && art.len() <= 1024 * 1024 {
        view["image"] = json!(art);
    }
    write_binary_origin(&mut view, data, kind, fields, next);
    view
}

fn authored_fields(data: &[u8]) -> (&[u8], String, &[u8], bool) {
    let next = data.starts_with(&[0x80, 7]);
    let mut fields = data.get(if next { 3 } else { 1 }..).unwrap_or_default();
    let art = read_i32(&mut fields, "card image length")
        .and_then(|length| usize::try_from(length).map_err(|error| error.to_string()))
        .and_then(|length| take(&mut fields, length, "card image"))
        .unwrap_or_default();
    let description = if next {
        text(&mut fields, "card name")
            .and_then(|_| number(&mut fields, "card ID"))
            .and_then(|_| text(&mut fields, "card description"))
    } else {
        read_field(&mut fields, "card name")
            .and_then(|_| take(&mut fields, 4, "card ID"))
            .and_then(|_| read_field(&mut fields, "card description"))
            .and_then(decode)
    }
    .unwrap_or_default()
    .replace("\r\n", "\n");
    let description = description
        .strip_prefix("TEXT\n")
        .unwrap_or(&description)
        .to_owned();
    (art, description, fields, next)
}

fn write_binary_origin(view: &mut Value, data: &[u8], kind: &str, mut fields: &[u8], next: bool) {
    if next {
        let origin = (|| -> Result<(String, String), String> {
            next_binary::read_card_effect(&mut fields, 0)?;
            take(&mut fields, 2, "card rarity/options")?;
            Ok((
                text(&mut fields, "card scenario")?,
                text(&mut fields, "card author")?,
            ))
        })();
        if let Ok((scenario, author)) = origin {
            add_origin(view, &scenario, &author);
        }
    } else if !data.is_empty() {
        let kind = match kind {
            "skill" => 5,
            "beast" => 6,
            _ => 3,
        };
        if let Ok(card) = classic_binary::read_card(&mut &data[..], kind, 1) {
            if let Some([scenario, author]) = card.authored_by {
                add_origin(view, &scenario, &author);
            }
        }
    }
}

pub(super) fn write_hand_details(
    view: &mut Value,
    kind: &str,
    data: &[u8],
    wsn: Option<&event::WsnItem>,
    wsn_description: Option<&str>,
) {
    let (_, description, fields, next) = authored_fields(data);
    let description = wsn_description.unwrap_or(&description);
    let description = description.strip_prefix("TEXT\n").unwrap_or(description);
    if !description.trim().is_empty() {
        view["description"] = json!(description);
    }
    if let Some([scenario, author]) = wsn.and_then(|item| item.scenario.as_ref()) {
        add_origin(view, scenario, author);
    } else if !data.is_empty() {
        write_binary_origin(view, data, kind, fields, next);
    }
}

fn add_origin(view: &mut Value, scenario: &str, author: &str) {
    for (key, value) in [("scenario", scenario), ("author", author)] {
        if !value.trim().is_empty() {
            view[key] = json!(value);
        }
    }
}

fn stored_item_view(item: &BackpackItem, index: usize, quantity: u32) -> Value {
    let mut view = card_view(
        "item",
        index,
        &item.name,
        quantity,
        &item.classic_wid,
        Metadata::item(ItemUse::read_stored(item), item.remaining_uses),
        true,
    );
    if let Some(wsn) = &item.wsn {
        if let Ok(card) = read_stored_item(item) {
            view["description"] = json!(card.description);
        }
        wsn_image(&mut view, Some(wsn));
    }
    view
}

fn wsn_beast_view(item: &BackpackItem, index: usize, level: u8) -> Value {
    let beast = wsn_content::read_owned_beast(item, level).ok();
    let mut view = card_view(
        "beast",
        index,
        &item.name,
        item.quantity,
        &[],
        Metadata::beast(beast.as_ref()),
        true,
    );
    view["description"] = json!(beast.map(|beast| beast.description).unwrap_or_default());
    wsn_image(&mut view, item.wsn.as_ref());
    view
}

fn wsn_image(view: &mut Value, wsn: Option<&event::WsnItem>) {
    if let Some(wsn) = wsn {
        if !wsn.image.is_empty() && wsn.image.len() <= 1024 * 1024 {
            view["image"] = json!(wsn.image);
        }
        if !wsn.image_layers.is_empty() {
            view["image_layers"] = json!(crate::wsn_art::stored_card_layers(wsn));
        }
        if let Some([scenario, author]) = &wsn.scenario {
            add_origin(view, scenario, author);
        }
    }
}

pub(crate) fn stock_view(cards: &[BackpackCard]) -> Vec<Value> {
    cards
        .iter()
        .enumerate()
        .map(|(index, card)| match card {
            BackpackCard::ClassicItem(item) => stored_item_view(item, index, item.quantity),
            BackpackCard::NextItem(item) => card_view(
                "item",
                index,
                &item.name,
                item.quantity,
                &item.next_wid,
                Metadata::item(ItemUse::read(&item.next_wid), item.remaining_uses),
                true,
            ),
            BackpackCard::NextSkill(skill) => {
                let definition = read_owned_skill(skill).ok();
                let mut view = card_view(
                    "skill",
                    index,
                    &skill.name,
                    1,
                    &skill.wid,
                    Metadata::skill(definition.as_ref(), None),
                    definition.as_ref().is_some_and(|def| def.backpack_compatible),
                );
                if skill.wsn.is_some() {
                    view["description"] =
                        json!(definition.as_ref().map(|skill| &skill.description));
                    wsn_image(&mut view, skill.wsn.as_ref());
                }
                view
            }
            BackpackCard::ClassicBeast(beast) if beast.wsn.is_some() => {
                wsn_beast_view(beast, index, 1)
            }
            BackpackCard::ClassicBeast(beast) => card_view(
                "beast",
                index,
                &beast.name,
                beast.quantity,
                &beast.classic_wid,
                Metadata::beast(read_classic_beast(&beast.classic_wid).ok().as_ref()),
                true,
            ),
            BackpackCard::NextBeast(beast) => {
                let parsed = read_beast_record(&mut beast.next_wid.as_ref(), 0).ok();
                card_view(
                    "beast",
                    index,
                    &beast.name,
                    beast.quantity,
                    &beast.next_wid,
                    Metadata::beast(parsed.as_ref().map(|(_, card)| card)),
                    parsed.is_some_and(|card| card.1.attached),
                )
            }
        })
        .collect()
}

pub(crate) fn view(party: &Party) -> Value {
    let backpack = stock_view(&party.backpack);
    let pockets: Vec<_> = party.members.iter().flatten().map(member_pocket).collect();
    json!({"backpack": backpack, "pockets": pockets})
}

/// The owned cards are independent of the round's dealt hand and planned action.
pub(super) fn enemy_owned_cards(cast: &CastState) -> Vec<Value> {
    [
        ("skill", &cast.skill_cards),
        ("item", &cast.item_cards),
        ("beast", &cast.beasts),
    ]
    .into_iter()
    .flat_map(|(kind, pocket)| {
        pocket.iter().enumerate().map(move |(index, card)| {
            let description = card.description.replace("\r\n", "\n");
            let description = description.strip_prefix("TEXT\n").unwrap_or(&description);
            let mut view = json!({
                "kind": kind, "index": index, "name": card.selection.name, "quantity": 1,
                "description": description, "remaining_uses": card.uses, "movable": false,
                "max_uses": card.limit,
                "recycle": card.selection.effect.keycodes.iter().any(|key| key == RECYCLE_KEYCODE),
                "rarity": match card.rarity {
                    Some(0) => Some("normal"), Some(1) => Some("rare"), Some(2) => Some("premium"), _ => None
                },
            });
            if kind == "skill" {
                view["skill_level"] = json!(card.selection.level);
            }
            if crate::numeric_display() {
                view["numeric_details"] = card.numeric_view();
            }
            let origin = card.authored_by.as_ref().or_else(|| {
                card.selection.wsn.as_ref().and_then(|scope| scope.scenario.as_ref())
            });
            if let Some([scenario, author]) = origin {
                add_origin(&mut view, scenario, author);
            }
            view
        })
    })
    .collect()
}

pub(crate) fn member_pocket(member: &event::Member) -> Vec<Value> {
    let skills = member.skills.iter().enumerate().map(|(index, skill)| {
        let definition = read_owned_skill(skill).ok();
        let limit = definition
            .as_ref()
            .map(|def| skill_use_limit(member.level, def.level));
        let mut view = card_view(
            "skill",
            index,
            &skill.name,
            1,
            &skill.wid,
            Metadata::skill(
                definition.as_ref(),
                skill.remaining_uses.or(limit).map(u32::from),
            ),
            definition.as_ref().is_some_and(|def| def.backpack_compatible),
        );
        if let Some(limit) = limit {
            view["max_uses"] = json!(limit);
        }
        if skill.wsn.is_some() {
            view["description"] = json!(definition.as_ref().map(|skill| &skill.description));
            wsn_image(&mut view, skill.wsn.as_ref());
        }
        view
    });
    let items = member.items.iter().enumerate().map(|(index, item)| {
        let data = match item {
            EquippedItem::Classic(item) => return stored_item_view(item, index, 1),
            EquippedItem::Next(item) => &item.next_wid,
        };
        card_view(
            "item",
            index,
            item.name(),
            1,
            data,
            Metadata::item(ItemUse::for_equipped(item), item.remaining_uses()),
            true,
        )
    });
    let beasts = member
        .classic_attachments
        .iter()
        .map(|data| {
            classic_binary::read_classic_attachment(data, member.level).map(|card| (data, card))
        })
        .chain(
            member
                .next_attachments
                .iter()
                .map(|data| read_beast_record(&mut data.as_ref(), 0).map(|(_, card)| (data, card))),
        )
        .enumerate()
        .filter_map(|(index, parsed)| {
            let (data, card) = parsed.ok()?;
            Some(card_view(
                "beast",
                index,
                &card.selection.name,
                1,
                data,
                Metadata::beast(Some(&card)),
                true,
            ))
        });
    let wsn_beasts = member
        .wsn_attachments
        .iter()
        .enumerate()
        .map(|(index, beast)| {
            wsn_beast_view(
                beast,
                index + member.classic_attachments.len() + member.next_attachments.len(),
                member.level,
            )
        });
    skills
        .chain(items)
        .chain(beasts)
        .chain(wsn_beasts)
        .collect::<Vec<_>>()
}

/// Move whole or partial stacks without decoding/rebuilding cards, which would
/// lose origin, binary payload, remaining uses, or metadata.
pub(crate) fn move_between_stocks(
    source: &mut Vec<BackpackCard>,
    destination: &mut Vec<BackpackCard>,
    request: &Value,
) -> Result<(), String> {
    let moves = request["moves"]
        .as_array()
        .filter(|moves| (1..=128).contains(&moves.len()))
        .ok_or("moves must be a nonempty bounded list")?;
    let mut positions = std::collections::BTreeMap::new();
    for (row, entry) in moves.iter().enumerate() {
        let index = entry["card_index"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("move {row}: invalid card_index"))?;
        let quantity = entry["quantity"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("move {row}: quantity must be positive"))?;
        let card = source
            .get(index)
            .ok_or_else(|| format!("move {row}: unknown card at that index"))?;
        let (kind, available) = stock_kind_and_quantity(card);
        if entry["kind"].as_str() != Some(kind) {
            return Err(format!("move {row}: kind does not match source card"));
        }
        if quantity > available || (kind != "item" && quantity != 1) {
            return Err(format!("move {row}: unsupported quantity"));
        }
        if let BackpackCard::NextBeast(beast) = card {
            if !read_beast_record(&mut beast.next_wid.as_ref(), 0)
                .is_ok_and(|(_, card)| card.attached)
            {
                return Err(format!("move {row}: temporary beasts cannot be stored"));
            }
        }
        if positions.insert(index, (quantity, available)).is_some() {
            return Err(format!("move {row}: duplicate source card"));
        }
    }
    // Validate every entry against the same snapshot before mutation. Remove
    // backwards so indexes stay stable, then append in original source order.
    let mut moved = Vec::with_capacity(positions.len());
    for (index, (quantity, available)) in positions.into_iter().rev() {
        let card = if quantity == available {
            source.remove(index)
        } else {
            let mut card = source[index].clone();
            set_stock_quantity(&mut source[index], available - quantity);
            set_stock_quantity(&mut card, quantity);
            card
        };
        moved.push(card);
    }
    destination.extend(moved.into_iter().rev());
    Ok(())
}

fn stock_kind_and_quantity(card: &BackpackCard) -> (&'static str, u32) {
    match card {
        BackpackCard::ClassicItem(item) => ("item", item.quantity),
        BackpackCard::NextItem(item) => ("item", item.quantity),
        BackpackCard::NextSkill(_) => ("skill", 1),
        BackpackCard::ClassicBeast(beast) => ("beast", beast.quantity),
        BackpackCard::NextBeast(beast) => ("beast", beast.quantity),
    }
}

fn set_stock_quantity(card: &mut BackpackCard, quantity: u32) {
    match card {
        BackpackCard::ClassicItem(card) | BackpackCard::ClassicBeast(card) => {
            card.quantity = quantity
        }
        BackpackCard::NextItem(card) | BackpackCard::NextBeast(card) => card.quantity = quantity,
        BackpackCard::NextSkill(_) => unreachable!("a skill has only one copy"),
    }
}

pub(crate) fn move_cards(
    party: &mut Party,
    request: &Value,
    inn_path: &Path,
) -> Result<(), String> {
    let source = request["source"]
        .as_str()
        .filter(|source| matches!(*source, "backpack" | "member"))
        .ok_or("source must be backpack or member")?;
    let moves = request["moves"]
        .as_array()
        .filter(|moves| (1..=128).contains(&moves.len()))
        .ok_or("moves must be a nonempty bounded list")?;
    let mut rows = Vec::with_capacity(moves.len());
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0_u64;
    for (row, entry) in moves.iter().enumerate() {
        let position = entry["card_index"]
            .as_u64()
            .ok_or_else(|| format!("move {row}: invalid card_index"))?;
        let slot = entry["member_slot"]
            .as_u64()
            .ok_or_else(|| format!("move {row}: invalid member_slot"))?;
        let kind = entry["kind"]
            .as_str()
            .ok_or_else(|| format!("move {row}: missing kind"))?;
        let quantity = entry["quantity"]
            .as_u64()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("move {row}: quantity must be positive"))?;
        total = total.saturating_add(quantity);
        if total > 1024
            || ((source == "member" || kind == "skill" || kind == "beast") && quantity != 1)
        {
            return Err(format!("move {row}: unsupported quantity"));
        }
        let key = if source == "backpack" {
            (0, "", position)
        } else {
            (slot, kind, position)
        };
        if !seen.insert(key) {
            return Err(format!("move {row}: duplicate source card"));
        }
        rows.push((position, row, slot, kind, quantity));
    }
    // Indexes are from the revision snapshot, not the shrinking working list.
    rows.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let mut staged = party.clone();
    for (position, row, slot, kind, quantity) in rows {
        if source == "backpack" && quantity > 1 {
            let available = staged
                .backpack
                .get(position as usize)
                .and_then(|card| match card {
                    BackpackCard::ClassicItem(item) => Some(item.quantity),
                    BackpackCard::NextItem(item) => Some(item.quantity),
                    _ => None,
                });
            if !available.is_some_and(|n| u64::from(n) >= quantity) {
                return Err(format!("move {row}: insufficient cards in source stack"));
            }
        }
        let move_one =
            json!({"source":source, "card_index":position, "member_slot":slot, "kind":kind});
        for _ in 0..quantity {
            move_card(&mut staged, &move_one, inn_path)
                .map_err(|error| format!("move {row}: {error}"))?;
        }
    }
    *party = staged;
    Ok(())
}

pub(crate) fn move_card(party: &mut Party, request: &Value, inn_path: &Path) -> Result<(), String> {
    let index = |key: &str| {
        request[key]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| format!("invalid {key}"))
    };
    let slot = index("member_slot")?;
    let index = index("card_index")?;
    let kind = request["kind"].as_str().ok_or("missing kind")?;
    let member = party
        .members
        .as_mut()
        .and_then(|members| members.get_mut(slot))
        .ok_or("unknown party member")?;
    match request["source"].as_str() {
        Some("backpack") => give(&mut party.backpack, member, kind, index),
        Some("member") => {
            match kind {
                "skill" => {
                    let skill = member
                        .skills
                        .get(index)
                        .ok_or("unknown skill at that index")?;
                    if !read_owned_skill(skill)?.backpack_compatible {
                        return Err("習得した技能は荷物袋に移せません。".into());
                    }
                    let mut skill = member.skills.remove(index);
                    skill.learned = false;
                    skill.remaining_uses = None;
                    skill.return_uses = None;
                    party.backpack.push(BackpackCard::NextSkill(skill));
                }
                "item" if index < member.items.len() => match member.items.remove(index) {
                    EquippedItem::Classic(item) => party.store_classic_item(item)?,
                    EquippedItem::Next(item) => store_shared_card(party, item, Header::Item)?,
                },
                "beast"
                    if index
                        >= member.classic_attachments.len() + member.next_attachments.len() =>
                {
                    let index =
                        index - member.classic_attachments.len() - member.next_attachments.len();
                    if index >= member.wsn_attachments.len() {
                        return Err("unknown beast at that index".into());
                    }
                    party.backpack.push(BackpackCard::ClassicBeast(
                        member.wsn_attachments.remove(index),
                    ));
                }
                "beast" => {
                    let origin = std::path::absolute(
                        inn_path
                            .parent()
                            .filter(|path| !path.as_os_str().is_empty())
                            .unwrap_or(Path::new(".")),
                    )
                    .map_err(|error| error.to_string())?;
                    if index < member.classic_attachments.len() {
                        let data = member.classic_attachments.remove(index);
                        let materials = member.binary_attachment_materials.remove(true, index);
                        let (id, name, _) =
                            crate::cards::read_classic_card_header(&mut data.as_ref(), 6)?
                                .ok_or("invalid classic beast header")?;
                        party
                            .backpack
                            .push(BackpackCard::ClassicBeast(BackpackItem {
                                materials,
                                id,
                                name,
                                quantity: 1,
                                origin,
                                classic_wid: data.as_ref().into(),
                                wsn: None,
                                remaining_uses: None,
                            }));
                    } else {
                        let index = index - member.classic_attachments.len();
                        if index >= member.next_attachments.len() {
                            return Err("unknown beast at that index".into());
                        }
                        let data = member.next_attachments.remove(index);
                        let materials = member.binary_attachment_materials.remove(false, index);
                        let (name, id) = read_beast(data.as_ref())?;
                        store_shared_card(
                            party,
                            NextCardStack {
                                materials,
                                id,
                                name,
                                quantity: 1,
                                origin,
                                next_wid: data.as_ref().into(),
                                remaining_uses: None,
                            },
                            Header::Beast,
                        )?;
                    }
                }
                _ => return Err("unknown card in the member's pocket".into()),
            }
            Ok(())
        }
        _ => Err("source must be backpack or member".into()),
    }
}

pub(crate) fn give(
    backpack: &mut Vec<BackpackCard>,
    member: &mut Member,
    kind: &str,
    index: usize,
) -> Result<(), String> {
    let card = backpack
        .get_mut(index)
        .ok_or("unknown card in the backpack")?;
    let remaining = match (kind, card) {
        ("skill", BackpackCard::NextSkill(skill)) => {
            if member.equipped_card_count() >= member.pocket_capacity() {
                return Err("技能カードの所持欄がいっぱいです。".into());
            }
            if !read_owned_skill(skill)?.backpack_compatible {
                return Err("習得した技能は荷物袋に移せません。".into());
            }
            let mut skill = skill.clone();
            skill.learned = false;
            skill.remaining_uses = None;
            skill.return_uses = None;
            member.skills.push(skill);
            0
        }
        ("item", BackpackCard::ClassicItem(item)) => {
            check_item_space(member)?;
            let mut single = item.clone();
            single.quantity = 1;
            member.items.push(EquippedItem::Classic(single));
            item.quantity -= 1;
            item.quantity
        }
        ("item", BackpackCard::NextItem(item)) => {
            check_item_space(member)?;
            let mut single = item.clone();
            single.quantity = 1;
            member.items.push(EquippedItem::Next(single));
            item.quantity -= 1;
            item.quantity
        }
        ("beast", BackpackCard::ClassicBeast(beast)) if beast.wsn.is_some() => {
            check_beast_space(
                member,
                (usize::from(member.level) + 2).div_ceil(4).clamp(1, 10),
            )?;
            let mut beast = beast.clone();
            beast.quantity = 1;
            member.wsn_attachments.push(beast);
            0
        }
        ("beast", BackpackCard::ClassicBeast(beast)) => {
            check_beast_space(
                member,
                (usize::from(member.level) + 2).div_ceil(4).clamp(1, 10),
            )?;
            let card = classic_binary::classic_granted_beast(&beast.classic_wid)?;
            let Some(SavedAttachment::Classic(data)) = card.saved_attachment else {
                return Err("この召喚獣は渡せません。".into());
            };
            member.binary_attachment_materials.push(true, member.classic_attachments.len(), beast.materials.clone());
            member.classic_attachments.push(data);
            beast.quantity -= 1;
            beast.quantity
        }
        ("beast", BackpackCard::NextBeast(beast)) => {
            check_beast_space(member, usize::from(member.level).div_ceil(2).clamp(1, 6))?;
            let (_, card) = read_beast_record(&mut beast.next_wid.as_ref(), 0)?;
            let Some(SavedAttachment::Next(data)) = card.saved_attachment else {
                return Err("この召喚獣は渡せません。".into());
            };
            member.binary_attachment_materials.push(false, member.next_attachments.len(), beast.materials.clone());
            member.next_attachments.push(data);
            beast.quantity -= 1;
            beast.quantity
        }
        _ => return Err("card kind does not match the backpack entry".into()),
    };
    if remaining == 0 {
        backpack.remove(index);
    }
    Ok(())
}

fn check_item_space(member: &Member) -> Result<(), String> {
    if member.items.len() >= member.pocket_capacity() {
        return Err("アイテムカードの所持欄がいっぱいです。".into());
    }
    Ok(())
}

fn check_beast_space(member: &Member, capacity: usize) -> Result<(), String> {
    if member.classic_attachments.len()
        + member.next_attachments.len()
        + member.wsn_attachments.len()
        >= capacity
    {
        return Err("召喚獣カードの所持欄がいっぱいです。".into());
    }
    Ok(())
}

// A diagnostic snapshot follows the same persistence eligibility as
// save_party_beasts, without serializing the live party or modifying the cards.
pub(crate) struct DiagnosticBeast {
    pub id:Option<i64>,
    pub name:String,
    pub identity:String,
    pub quantity:u32,
    pub uses:Option<u32>,
}
pub(crate) fn diagnostic_beasts(member:&Member,live:Option<&[CombatCard]>)->(Vec<DiagnosticBeast>,bool){
    use sha2::{Digest,Sha256};
    fn classic(raw:&Rc<[u8]>,card:&CombatCard)->Result<DiagnosticBeast,String>{
        let (offset,_)=classic_binary::classic_attachment_use_offset(raw)?;
        let mut h=Sha256::new();h.update(b"classic_attachment");h.update(&raw[..offset]);h.update(&raw[offset+4..]);
        let mut header=raw.as_ref();
        let kind=if raw.first()==Some(&0){0}else{6};
        let id=crate::cards::read_classic_card_header(&mut header,kind)?.map(|v|i64::from(v.0));
        Ok(DiagnosticBeast{id,name:card.selection.name.clone(),identity:format!("{:x}",h.finalize()),quantity:1,uses:card.uses})
    }
    fn next(raw:&Rc<[u8]>,id:u32,card:&CombatCard)->DiagnosticBeast{
        DiagnosticBeast{id:Some(i64::from(id)),name:card.selection.name.clone(),identity:format!("{:x}",Sha256::digest(raw)),quantity:1,uses:card.uses}
    }
    fn wsn(item:&BackpackItem,uses:Option<u32>)->DiagnosticBeast{
        DiagnosticBeast{id:Some(i64::from(item.id)),name:item.name.clone(),identity:crate::debug_diagnostics::origin(&item.origin),quantity:item.quantity,uses}
    }
    let mut rows=Vec::new();let mut incomplete=false;
    let mut append=|r:Result<DiagnosticBeast,String>|match r {Ok(v)=>rows.push(v),Err(_)=>incomplete=true};
    if let Some(cards)=live{
        for card in cards{
            match card.saved_attachment.as_ref(){
                Some(SavedAttachment::Classic(raw)) if !card.exhausted_beast()=>append(classic(raw,card)),
                Some(SavedAttachment::Wsn(item)) if card.attached&&!card.exhausted_beast()=>append(Ok(wsn(item,card.uses))),
                Some(SavedAttachment::Next(raw))=>{
                    let mut input=raw.as_ref();
                    append(read_beast_record(&mut input,0).and_then(|(id,_)|if input.is_empty(){Ok(next(raw,id,card))}else{Err("unsupported attachment".into())}));
                }
                None if card.attached&&!card.exhausted_beast()=>append(Err("unsupported attachment".into())),
                _=>{}
            }
        }
    }else{
        for raw in &member.classic_attachments{append(classic_binary::read_classic_attachment(raw,member.level).and_then(|card|classic(raw,&card)));}
        for raw in &member.next_attachments{let mut input=raw.as_ref();append(read_beast_record(&mut input,0).and_then(|(id,card)|if input.is_empty(){Ok(next(raw,id,&card))}else{Err("unsupported attachment".into())}));}
        for item in &member.wsn_attachments{append(if item.wsn.is_some(){Ok(wsn(item,item.remaining_uses))}else{Err("unsupported WSN attachment".into())});}
    }
    (rows,incomplete)
}

pub(crate) fn save_party_beasts(party: &mut Party, beasts: &PartyBeasts) {
    for (slot, member) in party.members.iter_mut().flatten().enumerate() {
        member.classic_attachments = beasts
            .get(&(slot as u8))
            .into_iter()
            .flatten()
            .filter(|card| !card.exhausted_beast())
            .filter_map(|card| {
                let SavedAttachment::Classic(raw) = card.saved_attachment.as_ref()? else {
                    return None;
                };
                Some(match card.uses {
                    Some(uses) if card.uses != card.limit => {
                        let mut updated = raw.to_vec();
                        let (offset, _) = classic_binary::classic_attachment_use_offset(raw)
                            .expect("a saved attachment was already validated");
                        updated[offset..offset + 4].copy_from_slice(&uses.to_le_bytes());
                        updated.into()
                    }
                    _ => raw.clone(),
                })
            })
            .collect();
        member.binary_attachment_materials.classic = beasts.get(&(slot as u8)).into_iter().flatten()
            .filter(|card| !card.exhausted_beast() && matches!(card.saved_attachment, Some(SavedAttachment::Classic(_))))
            .map(|card| card.selection.materials.clone()).collect();
        member.wsn_attachments = beasts
            .get(&(slot as u8))
            .into_iter()
            .flatten()
            .filter(|card| card.attached && !card.exhausted_beast())
            .filter_map(wsn_content::stored_beast)
            .collect();
        member.next_attachments = beasts
            .get(&(slot as u8))
            .into_iter()
            .flatten()
            .filter_map(|card| match &card.saved_attachment {
                Some(SavedAttachment::Next(raw)) => Some(raw.clone()),
                _ => None,
            })
            .collect();
        member.binary_attachment_materials.next = beasts.get(&(slot as u8)).into_iter().flatten()
            .filter(|card| matches!(card.saved_attachment, Some(SavedAttachment::Next(_))))
            .map(|card| card.selection.materials.clone()).collect();
    }
}

pub(crate) fn load_party_beasts(party: &Party) -> Result<PartyBeasts, String> {
    let mut beasts = PartyBeasts::new();
    for (slot, member) in party.members.iter().flatten().enumerate() {
        let cards = member
            .classic_attachments
            .iter()
            .enumerate()
            .map(|(index,data)| {
                let mut card = classic_binary::read_classic_attachment(data, member.level)?;
                let materials = member.binary_attachment_materials.classic.get(index).cloned().flatten().unwrap_or_default();
                super::card_play::bind_owned_materials(&mut card.selection, &materials);
                Ok(card)
            })
            .chain(member.next_attachments.iter().enumerate().map(|(index,raw)| {
                let mut input = raw.as_ref();
                let (_, mut card) = read_beast_record(&mut input, 0)?;
                let materials = member.binary_attachment_materials.next.get(index).cloned().flatten().unwrap_or_default();
                super::card_play::bind_owned_materials(&mut card.selection, &materials);
                if !input.is_empty() || !card.attached {
                    return Err("invalid NEXT attachment".into());
                }
                Ok(card)
            }))
            .chain(
                member
                    .wsn_attachments
                    .iter()
                    .map(|item| wsn_content::read_owned_beast(item, member.level)),
            )
            .collect::<Result<Vec<_>, _>>()?;
        if !cards.is_empty() {
            beasts.insert(slot as u8, cards);
        }
    }
    Ok(beasts)
}

pub(super) fn store_shared_card(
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
            && stack.materials == incoming.materials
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

/// A NEXT inn reference repeats the WID's use count when it is unchanged.
/// RE only stores an override when those counts differ.
pub(crate) fn next_inn_item_uses(wid: &[u8], uses: Option<u32>) -> Result<Option<u32>, String> {
    let Some(uses) = uses.filter(|uses| *uses > 0) else {
        return Ok(None);
    };
    Ok((ItemUse::read(wid)?.initial_uses != Some(uses)).then_some(uses))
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

pub(super) fn teach_skill(
    party: &mut Party,
    slot: usize,
    owner_level: u8,
    card: &BackpackSkill,
    level: i32,
    quantity: u32,
) -> Result<(), String> {
    let member = party.members.as_mut().and_then(|members| members.get_mut(slot))
        .ok_or("unknown party member")?;
    let compatible = read_owned_skill(card)?.backpack_compatible;
    // NEXT's explicitly incompatible definitions keep the existing learning
    // route until its native behavior can be verified. Ordinary skills obey
    // the same pocket limit and overflow-to-backpack as WSN.
    let equipped = if compatible {
        quantity.min(member.pocket_capacity().saturating_sub(member.equipped_card_count()) as u32)
    } else { quantity };
    let overflow = quantity - equipped;
    let mut owned = card.clone();
    owned.learned = !compatible;
    owned.remaining_uses = Some(skill_use_limit(owner_level, level));
    member.skills.try_reserve(equipped as usize).map_err(|error| error.to_string())?;
    party.backpack.try_reserve(overflow as usize).map_err(|error| error.to_string())?;
    member.skills.extend(std::iter::repeat_n(owned, equipped as usize));
    if overflow > 0 {
        let mut stored = card.clone();
        stored.learned = false;
        stored.remaining_uses = Some(0);
        stored.return_uses = None;
        party.backpack.extend(std::iter::repeat_n(BackpackCard::NextSkill(stored), overflow as usize));
    }
    Ok(())
}
