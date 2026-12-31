use super::{validate_inventory, AlbumAptitudes, AlbumEntry, InnState};
use crate::{
    event::{Member, Party},
    skin::Definition,
};
use serde_json::{json, Value};
use std::path::Path;

fn period(member: &Member, skin: &Definition) -> Option<usize> {
    let mut matches = skin
        .registration
        .periods
        .iter()
        .enumerate()
        .filter(|(_, p)| member.coupons.contains_key(&format!("＿{}", p.name)));
    let (index, _) = matches.next()?;
    if matches.next().is_some() {
        None
    } else {
        Some(index)
    }
}

pub(super) fn progress(member: &Member, skin: &Definition) -> Option<Value> {
    let index = period(member, skin)?;
    if member.aptitudes.is_none() {
        return None;
    }
    let periods = &skin.registration.periods;
    Some(
        json!({"current_age": periods[index].name, "next_age": periods.get(index+1).map(|p| &p.name), "retiring": index+1 == periods.len()}),
    )
}

pub(super) fn grow(state: &mut InnState, request: &Value, path: &Path) -> Result<(), String> {
    let id = request["adventurer_id"]
        .as_u64()
        .ok_or("missing adventurer_id")?;
    let index = state
        .adventurers
        .iter()
        .position(|m| m.registration.as_ref().is_some_and(|r| r.id == id))
        .ok_or("adventurer is not waiting at the inn")?;
    let skin = state
        .skin_definition()?
        .ok_or("age progression requires an installed explicit skin")?
        .clone();
    let current_index = period(&state.adventurers[index], &skin)
        .ok_or("age title does not identify a single skin period")?;
    let current = &skin.registration.periods[current_index];
    let Some(next) = skin.registration.periods.get(current_index + 1) else {
        if request["confirm_retire"] != true {
            return Err("retirement requires explicit confirmation".into());
        }
        let member = state.adventurers.remove(index);
        if member.skills.iter().any(|s| crate::scenario_runtime::read_owned_skill(s).is_ok_and(|def| !def.backpack_compatible)) {
            return Err("cannot retire an adventurer with non-transferable learned skills".into());
        }
        if !member.coupons.contains_key("＿消滅予約") {
            let mut coupons = member.coupons.clone();
            coupons.retain(|n, _| !n.starts_with(['：', '；']));
            coupons.insert("＿死亡".into(), 0);
            let title = skin
                .messages
                .get("lost_coupon_2")
                .cloned()
                .unwrap_or_else(|| "安らかに永眠す…".into());
            if !title.is_empty() {
                coupons.insert(title, 0);
            }
            state.album.push(AlbumEntry {
                source_profile: member.source_profile.clone(),
                aptitudes: member.aptitudes.as_ref().map(AlbumAptitudes::from),
                name: member.name.clone().unwrap_or_else(|| "冒険者".into()),
                level: member.level,
                profile: member.registration.as_ref().and_then(|r| r.profile.clone()),
                coupons,
            });
        }
        let mut transfer = Party::new(0);
        transfer.members = Some(vec![member]);
        for kind in ["skill", "item", "beast"] {
            loop {
                let m = &transfer.members.as_ref().unwrap()[0];
                let count = match kind {
                    "skill" => m.skills.len(),
                    "item" => m.items.len(),
                    _ => {
                        m.classic_attachments.len()
                            + m.next_attachments.len()
                            + m.wsn_attachments.len()
                    }
                };
                if count == 0 {
                    break;
                }
                crate::scenario_runtime::inventory::move_card(
                    &mut transfer,
                    &json!({"source":"member","kind":kind,"member_slot":0,"card_index":0}),
                    path,
                )?;
            }
        }
        state.storage.extend(transfer.backpack);
        validate_inventory(&state.storage)?;
        return Ok(());
    };
    let member = &mut state.adventurers[index];
    let old = format!("＿{}", current.name);
    let new = format!("＿{}", next.name);
    let race = skin
        .registration
        .races
        .iter()
        .find(|r| member.coupons.contains_key(&format!("＠Ｒ{}", r.name)));
    if member.coupons.keys().any(|n| n.starts_with("＠Ｒ")) && race.is_none() {
        return Err("unknown race for age progression".into());
    }
    let aptitude = member
        .aptitudes
        .as_mut()
        .ok_or("missing adventurer aptitudes")?;
    let maxima = race.map_or([12; 6], |r| r.physical.map(|v| v.saturating_add(6).max(1)));
    for i in 0..6 {
        aptitude.physical[i] = (f64::from(aptitude.physical[i]) - current.physical[i]
            + next.physical[i])
            .clamp(1.0, f64::from(maxima[i])) as i32;
    }
    if let Some(life) = aptitude.life.take() {
        let adjusted =
            (f64::from(aptitude.max_life(member.level)?) * life.coefficient).round_ties_even();
        if !adjusted.is_finite() || adjusted > f64::from(u32::MAX) {
            return Err("aged maximum life exceeds supported range".into());
        }
        aptitude.import_life(
            member.level,
            (adjusted as u32).max(1),
            Some(life.coefficient),
        );
    }
    member.coupon_order = member
        .ordered_coupon_names()
        .into_iter()
        .map(|n| if n == old { new.clone() } else { n.into() })
        .collect();
    let value = member.coupons.remove(&old).ok_or("missing age title")?;
    member.coupons.insert(new, value);
    if let Some(profile) = member
        .registration
        .as_mut()
        .and_then(|r| r.profile.as_mut())
    {
        profile.age = next.name.clone();
    }
    Ok(())
}
