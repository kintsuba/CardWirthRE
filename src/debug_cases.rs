//! Local test-case recording and isolated replay. No path supplied by a case
//! may designate a writable inn; every replay receives a fresh private copy.
use crate::debug_checkpoints as storage;
use crate::{Session, debug_diagnostics, debug_rng, debug_trace, material::ArchiveAudioCache};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
const MAX_STEPS: usize = 512;
const MAX_KEYS: usize = 8192;
const MAX_RESULTS: usize = 256;
const MAX_CASE_BYTES: usize = 16 * 1024 * 1024;
type Counts = BTreeMap<String, u64>;
#[derive(Default)]
struct Coverage {
    enabled: bool,
    committed: Counts,
    pending: Option<Counts>,
    partial: bool,
    last: Value,
    previous: Value,
    previous_partial: bool,
}
thread_local! {static COVERAGE:RefCell<Coverage>=RefCell::new(Coverage::default());}
pub(crate) fn reset_coverage() {
    COVERAGE.with_borrow_mut(|c| {
        *c = Coverage {
            enabled: true,
            ..Default::default()
        }
    });
}
fn clear_coverage() {
    COVERAGE.with_borrow_mut(|c| *c = Coverage::default());
}
pub(crate) fn coverage_begin() {
    COVERAGE.with_borrow_mut(|c| {
        if c.enabled {
            c.pending = Some(Counts::new());
            c.previous = c.last.clone();
            c.previous_partial = c.partial;
        }
    });
}
pub(crate) fn coverage_finish(ok: bool) {
    COVERAGE.with_borrow_mut(|c| {
        if let Some(p) = c.pending.take() {
            if ok {
                for (k, n) in p {
                    if c.committed.len() < MAX_KEYS || c.committed.contains_key(&k) {
                        let v = c.committed.entry(k).or_default();
                        *v = v.saturating_add(n);
                    } else {
                        c.partial = true;
                    }
                }
            } else {
                c.last = c.previous.clone();
                c.partial = c.previous_partial;
            }
        }
    });
}
pub(crate) fn coverage_hit(v: Value) {
    COVERAGE.with_borrow_mut(|c| {
        if let Some(p) = &mut c.pending {
            let k = v.to_string();
            if k.len() <= 1024 && (p.len() < MAX_KEYS || p.contains_key(&k)) {
                *p.entry(k).or_default() += 1;
            } else {
                c.partial = true;
            }
        }
    });
}
fn location_key(loc: &Value) -> Option<(Value, Value)> {
    let area = loc["area_id"].as_i64()?;
    let (kind, k) = loc["source"].as_object()?.iter().next()?;
    let (base, event) = match kind.as_str() {
        "Entry" => (json!(["area", area]), loc["event_index"].clone()),
        "Area" => (json!(["area", area]), k.clone()),
        "Menu" if k.is_array() => (json!(["menu", area, k[0]]), loc["event_index"].clone()),
        "Menu" => (json!(["menu", area, k]), json!(0)),
        "FieldMenu" => (json!(["menu", area, k[0]]), k[1].clone()),
        "Package" | "ClassicPackage" if k.is_array() => {
            (json!(["package", k[0]]), loc["event_index"].clone())
        }
        "Package" | "ClassicPackage" => (json!(["package", k]), json!(0)),
        "Battle" => (json!(["battle", k[0]]), k[1].clone()),
        "Enemy" => (json!(["enemy", k[0], k[1]]), k[2].clone()),
        _ => return None,
    };
    if event.is_null() {
        return None;
    }
    let path = loc.get("editor_path").unwrap_or(&loc["path"]);
    if !path.is_array() {
        return None;
    }
    Some((json!(["event", base, event]), path.clone()))
}
pub(crate) fn coverage_node(command: &str, loc: &Value) {
    if let Some((event, path)) = location_key(loc) {
        let key = json!(["content", event, path]);
        if path == json!([0]) {
            coverage_hit(event.clone());
            if event[1][0] == "package" {
                coverage_hit(event[1].clone());
            }
        }
        coverage_hit(key.clone());
        COVERAGE.with_borrow_mut(|c| {
            if c.pending.is_some() {
                c.last = json!({"key":key,"command":command,"location":loc});
            }
        });
    } else {
        COVERAGE.with_borrow_mut(|c| {
            if c.pending.is_some() {
                c.partial = true;
                c.last = Value::Null;
            }
        });
    }
}
fn coverage() -> (Counts, bool) {
    COVERAGE.with_borrow(|c| (c.committed.clone(), c.partial))
}
pub(crate) fn coverage_sequence(seq: u64) {
    let generation = debug_trace::position()["generation"].clone();
    COVERAGE.with_borrow_mut(|c| {
        if c.pending.is_some() && !c.last.is_null() {
            c.last["trace_seq"] = json!(seq);
            c.last["trace_generation"] = generation;
        }
    });
}
pub(crate) fn coverage_decision(kind: &str, result: &Value) {
    if kind == "random" && result.is_boolean() {
        let key = COVERAGE.with_borrow(|c| c.last["key"].clone());
        if !key.is_null() {
            coverage_hit(json!(["random", key, result]));
        }
    }
}
fn origin() -> Value {
    let mut value = COVERAGE.with_borrow(|c| c.last.clone());
    if value["trace_generation"] == debug_trace::position()["generation"] {
        if let Some(seq) = value["trace_seq"].as_u64() {
            if let Some(trace) = debug_trace::snapshot_origin(seq) {
                value["trace"] = trace;
            }
        }
    }
    value
}
fn root() -> Result<PathBuf, String> {
    let parent = storage::root()?;
    let p = parent.join("cases");
    if !p.exists() {
        match fs::create_dir(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let p = storage::safe_dir(&p)?;
    if p.parent() != Some(&parent) {
        return Err("debug case: unsafe storage".into());
    }
    Ok(p)
}
fn valid_id(v: &Value) -> Result<&str, String> {
    v.as_str()
        .filter(|s| storage::valid_id(s))
        .ok_or("debug case: invalid identifier".into())
}
fn work_key(request: &Value) -> String {
    let path = request["path"]
        .as_str()
        .map(Path::new)
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    storage::digest(
        json!([path, request["archive_member"]])
            .to_string()
            .as_bytes(),
    )
}
fn case_path(id: &str) -> Result<PathBuf, String> {
    Ok(root()?.join(format!("{id}.case")))
}
fn load(id: &str) -> Result<Case, String> {
    let b = storage::read(&case_path(id)?)?;
    if b.len() > MAX_CASE_BYTES {
        return Err("debug case: too large".into());
    }
    let c: Case = serde_json::from_slice(&b).map_err(|_| "debug case: corrupt case")?;
    if c.version != 1
        || c.id != id
        || c.rng.version != 1
        || c.steps.len() > MAX_STEPS
        || c.prepared_sha != storage::digest(&c.prepared)
    {
        return Err("debug case: incompatible case".into());
    }
    Ok(c)
}
fn save_case(c: &Case, new: bool) -> Result<(), String> {
    let p = case_path(&c.id)?;
    let data = serde_json::to_vec(c).map_err(|e| e.to_string())?;
    if data.len() > MAX_CASE_BYTES {
        return Err("debug case: capacity exceeded".into());
    }
    if new {
        let n = fs::read_dir(root()?)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "case"))
            .count();
        if n >= 64 {
            return Err("debug case: case limit".into());
        }
        let total = fs::read_dir(root()?)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "case"))
            .filter_map(|e| storage::safe_meta(&e.path()).ok().map(|m| m.len()))
            .sum::<u64>();
        if total + data.len() as u64 > 512 * 1024 * 1024 {
            return Err("debug case: storage limit".into());
        }
        storage::write_new(&p, &data)
    } else {
        storage::atomic(&p, &data)
    }
}
fn name(req: &Value) -> Result<String, String> {
    req["name"]
        .as_str()
        .filter(|v| {
            !v.trim().is_empty() && v.chars().count() <= 80 && !v.chars().any(char::is_control)
        })
        .map(str::to_owned)
        .ok_or("debug case: invalid name".into())
}
#[derive(Clone, Serialize, Deserialize)]
struct Step {
    command: String,
    input: Value,
    expected: Value,
    origin: Value,
}
#[derive(Clone, Serialize, Deserialize)]
struct Case {
    version: u32,
    id: String,
    name: String,
    #[serde(default)]
    capture_id: String,
    request: Value,
    fingerprint: String,
    engine: String,
    prepared: Vec<u8>,
    prepared_sha: String,
    rng: debug_rng::State,
    initial: Value,
    steps: Vec<Step>,
    observed: Counts,
    // Immutable observed completion, independent of editable expectations.
    #[serde(default)]
    observed_finished: Option<bool>,
    coverage_incomplete: bool,
    #[serde(default)]
    definitions: BTreeSet<String>,
    #[serde(default)]
    definition_unknown: usize,
}
impl Case {
    fn requires_rerecord(&self) -> bool {
        let has_identity = |v: &Value| v.get("speaker").is_some() && v.get("selected").is_some();
        self.observed_finished.is_none()
            || !has_identity(&self.initial)
            || self.steps.iter().any(|s| !has_identity(&s.expected))
    }
    fn summary(&self) -> Value {
        json!({"id":self.id,"name":self.name,"fingerprint":self.fingerprint,"engine":self.engine,"path":self.request["path"],"steps":self.steps.len(),"coverage_incomplete":self.coverage_incomplete,"external_dependencies":"unverified","observed_finished":self.observed_finished,"requires_rerecord":self.requires_rerecord()})
    }
}
pub(crate) struct Recording {
    case: Case,
    invalid: Option<String>,
    previous_origin: Value,
    bytes: usize,
}
impl Recording {
    pub(crate) fn new(
        mut request: Value,
        fingerprint: String,
        engine: String,
        prepared: Vec<u8>,
        rng: debug_rng::State,
    ) -> Self {
        for field in ["environment_id", "debug_generation", "inn_path", "edit_id"] {
            request.as_object_mut().unwrap().remove(field);
        }
        let prepared_sha = storage::digest(&prepared);
        Self {
            case: Case {
                version: 1,
                id: String::new(),
                name: String::new(),
                capture_id: storage::id(),
                request,
                fingerprint,
                engine,
                prepared,
                prepared_sha,
                rng,
                initial: Value::Null,
                steps: vec![],
                observed: Counts::new(),
                observed_finished: None,
                coverage_incomplete: false,
                definitions: BTreeSet::new(),
                definition_unknown: 0,
            },
            invalid: None,
            previous_origin: Value::Null,
            bytes: 0,
        }
    }
    pub(crate) fn invalidate(&mut self, reason: &str) {
        if self.invalid.is_none() {
            self.invalid = Some(reason.to_owned());
        }
    }
    pub(crate) fn start(&mut self, view: &Value, session: &Option<Session>) {
        self.case.initial = snapshot(view, session);
        self.previous_origin = origin();
        self.check(view);
    }
    fn check(&mut self, view: &Value) {
        if matches!(
            view["phase"].as_str(),
            Some("capture" | "effect_booster_frame" | "debug_paused" | "debug_yield")
        ) {
            self.invalidate("unsupported_interaction");
        }
    }
    pub(crate) fn record(
        &mut self,
        req: &Value,
        before: &Value,
        after: &Value,
        session: &Option<Session>,
    ) {
        if self.invalid.is_some() {
            return;
        }
        if self.case.steps.len() >= MAX_STEPS {
            self.invalidate("step_limit");
            return;
        }
        let Some(mut input) = input(req, before) else {
            self.invalidate("unsupported_or_ambiguous_input");
            return;
        };
        if matches!(req["command"].as_str(), Some("click" | "choose")) {
            input["context"] = self.previous_origin["key"].clone();
        }
        let expected = snapshot(
            if after.get("phase").is_some() || after["finished"] == true {
                after
            } else {
                before
            },
            session,
        );
        let size =
            expected.to_string().len() + input.to_string().len() + origin().to_string().len();
        self.bytes = self.bytes.saturating_add(size);
        if size > 256 * 1024 || self.bytes > 8 * 1024 * 1024 {
            self.invalidate("snapshot_limit");
            return;
        }
        self.case.observed_finished = Some(expected["finished"] == true);
        self.case.steps.push(Step {
            command: req["command"].as_str().unwrap_or("").to_owned(),
            input,
            expected,
            origin: origin(),
        });
        self.previous_origin = origin();
        self.check(after);
    }
    pub(crate) fn status(&self) -> Value {
        json!({"available":self.invalid.is_none(),"steps":self.case.steps.len(),"reason":self.invalid,"initial":self.case.initial["phase"],"finished":self.case.observed_finished})
    }
    pub(crate) fn save(&self, req: &Value, valid: bool) -> Result<Value, String> {
        if self.invalid.is_some() || !valid || self.case.steps.is_empty() {
            return Err("debug case: recording is incomplete or invalid".into());
        }
        let mut c = self.case.clone();
        c.id = storage::id();
        c.name = name(req)?;
        (c.observed, c.coverage_incomplete) = coverage();
        (c.definitions, c.definition_unknown) = enumerate(&c);
        if storage::fingerprint(&c.request).ok().as_ref() != Some(&c.fingerprint) {
            return Err("debug case: source changed during inventory".into());
        }
        save_case(&c, true)?;
        Ok(c.summary())
    }
}
pub(crate) fn gameplay(cmd: &str) -> bool {
    !matches!(
        cmd,
        "scenario_material"
            | "effect_booster_image"
            | "numeric_snapshot"
            | "adventure_inventory"
            | "inspect_member"
            | "debug_trace_set"
            | "debug_trace_read"
            | "debug_trace_location"
            | "skin_background"
    )
}
fn input(req: &Value, before: &Value) -> Option<Value> {
    let cmd = req["command"].as_str()?;
    let base = json!({"phase":before["phase"]});
    match cmd {
        "choose" | "click" => {
            let field = if cmd == "choose" { "choices" } else { "cards" };
            let rows = before[field].as_array()?;
            let row = rows.iter().find(|v| v["id"] == req["id"])?;
            let label_key = "label";
            let label = row[label_key].as_str()?;
            if cmd == "choose" && rows.iter().filter(|r| r[label_key] == label).count() != 1 {
                return None;
            }
            let index = rows.iter().position(|v| v["id"] == req["id"])?;
            Some(
                json!({"phase":before["phase"],"field":field,"label":label,"index":index,"definition_id":if cmd=="click"{row["id"].clone()}else{Value::Null},"context":origin()["key"]}),
            )
        }
        "ack_wait" => Some(base),
        "cycle" | "start_battle_round" | "escape_battle" | "open_camp" | "close_camp"
        | "accept_defeat" | "finish_skill_moves" => Some(base),
        "set_battle_action" => {
            let member = req["member_slot"].as_u64()? as usize;
            let index = req["hand_index"].as_u64()? as usize;
            let card = before["battle_hands"].get(member)?.get(index)?;
            let mut args = json!({"member_slot":member,"hand_index":index});
            for k in [
                "enemy_id",
                "target_member_slot",
                "target_companion_id",
                "target_enemy_id",
            ] {
                if let Some(v) = req.get(k) {
                    args[k] = v.clone();
                }
            }
            Some(
                json!({"phase":before["phase"],"round":before["battle_round"],"card":card_identity(card),"args":args}),
            )
        }
        _ => None,
    }
}
fn card_identity(c: &Value) -> Value {
    json!({"id":c["id"],"name":c["name"],"kind":c["kind"],"action":c["action"],"card_type":c["card_type"]})
}
fn resolve(step: &Step, view: &Value) -> Result<Value, String> {
    if step.input["phase"] != view["phase"] {
        return Err("input_phase_changed".into());
    }
    let mut req = json!({"command":step.command,"version":crate::protocol::VERSION});
    match step.command.as_str() {
        "choose" | "click" => {
            let field = step.input["field"].as_str().ok_or("invalid selector")?;
            if !step.input["context"].is_null() && step.input["context"] != origin()["key"] {
                return Err("input_source_changed".into());
            }
            let rows = view[field].as_array().ok_or("missing input")?;
            let key = "label";
            let candidate = if step.command == "click" {
                rows.iter().find(|r| {
                    r["id"] == step.input["definition_id"] && r[key] == step.input["label"]
                })
            } else {
                let matching = rows
                    .iter()
                    .filter(|r| r[key] == step.input["label"])
                    .collect::<Vec<_>>();
                if matching.len() != 1 {
                    return Err("missing_or_ambiguous_choice".into());
                }
                let index = step.input["index"]
                    .as_u64()
                    .ok_or("invalid choice position")? as usize;
                if rows.get(index) != matching.first().copied() {
                    return Err("choice_position_changed".into());
                }
                Some(matching[0])
            }
            .ok_or("missing_menu_card")?;
            req["id"] = candidate["id"].clone();
        }
        "ack_wait" => {
            req["wait_id"] = view["wait_id"].clone();
            if req["wait_id"].is_null() {
                return Err("missing_wait".into());
            }
        }
        "set_battle_action" => {
            let args = step.input["args"].as_object().ok_or("invalid action")?;
            let m = args["member_slot"].as_u64().ok_or("missing member")? as usize;
            let i = args["hand_index"].as_u64().ok_or("missing card")? as usize;
            let card = view["battle_hands"]
                .get(m)
                .and_then(|row| row.get(i))
                .ok_or("missing card")?;
            if step.input["round"] != view["battle_round"]
                || card_identity(card) != step.input["card"]
            {
                return Err("hand_changed".into());
            }
            for (k, v) in args {
                if !matches!(
                    k.as_str(),
                    "member_slot"
                        | "hand_index"
                        | "enemy_id"
                        | "target_member_slot"
                        | "target_companion_id"
                        | "target_enemy_id"
                ) {
                    return Err("invalid action argument".into());
                }
                req[k] = v.clone();
            }
        }
        "cycle" | "start_battle_round" | "escape_battle" | "open_camp" | "close_camp"
        | "accept_defeat" | "finish_skill_moves" => {}
        _ => return Err("unsupported input".into()),
    }
    Ok(req)
}

fn variables(session: &Option<Session>) -> Value {
    let cp = match session.as_ref() {
        Some(Session::Area(s)) if !s.terminal => crate::wsn_checkpoint::data(s).ok(),
        Some(Session::Next { session, .. }) => session
            .debug_inn_bytes()
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| v["next_checkpoint"].clone()),
        _ => None,
    };
    let Some(cp) = cp else {
        return Value::Null;
    };
    let container = if cp.get("format").is_some() {
        &cp
    } else {
        &cp["variables"]
    };
    let mut variables = json!({});
    for k in ["flags", "steps", "variants"] {
        if let Some(v) = container.get(k) {
            variables[k] = v.clone();
        }
    }
    variables
}
// Do not read presentation-only member rows: they omit or conceal numeric status.
pub(crate) fn party_snapshot(
    party: &crate::event::Party,
    status: &[crate::skill::MemberStatus],
) -> Value {
    let members = party.members.as_deref().unwrap_or_default();
    json!((0..members.len().max(status.len())).map(|slot| {
        let m=members.get(slot);
        json!({"slot":slot,"name":m.and_then(|m|m.name.as_deref()),"level":m.map(|m|m.level),"status":status.get(slot)})
    }).collect::<Vec<_>>())
}
fn live_members(session: &Option<Session>) -> Value {
    match session.as_ref() {
        Some(Session::Area(s)) => s.battle.as_ref().map_or_else(
            || party_snapshot(&s.inn_state.party, &s.status),
            |b| b.debug_case_members(),
        ),
        Some(Session::Next { session, .. }) => session.debug_case_members(),
        None => Value::Null,
    }
}
// A visible speaker and the event interpreter's selected character are
// independent: ??Random, dialogue and selected coupons need not agree.
fn speaker(view: &Value, session: &Option<Session>) -> Value {
    use crate::event::talk_portraits::Source;
    use crate::scenario_runtime::Selected;
    if view["phase"] != "message" {
        return Value::Null;
    }
    let card = || json!({"kind":"card","name":view["speaker_card_name"]});
    if let Some(Session::Area(s)) = session.as_ref().filter(|s| matches!(s, Session::Area(a) if a.battle.is_none())) {
        // Layered WSN portraits may not expose a companion ID in the view.
        match s.conversation.message_first_talker() {
            Some(Source::Character(actor)) => return crate::debug_trace::target_id(Some(actor)),
            Some(Source::Card) => return card(),
            _ => (),
        }
    }
    if view.get("speaker_card_name").is_some() {
        return card();
    }
    let actor = view["speaker_slot"].as_u64().and_then(|n| u8::try_from(n).ok()).map(Selected::Party)
        .or_else(|| view["speaker_enemy_id"].as_u64().and_then(|n| usize::try_from(n).ok()).map(Selected::Enemy))
        .or_else(|| view["speaker_companion_id"].as_u64().and_then(|n| u32::try_from(n).ok()).map(Selected::Companion));
    crate::debug_trace::target_id(actor)
}

fn selected(session: &Option<Session>) -> Value {
    match session.as_ref() {
        Some(Session::Area(s)) => s.battle.as_ref().map_or_else(
            || crate::debug_trace::target_id(s.conversation.selection()),
            |b| b.debug_case_selected(),
        ),
        Some(Session::Next { session, .. }) => session.debug_case_selected(),
        None => Value::Null,
    }
}

fn snapshot(view: &Value, session: &Option<Session>) -> Value {
    let choices = view["choices"]
        .as_array()
        .map(|a| a.iter().map(|r| r["label"].clone()).collect::<Vec<_>>());
    let cards = view["cards"].as_array().map(|a| {
        a.iter()
            .map(|r| json!([r["id"], r["label"]]))
            .collect::<Vec<_>>()
    });
    let hands = view["battle_hands"].as_array().map(|a| {
        a.iter()
            .map(|h| {
                h.as_array()
                    .map(|h| h.iter().map(card_identity).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>()
    });
    json!({"phase":view["phase"],"finished":view["finished"]==true,"message":view["message"],"speaker":speaker(view,session),"selected":selected(session),"choices":choices,"cards":cards,
        "area":match session.as_ref(){Some(Session::Area(s))=>Some(i64::from(s.scene.area_id)),Some(Session::Next{session,..})=>Some(i64::from(session.debug_area_id())),None=>None},
        "round":view["battle_round"],"orders":view["battle_orders"],"hands":hands,"money":view["money"],"members":live_members(session),"battle_result":view["battle_result"],"variables":variables(session),"rewards":debug_diagnostics::case_values(),
        "rng":debug_rng::get(),"resume_check":view["case_resume_check"]})
}
fn differences(expected: &Value, actual: &Value) -> Vec<Value> {
    expected
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| actual.get(*k) != Some(*v))
        .map(|(k, v)| json!({"field":k,"expected":v,"actual":actual[k]}))
        .collect()
}
fn run_handle(
    req: Value,
    session: &mut Option<Session>,
    audio: &mut ArchiveAudioCache,
    fresh: bool,
) -> Result<Value, String> {
    let command = req["command"].as_str().unwrap_or("").to_owned();
    if fresh {
        let path = req["path"].as_str();
        debug_trace::prepare_start(true, path, req.get("archive_member").is_some());
    }
    debug_trace::begin(&command, &req);
    debug_diagnostics::begin(fresh, None);
    let r = crate::handle(req, session, audio);
    if let Ok(v) = &r {
        match session.as_ref() {
            Some(Session::Area(s)) => {
                if let Some(b) = &s.battle {
                    b.diagnostic_observe();
                } else if v["finished"] == true || s.terminal {
                    s.inn_state.diagnostic_observe("operation", None);
                } else {
                    s.inn_state
                        .diagnostic_observe_live("operation", None, &s.scene.party_beasts);
                }
            }
            Some(Session::Next { session, .. }) => session.diagnostic_observe(),
            None => {}
        }
        debug_diagnostics::outcome(v);
    }
    debug_diagnostics::finish(r.is_ok());
    if command == "resume" {
        coverage_finish(false);
    }
    debug_trace::finish(r.is_ok());
    if fresh {
        debug_trace::finish_start(r.is_ok());
    }
    r
}
pub(crate) fn cycle(
    start: &Value,
    work: &Path,
    before: &Value,
    session: &mut Option<Session>,
    audio: &mut ArchiveAudioCache,
) -> Result<Value, String> {
    let pre = snapshot(before, session);
    crate::handle(
        json!({"version":crate::protocol::VERSION,"command":"suspend"}),
        session,
        audio,
    )?;
    if session.is_some() {
        return Err("debug case: suspend did not close session".into());
    }
    cycle_resume(start, work, &pre, session, audio)
}
fn cycle_resume(
    start: &Value,
    work: &Path,
    pre: &Value,
    session: &mut Option<Session>,
    audio: &mut ArchiveAudioCache,
) -> Result<Value, String> {
    let mut resume = start.clone();
    for k in [
        "path",
        "scenario_version",
        "archive_member",
        "archive_revision",
        "edit_id",
        "environment_id",
        "debug_generation",
    ] {
        resume.as_object_mut().unwrap().remove(k);
    }
    resume["command"] = json!("resume");
    resume["inn_path"] = json!(work);
    let mut r = run_handle(resume, session, audio, false)?;
    let post = snapshot(&r, session);
    r["case_resume_check"] = resume_check(pre, &post);
    Ok(r)
}

fn resume_check(pre: &Value, post: &Value) -> Value {
    let fields = [
        "phase",
        "area",
        "message",
        "speaker",
        "selected",
        "choices",
        "cards",
        "round",
        "hands",
        "orders",
        "money",
        "members",
        "variables",
        "rng",
    ];
    let mut changed = fields
        .into_iter()
        .filter(|k| pre[*k] != post[*k])
        .map(|k| json!({"field":k,"before":pre[k],"after":post[k]}))
        .collect::<Vec<_>>();
    // Saving updates diagnostic history. Compare only the live reward ledger.
    let before = &pre["rewards"]["ledger"];
    let after = &post["rewards"]["ledger"];
    if before != after {
        changed.push(json!({"field":"rewards.ledger","before":before,"after":after}));
    }
    json!({"equal":changed.is_empty(),"differences":changed})
}

#[test]
fn resume_checks_inventory_area_and_orders_independently() {
    let pre = json!({"area":1,"orders":[1],"rewards":{"ledger":{"values":{"item":1}}}});
    let mut post = pre.clone();
    post["rewards"]["saved"] = pre["rewards"]["ledger"].clone();
    assert_eq!(resume_check(&pre, &post)["equal"], true);
    for (path, field, value) in [
        ("/rewards/ledger/values/item", "rewards.ledger", json!(0)),
        ("/area", "area", json!(2)),
        ("/orders", "orders", json!([2])),
    ] {
        let mut changed = post.clone();
        *changed.pointer_mut(path).unwrap() = value;
        let check = resume_check(&pre, &changed);
        assert_eq!(check["equal"], false);
        assert_eq!(check["differences"][0]["field"], field);
    }
}
#[derive(Serialize, Deserialize)]
struct RunResult {
    version: u32,
    run_id: String,
    #[serde(default)]
    created: u128,
    case_id: String,
    fingerprint: String,
    #[serde(default)]
    work_key: String,
    engine: String,
    trial_kind: String,
    seed: debug_rng::State,
    #[serde(default)]
    condition_case: Option<String>,
    status: String,
    step: usize,
    first_difference: Value,
    coverage: Counts,
    coverage_incomplete: bool,
    #[serde(default)]
    outcome: Value,
    #[serde(default)]
    definitions: BTreeSet<String>,
    #[serde(default)]
    definition_unknown: usize,
}
#[derive(Serialize, Deserialize)]
struct Pending {
    version: u32,
    case_sha: String,
    result: RunResult,
    index: usize,
    pre: Value,
    view: Value,
    diagnostics: Value,
    rng: debug_rng::State,
    coverage: Counts,
    coverage_incomplete: bool,
    origin: Value,
    work_sha: String,
    elapsed_secs: u64,
}
fn pending_path(id: &str) -> Result<PathBuf, String> {
    Ok(root()?.join(format!("{id}.pending")))
}
fn run_lock(id: &str) -> Result<fs::File, String> {
    let path = root()?.join(format!("{id}.runlock"));
    if path.exists() {
        storage::safe_meta(&path)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| "debug case: run is already open")?;
    Ok(file)
}
pub(crate) struct Runner {
    case: Case,
    work: PathBuf,
    session: Option<Session>,
    audio: ArchiveAudioCache,
    view: Value,
    index: usize,
    started: Instant,
    result: RunResult,
    strict: bool,
    complete: bool,
    detached: bool,
    lock: Option<fs::File>,
}
impl Drop for Runner {
    fn drop(&mut self) {
        self.session = None;
        if !self.detached {
            let _ = fs::remove_file(&self.work);
            if let Some(n) = self.work.file_name().and_then(|x| x.to_str()) {
                let _ = fs::remove_file(self.work.with_file_name(format!(".{n}.lock")));
            }
            if let Ok(p) = pending_path(&self.result.run_id) {
                let _ = fs::remove_file(p);
            }
        }
        self.lock.take();
        if !self.detached {
            if let Ok(root) = root() {
                let _ = fs::remove_file(root.join(format!("{}.runlock", self.result.run_id)));
            }
        }
        debug_rng::set(None);
        debug_trace::clear();
        debug_diagnostics::clear();
        clear_coverage();
    }
}
impl Runner {
    fn start(case: Case, req: &Value) -> Result<Self, String> {
        if result_count()? >= MAX_RESULTS {
            return Err("debug case: result limit; delete retained results first".into());
        }
        let fp = storage::fingerprint(&case.request)?;
        let engine = storage::engine_revision()?;
        let mode = req["mode"].as_str().unwrap_or("replay");
        if !matches!(
            mode,
            "replay" | "compare" | "statistics" | "condition" | "sample_replay"
        ) {
            return Err("debug case: invalid run mode".into());
        }
        if matches!(mode, "replay" | "compare") && case.requires_rerecord() {
            return Err("debug case: legacy observations incomplete; record a new case".into());
        }
        if mode == "replay" && (fp != case.fingerprint || engine != case.engine) {
            return Err("debug case: version changed; select compare".into());
        }
        let sample = if mode == "sample_replay" {
            let id = valid_id(&req["sample_run_id"])?;
            let row = results()?
                .into_iter()
                .find(|r| {
                    r.run_id == id
                        && r.case_id == case.id
                        && r.fingerprint == fp
                        && r.engine == engine
                        && matches!(r.trial_kind.as_str(), "statistics" | "condition")
                })
                .ok_or("debug case: sample version changed")?;
            Some(row)
        } else {
            None
        };
        let condition = if mode == "condition" {
            Some(valid_id(&req["condition_case_id"])?.to_owned())
        } else {
            sample.as_ref().and_then(|s| s.condition_case.clone())
        };
        let alternate = condition.as_ref().map(|id| load(id)).transpose()?;
        let seed = sample.as_ref().map(|s| s.seed).unwrap_or_else(|| {
            if mode == "statistics" {
                debug_rng::initial()
            } else {
                case.rng
            }
        });
        let run_id = storage::id();
        let lock = run_lock(&run_id)?;
        let work = root()?.join(format!("work-{run_id}.json"));
        storage::write_new(
            &work,
            alternate.as_ref().map_or(&case.prepared, |c| &c.prepared),
        )?;
        let (definitions, definition_unknown) = enumerate(&case);
        let result = RunResult {
            version: 1,
            run_id,
            created: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            case_id: case.id.clone(),
            fingerprint: fp,
            work_key: work_key(&case.request),
            engine,
            trial_kind: mode.to_owned(),
            seed,
            condition_case: condition,
            status: "running".into(),
            step: 0,
            first_difference: Value::Null,
            coverage: Counts::new(),
            coverage_incomplete: false,
            outcome: Value::Null,
            definitions,
            definition_unknown,
        };
        let mut run = Self {
            case,
            work,
            session: None,
            audio: Default::default(),
            view: Value::Null,
            index: 0,
            started: Instant::now(),
            result,
            strict: matches!(mode, "replay" | "compare"),
            complete: false,
            detached: false,
            lock: Some(lock),
        };
        reset_coverage();
        debug_rng::set(Some(seed));
        let mut request = run.case.request.clone();
        request["inn_path"] = json!(run.work);
        request["command"] = json!("start");
        request["version"] = json!(crate::protocol::VERSION);
        if mode == "compare" {
            request.as_object_mut().unwrap().remove("scenario_version");
            if request.get("archive_member").is_some() {
                let path = Path::new(request["path"].as_str().ok_or("missing archive path")?);
                request["archive_revision"] = json!(crate::scenario_archive::revision(path)?);
            }
        }
        crate::REBOOT_AUTO_SELECTION.set(request["experimental_auto_selection"] == "reboot");
        let response = run_handle(request, &mut run.session, &mut run.audio, true);
        match response {
            Ok(v) => {
                run.view = v;
                run.compare(&run.case.initial.clone(), 0);
            }
            Err(e) => {
                run.finish("error", json!({"step":0,"error":e}))?;
            }
        }
        if storage::fingerprint(&run.case.request).ok().as_ref() != Some(&run.result.fingerprint) {
            run.finish("source_changed", Value::Null)?;
        }
        if run.result.status != "running" {
            run.persist()?;
        }
        Ok(run)
    }
    fn compare(&mut self, expected: &Value, step: usize) {
        let actual = snapshot(&self.view, &self.session);
        if !self.strict {
            if actual["rewards"]["incomplete"] == true || actual["resume_check"]["equal"] == false {
                self.result.status = "indeterminate".into();
                self.result.first_difference = json!({"step":step,"reason":"incomplete_ledger_or_resume","actual":actual,"origin":origin()});
            }
            return;
        }
        let diff = differences(expected, &actual);
        if !diff.is_empty() {
            self.result.status = "different".into();
            self.result.first_difference = json!({"step":step,"previous_match":step.checked_sub(1),"fields":diff,"origin":origin()});
        } else if actual["rewards"]["incomplete"] == true
            || actual["resume_check"]["equal"] == false
        {
            self.result.status = "indeterminate".into();
            self.result.first_difference = json!({"step":step,"reason":"incomplete_ledger_or_resume","actual":actual,"origin":origin()});
        }
    }
    fn finish(&mut self, status: &str, detail: Value) -> Result<(), String> {
        self.result.status = status.into();
        self.result.first_difference = detail;
        self.persist()
    }
    fn persist(&mut self) -> Result<(), String> {
        if self.complete {
            return Ok(());
        }
        (self.result.coverage, self.result.coverage_incomplete) = coverage();
        self.result.outcome = json!({"phase":self.view["phase"],"finished":self.view["finished"]==true,"battle_result":self.view["battle_result"],"battle_outcomes":debug_diagnostics::case_values()["battle_outcomes"],"random_checks":self.result.coverage.iter().filter(|(k,_)|k.starts_with("[\"random\",")).map(|(k,n)|json!({"key":serde_json::from_str::<Value>(k).unwrap_or(Value::Null),"count":n})).collect::<Vec<_>>(),"rounds":self.result.coverage.iter().filter(|(k,_)|k.starts_with("[\"round\",")).map(|(_,n)|*n).sum::<u64>(),"rewards":debug_diagnostics::case_values()});
        let p = root()?.join(format!("{}.result", self.result.run_id));
        let _lock = run_lock("result-store")?;
        // A case removed from another management connection cannot produce orphan results.
        load(&self.result.case_id)?;
        if result_count()? >= MAX_RESULTS {
            return Err("debug case: result limit".into());
        }
        let bytes = serde_json::to_vec(&self.result).map_err(|e| e.to_string())?;
        storage::write_new(&p, &bytes)?;
        self.complete = true;
        self.session = None;
        Ok(())
    }
    fn detach_cycle(&mut self) -> Result<(), String> {
        let pre = snapshot(&self.view, &self.session);
        let rng = debug_rng::get().ok_or("debug case: missing RNG")?;
        crate::handle(
            json!({"version":crate::protocol::VERSION,"command":"suspend"}),
            &mut self.session,
            &mut self.audio,
        )?;
        if storage::fingerprint(&self.case.request).ok().as_ref() != Some(&self.result.fingerprint)
        {
            return self.finish("source_changed", Value::Null);
        }
        if self.session.is_some() {
            return self.finish("error", json!({"reason":"suspend_not_closed"}));
        }
        let (counts, partial) = coverage();
        self.result.status = "reconnect".into();
        let pending = Pending {
            version: 1,
            case_sha: storage::digest(&serde_json::to_vec(&self.case).map_err(|e| e.to_string())?),
            result: serde_json::from_value(json!(self.result)).map_err(|e| e.to_string())?,
            index: self.index,
            pre,
            view: self.view.clone(),
            diagnostics: debug_diagnostics::checkpoint(),
            rng,
            coverage: counts,
            coverage_incomplete: partial,
            origin: origin(),
            work_sha: storage::digest(&storage::read(&self.work)?),
            elapsed_secs: self.started.elapsed().as_secs(),
        };
        let bytes = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_CASE_BYTES {
            return self.finish("error", json!({"reason":"resume_data_limit"}));
        }
        storage::write_new(&pending_path(&self.result.run_id)?, &bytes)?;
        self.detached = true;
        Ok(())
    }
    fn reconnect(id: &str) -> Result<Self, String> {
        let lock = run_lock(id)?;
        let path = pending_path(id)?;
        let bytes = storage::read(&path)?;
        if bytes.len() > MAX_CASE_BYTES {
            return Err("debug case: resume data too large".into());
        }
        let p: Pending =
            serde_json::from_slice(&bytes).map_err(|_| "debug case: corrupt resume data")?;
        if p.version != 1
            || p.result.run_id != id
            || p.result.status != "reconnect"
            || p.rng.version != 1
            || p.result.engine != storage::engine_revision()?
            || p.elapsed_secs > 180
        {
            return Err("debug case: incompatible resume data".into());
        }
        let case = load(&p.result.case_id)?;
        if storage::digest(&serde_json::to_vec(&case).map_err(|e| e.to_string())?) != p.case_sha {
            return Err("debug case: case changed during replay".into());
        }
        if p.index >= case.steps.len() || case.steps[p.index].command != "cycle" {
            return Err("debug case: invalid resume operation".into());
        }
        let work = root()?.join(format!("work-{id}.json"));
        if storage::digest(&storage::read(&work)?) != p.work_sha {
            return Err("debug case: altered working inn".into());
        }
        let strict = matches!(p.result.trial_kind.as_str(), "replay" | "compare");
        let mut run = Self {
            case,
            work,
            session: None,
            audio: Default::default(),
            view: p.view,
            index: p.index,
            started: Instant::now() - Duration::from_secs(p.elapsed_secs),
            result: p.result,
            strict,
            complete: false,
            detached: false,
            lock: Some(lock),
        };
        run.result.status = "running".into();
        reset_coverage();
        COVERAGE.with_borrow_mut(|c| {
            c.committed = p.coverage;
            c.partial = p.coverage_incomplete;
            c.last = p.origin;
        });
        debug_rng::set(Some(p.rng));
        debug_diagnostics::begin(true, Some(&p.diagnostics));
        debug_diagnostics::finish(true);
        debug_trace::prepare_start(
            true,
            run.case.request["path"].as_str(),
            run.case.request.get("archive_member").is_some(),
        );
        debug_trace::finish_start(true);
        if storage::fingerprint(&run.case.request).ok().as_ref() != Some(&run.result.fingerprint) {
            run.finish("source_changed", Value::Null)?;
            return Ok(run);
        }
        crate::REBOOT_AUTO_SELECTION
            .set(run.case.request["experimental_auto_selection"] == "reboot");
        let result = cycle_resume(
            &run.case.request,
            &run.work,
            &p.pre,
            &mut run.session,
            &mut run.audio,
        );
        fs::remove_file(path).map_err(|e| e.to_string())?;
        if storage::fingerprint(&run.case.request).ok().as_ref() != Some(&run.result.fingerprint) {
            run.finish("source_changed", Value::Null)?;
            return Ok(run);
        }
        match result {
            Ok(v) => {
                run.view = v;
                run.compare(&run.case.steps[run.index].expected.clone(), run.index + 1);
            }
            Err(e) => {
                run.finish("error", json!({"step":run.index+1,"reason":e}))?;
                return Ok(run);
            }
        }
        run.index += 1;
        run.result.step = run.index;
        if storage::fingerprint(&run.case.request).ok().as_ref() != Some(&run.result.fingerprint) {
            run.finish("source_changed", Value::Null)?;
        } else if run.result.status != "running" {
            run.persist()?;
        } else if run.index == run.case.steps.len() {
            run.finish(
                if run.strict {
                    if run.view["finished"] == true {
                        "passed"
                    } else {
                        "passed_prefix"
                    }
                } else {
                    "sample_completed"
                },
                Value::Null,
            )?;
        }
        Ok(run)
    }
    fn step(&mut self) -> Result<(), String> {
        if self.result.status != "running" {
            return Ok(());
        }
        if self.started.elapsed() > Duration::from_secs(180) {
            return self.finish("timeout", Value::Null);
        }
        if storage::fingerprint(&self.case.request).ok().as_ref() != Some(&self.result.fingerprint)
        {
            return self.finish("source_changed", Value::Null);
        }
        if self.index >= self.case.steps.len() {
            return self.finish(
                if self.strict {
                    if self.view["finished"] == true {
                        "passed"
                    } else {
                        "passed_prefix"
                    }
                } else {
                    "sample_completed"
                },
                Value::Null,
            );
        }
        let step = self.case.steps[self.index].clone();
        self.result.step = self.index + 1;
        let request=match resolve(&step,&self.view){Ok(r)=>r,Err(e)=>return self.finish("input_mismatch",json!({"step":self.result.step,"previous_match":self.index,"reason":e,"expected":step.input,"origin":origin()}))};
        crate::REBOOT_AUTO_SELECTION
            .set(self.case.request["experimental_auto_selection"] == "reboot");
        if step.command == "cycle" {
            return self.detach_cycle();
        }
        let response = run_handle(request, &mut self.session, &mut self.audio, false);
        match response {
            Ok(v) => {
                if v.get("phase").is_some() || v["finished"] == true {
                    self.view = v;
                }
                self.compare(&step.expected, self.index + 1);
            }
            Err(e) => {
                return self.finish(
                    "error",
                    json!({"step":self.result.step,"reason":e,"origin":origin()}),
                );
            }
        };
        self.index += 1;
        if storage::fingerprint(&self.case.request).ok().as_ref() != Some(&self.result.fingerprint)
        {
            return self.finish("source_changed", Value::Null);
        }
        if self.result.status != "running" {
            return self.persist();
        }
        if self.index == self.case.steps.len() {
            self.finish(
                if self.strict {
                    if self.view["finished"] == true {
                        "passed"
                    } else {
                        "passed_prefix"
                    }
                } else {
                    "sample_completed"
                },
                Value::Null,
            )?;
        }
        Ok(())
    }
    fn view(&self) -> Value {
        json!({"run_id":self.result.run_id,"status":self.result.status,"step":self.result.step,"total":self.case.steps.len(),"first_difference":self.result.first_difference,"fingerprint":self.result.fingerprint,"mode":self.result.trial_kind,"seed":self.result.seed,"condition_case":self.result.condition_case,"phase":self.view["phase"],"outcome":self.result.outcome,"external_dependencies":"unverified"})
    }
}
fn cases() -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    for e in fs::read_dir(root()?)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
    {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "case") {
            if let Some(id) = p
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| storage::valid_id(s))
            {
                if let Ok(c) = load(id) {
                    cases.push(c);
                }
            }
        }
    }
    cases.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    Ok(cases)
}
fn result_paths() -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(root()?).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.extension().is_some_and(|x| x == "result") {
            paths.push(p);
        }
    }
    Ok(paths)
}
fn result_count() -> Result<usize, String> {
    Ok(result_paths()?.len())
}
fn result_capacity() -> Result<Value, String> {
    let count = result_count()?;
    Ok(json!({"limit":MAX_RESULTS,"used":count,"remaining":MAX_RESULTS.saturating_sub(count)}))
}
// A global cleanup also reclaims orphaned/corrupt managed result files;
// never follow a reparse point or an arbitrary request-supplied path.
fn delete_result_path(p: &Path) -> Result<(), String> {
    if !p
        .file_stem()
        .and_then(|x| x.to_str())
        .is_some_and(storage::valid_id)
    {
        return Err("debug case: invalid result filename".into());
    }
    if !storage::safe_meta(p)?.is_file() {
        return Err("debug case: invalid result file".into());
    }
    fs::remove_file(p).map_err(|e| e.to_string())
}
fn delete_results(case_id: Option<&str>, run_id: Option<&str>) -> Result<usize, String> {
    let paths = if let Some(case_id) = case_id {
        result_headers()?
            .into_iter()
            .filter(|r| r.case_id == case_id && run_id.is_none_or(|id| r.run_id == id))
            .map(|r| root().map(|p| p.join(format!("{}.result", r.run_id))))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        result_paths()?
    };
    if run_id.is_some() && paths.is_empty() {
        return Err("debug case: result not found".into());
    }
    // Validate all paths before removing any.
    for p in &paths {
        if !p
            .file_stem()
            .and_then(|x| x.to_str())
            .is_some_and(storage::valid_id)
        {
            return Err("debug case: invalid result filename".into());
        }
        if !storage::safe_meta(p)?.is_file() {
            return Err("debug case: invalid result file".into());
        }
    }
    for p in &paths {
        delete_result_path(p)?;
    }
    Ok(paths.len())
}
#[derive(Serialize, Deserialize)]
struct RunHeader {
    version: u32,
    run_id: String,
    case_id: String,
    #[serde(default)]
    created: u128,
    status: String,
}
// The management picker needs only metadata, not up to 256 full traces.
fn result_headers() -> Result<Vec<RunHeader>, String> {
    let mut rows = Vec::new();
    for p in result_paths()? {
        if let Ok(bytes) = storage::read(&p) {
            if let Ok(r) = serde_json::from_slice::<RunHeader>(&bytes) {
                if r.version == 1
                    && p.file_stem().and_then(|x| x.to_str()) == Some(&r.run_id)
                    && storage::valid_id(&r.run_id)
                {
                    rows.push(r);
                }
            }
        }
    }
    rows.sort_by(|a, b| a.created.cmp(&b.created).then(a.run_id.cmp(&b.run_id)));
    Ok(rows)
}
fn results() -> Result<Vec<RunResult>, String> {
    let mut rows = Vec::new();
    for e in fs::read_dir(root()?)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
    {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "result") {
            if let Ok(b) = storage::read(&p) {
                if let Ok(r) = serde_json::from_slice::<RunResult>(&b) {
                    if r.version == 1 && p.file_stem().and_then(|s| s.to_str()) == Some(&r.run_id) {
                        rows.push(r);
                    }
                }
            }
        }
    }
    rows.sort_by(|a, b| a.created.cmp(&b.created).then(a.run_id.cmp(&b.run_id)));
    Ok(rows)
}

fn enumerate(c: &Case) -> (BTreeSet<String>, usize) {
    let mut keys = BTreeSet::new();
    let mut unknown = 0;
    let Some(path) = c.request["path"].as_str().map(Path::new) else {
        return (keys, 1);
    };
    if c.request.get("archive_member").is_some() {
        return (keys, 1);
    }
    if !crate::wsn::is_path(path) {
        let (rows, unknown) = crate::scenario_runtime::binary_coverage(path);
        return (rows.into_iter().map(|v| v.to_string()).collect(), unknown);
    }
    let Ok(files) = crate::wsn::Files::open(path) else {
        return (keys, 1);
    };
    for kind in ["Area", "Battle", "Package"] {
        let Ok(names) = files.resources(kind) else {
            unknown += 1;
            continue;
        };
        for file in names {
            let Some(bytes) = files.read(&file, 8 * 1024 * 1024).ok().flatten() else {
                unknown += 1;
                continue;
            };
            let Some(xml) = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|s| roxmltree::Document::parse(s).ok())
            else {
                unknown += 1;
                continue;
            };
            let element = xml.root_element();
            let prop = element.children().find(|n| n.has_tag_name("Property"));
            let Some(id) = prop
                .and_then(|n| n.children().find(|x| x.has_tag_name("Id")))
                .and_then(|n| n.text())
                .and_then(|n| n.trim().parse::<i32>().ok())
            else {
                unknown += 1;
                continue;
            };
            let base = json!([kind.to_ascii_lowercase(), id]);
            keys.insert(base.to_string());

            let mut enumerate_events = |parent: roxmltree::Node<'_, '_>, base: Value| {
                if let Some(events) = parent.children().find(|n| n.has_tag_name("Events")) {
                    for (j, event) in events.children().filter(|n| n.is_element()).enumerate() {
                        let e = json!(["event", base, j]);
                        keys.insert(e.to_string());
                        if let Ok(conv) = crate::wsn::event(event) {
                            for path in conv.coverage_paths() {
                                keys.insert(json!(["content", e, path]).to_string());
                            }
                        } else {
                            unknown += 1;
                        }
                    }
                }
            };
            enumerate_events(element, base.clone());
            if kind == "Battle" {
                if let Some(enemies) = element.children().find(|n| n.has_tag_name("EnemyCards")) {
                    for (i, enemy) in enemies.children().filter(|n| n.is_element()).enumerate() {
                        enumerate_events(enemy, json!(["enemy", id, i]));
                    }
                }
            }
            if kind == "Area" {
                if let Some(menu) = element.children().find(|n| n.has_tag_name("MenuCards")) {
                    for (i, card) in menu.children().filter(|n| n.is_element()).enumerate() {
                        enumerate_events(card, json!(["menu", id, i]));
                    }
                }
            }
            if keys.len() > MAX_KEYS {
                return (keys.into_iter().take(MAX_KEYS).collect(), unknown + 1);
            }
        }
    }
    (keys, unknown)
}
fn coverage_read(req: &Value) -> Result<Value, String> {
    let c = load(valid_id(&req["case_id"])?)?;
    let fp = req["fingerprint"].as_str().unwrap_or(&c.fingerprint);
    let mut counts = Counts::new();
    let mut incomplete = false;
    let work = work_key(&c.request);
    let mut completed = 0;
    let mut partial = 0;
    let mut unknown_trials = 0;
    let mut captures = BTreeMap::<String, Case>::new();
    for case in cases()?
        .into_iter()
        .filter(|v| v.fingerprint == fp && work_key(&v.request) == work && !v.observed.is_empty())
    {
        let key = if case.capture_id.is_empty() {
            case.id.clone()
        } else {
            case.capture_id.clone()
        };
        if captures
            .get(&key)
            .is_none_or(|old| old.steps.len() < case.steps.len())
        {
            captures.insert(key, case);
        }
    }
    for case in captures.into_values() {
        match case.observed_finished {
            Some(true) => completed += 1,
            Some(false) => partial += 1,
            None => unknown_trials += 1,
        }
        incomplete |= case.coverage_incomplete;
        for (k, n) in case.observed {
            if counts.len() < MAX_KEYS || counts.contains_key(&k) {
                *counts.entry(k).or_default() += n;
            } else {
                incomplete = true;
            }
        }
    }
    for r in results()?.into_iter().filter(|r| {
        r.fingerprint == fp
            && r.work_key == work
            && r.status != "source_changed"
            && matches!(r.trial_kind.as_str(), "replay" | "compare")
    }) {
        match r.outcome["finished"].as_bool() {
            Some(true) => completed += 1,
            Some(false) => partial += 1,
            None => unknown_trials += 1,
        }
        incomplete |= r.coverage_incomplete;
        for (k, n) in r.coverage {
            if counts.len() < MAX_KEYS || counts.contains_key(&k) {
                *counts.entry(k).or_default() += n;
            } else {
                incomplete = true;
            }
        }
    }
    let mut known = BTreeSet::new();
    let mut unknown = 0usize;
    let mut inventory = false;
    for case in cases()?
        .into_iter()
        .filter(|v| v.fingerprint == fp && work_key(&v.request) == work)
    {
        if !case.definitions.is_empty() || case.definition_unknown > 0 {
            inventory = true;
            unknown = unknown.max(case.definition_unknown);
            known.extend(case.definitions);
        }
    }
    for run in results()?
        .into_iter()
        .filter(|v| v.fingerprint == fp && v.work_key == work && v.status != "source_changed")
    {
        if !run.definitions.is_empty() || run.definition_unknown > 0 {
            inventory = true;
            unknown = unknown.max(run.definition_unknown);
            known.extend(run.definitions);
        }
    }
    if !inventory {
        if storage::fingerprint(&c.request).ok().as_deref() == Some(fp) {
            (known, unknown) = enumerate(&c);
        } else {
            unknown = 1;
        }
    }
    if known.len() > MAX_KEYS {
        known = known.into_iter().take(MAX_KEYS).collect();
        unknown += 1;
        incomplete = true;
    }
    let unknown = unknown + usize::from(incomplete);
    let known_count = known.len();
    let visited = known
        .iter()
        .filter(|k| counts.get(*k).copied().unwrap_or(0) > 0)
        .count();
    let all = known.iter().chain(counts.keys()).collect::<BTreeSet<_>>();
    let offset = req["offset"].as_u64().unwrap_or(0) as usize;
    let limit = req["limit"].as_u64().unwrap_or(100).clamp(1, 200) as usize;
    let rows=all.iter().skip(offset).take(limit).map(|k|{
        let n=counts.get(*k).copied().unwrap_or(0);json!({"key":serde_json::from_str::<Value>(k).unwrap_or(Value::Null),"count":n,"state":if n>0{"visited"}else if incomplete{"unknown"}else{"unvisited"},"enumerated":known.contains(*k)})
    }).collect::<Vec<_>>();
    Ok(
        json!({"fingerprint":fp,"known":known_count,"visited":visited,"unknown":unknown,"partial":incomplete,"complete_trials":completed,"partial_trials":partial,"unknown_trials":unknown_trials,"ratio":if known_count>0&&!incomplete{Some(visited as f64/known_count as f64)}else{None},"rows":rows,"total":all.len(),"has_more":offset.saturating_add(limit)<all.len()}),
    )
}
pub(crate) fn dispatch(
    req: &Value,
    runner: &mut Option<Runner>,
    busy: bool,
) -> Option<Result<Value, String>> {
    if req["version"].as_u64() != Some(crate::protocol::VERSION) {
        return None;
    }
    let cmd = req["command"].as_str()?;
    let action = req["debug_action"].as_str().unwrap_or("");
    if cmd == "debug_case" && matches!(action, "status" | "save" | "cycle") {
        return None;
    }
    if !matches!(cmd, "debug_case" | "debug_run" | "debug_coverage") {
        if runner.is_some() && cmd != "hello" {
            return Some(Err("debug case: dedicated replay connection".into()));
        }
        return None;
    }
    Some((|| {
        if req.get("inn_path").is_some()
            || req.get("source_path").is_some()
            || req.get("edit_id").is_some()
        {
            return Err("debug case: arbitrary inn path rejected".into());
        }
        if busy {
            return Err("debug case: use a separate management or replay connection".into());
        }
        if cmd == "debug_case" {
            return match action {
                "list" => Ok(
                    json!({"cases":cases()?.iter().map(Case::summary).collect::<Vec<_>>(),"result_capacity":result_capacity()?}),
                ),
                "read" => {
                    let c = load(valid_id(&req["case_id"])?)?;
                    {
                        let mut info = c.summary();
                        info["initial"] = c.initial;
                        Ok(json!({"case":info,"operations":c.steps}))
                    }
                }
                "duplicate" => {
                    let mut c = load(valid_id(&req["case_id"])?)?;
                    c.id = storage::id();
                    c.name = name(req)?;
                    c.observed.clear();
                    save_case(&c, true)?;
                    Ok(c.summary())
                }
                "delete" => {
                    let id = valid_id(&req["case_id"])?;
                    let c = load(id)?;
                    if req["name"] != c.name {
                        return Err("debug case: case changed".into());
                    }
                    let _lock = run_lock("result-store")?;
                    let removed = delete_results(Some(id), None)?;
                    fs::remove_file(case_path(id)?).map_err(|e| e.to_string())?;
                    Ok(
                        json!({"deleted":true,"deleted_results":removed,"result_capacity":result_capacity()?}),
                    )
                }
                "expect" => {
                    let mut c = load(valid_id(&req["case_id"])?)?;
                    let step = req["step"].as_u64().ok_or("debug case: invalid step")? as usize;
                    let field = req["field"].as_str().ok_or("debug case: invalid field")?;
                    let target = if step == 0 {
                        &mut c.initial
                    } else {
                        &mut c.steps.get_mut(step - 1).ok_or("invalid step")?.expected
                    };
                    if target.get(field) != req.get("previous")
                        || !target.as_object().is_some_and(|m| m.contains_key(field))
                    {
                        return Err("debug case: expectation changed".into());
                    }
                    target[field] = req
                        .get("value")
                        .ok_or("debug case: missing expectation")?
                        .clone();
                    save_case(&c, false)?;
                    Ok(c.summary())
                }
                _ => Err("debug case: invalid action".into()),
            };
        }
        if cmd == "debug_coverage" {
            return coverage_read(req);
        }
        match action {
            "list" => {
                if req["all"] == true {
                    return Ok(
                        json!({"result_capacity":result_capacity()?,"runs":result_headers()?}),
                    );
                }
                let id = valid_id(&req["case_id"])?;
                Ok(
                    json!({"result_capacity":result_capacity()?,"runs":results()?.into_iter().filter(|r|r.case_id==id).map(|r|json!({"run_id":r.run_id,"case_id":r.case_id,"created":r.created,"status":r.status,"step":r.step,"mode":r.trial_kind,"fingerprint":r.fingerprint,"seed":r.seed,"condition_case":r.condition_case,"first_difference":r.first_difference,"outcome":r.outcome})).collect::<Vec<_>>()}),
                )
            }
            "delete" | "delete_all" => {
                if runner
                    .as_ref()
                    .is_some_and(|r| matches!(r.result.status.as_str(), "running" | "reconnect"))
                {
                    return Err("debug case: use management connection".into());
                }
                let _lock = run_lock("result-store")?;
                let case_id =
                    if action == "delete_all" && req["all"] == true && req.get("case_id").is_none()
                    {
                        None
                    } else {
                        Some(valid_id(&req["case_id"])?)
                    };
                let run_id = if action == "delete" {
                    Some(valid_id(&req["run_id"])?)
                } else {
                    None
                };
                let removed = delete_results(case_id, run_id)?;
                Ok(json!({"deleted_results":removed,"result_capacity":result_capacity()?}))
            }
            "start" => {
                if busy
                    || runner.as_ref().is_some_and(|r| {
                        matches!(r.result.status.as_str(), "running" | "reconnect")
                    })
                {
                    return Err("debug case: dedicated replay required".into());
                }
                *runner = None;
                let c = load(valid_id(&req["case_id"])?)?;
                let r = Runner::start(c, req)?;
                let view = r.view();
                *runner = Some(r);
                Ok(view)
            }
            "reconnect" => {
                if busy || runner.is_some() {
                    return Err("debug case: reconnect requires a fresh connection".into());
                }
                let r = Runner::reconnect(valid_id(&req["run_id"])?)?;
                let view = r.view();
                *runner = Some(r);
                Ok(view)
            }
            "step" | "status" | "cancel" => {
                let r = runner.as_mut().ok_or("debug case: no runner")?;
                if req["run_id"] != r.result.run_id {
                    return Err("debug case: stale run".into());
                }
                if action == "step" {
                    r.step()?;
                } else if action == "cancel"
                    && matches!(r.result.status.as_str(), "running" | "reconnect")
                {
                    r.detached = false;
                    r.finish("cancelled", Value::Null)?;
                }
                Ok(r.view())
            }
            _ => Err("debug case: invalid run action".into()),
        }
    })())
}
