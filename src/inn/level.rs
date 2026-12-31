use super::{InnState, Member, Party};
use crate::event::BackpackCard;
use crate::scenario_runtime::inventory;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) fn limit(member: &Member) -> u8 {
    member
        .coupons
        .get("＠レベル原点")
        .copied()
        .unwrap_or_default()
        .clamp(i32::from(member.level), 255) as u8
}

pub(super) fn adjust(state: &mut InnState, request: &Value, path: &Path) -> Result<(), String> {
    let level = request["level"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| *v > 0)
        .ok_or("invalid level")?;
    match (request.get("adventurer_id"), request.get("member_slot")) {
        (None, Some(slot)) => {
            let slot = slot
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or("invalid member_slot")?;
            adjust_member(&mut state.party, slot, level, path, &mut state.storage)
        }
        (Some(id), None) => {
            let id = id
                .as_u64()
                .filter(|v| *v > 0)
                .ok_or("invalid adventurer_id")?;
            let index = state
                .adventurers
                .iter()
                .position(|m| m.registration.as_ref().is_some_and(|r| r.id == id))
                .ok_or("adventurer is not waiting")?;
            // Use the same card conversion and material handling as a party transfer.
            let mut waiting = Party::new(0);
            waiting.members = Some(vec![state.adventurers.remove(index)]);
            waiting.backpack = std::mem::take(&mut state.storage);
            adjust_member(&mut waiting, 0, level, path, &mut Vec::new())?;
            state
                .adventurers
                .insert(index, waiting.members.unwrap().remove(0));
            state.storage = waiting.backpack;
            Ok(())
        }
        _ => Err("specify either adventurer_id or member_slot".into()),
    }
}

fn adjust_member(
    party: &mut Party,
    slot: usize,
    level: u8,
    path: &Path,
    storage: &mut Vec<BackpackCard>,
) -> Result<(), String> {
    let member = party
        .members
        .as_mut()
        .and_then(|members| members.get_mut(slot))
        .ok_or("unknown member_slot")?;
    let origin = limit(member);
    if level > origin {
        return Err("level exceeds level_limit".into());
    }
    if level == member.level {
        return Ok(());
    }
    if member
        .coupons
        .get("＠レベル原点")
        .is_none_or(|&v| v < i32::from(member.level))
    {
        member.change_coupon("＠レベル原点", Some(i32::from(origin)));
    }
    let lower = level < member.level;
    member.level = level;
    for skill in &mut member.skills {
        skill.remaining_uses = None;
        skill.return_uses = None;
    }
    if !lower {
        restore_cards(member, &mut party.backpack, storage)?;
        crate::skill::MemberStatus::for_member(member)?;
        return Ok(());
    }

    let capacity = member.pocket_capacity();
    let mut moves = Vec::new();
    for (index, _) in member
        .skills
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, s)| crate::scenario_runtime::read_owned_skill(s).is_ok_and(|def| def.backpack_compatible))
        .take(member.skills.len().saturating_sub(capacity))
    {
        moves.push(("skill", index));
    }
    moves.extend((capacity..member.items.len()).rev().map(|i| ("item", i)));
    let classic = member.classic_attachments.len();
    let next = member.next_attachments.len();
    for i in (0..classic + next + member.wsn_attachments.len()).rev() {
        let max = beast_capacity(level, (classic..classic + next).contains(&i));
        if i < max {
            break;
        }
        moves.push(("beast", i));
    }
    for (kind, index) in moves {
        // Item transfers may merge with an existing stack instead of appending.
        let counts: Vec<_> = party.backpack.iter().map(quantity).collect();
        inventory::move_card(
            party,
            &json!({
                "member_slot":slot, "source":"member", "kind":kind, "card_index":index
            }),
            path,
        )?;
        let moved = party
            .backpack
            .iter()
            .enumerate()
            .find(|(i, card)| counts.get(*i) != Some(&quantity(card)))
            .ok_or("missing transferred card")?
            .1;
        party.members.as_mut().unwrap()[slot]
            .level_card_memories
            .push((kind.into(), identity(moved)?));
    }
    Ok(())
}

fn quantity(card: &BackpackCard) -> u32 {
    match card {
        BackpackCard::NextSkill(_) => 1,
        BackpackCard::NextItem(c) | BackpackCard::NextBeast(c) => c.quantity,
        BackpackCard::ClassicItem(c) | BackpackCard::ClassicBeast(c) => c.quantity,
    }
}

// Remember the definition, not a copy of the card or a mutable stock index.
fn identity(card: &BackpackCard) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    let result = match card {
        BackpackCard::NextSkill(c) => {
            hash.update(&c.wid);
            serde_json::to_writer(&mut hash, &(&c.name, &c.wsn))
        }
        BackpackCard::NextItem(c) | BackpackCard::NextBeast(c) => {
            hash.update(&c.next_wid);
            serde_json::to_writer(&mut hash, &(&c.name, c.remaining_uses))
        }
        BackpackCard::ClassicItem(c) | BackpackCard::ClassicBeast(c) => {
            hash.update(&c.classic_wid);
            serde_json::to_writer(&mut hash, &(&c.name, &c.wsn, c.remaining_uses))
        }
    };
    result.map_err(|e| e.to_string())?;
    Ok(hash.finalize().into())
}

fn restore_cards(
    member: &mut Member,
    backpack: &mut Vec<BackpackCard>,
    storage: &mut Vec<BackpackCard>,
) -> Result<(), String> {
    let mut pending = Vec::new();
    for (kind, key) in std::mem::take(&mut member.level_card_memories)
        .into_iter()
        .rev()
    {
        let mut full = match kind.as_str() {
            "skill" => member.equipped_card_count() >= member.pocket_capacity(),
            "item" => member.items.len() >= member.pocket_capacity(),
            "beast" => false,
            _ => continue,
        };
        if !full {
            'search: for stock in [&mut *backpack, &mut *storage] {
                for (i, card) in stock.iter().enumerate() {
                    let card_kind = match card {
                        BackpackCard::NextSkill(_) => "skill",
                        BackpackCard::NextItem(_) | BackpackCard::ClassicItem(_) => "item",
                        _ => "beast",
                    };
                    if card_kind != kind || identity(card)? != key {
                        continue;
                    }
                    if kind == "beast" {
                        let count = member.classic_attachments.len()
                            + member.next_attachments.len()
                            + member.wsn_attachments.len();
                        full = count
                            >= beast_capacity(
                                member.level,
                                matches!(card, BackpackCard::NextBeast(_)),
                            );
                    }
                    if !full {
                        inventory::give(stock, member, &kind, i)?;
                    }
                    break 'search;
                }
            }
        }
        if full {
            pending.push((kind, key));
        }
    }
    pending.reverse();
    member.level_card_memories = pending;
    Ok(())
}

fn beast_capacity(level: u8, next: bool) -> usize {
    if next {
        usize::from(level).div_ceil(2).clamp(1, 6)
    } else {
        (usize::from(level) + 2).div_ceil(4).clamp(1, 10)
    }
}
