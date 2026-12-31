//! Explicit per-inn workspaces for clients which choose deferred saving.
use super::*;

struct Paths {
    primary: PathBuf,
    baseline: PathBuf,
    working: PathBuf,
}

impl Paths {
    fn from_request(request: &Value) -> Result<Self, String> {
        let path = request["inn_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or("missing inn_path")?;
        let id = request["edit_id"]
            .as_str()
            .filter(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            .ok_or("edit_id must be 32 lowercase hexadecimal characters")?;
        let primary = Inn::resolve_path(Path::new(path))?;
        let sidecar = |kind| {
            let mut name = OsString::from(".");
            name.push(primary.file_name().unwrap());
            name.push(format!(".edit-{id}.{kind}"));
            primary.with_file_name(name)
        };
        Ok(Self {
            baseline: sidecar("base"),
            working: sidecar("work"),
            primary,
        })
    }

    fn baseline(&self) -> Result<Vec<u8>, String> {
        read_save(&self.baseline)?.ok_or("inn editing session does not exist".into())
    }

    fn close(&self, response: &mut Value) {
        // The baseline doubles as the session's existence marker. Remove it
        // first. If removing the working data then fails, no request can route
        // to it as an active session.
        if let Err(error) = fs::remove_file(&self.baseline) {
            response["closed"] = json!(false);
            response["cleanup_error"] = json!(error.to_string());
            return;
        }
        response["closed"] = json!(true);
        if let Err(error) = fs::remove_file(&self.working) {
            response["cleanup_error"] = json!(error.to_string());
        }
    }
}

pub(crate) fn is_session_command(command: &str) -> bool {
    matches!(
        command,
        "inn_edit_begin" | "inn_edit_status" | "inn_edit_commit" | "inn_edit_discard"
    )
}

pub(crate) fn route(command: &str, request: &Value) -> Result<PathBuf, String> {
    if !matches!(
        command,
        "inn_get"
            | "inn_inventory"
            | "inn_album"
            | "inn_dispose_card"
            | "inn_move_card"
            | "inn_move_cards"
            | "inn_move_storage_cards"
            | "inn_set_party_money"
            | "inn_utility_funds"
            | "inn_utility_stamp_status"
            | "inn_utility_stamp_set"
            | "inn_set_levelup_suspended"
            | "inn_set_skin"
            | "inn_add_member"
            | "inn_reorder"
            | "inn_coupon_list"
            | "inn_edit_coupon"
            | "inn_adjust_level" | "inn_set_description"
            | "inn_grow_adventurer"
            | "inn_register_adventurer"
            | "inn_dismiss_adventurer"
            | "inn_dissolve_party"
            | "inn_switch_party"
            | "inn_park_party"
            | "inn_enlist_adventurer"
            | "start"
            | "skin_system_open"
            | "resume"
            | "discard_adventure"
    ) {
        return Err("edit_id is not supported for this command".into());
    }
    let paths = Paths::from_request(request)?;
    for (path, message) in [
        (&paths.baseline, "inn editing session does not exist"),
        (&paths.working, "inn editing session has no working save"),
    ] {
        if !fs::symlink_metadata(path).is_ok_and(|entry| entry.is_file()) {
            return Err(message.into());
        }
    }
    Ok(paths.working)
}

pub(crate) fn manage(
    command: &str,
    request: &Value,
    active: impl Fn(&Path) -> bool,
) -> Result<Value, String> {
    let paths = Paths::from_request(request)?;
    if command == "inn_edit_begin" {
        if active(&paths.primary) {
            return Err("cannot begin inn editing during an active adventure".into());
        }
        let (main, state) = Inn::open(&paths.primary, None)?;
        let original = main.original.as_ref().ok_or("inn does not exist")?;
        check_revision(request, original)?;
        let _lock = main.lock_current()?;
        if read_save(&paths.baseline)?.is_some() || read_save(&paths.working)?.is_some() {
            return Err("inn editing session already exists".into());
        }
        let stage = |path: &Path| {
            main.write_snapshot_at(path, original)
                .map_err(|error| format!("{}: {error}", path.display()))
        };
        // Publish the session's existence marker last.
        stage(&paths.working)?;
        if let Err(error) = stage(&paths.baseline) {
            let _ = fs::remove_file(&paths.working);
            return Err(error);
        }
        return Ok(status_view(
            &state,
            original,
            original,
            false,
            main.checkpoint().is_some(),
        ));
    }
    let baseline = paths.baseline()?;
    let (work, state) = Inn::open(&paths.working, None)?;
    let working = work
        .original
        .as_ref()
        .ok_or("inn editing session has no working save")?;
    if command == "inn_edit_status" {
        let conflict = read_save(&paths.primary)?.as_ref() != Some(&baseline);
        return Ok(status_view(
            &state,
            working,
            &baseline,
            conflict,
            work.checkpoint().is_some(),
        ));
    }
    check_revision(request, working)?;
    if active(&paths.working) || active(&paths.primary) {
        return Err("cannot close inn editing during an active adventure".into());
    }
    if command == "inn_edit_discard" {
        let _lock = work.lock_current()?;
        let mut response = json!({});
        paths.close(&mut response);
        return Ok(response);
    }
    if work.checkpoint().is_some() {
        return Err("resume or discard the saved adventure before committing the inn".into());
    }
    let (main, _) = Inn::open(&paths.primary, None)?;
    let _main_lock = main.lock_current()?;
    let _work_lock = work.lock_current()?;
    // Compare against the exact bytes from begin, not merely the caller's
    // revision or the latest version returned by another client.
    if main.original.as_ref() != Some(&baseline) {
        return Err("committed inn was changed by another session".into());
    }
    if working != &baseline {
        main.write_snapshot_at(&paths.primary, working)
            .map_err(|error| format!("{}: {error}", paths.primary.display()))?;
    }
    let mut response = management_view(&state, working, false);
    response["committed"] = json!(true);
    paths.close(&mut response);
    Ok(response)
}

fn check_revision(request: &Value, bytes: &[u8]) -> Result<(), String> {
    if request["revision"].as_str().ok_or("missing revision")? != revision(bytes) {
        return Err("inn was changed by another session".into());
    }
    Ok(())
}

fn status_view(
    state: &InnState,
    working: &[u8],
    baseline: &[u8],
    conflict: bool,
    has_checkpoint: bool,
) -> Value {
    let mut view = management_view(state, working, has_checkpoint);
    view["dirty"] = json!(working != baseline);
    view["conflict"] = json!(conflict);
    view["base_revision"] = json!(revision(baseline));
    view
}
