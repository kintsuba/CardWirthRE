mod adventurer;
mod aging;
mod coupons;
mod genealogy;
pub(crate) mod edit;
pub(crate) mod migration;
mod snapshot;
mod utility_records;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::event::{BackpackCard, BackpackItem, BackpackSkill, Member, Party, MAX_PARTY_MONEY};

pub(crate) use adventurer::Registration;
use adventurer::{make_adventurer, Profile};

const FORMAT: &str = "reiwa-cardwirth-inn";
const LEGACY_WRITE_VERSION: u32 = 7;
const STORAGE_WRITE_VERSION: u32 = 8;
const VERSION: u32 = 15;
const SKIN_WRITE_VERSION: u32 = 13;
const ARCHIVE_WRITE_VERSION: u32 = 12;
const FORMATION_ALLOWANCE: u32 = 4000;
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Read-only gate for a selected inn, optional edit workspace or manual save.
pub(crate) fn preflight(request: &Value) -> Result<Value, String> {
    let path = request["inn_path"].as_str().filter(|p| !p.is_empty()).ok_or("missing inn_path")?;
    let (primary, _) = Inn::open(Path::new(path), None)?;
    if !primary.exists() { return Err("inn does not exist".into()); }
    let working;
    let inn = if request.get("edit_id").is_some() {
        working = Inn::open(&edit::route("inn_get", request)?, None)?.0;
        &working
    } else {
        &primary
    };
    let bytes = inn.original.as_ref().ok_or("inn does not exist")?;
    let header: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let token = revision(bytes);
    if request.get("revision").is_some() && request["revision"].as_str() != Some(token.as_str()) {
        return Err("inn was changed by another session".into());
    }
    let checkpoint = if let Some(value) = inn.checkpoint() {
        match value.get("format") {
            Some(v) if matches!(v.as_str(), Some("classic" | "wsn")) =>
                crate::wsn_checkpoint::inspect_checkpoint(value)?,
            None => crate::scenario_runtime::inspect_next_checkpoint(value)?,
            Some(v) if v.as_str() == Some("next") =>
                crate::scenario_runtime::inspect_next_checkpoint(value)?,
            _ => return Err("unsupported NEXT checkpoint version".into()),
        }
        json!({"format":value["format"].as_str().unwrap_or("next"), "version":value["version"]})
    } else { Value::Null };
    let mut response = json!({"compatible":true, "inn_format":FORMAT,
        "save_version":header["version"], "max_read_version":VERSION, "revision":token,
        "checkpoint":checkpoint, "editing":request.get("edit_id").is_some()});
    if let Some(slot) = request.get("slot") {
        let number = slot.as_u64().filter(|n| (1..=100).contains(n)).ok_or("slot must be an integer from 1 to 100")?;
        let suffix = if number == 1 { ".manual-save".to_owned() } else { format!(".manual-save-{number:02}") };
        let slot_path = primary.sibling(&suffix);
        let slot_bytes = read_save(&slot_path)?.ok_or("inn snapshot does not exist")?;
        let (_, checkpoint) = Inn::decode_save(&slot_path, &slot_bytes)?;
        if checkpoint.is_some() { return Err("an inn snapshot must not contain a suspended adventure".into()); }
        let slot_header: Value = serde_json::from_slice(&slot_bytes).map_err(|e| e.to_string())?;
        response["snapshot"] = json!({"slot":number, "save_version":slot_header["version"]});
    }
    Ok(response)
}

pub(crate) fn manage(command: &str, request: &Value) -> Result<Value, String> {
    let path = Path::new(
        request["inn_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or("missing inn_path")?,
    );
    let (inn, mut state) = Inn::open(path, None)?;
    if command == "inn_create" {
        if inn.original.is_some() {
            return Err("inn already exists".into());
        }
        state.name = Some(request_name(request)?);
        if let Some(id) = request.get("skin_id") {
            let definition = crate::skin::load(id.as_str().ok_or("invalid skin_id")?)?;
            state.shared_money = definition.initial_cash;
            state.skin = Some(definition.selection);
        }
        if let Some(money) = request.get("initial_shared_money") {
            state.shared_money = money
                .as_u64()
                .filter(|&amount| amount <= u64::from(MAX_PARTY_MONEY))
                .ok_or("initial_shared_money is outside the allowed balance range")?
                as u32;
        }
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }

    let original = inn.original.as_ref().ok_or("inn does not exist")?;
    let has_checkpoint = inn.checkpoint().is_some();
    if matches!(
        command,
        "inn_snapshot_list" | "inn_snapshot_status" | "inn_save_snapshot" | "inn_restore_snapshot"
    ) {
        return snapshot::manage(command, request, &inn, &state, original);
    }
    if command == "inn_inventory" {
        return Ok(inventory_view(&state, original, has_checkpoint));
    }
    if command == "inn_inspect_member" {
        let members = state.party.members.as_deref().unwrap_or_default();
        let member = if let Some(id) = request["adventurer_id"].as_u64() {
            members.iter().chain(&state.adventurers).find(|member| {
                member
                    .registration
                    .as_ref()
                    .is_some_and(|entry| entry.id == id)
            })
        } else {
            request["member_slot"]
                .as_u64()
                .and_then(|slot| usize::try_from(slot).ok())
                .and_then(|slot| members.get(slot))
        }
        .ok_or("unknown adventurer")?;
        return Ok(inspect_member_view(member, None));
    }
    if command == "inn_album" {
        return Ok(json!({"entries": state.album, "revision": revision(original)}));
    }
    if command == "inn_get" {
        return Ok(management_view(&state, original, has_checkpoint));
    }
    if request["revision"].as_str().ok_or("missing revision")? != revision(original) {
        return Err("inn was changed by another session".into());
    }
    if command == "inn_duplicate" {
        let destination = Path::new(
            request["destination"]
                .as_str()
                .ok_or("missing destination")?,
        );
        let (copy, _) = Inn::open(destination, None)?;
        if copy.original.is_some() {
            return Err("destination already exists".into());
        }
        state.name = Some(request_name(request)?);
        let bytes = copy.write(&state, inn.checkpoint())?;
        return Ok(management_view(&state, &bytes, has_checkpoint));
    }
    if command == "inn_delete" {
        let _lock = inn.lock_current()?;
        if let Some(expected) = request.get("snapshot_revisions") {
            snapshot::delete_with_inn(&inn, expected)?;
        } else {
            fs::remove_file(path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        return Ok(management_view(&state, original, has_checkpoint));
    }
    if let Some(checkpoint) = inn.checkpoint() {
        if command == "inn_dispose_card" { return Err("inn card disposal blocked: suspended".into()); }
        let format = crate::wsn_checkpoint::format(checkpoint).label();
        return Err(format!(
            "this inn has a saved {format} adventure; use resume or discard_adventure"
        ));
    }
    if utility_records::is_command(command) {
        return utility_records::manage(command, request, &inn, &mut state, original);
    }
    if command == "inn_coupon_list" {
        return coupons::list(&state, request, original);
    }
    if command == "inn_edit_coupon" {
        if !coupons::edit(&mut state, request)? { return Ok(management_view(&state, original, false)); }
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }
    if command == "inn_set_skin" {
        let id = request["skin_id"].as_str().ok_or("missing skin_id")?;
        let definition = crate::skin::load(id)?;
        if state.skin_type() != definition.selection.world {
            return Err("cannot switch inn to a different skin type".into());
        }
        state.skin = Some(definition.selection);
        state.skin_definition = Default::default();
        // The previous event's synthetic number aliases are not persistent
        // character titles; the new skin will assign them on next start.
        for member in state.party.members.iter_mut().flatten() {
            member.first_slot_coupon = None;
            member.classic_slot_coupons = Default::default();
        }
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }
    if command == "inn_move_storage_cards" {
        if !state.has_party() {
            return Err("card transfer requires a party".into());
        }
        let (source, destination) = match request["source"].as_str() {
            Some("backpack") => (&mut state.party.backpack, &mut state.storage),
            Some("storage") => (&mut state.storage, &mut state.party.backpack),
            _ => return Err("source must be backpack or storage".into()),
        };
        crate::scenario_runtime::inventory::move_between_stocks(source, destination, request)?;
        validate_party(&state.party)?;
        validate_inventory(&state.storage)?;
        let bytes = inn.write(&state, None)?;
        return Ok(inventory_view(&state, &bytes, false));
    }
    if command == "inn_set_levelup_suspended" {
        if !state.has_party() { return Err("party is empty".into()); }
        let suspended = request["suspended"].as_bool().ok_or("suspended must be a boolean")?;
        if state.party.levelup_suspended == suspended {
            return Ok(management_view(&state, original, false));
        }
        state.party.levelup_suspended = suspended;
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }
    if command == "inn_set_party_money" {
        if !state.has_party() {
            return Err("money redistribution requires a party".into());
        }
        let total = u64::from(state.party.money) + u64::from(state.shared_money);
        let max = u64::from(MAX_PARTY_MONEY);
        let money = request["money"]
            .as_u64()
            .filter(|&money| money <= max && money <= total && total - money <= max)
            .ok_or("party money is outside the available balance range")?
            as u32;
        if money == state.party.money {
            return Ok(management_view(&state, original, false));
        }
        state.party.money = money;
        state.shared_money = (total - u64::from(money)) as u32;
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }
    if command == "inn_dispose_card" {
        let has_party = state.has_party();
        crate::scenario_runtime::inventory::disposal::dispose(
            &mut state.party, &mut state.storage, &mut state.shared_money, has_party, request)?;
        validate_party(&state.party)?;
        validate_inventory(&state.storage)?;
        let bytes = inn.write(&state, None).map_err(|error| {
            if error.ends_with("inn was changed by another session") { error } else { format!("inn card disposal write failed: {error}") }
        })?;
        return Ok(inventory_view(&state, &bytes, false));
    }
    if matches!(command, "inn_move_card" | "inn_move_cards") {
        if command == "inn_move_cards" {
            crate::scenario_runtime::inventory::move_cards(&mut state.party, request, path)?;
        } else {
            crate::scenario_runtime::inventory::move_card(&mut state.party, request, path)?;
        }
        validate_party(&state.party)?;
        let bytes = inn.write(&state, None)?;
        return Ok(inventory_view(&state, &bytes, false));
    }
    if matches!(command, "inn_park_party" | "inn_switch_party") {
        let next = if command == "inn_park_party" {
            if !state.has_party() {
                return Err("party is empty".into());
            }
            Party::new(0)
        } else {
            let index = request["party_index"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < state.waiting_parties.len())
                .ok_or("invalid waiting party index")?;
            state.waiting_parties.remove(index)
        };
        let previous = std::mem::replace(&mut state.party, next);
        if previous.members.is_some() {
            state.waiting_parties.push(previous);
        } else if previous.money != 0 || !previous.backpack.is_empty() {
            return Err("empty party still has belongings".into());
        }
        let bytes = inn.write(&state, None)?;
        return Ok(management_view(&state, &bytes, false));
    }
    let had_party = state.has_party();
    match command {
        "inn_add_member" => {
            let members = state.party.members.get_or_insert_with(Vec::new);
            if members.len() >= 6 {
                return Err("party already has six members".into());
            }
            members.push(Member {
                name: Some(request_name(request)?),
                coupons: Default::default(),
                source_profile: None,
                coupon_order: Vec::new(),
                classic_slot_coupons: Default::default(),
                auto_hold_pockets: Default::default(),
                level_card_memories: Vec::new(),
                first_slot_coupon: None,
                level: crate::event::default_member_level(),
                registration: None,
                aptitudes: None,
                binary_attachment_materials: Default::default(),
                classic_attachments: Vec::new(),
                wsn_attachments: Vec::new(),
                next_attachments: Vec::new(),
                skills: Vec::new(),
                items: Vec::new(),
            });
        }
        "inn_register_adventurer" => {
            let profile: Profile = serde_json::from_value(request["profile"].clone())
                .map_err(|error| format!("invalid adventurer profile: {error}"))?;
            let id = state
                .last_adventurer_id
                .checked_add(1)
                .ok_or("inn has exhausted its adventurer IDs")?;
            let father: Option<genealogy::ParentRef> = serde_json::from_value(request["father"].clone()).map_err(|e| format!("invalid father: {e}"))?;
            let mother: Option<genealogy::ParentRef> = serde_json::from_value(request["mother"].clone()).map_err(|e| format!("invalid mother: {e}"))?;
            let has_parents = father.is_some() || mother.is_some();
            let member = if let Some(selection)=&state.skin {
                let definition=crate::skin::load(&selection.id)?;
                if definition.selection.world != selection.world {return Err("skin type changed".into());}
                if definition.registration.sexes.is_empty() && selection.id=="Classic" {
                    if has_parents { return Err("genealogy requires installed skin registration rules".into()); }
                    make_adventurer(request_name(request)?,id,profile)?
                } else {
                    let genes = genealogy::prepare(&mut state,&definition,father,mother)?;
                    adventurer::make_variant_adventurer(request_name(request)?,id,profile,&definition,genes)?
                }
            } else {
                if has_parents { return Err("genealogy requires an explicitly selected skin".into()); }
                make_adventurer(request_name(request)?, id, profile)?
            };
            state.adventurers.push(member);
            state.last_adventurer_id = id;
        }
        "inn_adjust_level" => level::adjust(&mut state, request, path)?,
        "inn_set_description" => {
            let text = request["description"].as_str().ok_or("missing or invalid description")?;
            let member = match (request.get("adventurer_id"), request.get("member_slot")) {
                (Some(id), None) => {
                    let id = id.as_u64().filter(|id| *id > 0).ok_or("invalid adventurer_id")?;
                    state.adventurers.iter_mut().find(|m| {
                        m.registration.as_ref().is_some_and(|r| r.id == id)
                    }).ok_or("adventurer is not waiting")?
                }
                (None, Some(slot)) => {
                    let slot = slot.as_u64().and_then(|s| usize::try_from(s).ok()).ok_or("invalid member_slot")?;
                    state.party.members.as_mut().and_then(|members| members.get_mut(slot))
                        .ok_or("unknown member_slot")?
                }
                _ => return Err("specify either adventurer_id or member_slot".into()),
            };
            let source = member.source_profile.get_or_insert_with(Default::default);
            std::sync::Arc::make_mut(source).description = text.replace("\r\n", "\n").replace('\r', "\n");
        }
        "inn_grow_adventurer" => aging::grow(&mut state, request, path)?,
        "inn_enlist_adventurer" => {
            let id = request["adventurer_id"]
                .as_u64()
                .filter(|&id| id > 0)
                .ok_or("adventurer_id must be a positive integer")?;
            let members = state.party.members.get_or_insert_with(Vec::new);
            if members.len() >= 6 {
                return Err("party already has six members".into());
            }
            let index = state
                .adventurers
                .iter()
                .position(|member| {
                    member
                        .registration
                        .as_ref()
                        .is_some_and(|entry| entry.id == id)
                })
                .ok_or("adventurer is not waiting at the inn")?;
            members.push(state.adventurers.remove(index));
        }
        "inn_dismiss_adventurer" => {
            let slot = request["member_slot"]
                .as_u64()
                .and_then(|slot| usize::try_from(slot).ok())
                .ok_or("member_slot must be a nonnegative integer")?;
            let members = state.party.members.as_mut().ok_or("party is empty")?;
            if slot >= members.len() {
                return Err("member_slot is outside the party".into());
            }
            let member = members.remove(slot);
            if members.is_empty() {
                state.party.members = None;
            }
            state.return_adventurers_to_inn(std::iter::once(member))?;
        }
        "inn_dissolve_party" => {
            let members = state.party.members.take().ok_or("party is empty")?;
            state.return_adventurers_to_inn(members)?;
        }
        "inn_reorder" => {
            let members = state.party.members.as_mut().ok_or("party is empty")?;
            let order = request["order"]
                .as_array()
                .filter(|order| order.len() == members.len())
                .ok_or("order must include every current member slot exactly once")?;
            let mut used = BTreeSet::new();
            let reordered = order
                .iter()
                .map(|index| {
                    index
                        .as_u64()
                        .and_then(|index| usize::try_from(index).ok())
                        .filter(|&index| used.insert(index))
                        .and_then(|index| members.get(index))
                        .cloned()
                        .ok_or("order must include every current member slot exactly once")
                })
                .collect::<Result<Vec<_>, _>>()?;
            *members = reordered;
        }
        _ => unreachable!(),
    }
    state.update_funds_on_formation_change(had_party)?;
    let bytes = inn.write(&state, None)?;
    Ok(management_view(&state, &bytes, false))
}

fn request_name(request: &Value) -> Result<String, String> {
    request["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "name must be a nonempty string".into())
}

fn revision(bytes: &[u8]) -> String {
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn management_view(state: &InnState, bytes: &[u8], has_checkpoint: bool) -> Value {
    let mut view = json!({
        "name": state.name,
        "money": state.party.money,
        "shared_money": state.shared_money,
        "members": member_views(state.party.members.as_deref().unwrap_or_default()),
        "adventurers": member_views(&state.adventurers),
        "supports_set_description": true,
        "supports_coupon_editor": true,
        "supports_levelup_suspend": true,
        "supports_utility_records": true,
        "levelup_suspended": state.party.levelup_suspended,
        "supports_dismiss_adventurer": true,
        "supports_dissolve_party": true,
        "waiting_parties": state.waiting_parties.iter().map(|party| json!({
            "name": party.name,
            "money": party.money,
            "levelup_suspended": party.levelup_suspended,
            "members": party.members.iter().flatten().map(|m| &m.name).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "supports_inn_snapshots": true,
        "supports_inn_album": true,
        "supports_inn_snapshot_slots": true,
        "supports_snapshot_delete": true,
        "supports_inn_edit_sessions": true,
        "supports_revisioned_discard": true,
        "supports_shared_storage": true,
        "max_money": MAX_PARTY_MONEY,
        "has_checkpoint": has_checkpoint,
        "revision": revision(bytes),
    });
    if let Some(skin) = &state.skin {
        view["skin"] = crate::skin::view(skin);
        if view["skin"]["available"] == true {
            if let Ok(Some(definition)) = state.skin_definition() {
                view["skin"]["parent_candidates"] = genealogy::candidates(state,definition);
                if let Some(adventurers) = view["adventurers"].as_array_mut() {
                    for (member, entry) in state.adventurers.iter().zip(adventurers) {
                        if let Some(progress) = aging::progress(member, definition) { entry["age_progression"] = progress; }
                    }
                }
            }
            match crate::skin_variables::SkinVariables::load(skin, state.skin_variables_xml.as_deref()) {
                Ok(Some(variables)) => view["skin"]["system_variables"] = json!({"key": variables.key, "values": variables.values()}),
                Ok(None) => {},
                Err(error) => view["skin"]["system_variables_error"] = json!(error),
            }
        }
    }
    view
}

fn inventory_view(state: &InnState, bytes: &[u8], has_checkpoint: bool) -> Value {
    let mut view = crate::scenario_runtime::inventory::view(&state.party);
    view["revision"] = json!(revision(bytes));
    view["has_checkpoint"] = json!(has_checkpoint);
    view["storage"] = json!(crate::scenario_runtime::inventory::stock_view(
        &state.storage
    ));
    view["money"] = json!(state.party.money);
    view["shared_money"] = json!(state.shared_money);
    view["max_money"] = json!(MAX_PARTY_MONEY);
    view["has_party"] = json!(state.has_party());
    view["supports_shared_storage"] = json!(true);
    crate::scenario_runtime::inventory::disposal::add_view(
        &mut view, &state.party, &state.storage, state.shared_money, state.has_party(), has_checkpoint);
    view
}

pub(crate) use adventurer::details as member_details;

pub(crate) fn inspect_member_view(
    member: &Member,
    status: Option<&crate::skill::MemberStatus>,
) -> Value {
    json!({
        "details": member_details(member, status),
        "cards": crate::scenario_runtime::inventory::member_pocket(member),
    })
}

mod level;

fn member_views(members: &[Member]) -> Vec<Value> {
    members
        .iter()
        .map(|member| {
            let mut view = if let Some(entry) = &member.registration {
                json!({
                    "id": entry.id,
                    "name": member.name,
                    "level": member.level,
                    "profile": entry.profile,
                    "details": member_details(member, None),
                })
            } else {
                json!({"name": member.name, "level": member.level, "details": member_details(member, None)})
            };
            view["level_limit"] = json!(level::limit(member));
            if let Some(source) = &member.source_profile {
                if let Some(image) = source.portraits.first() {
                    view["portrait_image"] = json!(image);
                }
                view["description"] = json!(source.description);
            }
            view
        })
        .collect()
}

#[derive(Clone)]
pub struct Inn {
    path: PathBuf,
    original: Option<Vec<u8>>,
    baseline: InnState,
    checkpoint: Option<serde_json::Value>,
}

type ScenarioVariables = BTreeMap<String, BTreeMap<String, crate::wsn_variables::SavedValues>>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Save<T, C, A> {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skin: Option<crate::skin::Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skin_variables_xml: Option<String>,
    party: T,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    waiting_parties: Vec<Party>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    import_archive: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    shared_money: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    storage: Vec<BackpackCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gossips: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    completion_stamps: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    adventure_history: BTreeSet<(String, String)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    wsn_scenario_variables: ScenarioVariables,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_checkpoint: Option<C>,
    #[serde(default)]
    last_adventurer_id: u64,
    #[serde(default)]
    adventurers: A,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    album: Vec<AlbumEntry>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct InnState {
    pub party: Party,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) skin: Option<crate::skin::Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) skin_variables_xml: Option<String>,
    /// Only serialized inside adventure checkpoints. Normal inn Save is
    /// explicitly encoded and does not retain an adventure's definition pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) skin_revision: Option<String>,
    #[serde(skip)]
    skin_definition: std::cell::OnceCell<Result<crate::skin::Definition,String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    waiting_parties: Vec<Party>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    import_archive: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    shared_money: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    storage: Vec<BackpackCard>,
    pub name: Option<String>,
    pub gossips: Vec<String>,
    pub completion_stamps: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) adventure_history: BTreeSet<(String, String)>,
    // Pinned at departure; carried only by an adventure checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) adventure_identity: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) wsn_scenario_variables: ScenarioVariables,
    #[serde(default)]
    last_adventurer_id: u64,
    #[serde(default)]
    adventurers: Vec<Member>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    album: Vec<AlbumEntry>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AlbumEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_profile: Option<std::sync::Arc<crate::event::SourceProfile>>,
    name: String,
    level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<Profile>,
    coupons: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aptitudes: Option<AlbumAptitudes>,
}

// Py's Album/Property/Ability retains these three groups, not a live battle state.
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct AlbumAptitudes {
    physical: [i32; 6],
    // Py albums copy XML directly from adventurers; some mental ability values
    // are written with a decimal point. Keep their exact value without f64 rounding.
    mental: [serde_json::Number; 5],
    enhance: [i32; 3],
}

// Convert a JSON number to an i32 only if it denotes an exact integer.
// For example, 1.00000000000000001 must not become 1 through f64 conversion.
fn exact_album_integer(number: &serde_json::Number) -> Option<i32> {
    if let Some(n) = number.as_i64() {
        return n.try_into().ok();
    }
    let text = number.as_str();
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().ok()?),
        None => (text, 0),
    };
    let (digits, negative) = match mantissa.strip_prefix('-') {
        Some(m) => (m, true),
        None => (mantissa, false),
    };
    let (integer, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let meaningful = format!("{integer}{fraction}");
    let meaningful = meaningful.trim_start_matches('0');
    if meaningful.is_empty() {
        return Some(0);
    }
    let trimmed = meaningful.trim_end_matches('0');
    let places = exponent
        .checked_sub(i64::try_from(fraction.len()).ok()?)?
        .checked_add(i64::try_from(meaningful.len() - trimmed.len()).ok()?)?;
    let places = usize::try_from(places).ok()?;
    if trimmed.len().checked_add(places)? > 10 {
        return None;
    }
    format!(
        "{}{trimmed}{}",
        if negative { "-" } else { "" },
        "0".repeat(places)
    )
    .parse()
    .ok()
}

impl From<&crate::event::MemberAptitudes> for AlbumAptitudes {
    fn from(a: &crate::event::MemberAptitudes) -> Self {
        Self {
            physical: a.physical,
            mental: a.mental.map(Into::into),
            enhance: [a.innate.avoidance, a.innate.resistance, a.innate.defense],
        }
    }
}

impl InnState {
    pub(crate) fn informant_backpacks(&self) -> impl Iterator<Item=&BackpackCard> {
        self.party.backpack.iter().chain(self.storage.iter())
    }

    pub(crate) fn pin_skin_revision(&mut self) -> Result<(), String> {
        let revision = crate::material::skin_definition_revision();
        if self.skin.is_some() != revision.is_some()
            || self.skin_revision.as_ref().is_some_and(|saved| Some(saved) != revision.as_ref())
        {
            return Err("skin definition changed during the adventure".into());
        }
        self.skin_revision = revision;
        Ok(())
    }

    pub(crate) fn skin_definition(&self)->Result<Option<&crate::skin::Definition>,String>{
        let Some(selection)=&self.skin else {return Ok(None);};
        self.skin_definition.get_or_init(||{
            let d=crate::skin::load(&selection.id)?;
            if d.selection.world != selection.world {return Err("skin type changed".into());}
            Ok(d)
        }).as_ref().map(Some).map_err(Clone::clone)
    }
    pub(crate) fn skin_coupon(&self,name:&str)->Result<bool,String>{
        Ok(self.skin_definition()?.is_some_and(|d|d.matches_system_coupon(name)))
    }
    pub(crate) fn prepare_skin_slot_coupons(&mut self) -> Result<(), String> {
        let Some(definition) = self.skin_definition()? else { return Ok(()); };
        let first = definition.messages.get("number_1_coupon").filter(|s| !s.is_empty())
            .map(String::as_str).unwrap_or(crate::event::SLOT_COUPONS[0]).to_owned();
        if crate::event::SLOT_COUPONS[1..].contains(&first.as_str()) {
            return Err("skin number_1_coupon collides with another party slot".into());
        }
        let secondary = definition.messages.get("number_1_coupon_2").filter(|s| !s.is_empty()).cloned();
        for member in self.party.members.iter_mut().flatten() {
            member.first_slot_coupon = if first == crate::event::SLOT_COUPONS[0] { None } else { Some(first.clone()) };
            member.classic_slot_coupons = Default::default();
            // Only the first name and explicitly declared alternate are removed
            // in Py5. Do not erase an ordinary old ＿１ in a renamed skin.
            for name in std::iter::once(first.as_str()).chain(secondary.as_deref()) {
                member.coupons.remove(name);
                member.coupon_order.retain(|n| n != name);
            }
        }
        Ok(())
    }
    pub(crate) fn diagnostic_ledger(&self)->crate::debug_diagnostics::Ledger {self.diagnostic_ledger_with_beasts(None)}
    fn diagnostic_ledger_with_beasts(&self,live:Option<&crate::scenario_runtime::PartyBeasts>)->crate::debug_diagnostics::Ledger {
        use crate::event::{BackpackCard,EquippedItem};
        let mut l=crate::debug_diagnostics::Ledger::default();
        l.add(json!({"kind":"money","owner":"party"}),i64::from(self.party.money));
        l.add(json!({"kind":"money","owner":"shared"}),i64::from(self.shared_money));
        for g in &self.gossips {l.add(json!({"kind":"gossip","name":g}),1);}
        for g in &self.completion_stamps {l.add(json!({"kind":"stamp","name":g}),1);}
        fn card(l:&mut crate::debug_diagnostics::Ledger,owner:&Value,kind:&str,id:i64,name:&str,origin:&Path,quantity:u32,uses:Option<u32>){
            let mut key=json!({"kind":"card","owner":owner,"card_kind":kind,"id":id,"name":name,"origin":crate::debug_diagnostics::origin(origin)});
            l.add(key.clone(),i64::from(quantity));
            if let Some(count)=uses {key["kind"]=json!("card_uses");l.add(key,i64::from(count)*i64::from(quantity));}
        }
        fn stack(l:&mut crate::debug_diagnostics::Ledger,owner:&Value,c:&BackpackCard){
            match c {
                BackpackCard::ClassicItem(v)=>card(l,owner,"item",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
                BackpackCard::ClassicBeast(v)=>card(l,owner,"beast",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
                BackpackCard::NextItem(v)=>card(l,owner,"item",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
                BackpackCard::NextBeast(v)=>card(l,owner,"beast",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
                BackpackCard::NextSkill(v)=>card(l,owner,"skill",i64::from(v.id),&v.name,&v.origin,1,v.remaining_uses.map(u32::from)),
            }
        }
        for c in &self.party.backpack {stack(&mut l,&json!("backpack"),c);}
        for c in &self.storage {stack(&mut l,&json!("storage"),c);}
        for (slot,m) in self.party.members.iter().flatten().enumerate(){
            let owner=m.registration.as_ref().map_or_else(||json!({"slot":slot}),|r|json!({"member_id":r.id}));
            l.add(json!({"kind":"member","owner":owner}),1);
            for (name,points) in &m.coupons {l.add(json!({"kind":"title","owner":owner,"name":name}),i64::from(*points));}
            for c in &m.skills {card(&mut l,&owner,"skill",i64::from(c.id),&c.name,&c.origin,1,c.remaining_uses.map(u32::from));}
            for c in &m.items {match c {
                EquippedItem::Classic(v)=>card(&mut l,&owner,"item",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
                EquippedItem::Next(v)=>card(&mut l,&owner,"item",i64::from(v.id),&v.name,&v.origin,v.quantity,v.remaining_uses),
            }}
            let live=live.map(|beasts|beasts.get(&(slot as u8)).map(Vec::as_slice).unwrap_or(&[]));
            let (beasts,incomplete)=crate::scenario_runtime::inventory::diagnostic_beasts(m,live);
            l.incomplete|=incomplete;
            for beast in beasts{
                let mut key=json!({"kind":"card","owner":owner,"card_kind":"beast","id":beast.id,"name":beast.name,"origin":beast.identity});
                l.add(key.clone(),i64::from(beast.quantity));
                if let Some(uses)=beast.uses{key["kind"]=json!("card_uses");l.add(key,i64::from(uses)*i64::from(beast.quantity));}
            }
        }
        for (slot,m) in self.adventurers.iter().enumerate(){
            let owner=m.registration.as_ref().map_or_else(||json!({"waiting_slot":slot}),|r|json!({"member_id":r.id}));
            l.add(json!({"kind":"waiting_member","owner":owner}),1);
        }
        l
    }
    pub(crate) fn diagnostic_observe(&self,stage:&str,node:Option<u64>){
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::observe_rewards(self.diagnostic_ledger(),stage,node);}
    }
    pub(crate) fn diagnostic_observe_live(&self,stage:&str,node:Option<u64>,beasts:&crate::scenario_runtime::PartyBeasts){
        if crate::debug_diagnostics::active(){crate::debug_diagnostics::observe_rewards(self.diagnostic_ledger_with_beasts(Some(beasts)),stage,node);}
    }
    pub(crate) fn record_adventure_return(&mut self, summary_path: &Path) {
        let identity = self.adventure_identity.take().or_else(|| {
            // Older suspended adventures did not store the departure identity.
            crate::scenario::inspect(summary_path).ok().map(|s| (s.title, s.author))
        });
        if let Some(identity) = identity.filter(|(title, _)| !title.is_empty()) {
            self.adventure_history.insert(identity);
        }
    }
    pub(crate) fn content_unlocked(&self, title: &str, author: &str) -> bool {
        !title.is_empty() && (self.completion_stamps.contains(title) ||
            self.adventure_history.contains(&(title.to_owned(), author.to_owned())))
    }
    /// Return to the inn once, after the scenario's final event. Original
    /// slots are captured before permanent losses compact the roster.
    pub(crate) fn finish_party_return(&mut self, status: &mut Vec<crate::skill::MemberStatus>,
        beasts: &crate::scenario_runtime::PartyBeasts) -> Result<Vec<Value>, String> {
        self.diagnostic_observe_live("before_return",None,beasts);
        for member in status.iter_mut() { member.cancel_pending_vanish(); }
        self.record_permanent_losses(status);
        crate::scenario_runtime::save_party_beasts(&mut self.party, beasts);
        let slots: Vec<_> = self.party.members.iter().flatten().enumerate()
            .filter(|(slot,_)| !status.get(*slot).is_some_and(|s| s.vanished))
            .map(|(slot,_)| slot).collect();
        self.party.remove_vanished_members(status);
        self.party.remove_timed_coupons();
        crate::wsn_variables::reset_party_cards(&mut self.party)?;
        let (statuses, rows) = self.apply_return_growth(&slots)?;
        *status = statuses;
        self.diagnostic_observe("after_return",None);
        Ok(rows)
    }

    fn apply_return_growth(&mut self, slots: &[usize]) -> Result<(Vec<crate::skill::MemberStatus>, Vec<Value>), String> {
        let races = self.skin_definition()?.map(|d| d.registration.races.clone()).unwrap_or_default();
        let suspended = self.party.levelup_suspended;
        let mut statuses = Vec::new();
        let mut rows = Vec::new();
        for (final_slot, member) in self.party.members.iter_mut().flatten().enumerate() {
            let growth = member.aptitudes.as_ref().map_or_else(crate::event::GrowthCoefficients::default, |a| a.growth);
            let mut growth = growth;
            if let Some(race) = races.iter().find(|r| r.coefficient_defined && member.coupons.contains_key(&format!("＠Ｒ{}", r.name))) {
                if race.level_coefficient_defined { growth.level = race.level_coefficient; }
                if race.ep_coefficient_defined { growth.ep = race.ep_coefficient; }
            }
            growth.validate()?;
            if let Some(stats) = &mut member.aptitudes { stats.growth = growth; }
            let current = i32::from(member.level);
            let origin = member.coupons.get("＠レベル原点").copied().unwrap_or(current).clamp(1, 255).max(current);
            let limit = member.coupons.get("＠レベル上限").or_else(|| member.coupons.get("＠本来の上限")).copied().unwrap_or(10).clamp(1, 255);
            let score = member.coupons.iter().filter(|(name,_)| !name.is_empty() && !name.starts_with(['＠','：','；'])).map(|(_,v)| i64::from(*v)).sum::<i64>();
            let mut target = 1;
            for lv in 1..limit {
                if (f64::from(lv * (lv + 1)) * growth.level).trunc() <= score as f64 { target = lv + 1; }
                else { break; }
            }
            let after = target.max(origin);
            let gain = (after - origin).checked_mul(growth.ep).ok_or("EP growth overflow")?;
            let set_system = |member: &mut Member, name: &str, value: i32| {
                if !member.coupons.contains_key(name) {
                    member.coupon_order = member.ordered_coupon_names().into_iter().map(str::to_owned).collect();
                    member.coupon_order.push(name.to_owned());
                }
                member.coupons.insert(name.to_owned(), value);
            };
            if after > origin {
                let ep = member.coupons.get("＠ＥＰ").copied().unwrap_or(0);
                let next_ep = ep.checked_add(gain).ok_or("EP growth overflow")?;
                set_system(member, "＠レベル原点", after);
                set_system(member, "＠ＥＰ", next_ep);
                if !member.coupons.contains_key("＠レベル上限") { set_system(member, "＠レベル上限", limit); }
                // Do not actually apply any intermediate presentation level:
                // adjusted and stopped players keep their current pocket sizes.
                if current == origin && !suspended { member.level = after as u8; }
            }
            let recovered = crate::skill::MemberStatus::for_member(member)?;
            rows.push(json!({
                "id": slots[final_slot], "final_slot": final_slot,
                "level_before":current, "origin_before":origin, "origin_after":after,
                "level_after":member.level, "ep_gain":gain,
                "card_status":recovered.card_status(false),
                "name":member.name
            }));
            statuses.push(recovered);
        }
        Ok((statuses,rows))
    }
    pub(crate) fn skin_type(&self) -> &str {
        self.skin
            .as_ref()
            .map_or(crate::skin::DEFAULT_TYPE, |s| s.world.as_str())
    }
    pub(crate) fn skin_id(&self) -> &str {
        self.skin.as_ref().map_or("Classic", |s| s.id.as_str())
    }
    fn validate_skin(&self) -> Result<(), String> {
        if let Some(skin) = &self.skin {
            skin.validate()?;
        }
        if let Some(xml) = &self.skin_variables_xml {
            crate::skin::validate_variables_xml(xml)?;
        }
        Ok(())
    }
    pub fn new(money: u32) -> Self {
        Self {
            party: Party::new(money),
            skin: None,
            skin_variables_xml: None,
            skin_revision: None,
            skin_definition: Default::default(),
            shared_money: 0,
            storage: Vec::new(),
            waiting_parties: Vec::new(),
            import_archive: BTreeMap::new(),
            name: None,
            gossips: Vec::new(),
            completion_stamps: BTreeSet::new(),
            adventure_history: BTreeSet::new(),
            adventure_identity: None,
            wsn_scenario_variables: Default::default(),
            last_adventurer_id: 0,
            adventurers: Vec::new(),
            album: Vec::new(),
        }
    }

    pub(crate) fn record_permanent_losses(&mut self, status: &[crate::skill::MemberStatus]) {
        self.record_album_losses(|slot| {
            status
                .get(slot)
                .is_some_and(|member| member.vanished && !member.vanish_pending)
        });
    }

    pub(crate) fn party_wiped(&self, status: &[crate::skill::MemberStatus]) -> bool {
        self.party
            .members
            .as_ref()
            .is_some_and(|members| !members.is_empty() && members.len() == status.len())
            && status
                .iter()
                .all(|member| !member.matches_life_status(crate::skill::LifeStatus::Alive))
    }

    pub(crate) fn lose_party(&mut self) {
        self.record_album_losses(|_| true);
        self.party = Party::new(0);
    }

    fn record_album_losses(&mut self, lost: impl Fn(usize) -> bool) {
        let Some(members) = &self.party.members else {
            return;
        };
        self.album
            .extend(members.iter().enumerate().filter_map(|(slot, member)| {
                if !lost(slot) || member.coupons.contains_key("＿消滅予約") {
                    return None;
                }
                let mut coupons = member.coupons.clone();
                coupons.retain(|name, _| !name.starts_with(['：', '；']));
                coupons.insert("＿死亡".into(), 0);
                coupons.insert("旅の中、帰らぬ人となる…".into(), 0);
                Some(AlbumEntry {
                    source_profile: member.source_profile.clone(),
                    aptitudes: member.aptitudes.as_ref().map(AlbumAptitudes::from),
                    name: member
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("冒険者 {}", slot + 1)),
                    level: member.level,
                    profile: member
                        .registration
                        .as_ref()
                        .and_then(|entry| entry.profile.clone()),
                    coupons,
                })
            }));
    }

    pub(crate) fn has_party(&self) -> bool {
        self.party
            .members
            .as_ref()
            .is_some_and(|members| !members.is_empty())
    }

    pub(crate) fn return_adventurers_to_inn(
        &mut self,
        members: impl IntoIterator<Item = Member>,
    ) -> Result<(), String> {
        for mut member in members {
            if member.registration.is_none() {
                let id = self
                    .last_adventurer_id
                    .checked_add(1)
                    .ok_or("inn has exhausted its adventurer IDs")?;
                member.registration = Some(Registration { id, profile: None });
                self.last_adventurer_id = id;
            }
            self.adventurers.push(member);
        }
        self.adventurers
            .sort_by_key(|member| member.registration.as_ref().map(|entry| entry.id));
        Ok(())
    }

    fn update_funds_on_formation_change(&mut self, had_party: bool) -> Result<(),String> {
        match (had_party, self.has_party()) {
            (false, true) => {
                // An older inn may already have a party balance but no members.
                let allowance = self.skin_definition()?.map_or(FORMATION_ALLOWANCE,|d|d.initial_cash)
                    .min(self.shared_money)
                    .min(MAX_PARTY_MONEY - self.party.money);
                self.shared_money -= allowance;
                self.party.money += allowance;
            }
            (true, false) => {
                self.storage.append(&mut self.party.backpack);
                self.party.name = None;
                self.party.levelup_suspended = false;
                self.shared_money = self
                    .shared_money
                    .saturating_add(std::mem::take(&mut self.party.money))
                    .min(MAX_PARTY_MONEY);
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_material_budget(&self) -> Result<(), String> {
        const MAX_INN_MATERIAL_BYTES: usize = 32 * 1024 * 1024;
        let mut remaining = MAX_INN_MATERIAL_BYTES;
        let mut consume = |materials: Option<&crate::event::owned_materials::MaterialSet>| -> Result<(), String> {
            if let Some(materials) = materials {
                materials.validate()?;
                remaining = remaining.checked_sub(materials.bytes())
                    .ok_or("inn retained card materials exceed total size limit")?;
            }
            Ok(())
        };
        let parties = std::iter::once(&self.party).chain(self.waiting_parties.iter());
        for card in self.storage.iter().chain(parties.clone().flat_map(|p| &p.backpack)) {
            let (material, wsn) = match card {
                BackpackCard::ClassicItem(item) | BackpackCard::ClassicBeast(item) => (item.materials.as_ref(), item.wsn.as_ref()),
                BackpackCard::NextSkill(skill) => (skill.materials.as_ref(), skill.wsn.as_ref()),
                BackpackCard::NextItem(item) | BackpackCard::NextBeast(item) => (item.materials.as_ref(),None),
            };
            consume(material)?;
            consume(wsn.and_then(|data| data.materials.as_ref()))?;
        }
        for member in self.adventurers.iter().chain(parties.flat_map(|p| p.members.iter().flatten())) {
            if member.binary_attachment_materials.classic.len() > member.classic_attachments.len()
                || member.binary_attachment_materials.next.len() > member.next_attachments.len() {
                return Err("invalid owned attachment material index".into());
            }
            for materials in member.binary_attachment_materials.classic.iter().chain(&member.binary_attachment_materials.next) {
                consume(materials.as_ref())?;
            }
            for (material, wsn) in member.skills.iter().map(|skill| (skill.materials.as_ref(),skill.wsn.as_ref()))
                .chain(member.wsn_attachments.iter().map(|item| (item.materials.as_ref(),item.wsn.as_ref())))
                .chain(member.items.iter().map(|item| match item {
                    crate::event::EquippedItem::Classic(item) => (item.materials.as_ref(),item.wsn.as_ref()),
                    crate::event::EquippedItem::Next(item) => (item.materials.as_ref(),None),
                }))
            {
                consume(material)?;
                consume(wsn.and_then(|data| data.materials.as_ref()))?;
            }
        }
        Ok(())
    }

    pub(crate) fn validate_adventurers(&self) -> Result<(), String> {
        self.validate_material_budget()?;
        let mut used = BTreeSet::new();
        let party = self.party.members.as_deref().unwrap_or_default();
        if self
            .adventurers
            .iter()
            .any(|member| member.registration.is_none())
        {
            return Err("inn has an invalid waiting adventurer".into());
        }
        validate_members(&self.adventurers)?;
        for waiting in &self.waiting_parties {
            if waiting.members.is_none() {
                return Err("waiting party is empty".into());
            }
            validate_party(waiting)?;
        }
        let waiting = self
            .waiting_parties
            .iter()
            .flat_map(|p| p.members.iter().flatten());
        for member in self.adventurers.iter().chain(party).chain(waiting) {
            if let Some(entry) = &member.registration {
                if entry.id == 0
                    || entry.id > self.last_adventurer_id
                    || !used.insert(entry.id)
                    || (entry.profile.is_some()
                        && member
                            .name
                            .as_ref()
                            .is_none_or(|name| name.trim().is_empty()))
                {
                    return Err("inn has an invalid adventurer registration".into());
                }
                if let Some(profile) = &entry.profile {
                    profile.validate()?;
                }
            }
        }
        Ok(())
    }

    pub fn change_gossip(&mut self, name: &str, add: bool) {
        if name.is_empty() {
            return;
        }
        if add {
            if !self.gossips.iter().any(|gossip| gossip == name) {
                self.gossips.push(name.to_owned());
            }
        } else {
            self.gossips.retain(|gossip| gossip != name);
        }
    }

    pub fn change_completion_stamp(&mut self, title: &str, add: bool) {
        if title.is_empty() {
            return;
        }
        if add {
            self.completion_stamps.insert(title.to_owned());
        } else {
            self.completion_stamps.remove(title);
        }
    }
}

#[derive(Deserialize)]
struct LegacyParty {
    money: u32,
    backpack: Vec<BackpackItem>,
    #[serde(default)]
    members: Option<Vec<Member>>,
}

impl From<LegacyParty> for Party {
    fn from(party: LegacyParty) -> Self {
        Self {
            money: party.money,
            name: None,
            levelup_suspended: false,
            backpack: party
                .backpack
                .into_iter()
                .map(BackpackCard::ClassicItem)
                .collect(),
            members: party.members,
        }
    }
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Inn {
    pub(crate) fn matches_path(&self, path: &Path) -> bool {
        fs::canonicalize(path)
            .ok()
            .is_some_and(|path| fs::canonicalize(&self.path).is_ok_and(|active| active == path))
    }

    fn resolve_path(path: &Path) -> Result<PathBuf, String> {
        let name = path.file_name().ok_or("inn path must name a file")?;
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Ok(parent
            .canonicalize()
            .map_err(|error| format!("{}: {error}", parent.display()))?
            .join(name))
    }

    pub fn open(path: &Path, money: Option<u32>) -> Result<(Self, InnState), String> {
        let path = Self::resolve_path(path)?;
        let original = read_save(&path)?;
        let (state, checkpoint) = if let Some(bytes) = &original {
            if money.is_some() {
                return Err("money can only be set when creating a new inn".into());
            }
            Self::decode_save(&path, bytes)?
        } else {
            (InnState::new(money.unwrap_or(0)), None)
        };
        if crate::debug_diagnostics::needs_baseline(){crate::debug_diagnostics::observe_rewards(state.diagnostic_ledger(),"initial",None);}
        Ok((
            Self {
                path,
                original,
                baseline: state.clone(),
                checkpoint,
            },
            state,
        ))
    }

    fn decode_save(path: &Path, bytes: &[u8]) -> Result<(InnState, Option<Value>), String> {
        let save: Save<Value, Value, Vec<Member>> = serde_json::from_slice(bytes)
            .map_err(|error| format!("{}: invalid inn save: {error}", path.display()))?;
        if save.format != FORMAT || !(1..=VERSION).contains(&save.version) {
            return Err(format!(
                "{}: unsupported inn save format or version",
                path.display()
            ));
        }
        let checkpoint = save.next_checkpoint;
        let party = if save.version == 1 {
            serde_json::from_value::<LegacyParty>(save.party).map(Party::from)
        } else {
            serde_json::from_value(save.party)
        }
        .map_err(|error| format!("{}: invalid inn party: {error}", path.display()))?;
        validate_party(&party).map_err(|error| format!("{}: {error}", path.display()))?;
        validate_inventory(&save.storage)
            .map_err(|error| format!("{}: invalid inn storage: {error}", path.display()))?;
        if save.shared_money > MAX_PARTY_MONEY {
            return Err(format!("{}: inn has invalid shared money", path.display()));
        }
        if save
            .name
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(format!("{}: inn has an empty name", path.display()));
        }
        if save.gossips.iter().any(String::is_empty) {
            return Err(format!("{}: inn has an empty gossip name", path.display()));
        }
        if save.completion_stamps.contains("") {
            return Err(format!(
                "{}: inn has an empty completion stamp",
                path.display()
            ));
        }
        let state = InnState {
            party,
            skin: save.skin,
            skin_variables_xml: save.skin_variables_xml,
            skin_revision: None,
            skin_definition: Default::default(),
            shared_money: save.shared_money,
            storage: save.storage,
            waiting_parties: save.waiting_parties,
            import_archive: save.import_archive,
            name: save.name,
            gossips: save.gossips,
            completion_stamps: save.completion_stamps,
            adventure_history: save.adventure_history,
            adventure_identity: None,
            wsn_scenario_variables: save.wsn_scenario_variables,
            last_adventurer_id: save.last_adventurer_id,
            adventurers: save.adventurers,
            album: save.album,
        };
        state.validate_skin()?;
        state
            .validate_adventurers()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok((state, checkpoint))
    }

    pub(crate) fn can_accept_defeat(&self) -> bool {
        self.exists() && self.baseline.has_party()
    }

    pub(crate) fn exists(&self) -> bool {
        self.original.is_some()
    }

    pub fn save(&self, state: &InnState) -> Result<(), String> {
        self.write(state, None).map(|_| {if crate::debug_diagnostics::active(){crate::debug_diagnostics::saved_rewards(state.diagnostic_ledger());}})
    }

    pub(crate) fn checkpoint(&self) -> Option<&serde_json::Value> {
        self.checkpoint.as_ref()
    }

    pub(crate) fn discard_checkpoint(self, expected: Option<&str>) -> Result<(), String> {
        if let Some(expected) = expected {
            let original = self.original.as_ref().ok_or("inn does not exist")?;
            if revision(original) != expected {
                return Err("inn was changed by another session".into());
            }
        }
        if self.checkpoint.is_none() {
            return Err("no saved adventure".into());
        }
        self.save(&self.baseline)
    }

    pub(crate) fn debug_baseline(&self, checkpoint: Option<&Value>) -> Result<Vec<u8>, String> {
        if !self.exists() { return Err("debug checkpoint requires existing inn".into()); }
        Self::encode(&self.baseline, checkpoint)
    }

    pub(crate) fn save_checkpoint(&mut self, checkpoint: serde_json::Value) -> Result<(), String> {
        let bytes = self.write(&self.baseline, Some(&checkpoint))?;
        self.original = Some(bytes);
        self.checkpoint = Some(checkpoint);
        Ok(())
    }

    fn write(
        &self,
        state: &InnState,
        next_checkpoint: Option<&serde_json::Value>,
    ) -> Result<Vec<u8>, String> {
        let bytes = Self::encode(state, next_checkpoint)?;
        let _lock = self.lock_current()?;
        self.write_snapshot_at(&self.path, &bytes)
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        Ok(bytes)
    }

    fn encode(state: &InnState, next_checkpoint: Option<&Value>) -> Result<Vec<u8>, String> {
        state.validate_material_budget()?;
        state.validate_skin()?;
        let mut bytes = serde_json::to_vec(&Save {
            format: FORMAT.to_owned(),
            // Older engines ignore the new growth field when opening v11/12
            // saves. Require v13 for every nonstandard coefficient, even in
            // a Py inn without an explicit skin (all three roster locations).
            version: if !state.adventure_history.is_empty() {
                VERSION
            } else if state.party.levelup_suspended || state.waiting_parties.iter().any(|p| p.levelup_suspended) {
                14
            } else if state.skin.is_some() || state.skin_variables_xml.is_some()
                || state.adventurers.iter()
                    .chain(state.party.members.iter().flatten())
                    .chain(state.waiting_parties.iter().flat_map(|p| p.members.iter().flatten()))
                    .any(|m| m.aptitudes.as_ref().is_some_and(|a| !a.growth.is_default()))
            {
                SKIN_WRITE_VERSION
            } else if !state.import_archive.is_empty() {
                ARCHIVE_WRITE_VERSION
            } else if state
                .adventurers
                .iter()
                .chain(state.party.members.iter().flatten())
                .chain(
                    state
                        .waiting_parties
                        .iter()
                        .flat_map(|p| p.members.iter().flatten()),
                )
                .any(|m| {
                    m.source_profile.is_some()
                        || m.aptitudes
                            .as_ref()
                            .is_some_and(|a| a.life.is_some() || !a.innate.is_default())
                })
                || state
                    .album
                    .iter()
                    .any(|entry| entry.source_profile.is_some())
            {
                11
            } else if !state.waiting_parties.is_empty() {
                10
            } else if !state.album.is_empty() {
                9
            } else if state.storage.is_empty() {
                LEGACY_WRITE_VERSION
            } else {
                STORAGE_WRITE_VERSION
            },
            party: &state.party,
            skin: state.skin.clone(),
            skin_variables_xml: state.skin_variables_xml.clone(),
            shared_money: state.shared_money,
            storage: state.storage.clone(),
            waiting_parties: state.waiting_parties.clone(),
            import_archive: state.import_archive.clone(),
            gossips: state.gossips.clone(),
            completion_stamps: state.completion_stamps.clone(),
            adventure_history: state.adventure_history.clone(),
            wsn_scenario_variables: state.wsn_scenario_variables.clone(),
            name: state.name.clone(),
            next_checkpoint,
            last_adventurer_id: state.last_adventurer_id,
            adventurers: &state.adventurers,
            album: state.album.clone(),
        })
        .map_err(|error| error.to_string())?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    fn lock_current(&self) -> Result<File, String> {
        // Hold the lock around the comparison and replacement. Other sessions
        // may play concurrently, but cannot overwrite a newer return to the inn.
        let lock_path = self.sibling(".lock");
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| format!("{}: {error}", lock_path.display()))?;
        lock.try_lock()
            .map_err(|error| format!("{}: cannot lock inn: {error}", self.path.display()))?;
        if read_save(&self.path)? != self.original {
            return Err(format!(
                "{}: inn was changed by another session",
                self.path.display()
            ));
        }
        Ok(lock)
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = OsString::from(".");
        name.push(self.path.file_name().unwrap());
        name.push(suffix);
        self.path.with_file_name(name)
    }

    fn create_stage(&self) -> io::Result<(PathBuf, File)> {
        loop {
            let serial = STAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = self.sibling(&format!(".{}.{serial}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn write_snapshot_at(&self, destination: &Path, bytes: &[u8]) -> io::Result<()> {
        let (stage, mut file) = self.create_stage()?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&stage, destination)
        })();
        if result.is_err() {
            let _ = fs::remove_file(stage);
        }
        result
    }
}

fn read_save(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => fs::read(path)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Ok(_) => Err(format!(
            "{}: inn save must be a regular file",
            path.display()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub(crate) fn validate_party(party: &Party) -> Result<(), String> {
    if party.money > MAX_PARTY_MONEY {
        return Err("inn has invalid party money".into());
    }
    if let Some(members) = &party.members {
        if !(1..=6).contains(&members.len()) {
            return Err("inn has invalid party members".into());
        }
        validate_members(members)?;
    }
    validate_inventory(&party.backpack)
}

fn validate_inventory(cards: &[BackpackCard]) -> Result<(), String> {
    for card in cards {
        match card {
            BackpackCard::ClassicItem(item) => validate_classic_item(item)?,
            BackpackCard::NextSkill(skill) => {
                if skill.learned {
                    return Err("inn has a learned skill in the backpack".into());
                }
                validate_skill(skill)?;
            }
            BackpackCard::ClassicBeast(beast) if beast.wsn.is_some() => {
                crate::scenario_runtime::validate_wsn_beast(beast)?;
            }
            BackpackCard::ClassicBeast(beast) => {
                let mut bytes = beast.classic_wid.as_ref();
                let (id, name, _) = crate::cards::read_classic_card_header(&mut bytes, 6)?
                    .ok_or("invalid classic backpack beast")?;
                if !beast.origin.is_absolute()
                    || beast.quantity == 0
                    || beast.remaining_uses.is_some()
                    || beast.name != name
                    || beast.id != id
                {
                    return Err("inn has an invalid classic backpack beast".into());
                }
                crate::scenario_runtime::read_classic_beast(&beast.classic_wid)?;
            }
            BackpackCard::NextBeast(beast) => {
                let (name, id) = crate::scenario_runtime::read_beast(&beast.next_wid)?;
                if !beast.origin.is_absolute()
                    || beast.quantity == 0
                    || beast.remaining_uses.is_some()
                    || beast.name != name
                    || beast.id != id
                {
                    return Err("inn has an invalid NEXT backpack beast".into());
                }
            }
            BackpackCard::NextItem(item) => validate_next_item(item)?,
        }
    }
    Ok(())
}

fn validate_members(members: &[Member]) -> Result<(), String> {
    if members.iter().any(|member| {
        member
            .name
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
            || member.coupons.keys().any(String::is_empty)
            || member.level == 0
            // Historical learned cards did not count toward the pocket. Keep
            // overfull legacy owners readable, but all new additions use the
            // full count and cannot recreate an overflow of ordinary cards.
            || member.skills.iter().filter(|card| !card.learned).count() > member.pocket_capacity()
            || member.items.len() > member.pocket_capacity()
    }) {
        return Err("inn has invalid party members".into());
    }
    for member in members {
        if let Some(stats) = &member.aptitudes {
            stats.max_life(member.level)?;
        }
    }
    for beast in members.iter().flat_map(|member| &member.wsn_attachments) {
        crate::scenario_runtime::validate_wsn_beast(beast)?;
    }
    for skill in members.iter().flat_map(|member| &member.skills) {
        validate_skill(skill)?;
    }
    for item in members.iter().flat_map(|member| &member.items) {
        match item {
            crate::event::EquippedItem::Next(item) if item.quantity == 1 => {
                validate_next_item(item)?
            }
            crate::event::EquippedItem::Classic(item) if item.quantity == 1 => {
                validate_classic_item(item)?
            }
            _ => return Err("inn has an invalid equipped item quantity".into()),
        }
    }
    Ok(())
}

fn validate_classic_item(item: &BackpackItem) -> Result<(), String> {
    let identity = crate::scenario_runtime::stored_item_identity(item)?;
    if !item.origin.is_absolute()
        || item.quantity == 0
        || !identity.is_some_and(|(id, name)| id == item.id && name == item.name)
    {
        return Err("inn has an invalid classic item".into());
    }
    crate::scenario_runtime::validate_classic_item_uses(item)
}

fn validate_next_item(item: &crate::event::NextCardStack) -> Result<(), String> {
    let (name, id, _) = crate::scenario_runtime::read_item(&item.next_wid)?;
    if !item.origin.is_absolute() || item.quantity == 0 || item.name != name || item.id != id {
        return Err("inn has an invalid NEXT item".into());
    }
    crate::scenario_runtime::validate_item_uses(item)
}

fn validate_skill(skill: &BackpackSkill) -> Result<(), String> {
    let definition = crate::scenario_runtime::read_owned_skill(skill)?;
    if !skill.origin.is_absolute()
        || skill.wsn.as_ref().is_some_and(|data| {
            !skill.wid.is_empty() || data.image.len() > crate::scenario::MAX_IMAGE_BYTES
        })
        || definition.id != skill.id
        || definition.name != skill.name
        || !(skill.learned || definition.backpack_compatible)
    {
        return Err("inn has an invalid NEXT skill".into());
    }
    Ok(())
}
