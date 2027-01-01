use serde_json::{Value, json};
use std::{cell::RefCell, collections::VecDeque};

const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_ROW: usize = 8192;
#[derive(Default)]
struct Ring {
    rows: VecDeque<(Value, usize)>,
    bytes: usize,
}
impl Ring {
    fn push(&mut self, mut row: Value) {
        let mut size = row.to_string().len();
        if size > MAX_ROW {
            row = json!({"seq":row["seq"],"operation":row["operation"],"kind":"omitted","reason":"entry_too_large"});
            size = row.to_string().len();
        }
        self.rows.push_back((row, size));
        self.bytes += size;
        while self.rows.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
            if let Some((_, size)) = self.rows.pop_front() {
                self.bytes -= size;
            }
        }
    }
}
#[derive(Default)]
struct Trace {
    generation: u64,
    seq: u64,
    operation: u64,
    log: Ring,
    pending: Option<Ring>,
    stack: Vec<(Option<u64>, u64)>,
    last_location: Value,
    previous_stack: Vec<(Option<u64>, u64)>,
    watch: Vec<(&'static str, String, Value)>,
    last_selection: Option<Value>,
    previous_selection: Option<Value>,
}
#[derive(Default)]
struct Store {
    generation: u64,
    trace: Option<Trace>,
    previous: Option<Trace>,
}
thread_local! { static STORE: RefCell<Store> = RefCell::new(Store::default()); }
pub(crate) fn recording() -> bool {
    STORE.with_borrow(|s| s.trace.as_ref().is_some_and(|t| t.pending.is_some()))
}
pub(crate) fn clear() {
    STORE.with_borrow_mut(|s| {
        s.trace = None;
        s.previous = None;
    });
}
pub(crate) fn prepare_start(enabled: bool) {
    STORE.with_borrow_mut(|s| {
        s.previous = s.trace.take();
    });
    if enabled {
        enable();
    }
}
pub(crate) fn finish_start(success: bool) {
    STORE.with_borrow_mut(|s| {
        if success {
            s.previous = None;
        } else {
            // None is also a valid pre-start state (recording was disabled).
            s.trace = s.previous.take();
        }
    });
}
pub(crate) fn enable() {
    STORE.with_borrow_mut(|s| {
        if s.trace.is_none() {
            s.generation += 1;
            s.trace = Some(Trace {
                generation: s.generation,
                ..Trace::default()
            });
        }
    });
}
pub(crate) fn set(req: &Value, active: bool) -> Result<Value, String> {
    let enabled = req["enabled"]
        .as_bool()
        .ok_or("invalid debug_trace enabled")?;
    if enabled && !active {
        return Err("no active adventure for debug trace".into());
    }
    if enabled {
        enable();
    } else {
        clear();
    }
    Ok(STORE.with_borrow(
        |s| json!({"enabled":s.trace.is_some(),"generation":s.trace.as_ref().map(|t|t.generation)}),
    ))
}
pub(crate) fn read(req: &Value) -> Result<Value, String> {
    let after = match req.get("after") {
        None => 0,
        Some(v) => v.as_u64().ok_or("invalid debug trace cursor")?,
    };
    let limit = match req.get("limit") {
        None => 200,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=200).contains(n))
            .ok_or("invalid debug trace limit")?,
    };
    let generation = req
        .get("generation")
        .map(|v| v.as_u64().ok_or("invalid debug trace generation"))
        .transpose()?;
    STORE.with_borrow(|s| {
        let Some(t) = &s.trace else {
            if generation.is_some() {
                return Err("stale debug trace generation".into());
            }
            return Ok(json!({"enabled":false,"generation":null,"entries":[]}));
        };
        if generation.is_some_and(|g| g != t.generation) {
            return Err("stale debug trace generation".into());
        }
        if after > t.seq {
            return Err("invalid debug trace cursor".into());
        }
        let oldest = t
            .log
            .rows
            .front()
            .and_then(|r| r.0["seq"].as_u64())
            .unwrap_or(t.seq + 1);
        let entries: Vec<_> = t
            .log
            .rows
            .iter()
            .map(|r| &r.0)
            .filter(|r| r["seq"].as_u64().unwrap_or(0) > after)
            .take(limit as usize)
            .collect();
        let cursor = entries
            .last()
            .and_then(|r| r["seq"].as_u64())
            .unwrap_or(after);
        Ok(
            json!({"enabled":true,"generation":t.generation,"oldest":oldest,"latest":t.seq,
            "gap":(after.saturating_add(1)<oldest).then(||json!([after+1,oldest-1])),
            "entries":entries,"cursor":cursor,"has_more":cursor<t.seq}),
        )
    })
}
fn add(t: &mut Trace, mut row: Value) -> u64 {
    t.seq += 1;
    row["seq"] = json!(t.seq);
    row["operation"] = json!(t.operation);
    if let Some(p) = &mut t.pending {
        p.push(row);
    }
    t.seq
}
pub(crate) fn begin(command: &str, req: &Value) {
    STORE.with_borrow_mut(|s| {
        if let Some(t) = &mut s.trace {
            t.operation += 1;
            t.previous_stack = t.stack.clone();
            t.previous_selection = t.last_selection.clone();
            t.pending = Some(Ring::default());
            t.last_location = Value::Null;
            if !matches!(command,"choose"|"ack_wait"|"ack_capture"|"ack_effect_booster_frame") { t.stack.clear(); }
            add(t,json!({"kind":"operation","command":command,"id":req.get("id").and_then(Value::as_u64),"member_slot":req.get("member_slot").and_then(Value::as_u64),"card_id":req.get("card_id").and_then(Value::as_u64)}));
        }
    });
}
pub(crate) fn finish(success: bool) {
    STORE.with_borrow_mut(|s| {
        if let Some(t) = &mut s.trace {
            if let Some(p) = t.pending.take() {
                if success {
                    t.previous_stack.clear();
                    t.previous_selection=None;
                    for (row,_) in p.rows { t.log.push(row); }
                } else {
                    t.seq = t.log.rows.back().and_then(|r|r.0["seq"].as_u64()).unwrap_or(0);
                    t.stack = std::mem::take(&mut t.previous_stack);
                    t.last_selection=t.previous_selection.take();
                    t.pending = Some(Ring::default());
                    add(t,json!({"kind":"failure","location":t.last_location,"reason":"request_failed"}));
                    if let Some(p)=t.pending.take() { for (row,_) in p.rows { t.log.push(row); } }
                }
            }
        }
    });
}
pub(crate) fn node(depth: usize, command: &str, location: Value) -> u64 {
    STORE.with_borrow_mut(|s| {
        let Some(t)=s.trace.as_mut().filter(|t|t.pending.is_some()) else { return 0; };
        t.last_location=location.clone();
        t.watch.clear();
        let old_depth=t.stack.len().saturating_sub(1);
        if !t.stack.is_empty() && depth<old_depth {
            add(t,json!({"kind":"return","depth":depth,"from_depth":old_depth}));
        }
        let parent=if depth==0 {None} else {t.stack.get(depth-1).map(|v|v.1).filter(|seq|*seq!=0)};
        t.stack.truncate(depth+1);
        let seq=add(t,json!({"kind":"content","command":command,"location":location,"depth":depth,"parent":parent}));
        // Mid-call recording has unknown ancestors, never unrelated ones.
        t.stack.resize(depth+1,(None,0));
        t.stack[depth]=(parent,seq);
        seq
    })
}
pub(crate) fn row(node: u64, mut value: Value) {
    STORE.with_borrow_mut(|s| {
        if let Some(t) = s.trace.as_mut().filter(|t| t.pending.is_some()) {
            // With recording enabled mid-wait, the triggering content may
            // have no sequence number. Keep the observed change or route
            // without inventing a parent (0 is not a valid trace sequence).
            value["parent"] = json!((node != 0).then_some(node));
            add(t, value);
        }
    });
}
pub(crate) fn selected(
    value: Option<crate::scenario_runtime::Selected>,
    party: &crate::event::Party,
) -> Value {
    use crate::scenario_runtime::Selected::*;
    match value {
        Some(Party(slot)) => json!({"kind":"party","slot":slot,"name":party.member_name(slot)}),
        Some(Enemy(id)) => json!({"kind":"enemy","slot":id}),
        Some(Companion(id)) => json!({"kind":"companion","id":id}),
        None => Value::Null,
    }
}
fn identity_equal(a: &Value, b: &Value) -> bool {
    a["kind"] == b["kind"] && a["slot"] == b["slot"] && a["id"] == b["id"]
}
pub(crate) fn observe_selection(value: Value) {
    STORE.with_borrow_mut(|s| if let Some(t)=s.trace.as_mut().filter(|t|t.pending.is_some()) {
        if let Some(before)=t.last_selection.replace(value.clone()) {
            if !identity_equal(&before,&value) {
                add(t,json!({"kind":"selection","before":before,"after":value,"source":"between_contents","location":null}));
            }
        }
    });
}
pub(crate) fn selection(node: u64, before: Value, after: Value) {
    if !identity_equal(&before, &after) {
        row(
            node,
            json!({"kind":"selection","before":before,"after":after}),
        );
    }
    STORE.with_borrow_mut(|s| {
        if let Some(t) = s.trace.as_mut().filter(|t| t.pending.is_some()) {
            t.last_selection = Some(after);
        }
    });
}
pub(crate) fn variable(
    node: u64,
    kind: &str,
    name: &str,
    scope: &str,
    before: Value,
    after: Value,
) {
    if before != after {
        row(
            node,
            json!({"kind":"variable","variable_kind":kind,"name":name,"scope":scope,"before":before,"after":after}),
        );
    }
}
pub(crate) fn node_at_depth(depth: usize) -> u64 {
    STORE.with_borrow(|s| {
        s.trace
            .as_ref()
            .and_then(|t| t.stack.get(depth).map(|r| r.1))
            .unwrap_or(0)
    })
}
pub(crate) fn watch(kind: &'static str, name: &str) {
    STORE.with_borrow_mut(|s| {
        if let Some(t) = s.trace.as_mut() {
            t.watch.push((kind, name.to_owned(), Value::Null));
        }
    });
}
// Called only when the interpreter itself loads NEXT variables.
pub(crate) fn capture_loaded(vars: &crate::scenario::NextVariables) {
    STORE.with_borrow_mut(|s| {
        if let Some(t) = s.trace.as_mut().filter(|t| t.pending.is_some()) {
            for (kind, name, value) in &mut t.watch {
                *value = if *kind == "flag" {
                    json!(vars.flags.get(name).map(|v| v.value))
                } else {
                    json!(vars.steps.get(name).map(|v| v.value))
                };
            }
        }
    });
}
pub(crate) fn baseline(kind: &str, name: &str) -> Value {
    STORE.with_borrow(|s| {
        s.trace
            .as_ref()
            .and_then(|t| {
                t.watch
                    .iter()
                    .find(|(k, n, _)| *k == kind && n == name)
                    .map(|(_, _, v)| v.clone())
            })
            .unwrap_or(Value::Null)
    })
}
pub(crate) fn last_node() -> u64 {
    STORE.with_borrow(|s| {
        s.trace
            .as_ref()
            .and_then(|t| t.stack.last().map(|r| r.1))
            .unwrap_or(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_ring_drops_oldest_and_oversized_rows() {
        let mut ring = Ring::default();
        for i in 1..=5000 {
            ring.push(json!({"seq":i,"operation":1,"kind":"content","name":"x".repeat(2000)}));
        }
        assert!(ring.rows.len() <= MAX_ENTRIES && ring.bytes <= MAX_BYTES);
        assert!(ring.rows.front().unwrap().0["seq"].as_u64().unwrap() > 1);
        ring.push(json!({"seq":5001,"operation":2,"kind":"content","name":"x".repeat(MAX_ROW)}));
        assert_eq!(ring.rows.back().unwrap().0["kind"], "omitted");
        assert_eq!(ring.rows.back().unwrap().0["seq"], 5001);
    }
}
