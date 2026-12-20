use std::time::{Duration, UNIX_EPOCH};

use super::*;

const MAX_SLOT: u8 = 100;

pub(super) fn manage(
    command: &str,
    request: &Value,
    inn: &Inn,
    state: &InnState,
    original: &[u8],
) -> Result<Value, String> {
    // Share the primary inn's lock. The live revision and the selected
    // slot's own revision are checked with this lock held through publication.
    let _lock = inn.lock_current()?;
    if command == "inn_snapshot_list" {
        if request.get("slot").is_some() {
            return Err("inn_snapshot_list does not accept slot".into());
        }
        let slots: Vec<_> = (1..=MAX_SLOT)
            .filter_map(|number| {
                let path = slot_path(inn, number);
                match read_slot(&path) {
                    Ok(Some(data)) => Some(detail(number, &path, &data)),
                    Ok(None) => None,
                    Err(error) => Some(broken_slot(number, error)),
                }
            })
            .collect();
        return Ok(json!({"slots":slots}));
    }
    let specified = request.get("slot").is_some();
    let number = match request.get("slot") {
        None => 1,
        Some(slot) => slot
            .as_u64()
            .filter(|number| (1..=u64::from(MAX_SLOT)).contains(number))
            .ok_or("slot must be an integer from 1 to 100")? as u8,
    };
    let path = slot_path(inn, number);
    match command {
        "inn_snapshot_status" => status(number, &path, specified),
        "inn_save_snapshot" => {
            if request["revision"].as_str().ok_or("missing revision")? != revision(original) {
                return Err("inn was changed by another session".into());
            }
            if inn.checkpoint().is_some() {
                return Err("cannot save an inn snapshot with a suspended adventure".into());
            }
            let saved = read_slot(&path)?;
            if specified || request.get("snapshot_revision").is_some() {
                match (request.get("snapshot_revision"), &saved) {
                    (Some(Value::Null), None) => {}
                    (Some(Value::String(expected)), Some(data))
                        if expected == &data.token(number, specified) => {}
                    (None, _) => return Err("missing snapshot_revision".into()),
                    _ => return Err("inn snapshot was changed by another session".into()),
                }
            }
            inn.write_snapshot_at(&path, original)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            status(number, &path, specified)
        }
        "inn_restore_snapshot" => {
            let data = read_slot(&path)?.ok_or("inn snapshot does not exist")?;
            if request["snapshot_revision"]
                .as_str()
                .ok_or("missing snapshot_revision")?
                != data.token(number, specified)
            {
                return Err("inn snapshot was changed by another session".into());
            }
            let mut snapshot = validated_state(&path, &data)?;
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

// Caller holds the inn lock. Validate the full set before removing any file.
pub(super) fn delete_with_inn(inn: &Inn, expected: &Value) -> Result<(), String> {
    let mut revisions = json!({});
    let mut saves = Vec::new();
    for number in 1..=MAX_SLOT {
        let path = slot_path(inn, number);
        if let Some(data) = read_slot(&path)? {
            revisions[number.to_string()] = json!(data.token(number, true));
            saves.push((path, data.bytes));
        }
    }
    if expected != &revisions {
        return Err("inn snapshot was changed by another session".into());
    }
    // Keep the primary save until last. Recover already removed slots on I/O errors.
    for (index, path) in saves
        .iter()
        .map(|(path, _)| path)
        .chain(std::iter::once(&inn.path))
        .enumerate()
    {
        if let Err(error) = fs::remove_file(path) {
            let mut message = format!("{}: {error}", path.display());
            for (removed, bytes) in &saves[..index] {
                if let Err(failure) = File::create_new(removed).and_then(|mut f| f.write_all(bytes)) {
                    message.push_str(&format!("; {}: {failure}", removed.display()));
                }
            }
            return Err(message);
        }
    }
    Ok(())
}

fn slot_path(inn: &Inn, number: u8) -> PathBuf {
    // Slot 1 stays in its original place and retains the original save format.
    if number == 1 {
        inn.sibling(".manual-save")
    } else {
        inn.sibling(&format!(".manual-save-{number:02}"))
    }
}

struct SlotData {
    bytes: Vec<u8>,
    saved_at: Duration,
}

impl SlotData {
    fn token(&self, number: u8, specified: bool) -> String {
        if !specified {
            return revision(&self.bytes);
        }
        // Do not accept another slot's token, and distinguish explicit
        // saves of the same state when the recorded write time changes.
        let mut hash = DefaultHasher::new();
        (number, self.saved_at, &self.bytes).hash(&mut hash);
        format!("{:016x}", hash.finish())
    }
}

fn read_slot(path: &Path) -> Result<Option<SlotData>, String> {
    let Some(bytes) = read_save(path)? else {
        return Ok(None);
    };
    let saved_at = fs::symlink_metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| format!("{}: {error}", path.display()))?
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(SlotData { bytes, saved_at }))
}

fn validated_state(path: &Path, data: &SlotData) -> Result<InnState, String> {
    let (state, checkpoint) = Inn::decode_save(path, &data.bytes)?;
    if checkpoint.is_some() {
        return Err("an inn snapshot must not contain a suspended adventure".into());
    }
    Ok(state)
}

fn status(number: u8, path: &Path, specified: bool) -> Result<Value, String> {
    match read_slot(path) {
        Ok(Some(data)) if specified => Ok(detail(number, path, &data)),
        Ok(Some(data)) => Ok(json!({
            "exists":true, "saved_at_unix":data.saved_at.as_secs(),
            "snapshot_revision":data.token(number, false)
        })),
        Ok(None) if specified => Ok(json!({
            "slot":number, "exists":false, "saved_at_unix":null,
            "snapshot_revision":null, "valid":false, "member_names":[]
        })),
        Ok(None) => Ok(json!({"exists":false, "saved_at_unix":null, "snapshot_revision":null})),
        Err(error) if specified => Ok(broken_slot(number, error)),
        Err(error) => Err(error),
    }
}

fn detail(number: u8, path: &Path, data: &SlotData) -> Value {
    let mut result = json!({
        "slot":number, "exists":true, "saved_at_unix":data.saved_at.as_secs(),
        "snapshot_revision":data.token(number, true), "valid":false, "member_names":[]
    });
    match validated_state(path, data) {
        Ok(state) => {
            result["valid"] = json!(true);
            result["member_names"] = json!(state
                .party
                .members
                .iter()
                .flatten()
                .filter_map(|member| member.name.as_deref())
                .collect::<Vec<_>>());
        }
        Err(error) => crate::error_code::attach(&mut result, &error),
    }
    result
}

fn broken_slot(number: u8, error: String) -> Value {
    let mut result = json!({
        "slot":number, "exists":true, "saved_at_unix":null,
        "snapshot_revision":null, "valid":false, "member_names":[]
    });
    crate::error_code::attach(&mut result, &error);
    result
}
