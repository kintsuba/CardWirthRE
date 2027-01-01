//! Cooperative debugger transport. The protocol worker parks at command
//! boundaries, preserving the native interpreter stack, Work and audio. It
//! consumes only debugger requests while parked; ordinary requests cannot
//! re-enter the interpreter. A continuation reply belongs to the same command.
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    io::{self, Write},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub(crate) fn frame_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
#[derive(Clone)]
struct Context {
    env: Value,
    source: Value,
    fingerprint: String,
}
#[derive(Clone, Default)]
enum Mode {
    #[default]
    Run,
    Pause,
    Into,
    Over(Vec<u64>),
    Return(Vec<u64>),
}
#[derive(Default)]
struct State {
    enabled: bool,
    mode: Mode,
    conditions: Vec<Value>,
    observed: Vec<Value>,
    context: Option<Context>,
    last: Value,
    slice_count: usize,
    slice: Option<Instant>,
    tainted: bool,
}
thread_local! {static STATE: RefCell<State> = RefCell::new(State::default());}
fn error(reason: &str) -> String {
    format!("debug step: {reason}")
}
pub(crate) fn enabled() -> bool {
    STATE.with_borrow(|s| s.enabled)
}
pub(crate) fn tracking_source() -> bool {
    STATE.with_borrow(|s| s.context.is_some())
}
pub(crate) fn reset_candidate() {
    STATE.with_borrow_mut(|s| { s.tainted = false; s.observed.clear(); s.last = Value::Null; });
}
pub(crate) fn is_tainted() -> bool {
    STATE.with_borrow(|s| s.tainted)
}
// The editor's definition manifest also validates actual loaded bytes.
pub(crate) fn source_changed() {
    STATE.with_borrow_mut(|s| {
        if s.context.is_some() {
            s.tainted = true;
        }
    });
}
pub(crate) fn reset_trial() {
    STATE.with_borrow_mut(|s| {
        s.mode = Mode::Run;
        s.observed.clear();
        s.last = Value::Null;
        s.tainted = false;
    });
}
pub(crate) fn begin(env: Value, source: Value, fingerprint: String) {
    STATE.with_borrow_mut(|s| {
        for condition in &mut s.conditions {
            if condition["kind"] == "position" && condition["fingerprint"] != fingerprint {
                condition["enabled"] = json!(false);
            }
        }
        s.context = Some(Context {
            env,
            source,
            fingerprint,
        });
        s.slice_count = 0;
        s.slice = Some(Instant::now());
    });
}
pub(crate) fn end(result: &mut Result<Value, String>) {
    // A final mutation may have no subsequent instruction. Park before the
    // operation's real response, without pretending another node will run.
    let terminal = STATE.with_borrow_mut(|s| {
        let context = s.context.clone()?;
        if !s.enabled || result.is_err() || s.observed.is_empty() { return None; }
        let reasons = std::mem::take(&mut s.observed);
        let info = json!({"position":s.last["position"],"command":"OperationEnd","frames":[],"at_operation_end":true});
        s.mode = Mode::Run;
        Some((context, info, reasons))
    });
    if let Some((context, info, reasons)) = terminal {
        if let Err(e) = wait(&context, &info, &[], reasons, true) {
            *result = Err(e);
        }
    }
    STATE.with_borrow_mut(|s| {
        s.context = None;
        s.observed.clear();
        match result {
            Ok(r) if s.enabled => {
                // A real input boundary remains a game response; a pending step
                // is held until the next actual instruction (never chooses for user).
                r["debug_stepping"] = json!(true);
                if r["finished"] == true {
                    r["debug_step_finished"] = json!(true);
                    s.mode = Mode::Run;
                    s.observed.clear();
                    s.last = Value::Null;
                }
            }
            Err(_) => {
                s.mode = Mode::Run;
                s.observed.clear();
                s.last = Value::Null;
            }
            _ => {}
        }
    });
}
fn valid_condition(v: &Value) -> bool {
    if v["id"]
        .as_str()
        .is_none_or(|s| s.is_empty() || s.len() > 80)
        || v["enabled"].as_bool().is_none()
    {
        return false;
    }
    match v["kind"].as_str() {
        Some("position") => {
            v["location"].is_object() && v["fingerprint"].as_str().is_some_and(|s| s.len() == 64)
        }
        Some("variable") => {
            matches!(
                v["variable_kind"].as_str(),
                Some("flag" | "step" | "variant")
            ) && v["scope"] == "scenario"
                && v["name"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 512)
        }
        Some("selection" | "keycode" | "card_gain") => true,
        _ => false,
    }
}
fn configure(req: &Value, parked: bool) -> Result<Value, String> {
    let enabled = req["enabled"]
        .as_bool()
        .ok_or_else(|| error("invalid settings"))?;
    let conditions = if let Some(v) = req.get("conditions") {
        let a = v
            .as_array()
            .filter(|a| a.len() <= 64)
            .ok_or_else(|| error("invalid conditions"))?;
        let mut ids = std::collections::HashSet::new();
        if !a
            .iter()
            .all(|v| valid_condition(v) && ids.insert(v["id"].as_str().unwrap()))
        {
            return Err(error("invalid conditions"));
        }
        Some(a.clone())
    } else {
        None
    };
    if parked && !enabled {
        return Err(error("use continuation to disable"));
    }
    Ok(STATE.with_borrow_mut(|s| {
        s.enabled = enabled;
        if let Some(mut c) = conditions {
            if let Some(context) = &s.context {
                for condition in &mut c {
                    if condition["kind"] == "position"
                        && condition["fingerprint"] != context.fingerprint
                    {
                        condition["enabled"] = json!(false);
                    }
                }
            }
            s.conditions = c;
        }
        if !enabled {
            s.mode = Mode::Run;
            s.conditions.clear();
            s.observed.clear();
        } else if req["pause"] == true {
            s.mode = Mode::Pause;
        }
        json!({"enabled":s.enabled,"conditions":s.conditions})
    }))
}
pub(crate) fn command(req: &Value) -> Result<Value, String> {
    match req["debug_action"].as_str() {
        Some("configure") => configure(req, false),
        Some("status") => Ok(STATE.with_borrow(
            |s| json!({"enabled":s.enabled,"conditions":s.conditions,"paused":false}),
        )),
        Some("continue") => Err(error("stale continuation")),
        _ => Err(error("invalid action")),
    }
}
fn matches_condition(c: &Value, event: &Value) -> bool {
    if c["enabled"] != true || c["kind"] != event["kind"] {
        return false;
    }
    match c["kind"].as_str() {
        Some("variable") => {
            c["variable_kind"] == event["variable_kind"]
                && c["scope"] == event["scope"]
                && c["name"] == event["name"]
        }
        Some("selection" | "keycode" | "card_gain") => true,
        _ => false,
    }
}
pub(crate) fn watches(kind: &str) -> bool {
    STATE.with_borrow(|s| {
        s.enabled
            && s.context.is_some()
            && s.conditions
                .iter()
                .any(|c| c["enabled"] == true && c["kind"] == kind)
    })
}
pub(crate) fn observe(event: Value) {
    STATE.with_borrow_mut(|s| {
        if !s.enabled || s.context.is_none() {
            return;
        }
        // Match actual values at the point of observation, not retained trace rows.
        let matching: Vec<_> = s
            .conditions
            .iter()
            .filter(|c| matches_condition(c, &event))
            .map(|c| c["id"].clone())
            .collect();
        if !matching.is_empty() && s.observed.len() < 128 {
            let event = if event.to_string().len() > 8192 {
                json!({"kind":event["kind"],"name":event["name"],"details_omitted":true})
            } else {
                event
            };
            s.observed
                .push(json!({"condition_ids":matching,"event":event,"cause":s.last}));
        }
    });
}
fn send(result: Result<Value, String>) -> Result<(), String> {
    let reply = match result {
        Ok(v) => json!({"version":crate::protocol::VERSION,"result":v}),
        Err(e) => {
            let mut v = json!({"version":crate::protocol::VERSION});
            crate::error_code::attach(&mut v, &e);
            v
        }
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{reply}")
        .and_then(|_| out.flush())
        .map_err(|_| error("connection closed"))
}
fn verify(req: &Value, context: &Context) -> bool {
    req["version"].as_u64() == Some(crate::protocol::VERSION)
        && req["environment_id"] == context.env["environment_id"]
        && req["debug_generation"] == context.env["debug_generation"]
        && req.get("inn_path").is_none()
        && req.get("edit_id").is_none()
}
fn check_source(context: &Context) {
    let changed = !crate::debug_checkpoints::fingerprint(&context.source)
        .is_ok_and(|v| v == context.fingerprint);
    if changed {
        STATE.with_borrow_mut(|s| s.tainted = true);
    }
}
fn wait(
    context: &Context,
    info: &Value,
    frames: &[u64],
    mut reasons: Vec<Value>,
    mut paused: bool,
) -> Result<(), String> {
    loop {
        let token = frame_id();
        if paused
            && (info["at_operation_end"]==true || reasons
                .iter()
                .any(|r| matches!(r["kind"].as_str(), Some("pause" | "position"))))
        {
            check_source(context);
        }
        if is_tainted() {
            reasons.retain(|r| r["kind"] != "position");
            if paused && reasons.is_empty() {
                reasons.push(json!({"kind":"source_changed"}));
            }
        }
        let response = json!({"phase":if paused{"debug_paused"}else{"debug_yield"},"finished":false,
          "can_save":false,"debug_environment":context.env,"continuation_id":token,
          "position":info["position"],"command":info["command"],"frames":info["frames"],
          "reasons":reasons,"source_fingerprint":context.fingerprint,"source_verified":!is_tainted(),
          "can_step_return":frames.len()>1,"at_operation_end":info["at_operation_end"]==true});
        send(Ok(response))?;
        loop {
            let mut line = String::new();
            if io::stdin()
                .read_line(&mut line)
                .map_err(|_| error("connection closed"))?
                == 0
            {
                return Err(error("connection closed"));
            }
            let req: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => {
                    send(Err(error("invalid request")))?;
                    continue;
                }
            };
            if !verify(&req, context) {
                send(Err(error("stale generation")))?;
                continue;
            }
            match req["command"].as_str(){
                Some("debug_trace_read")=>{
                    let mut req=req;
                    req["include_pending"]=json!(true);
                    send(crate::debug_trace::read(&req))?;
                }
                Some("debug_trace_location")=>send(crate::debug_trace::location(&req))?,
                Some("debug_diagnostics") if req["debug_action"]=="read"=>send(crate::debug_diagnostics::read(&req))?,
                Some("debug_step")=>match req["debug_action"].as_str(){
                    Some("status")=>send(Ok(STATE.with_borrow(|s|json!({"enabled":s.enabled,"paused":paused,"continuation_id":token,"position":info["position"],"reasons":reasons,"frames":info["frames"],"conditions":s.conditions}))))?,
                    Some("configure")=>send(configure(&req,true))?,
                    Some("continue")=>{
                        if req["continuation_id"].as_u64()!=Some(token){send(Err(error("stale continuation")))?;continue;}
                        let mode=match req["mode"].as_str(){
                            Some("slice") if !paused=>None,
                            Some("pause") if !paused=>{
                                paused=true;reasons=vec![json!({"kind":"pause"})];break;
                            }
                            Some("resume")=>Some(Mode::Run),
                            Some("in") if paused&&info["at_operation_end"]!=true=>Some(Mode::Into),
                            Some("over") if paused&&info["at_operation_end"]!=true=>Some(Mode::Over(frames.to_vec())),
                            Some("return") if paused&&frames.len()>1=>Some(Mode::Return(frames.to_vec())),
                            Some("disable")=>{
                                STATE.with_borrow_mut(|s|{s.enabled=false;s.conditions.clear();s.observed.clear();});
                                Some(Mode::Run)
                            }
                            _=>{send(Err(error("invalid mode")))?;continue;}
                        };
                        // Loaded definitions are checked as they are read. Full
                        // verification on free-running resume/disable, not each step.
                        if paused && matches!(req["mode"].as_str(),Some("resume"|"disable")) {check_source(context);}
                        STATE.with_borrow_mut(|s|{if let Some(m)=mode{s.mode=m;}s.slice_count=0;s.slice=Some(Instant::now());});
                        return Ok(());
                    }
                    _=>send(Err(error("invalid action")))?,
                },
                _=>send(Err(error("command unavailable while stepping")))?,
            }
        }
    }
}
pub(crate) fn boundary(
    command: &str,
    position: Value,
    frames: Vec<(u64, Value)>,
) -> Result<(), String> {
    if !enabled() {
        return Ok(());
    }
    let ids: Vec<u64> = frames.iter().map(|(id, _)| *id).collect();
    let info = json!({"position":position,"command":command,"frames":frames.iter().map(|(id,v)|json!({"id":id,"location":v})).collect::<Vec<_>>()});
    let decision = STATE.with_borrow_mut(|s| {
        let context = s.context.clone()?;
        s.slice_count += 1;
        let mut reasons = std::mem::take(&mut s.observed);
        if !s.tainted {
            for c in &s.conditions {
                if c["enabled"] == true
                    && c["kind"] == "position"
                    && c["fingerprint"] == context.fingerprint
                    && c["location"] == info["position"]
                {
                    reasons.push(json!({"kind":"position","condition_ids":[c["id"]]}));
                }
            }
        }
        let matches = match &s.mode {
            Mode::Run => false,
            Mode::Pause | Mode::Into => true,
            Mode::Over(target) => ids.len() <= target.len() || !ids.starts_with(target),
            Mode::Return(target) => ids.len() < target.len() || !ids.starts_with(target),
        };
        if matches {
            reasons.push(json!({"kind":if matches!(s.mode,Mode::Pause){"pause"}else{"step"}}));
        }
        let paused = !reasons.is_empty();
        if paused {
            s.mode = Mode::Run;
        }
        let yield_now = s.slice_count >= 128
            || s.slice
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(30));
        (paused || yield_now).then_some((context, reasons, paused))
    });
    if let Some((context, reasons, paused)) = decision {
        wait(&context, &info, &ids, reasons, paused)?;
    }
    STATE.with_borrow_mut(|s| s.last = info);
    Ok(())
}

// Count only actual card grant nodes. A move is not a grant, and unchanged
// destination counts produce no observation. This covers persisted party
// pockets/backpack; transient companion and summoned status slots are separate.
type Counts = std::collections::BTreeMap<(String, String, i64, String), u64>;
pub(crate) fn cards(party: &crate::event::Party) -> Counts {
    use crate::event::{BackpackCard, EquippedItem};
    let mut counts = Counts::new();
    let mut add = |owner: String, kind: &str, id: i64, name: &str, count: u32| {
        *counts
            .entry((owner, kind.to_owned(), id, name.to_owned()))
            .or_default() += u64::from(count);
    };
    for c in &party.backpack {
        let owner = "backpack".to_owned();
        match c {
            BackpackCard::ClassicItem(c) => {
                add(owner, "item", i64::from(c.id), &c.name, c.quantity)
            }
            BackpackCard::ClassicBeast(c) => {
                add(owner, "beast", i64::from(c.id), &c.name, c.quantity)
            }
            BackpackCard::NextItem(c) => add(owner, "item", i64::from(c.id), &c.name, c.quantity),
            BackpackCard::NextBeast(c) => add(owner, "beast", i64::from(c.id), &c.name, c.quantity),
            BackpackCard::NextSkill(c) => add(owner, "skill", i64::from(c.id), &c.name, 1),
        }
    }
    if let Some(members) = &party.members {
        for (slot, m) in members.iter().enumerate() {
            let owner = format!("party:{slot}");
            for c in &m.skills {
                add(owner.clone(), "skill", i64::from(c.id), &c.name, 1);
            }
            for c in &m.items {
                match c {
                    EquippedItem::Classic(c) => {
                        add(owner.clone(), "item", i64::from(c.id), &c.name, c.quantity)
                    }
                    EquippedItem::Next(c) => {
                        add(owner.clone(), "item", i64::from(c.id), &c.name, c.quantity)
                    }
                }
            }
        }
    }
    counts
}
pub(crate) fn card_changes(before: &Counts, party: &crate::event::Party) {
    let after = cards(party);
    let gains: Vec<_> = after
        .iter()
        .filter_map(|(k, n)| {
            let old = before.get(k).copied().unwrap_or(0);
            (*n > old).then(
                || json!({"owner":k.0,"card_kind":k.1,"card_id":k.2,"name":k.3,"quantity":n-old}),
            )
        })
        .collect();
    if !gains.is_empty() {
        observe(json!({"kind":"card_gain","gains":gains}));
    }
}
