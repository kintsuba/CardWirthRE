use super::*;
use crate::event::SLOT_COUPONS;

enum Target {
    Waiting(u64),
    Party(usize),
}

impl Target {
    fn read(request: &Value) -> Result<Self, String> {
        match (request.get("adventurer_id"), request.get("member_slot")) {
            (Some(id), None) => id.as_u64().filter(|id| *id > 0)
                .map(Self::Waiting).ok_or("invalid adventurer_id".into()),
            (None, Some(slot)) => slot.as_u64().and_then(|slot| usize::try_from(slot).ok())
                .map(Self::Party).ok_or("invalid member_slot".into()),
            _ => Err("specify either adventurer_id or member_slot".into()),
        }
    }

    fn member<'a>(&self, state: &'a InnState) -> Result<&'a Member, String> {
        match self {
            Self::Waiting(id) => state.adventurers.iter().find(|member|
                member.registration.as_ref().is_some_and(|r| r.id == *id)),
            Self::Party(slot) => state.party.members.as_ref().and_then(|members| members.get(*slot)),
        }.ok_or("unknown coupon editor adventurer".into())
    }

    fn member_mut<'a>(&self, state: &'a mut InnState) -> Result<&'a mut Member, String> {
        match self {
            Self::Waiting(id) => state.adventurers.iter_mut().find(|member|
                member.registration.as_ref().is_some_and(|r| r.id == *id)),
            Self::Party(slot) => state.party.members.as_mut().and_then(|members| members.get_mut(*slot)),
        }.ok_or("unknown coupon editor adventurer".into())
    }
}

fn mode(request: &Value) -> Result<(), String> {
    if request["utility_mode"] != true { return Err("coupon editor requires utility_mode: true".into()); }
    Ok(())
}

fn editable(state: &InnState, member: &Member, name: &str) -> Result<bool, String> {
    if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control)
        || name.starts_with(['＠', '@', '：', ':', '；', ';'])
        || SLOT_COUPONS.contains(&name) || member.slot_coupon_index(name).is_some()
        || adventurer::protected_profile_coupon(member, name) {
        return Ok(false);
    }
    // Reboot's editor omits sex/age/nature/making and party position coupons.
    // Also protect the skin's explicit builtin and registration coupons; editing
    // those independently would break cached profile/ability/growth data.
    if let Some(skin) = state.skin_definition()? {
        if skin.protects_coupon_editor(name) ||
            ["number_1_coupon", "number_1_coupon_2"].iter()
                .any(|key| skin.messages.get(*key).is_some_and(|value| value == name)) {
            return Ok(false);
        }
        let rules = &skin.registration;
        let normalized = name.strip_prefix(['＿', '_']).unwrap_or(name);
        if rules.sexes.iter().chain(&rules.periods).chain(&rules.natures).chain(&rules.makings)
            .any(|feature| feature.name == normalized || feature.coupons.iter().any(|(key, _)| key == name))
            || rules.races.iter().any(|race| race.coupons.iter().any(|(key, _)| key == name)) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn list(state: &InnState, request: &Value, original: &[u8]) -> Result<Value, String> {
    mode(request)?;
    let target = Target::read(request)?;
    let member = target.member(state)?;
    let mut coupons = Vec::new();
    let order = member.ordered_coupon_names();
    let mut counts = BTreeMap::new();
    for &name in &order { *counts.entry(name).or_insert(0usize) += 1; }
    let mut seen = BTreeSet::new();
    for name in &order {
        if seen.insert(*name) && editable(state, member, name)? {
            coupons.push(json!({
                "name": name,
                "value": member.coupons[*name],
                "hidden": name.starts_with(['＿', '_']),
                "count": counts[name],
            }));
        }
    }
    Ok(json!({"name": member.name, "revision": revision(original), "coupons": coupons}))
}

pub(super) fn edit(state: &mut InnState, request: &Value) -> Result<bool, String> {
    mode(request)?;
    let target = Target::read(request)?;
    let name = request["coupon_name"].as_str().ok_or("invalid coupon_name")?;
    let action = request["coupon_action"].as_str().ok_or("invalid coupon_action")?;
    let member = target.member(state)?;
    if !editable(state, member, name)? { return Err("coupon is protected or invalid".into()); }
    let exists = member.coupons.get(name).copied();
    let value = match action {
        "add" | "set" => Some(request["coupon_value"].as_i64().filter(|v| (-9999..=9999).contains(v))
            .ok_or("coupon_value must be an integer between -9999 and 9999")? as i32),
        "delete" if request.get("coupon_value").is_none() => None,
        "delete" => return Err("coupon_value is not allowed when deleting".into()),
        _ => return Err("invalid coupon_action".into()),
    };
    if (action == "add") == exists.is_some() { return Err("coupon action does not match existing title".into()); }
    if value == exists { return Ok(false); }
    let member = target.member_mut(state)?;
    // Materialize legacy order before changing the map. Unlike scenario Get
    // Coupon, changing a score in this editor must not move the title.
    member.coupon_order = member.ordered_coupon_names().into_iter().map(str::to_owned).collect();
    match value {
        Some(value) => {
            if action == "add" { member.coupon_order.push(name.to_owned()); }
            member.coupons.insert(name.to_owned(), value);
        }
        None => {
            member.coupon_order.retain(|other| other != name);
            member.coupons.remove(name);
        }
    }
    Ok(true)
}
