use super::*;

fn card_view(
    kind: &str,
    index: usize,
    name: &str,
    quantity: u32,
    data: &[u8],
    uses: Option<u32>,
    movable: bool,
) -> Value {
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
    let description = description.strip_prefix("TEXT\n").unwrap_or(&description);
    let mut view = json!({"kind":kind,"index":index,"name":name,"quantity":quantity,
        "description":description,"remaining_uses":uses,"movable":movable});
    if !art.is_empty() && art.len() <= 1024 * 1024 {
        view["image"] = json!(art);
    }
    view
}

pub(crate) fn view(party: &Party) -> Value {
    let backpack: Vec<_> = party
        .backpack
        .iter()
        .enumerate()
        .map(|(index, card)| match card {
            BackpackCard::ClassicItem(item) => card_view(
                "item",
                index,
                &item.name,
                item.quantity,
                &item.classic_wid,
                uses(&classic_item_view(item)),
                true,
            ),
            BackpackCard::NextItem(item) => card_view(
                "item",
                index,
                &item.name,
                item.quantity,
                &item.next_wid,
                uses(&item_view(item)),
                true,
            ),
            BackpackCard::NextSkill(skill) => {
                card_view("skill", index, &skill.name, 1, &skill.wid, None, true)
            }
            BackpackCard::ClassicBeast(beast) => card_view(
                "beast",
                index,
                &beast.name,
                beast.quantity,
                &beast.classic_wid,
                read_classic_beast(&beast.classic_wid)
                    .ok()
                    .and_then(|card| card.uses),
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
                    parsed.as_ref().and_then(|card| card.1.uses),
                    parsed.is_some_and(|card| card.1.attached),
                )
            }
        })
        .collect();
    let pockets: Vec<_> = party
        .members
        .iter()
        .flatten()
        .map(|member| {
            let skills = member.skills.iter().enumerate().map(|(index, skill)| {
                let limit = read_skill(&skill.wid)
                    .ok()
                    .map(|def| skill_use_limit(member.level, def.level));
                card_view(
                    "skill",
                    index,
                    &skill.name,
                    1,
                    &skill.wid,
                    skill.remaining_uses.or(limit).map(u32::from),
                    !skill.learned,
                )
            });
            let items = member.items.iter().enumerate().map(|(index, item)| {
                let data = match item {
                    EquippedItem::Classic(item) => &item.classic_wid,
                    EquippedItem::Next(item) => &item.next_wid,
                };
                card_view(
                    "item",
                    index,
                    item.name(),
                    1,
                    data,
                    uses(&equipped_item_view(item)),
                    true,
                )
            });
            let beasts = member
                .classic_attachments
                .iter()
                .map(|data| {
                    classic_battle::read_classic_attachment(data, member.level)
                        .map(|card| (data, card))
                })
                .chain(member.next_attachments.iter().map(|data| {
                    read_beast_record(&mut data.as_ref(), 0).map(|(_, card)| (data, card))
                }))
                .enumerate()
                .filter_map(|(index, parsed)| {
                    let (data, card) = parsed.ok()?;
                    Some(card_view(
                        "beast",
                        index,
                        &card.selection.name,
                        1,
                        data,
                        card.uses,
                        true,
                    ))
                });
            skills.chain(items).chain(beasts).collect::<Vec<_>>()
        })
        .collect();
    json!({"backpack": backpack, "pockets": pockets})
}

fn uses(view: &Value) -> Option<u32> {
    view["remaining_uses"].as_u64().map(|value| value as u32)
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
                    if skill.learned {
                        return Err("習得した技能は荷物袋に移せません。".into());
                    }
                    let mut skill = member.skills.remove(index);
                    skill.remaining_uses = None;
                    skill.return_uses = None;
                    party.backpack.push(BackpackCard::NextSkill(skill));
                }
                "item" if index < member.items.len() => match member.items.remove(index) {
                    EquippedItem::Classic(item) => party.store_classic_item(item)?,
                    EquippedItem::Next(item) => store_shared_card(party, item, Header::Item)?,
                },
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
                        let (id, name, _) =
                            crate::cards::read_classic_card_header(&mut data.as_ref(), 6)?
                                .ok_or("invalid classic beast header")?;
                        party
                            .backpack
                            .push(BackpackCard::ClassicBeast(BackpackItem {
                                id,
                                name,
                                quantity: 1,
                                origin,
                                classic_wid: data.as_ref().into(),
                                remaining_uses: None,
                            }));
                    } else {
                        let index = index - member.classic_attachments.len();
                        if index >= member.next_attachments.len() {
                            return Err("unknown beast at that index".into());
                        }
                        let data = member.next_attachments.remove(index);
                        let (name, id) = read_beast(data.as_ref())?;
                        store_shared_card(
                            party,
                            NextCardStack {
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

fn give(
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
                return Err("技能の持ち札がいっぱいです。".into());
            }
            member.skills.push(skill.clone());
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
        ("beast", BackpackCard::ClassicBeast(beast)) => {
            check_beast_space(
                member,
                (usize::from(member.level) + 2).div_ceil(4).clamp(1, 10),
            )?;
            let card = classic_battle::classic_granted_beast(&beast.classic_wid)?;
            let Some(SavedAttachment::Classic(data)) = card.saved_attachment else {
                return Err("この召喚獣は渡せません。".into());
            };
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
        return Err("アイテムの持ち札がいっぱいです。".into());
    }
    Ok(())
}

fn check_beast_space(member: &Member, capacity: usize) -> Result<(), String> {
    if member.classic_attachments.len() + member.next_attachments.len() >= capacity {
        return Err("召喚獣の持ち札がいっぱいです。".into());
    }
    Ok(())
}
