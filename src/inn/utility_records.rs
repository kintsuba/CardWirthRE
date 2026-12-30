use super::*;

pub(super) fn is_command(command: &str) -> bool {
    matches!(command, "inn_utility_funds" | "inn_utility_stamp_status" | "inn_utility_stamp_set")
}

// Shared revision/checkpoint validation and atomic write remain in inn::manage
// and Inn::write. A separate command, not a flag on redistribution, is the only
// way to alter the total balance.
pub(super) fn manage(
    command: &str,
    request: &Value,
    inn: &Inn,
    state: &mut InnState,
    original: &[u8],
) -> Result<Value, String> {
    if request["utility_mode"].as_bool() != Some(true) {
        return Err("inn utility operation requires utility_mode: true".into());
    }
    if command == "inn_utility_funds" {
        let read_amount = |key: &str| {
            request[key]
                .as_u64()
                .filter(|&amount| amount <= u64::from(MAX_PARTY_MONEY))
                .map(|amount| amount as u32)
                .ok_or_else(|| format!("{key} is outside the allowed balance range"))
        };
        let shared = read_amount("shared_money")?;
        let money = read_amount("money")?;
        if !state.has_party() && money != 0 {
            return Err("cannot set a nonzero balance without a party".into());
        }
        if state.party.money == money && state.shared_money == shared {
            return Ok(management_view(state, original, false));
        }
        state.party.money = money;
        state.shared_money = shared;
    } else {
        // Do not normalize the key: scenario branching and legacy engine
        // compatibility use the exact scenario title, independent of its path.
        let title = request["title"]
            .as_str()
            .filter(|title| !title.trim().is_empty() && !title.contains('\0'))
            .ok_or("title must be a nonempty string without NUL")?;
        let present = state.completion_stamps.contains(title);
        if command == "inn_utility_stamp_status" {
            return Ok(json!({"title": title, "present": present, "revision": revision(original)}));
        }
        let target = request["present"].as_bool().ok_or("present must be a boolean")?;
        if target == present {
            return Ok(management_view(state, original, false));
        }
        state.change_completion_stamp(title, target);
    }
    let bytes = inn.write(state, None)?;
    Ok(management_view(state, &bytes, false))
}
