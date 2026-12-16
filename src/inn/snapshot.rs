use std::time::UNIX_EPOCH;

use super::*;

pub(super) fn manage(
    command: &str,
    request: &Value,
    inn: &Inn,
    state: &InnState,
    original: &[u8],
) -> Result<Value, String> {
    let path = inn.sibling(".manual-save");
    // Share the primary inn's lock. A manual write is ordered against any
    // automatic save; the slot revision protects copies against replacement.
    let _lock = inn.lock_current()?;
    match command {
        "inn_snapshot_status" => slot_view(&path),
        "inn_save_snapshot" => {
            if request["revision"].as_str().ok_or("missing revision")? != revision(original) {
                return Err("inn was changed by another session".into());
            }
            if inn.checkpoint().is_some() {
                return Err("cannot save an inn snapshot with a suspended adventure".into());
            }
            // Check the slot itself, not a possibly symlinked file target.
            let _ = read_save(&path)?;
            inn.write_snapshot_at(&path, original)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            slot_view(&path)
        }
        "inn_restore_snapshot" => {
            let (slot, mut snapshot) = Inn::open(&path, None)?;
            let bytes = slot
                .original
                .as_ref()
                .ok_or("inn snapshot does not exist")?;
            if request["snapshot_revision"]
                .as_str()
                .ok_or("missing snapshot_revision")?
                != revision(bytes)
            {
                return Err("inn snapshot was changed by another session".into());
            }
            if slot.checkpoint().is_some() {
                return Err("an inn snapshot must not contain a suspended adventure".into());
            }
            let name = request_name(request)?;
            if state.name.as_ref() == Some(&name) || snapshot.name.as_ref() == Some(&name) {
                return Err("restored inn requires a different name".into());
            }
            let target = request["destination"]
                .as_str()
                .filter(|path| !path.is_empty())
                .ok_or("missing destination")?;
            let (destination, _) = Inn::open(Path::new(target), None)?;
            if destination.original.is_some() {
                return Err("destination already exists".into());
            }
            snapshot.name = Some(name);
            let saved = destination.write(&snapshot, None)?;
            Ok(management_view(&snapshot, &saved, false))
        }
        _ => unreachable!(),
    }
}

fn slot_view(path: &Path) -> Result<Value, String> {
    let Some(bytes) = read_save(path)? else {
        return Ok(json!({"exists":false, "saved_at_unix":null, "snapshot_revision":null}));
    };
    let saved_at = fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| format!("{}: {error}", path.display()))?
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .as_secs();
    Ok(json!({"exists":true, "saved_at_unix":saved_at, "snapshot_revision":revision(&bytes)}))
}
