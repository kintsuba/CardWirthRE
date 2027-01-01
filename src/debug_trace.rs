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
    operation_seq: u64,
    log: Ring,
    pending: Option<Ring>,
    stack: Vec<(Option<u64>, u64)>,
    last_location: Value,
    previous_stack: Vec<(Option<u64>, u64)>,
    watch: Vec<(&'static str, String, Value)>,
    last_selection: Option<Value>,
    previous_selection: Option<Value>,
    comparison:u64,
}
#[derive(Default)]
struct Store {
    generation: u64,
    trace: Option<Trace>,
    previous: Option<Trace>,
    // Definition evidence belongs to the run, not the optional history.
    editor: Option<crate::debug_location::Origin>,
    previous_editor: Option<crate::debug_location::Origin>,
    editor_reason: Option<&'static str>,
    previous_editor_reason: Option<&'static str>,
}
thread_local! { static STORE: RefCell<Store> = RefCell::new(Store::default()); }
thread_local! { static DETAIL_PARENT: std::cell::Cell<Option<u64>> = const {std::cell::Cell::new(None)}; }
thread_local! { static EXECUTION: std::cell::Cell<u32> = const {std::cell::Cell::new(0)}; }
pub(crate) struct ExecutionGuard(bool);
impl Drop for ExecutionGuard {fn drop(&mut self){if self.0{EXECUTION.with(|v|v.set(v.get()-1));}}}
pub(crate) fn execution()->ExecutionGuard {
    let active=recording();if active{EXECUTION.with(|v|v.set(v.get()+1));}ExecutionGuard(active)
}
pub(crate) fn recording_decisions()->bool {recording()&&EXECUTION.with(|v|v.get()!=0)}

pub(crate) fn recording() -> bool {
    STORE.with_borrow(|s| s.trace.as_ref().is_some_and(|t| t.pending.is_some()))
}
pub(crate) fn position() -> Value {
    STORE.with_borrow(|s| s.trace.as_ref().map_or(Value::Null, |t| json!({"generation":t.generation,"seq":t.seq})))
}
pub(crate) fn checkpoint_restored(id:&str, previous:&Value) {
    begin("debug_checkpoint_restore", &json!({}));
    STORE.with_borrow_mut(|s| if let Some(t)=s.trace.as_mut(){add(t,json!({"kind":"checkpoint_restore","checkpoint_id":id,"previous":previous}));});
    finish(true);
}
pub(crate) fn intervention(id:&str,kind:&str,name:&str,before:&Value,after:&Value){
    begin("debug_intervention",&json!({}));
    STORE.with_borrow_mut(|s| if let Some(t)=s.trace.as_mut(){add(t,json!({"kind":"intervention","checkpoint_id":id,"variable_kind":kind,"name":name,"before":before,"after":after}));});
    finish(true);
}
pub(crate) fn clear() {
    STORE.with_borrow_mut(|s| {
        s.trace = None;
        s.previous = None;
        s.editor = None;
        s.previous_editor = None;
        s.editor_reason = None;
        s.previous_editor_reason = None;
    });
}
pub(crate) fn prepare_start(enabled: bool, path: Option<&str>, archived:bool) {
    STORE.with_borrow_mut(|s| {
        s.previous = s.trace.take();
        s.previous_editor = s.editor.take();
        s.previous_editor_reason = s.editor_reason.take();
    });
    if enabled {
        enable();
        // Only an unpacked scenario opened from its summary can be associated
        // with an editor source. No extra file reads when recording is off.
        let editor=path.and_then(|p|crate::debug_location::Origin::new(std::path::Path::new(p)));
        STORE.with_borrow_mut(|s| {s.editor=editor;s.editor_reason=Some(if archived {"archive"} else {"source_not_verified"});});
    }
}
pub(crate) fn finish_start(success: bool) {
    STORE.with_borrow_mut(|s| {
        if success {
            s.previous = None;
            s.previous_editor = None;
            s.previous_editor_reason = None;
        } else {
            // None is also a valid pre-start state (recording was disabled).
            s.trace = s.previous.take();
            s.editor = s.previous_editor.take();
            s.editor_reason = s.previous_editor_reason.take();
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
        // Turning off the history must not discard the run's version evidence.
        if crate::debug_step::tracking_source() {
            STORE.with_borrow_mut(|s| { s.trace = None; s.previous = None; });
        } else {
            clear();
        }
    }
    Ok(STORE.with_borrow(
        |s| json!({"enabled":s.trace.is_some(),"generation":s.trace.as_ref().map(|t|t.generation)}),
    ))
}
pub(crate) fn source_tracking() -> bool {
    recording() || crate::debug_step::tracking_source()
}
pub(crate) fn source_invalid() -> bool {
    STORE.with_borrow(|s| s.editor.as_ref().is_some_and(|e| e.invalid()))
}
pub(crate) fn source_digest(path:&std::path::Path,key:&str,hash:[u8;32]) {
    STORE.with_borrow_mut(|s| if let Some(editor)=s.editor.as_mut() {
        editor.loaded_digest(path,key,hash);
        if editor.invalid(){crate::debug_step::source_changed();}
    });
}
pub(crate) fn source_loaded(path:&std::path::Path,key:&str,bytes:&[u8]) {
    STORE.with_borrow_mut(|s| if let Some(editor)=s.editor.as_mut() {
        editor.loaded(path,key,bytes);
        if editor.invalid(){crate::debug_step::source_changed();}
    });
}
pub(crate) fn location(req:&Value)->Result<Value,String> {
    if req.get("path").is_some(){return Err("invalid debug trace source path".into());}
    let generation=req["generation"].as_u64().ok_or("invalid debug trace generation")?;
    let seq=req["seq"].as_u64().filter(|n|*n>0).ok_or("invalid debug trace cursor")?;
    STORE.with_borrow(|s|{
        let t=s.trace.as_ref().filter(|t|t.generation==generation).ok_or("stale debug trace generation")?;
        let row=t.log.rows.iter().find(|(r,_)|r["seq"].as_u64()==Some(seq)).map(|(r,_)|r).ok_or("debug trace row not retained")?;
        let Some(editor)=s.editor.as_ref() else{return Ok(json!({"available":false,"reason":s.editor_reason.unwrap_or("source_not_verified")}));};
        let result=if let Some(detail_index)=req.get("detail") {
            let idx=detail_index.as_u64().and_then(|i|usize::try_from(i).ok()).ok_or("invalid debug trace detail")?;
            let candidate=req["candidate"].as_u64().ok_or("invalid debug trace candidate")?;
            let detail=row["details"].get(idx).ok_or("invalid debug trace detail")?;
            editor.candidate(detail,candidate)
        } else {
            let source=if row.get("location").is_some(){Some(row)} else {
                row["parent"].as_u64().and_then(|p|t.log.rows.iter().find(|(r,_)|r["seq"].as_u64()==Some(p)).map(|(r,_)|r))
            };
            source.and_then(|r|editor.content(&r["location"]))
        };
        let Some(cwxpath)=result else{return Ok(json!({"available":false,"reason":"position_unknown"}));};
        if !editor.unchanged(){return Ok(json!({"available":false,"reason":"source_changed"}));}
        Ok(json!({"available":true,"cwxpath":cwxpath}))
    })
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
    let details = match req.get("details") { None => false, Some(v) => v.as_bool().ok_or("invalid debug trace details")? };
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
        let committed=t.log.rows.back().and_then(|r|r.0["seq"].as_u64()).unwrap_or(0);
        let oldest = t
            .log
            .rows
            .front()
            .and_then(|r| r.0["seq"].as_u64())
            .unwrap_or(committed + 1);
        let entries: Vec<_> = t
            .log
            .rows
            .iter()
            .map(|r| &r.0)
            .filter(|r| r["seq"].as_u64().unwrap_or(0) > after && (details || r["check_only"] != true))
            .take(limit as usize)
            .collect();
        // Legacy readers omit check-only rows. Advance past hidden trailing
        // rows as well, so an all-hidden page cannot stall pagination.
        let cursor = if entries.len()<limit as usize {if t.pending.is_some(){committed}else{t.seq}} else {
            entries.last().and_then(|r|r["seq"].as_u64()).unwrap_or(after)
        };
        let entries: Vec<_> = entries.into_iter().map(|row| {
            let mut row = row.clone();
            if !details {
                if let Some(obj) = row.as_object_mut() { obj.remove("details"); obj.remove("details_truncated"); }
            }
            row
        }).collect();
        let mut result=json!({"enabled":true,"generation":t.generation,"oldest":oldest,"latest":if t.pending.is_some(){committed}else{t.seq},
            "gap":(after.saturating_add(1)<oldest).then(||json!([after+1,oldest-1])),
            "entries":entries,"cursor":cursor,"has_more":cursor<committed});
        if req["include_pending"]==true {result["pending_entries"]=json!(t.pending.as_ref().map(|p|p.rows.iter().rev().take(limit as usize).rev().map(|(r,_)|r.clone()).collect::<Vec<_>>()));}
        Ok(result)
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
    crate::debug_cases::coverage_begin();
    STORE.with_borrow_mut(|s| {
        if let Some(t) = &mut s.trace {
            t.operation += 1;
            t.comparison=0;
            t.previous_stack = t.stack.clone();
            t.previous_selection = t.last_selection.clone();
            t.pending = Some(Ring::default());
            t.last_location = Value::Null;
            if !matches!(command,"choose"|"ack_wait"|"ack_capture"|"ack_effect_booster_frame") { t.stack.clear(); }
            t.operation_seq=add(t,json!({"kind":"operation","command":command,"id":req.get("id").and_then(Value::as_u64),"member_slot":req.get("member_slot").and_then(Value::as_u64),"card_id":req.get("card_id").and_then(Value::as_u64)}));
        }
    });
}
pub(crate) fn finish(success: bool) {
    crate::debug_cases::coverage_finish(success);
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
/// Capture a minimal, immutable origin and its actual callers from the current
/// trace. No invented parent, no event text/material, no later generation lookup.
pub(crate) fn snapshot_origin(seq:u64)->Option<Value>{
    STORE.with_borrow(|s|{
        let trace=s.trace.as_ref()?;
        let lookup=|id:u64|trace.pending.as_ref().and_then(|p|p.rows.iter().find(|(r,_)|r["seq"].as_u64()==Some(id))).or_else(||trace.log.rows.iter().find(|(r,_)|r["seq"].as_u64()==Some(id))).map(|(r,_)|r);
        let mut rows=Vec::new();let mut next=Some(seq);let mut truncated=false;
        while let Some(id)=next{
            if rows.len()>=8{truncated=true;break;}
            let Some(row)=lookup(id) else{truncated=true;break;};
            let mut minimal=json!({"seq":row["seq"],"operation":row["operation"],"kind":row["kind"],"command":row["command"],"location":row["location"],"depth":row["depth"],"parent":row["parent"]});
            if minimal.to_string().len()>800{minimal["location"]=Value::Null;truncated=true;}
            rows.push(minimal);
            next=row["parent"].as_u64().filter(|n|*n>0&&*n<id);
        }
        if rows.is_empty(){return None;}
        rows.reverse();
        Some(json!({"enabled":true,"generation":trace.generation,"selected_seq":seq,"oldest":rows[0]["seq"],"latest":seq,"cursor":seq,"has_more":false,"entries":rows,"truncated":truncated}))
    })
}
pub(crate) fn node(depth: usize, command: &str, location: Value) -> u64 {
    crate::debug_cases::coverage_node(command,&location);
    let seq=STORE.with_borrow_mut(|s| {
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
    });
    if seq>0{crate::debug_cases::coverage_sequence(seq);}
    if seq>0&&crate::debug_diagnostics::in_battle(){if let Some(origin)=snapshot_origin(seq){crate::debug_diagnostics::event(command,origin);}}
    seq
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

/// A detail belongs to a row being recorded in the current operation. If the
/// parent is from an older operation (e.g. after a wait), fall back to the
/// current operation rather than modifying a row already delivered to clients.
pub(crate) fn detail(mut value: Value, operation: bool) {
    if !operation && !recording_decisions(){return;}
    STORE.with_borrow_mut(|s| {
        let Some(t)=s.trace.as_mut().filter(|t|t.pending.is_some()) else {return;};
        if value["kind"]=="keycode_ignition" {t.comparison+=1;value["comparison"]=json!(t.comparison);}
        let preferred=if operation {t.operation_seq} else {DETAIL_PARENT.with(|v|v.get()).unwrap_or_else(||t.stack.last().map(|r|r.1).unwrap_or(0))};
        let ring=t.pending.as_mut().unwrap();
        let index=ring.rows.iter().rposition(|(r,_)|r["seq"].as_u64()==Some(preferred))
            .or_else(||ring.rows.iter().position(|(r,_)|r["seq"].as_u64()==Some(t.operation_seq)));
        let Some(i)=index else {return;};
        let (row,size)=&mut ring.rows[i];
        if row["kind"]=="omitted" {return;}
        if value["kind"]=="keycode_ignition" {
            while value.to_string().len()>3600 {
                if let Some(items)=value["candidates"].as_array_mut().filter(|a|!a.is_empty()) {items.pop();value["candidates_truncated"]=json!(true);}
                else if let Some(items)=value["keycodes"].as_array_mut().filter(|a|!a.is_empty()){items.pop();value["keycodes_truncated"]=json!(true);}
                else {break;}
            }
        }
        let mut candidate=row.clone();
        if candidate["details"].is_null() {candidate["details"]=json!([]);}
        if let Some(list)=candidate["details"].as_array_mut() {list.push(value);}
        let new_size=candidate.to_string().len();
        let old=*size;
        // Preserve the base row regardless of the size of optional details.
        if new_size<=MAX_ROW-40 && candidate["details"].as_array().is_some_and(|v|v.len()<=32) {
            *row=candidate; *size=new_size;
        } else {
            row["details_truncated"]=json!(true);
            *size=row.to_string().len();
        }
        ring.bytes=ring.bytes-old+*size;
        while ring.rows.len()>MAX_ENTRIES || ring.bytes>MAX_BYTES {
            if let Some((_,size))=ring.rows.pop_front(){ring.bytes-=size;}
        }
    });
}
/// Record a check evaluated while selecting a child without changing the
/// interpreter's execution stack. A rejected child still has a real location.
pub(crate) struct CheckGuard(Option<Option<u64>>);
impl Drop for CheckGuard {
    fn drop(&mut self) {
        if let Some(previous)=self.0 {DETAIL_PARENT.with(|v|v.set(previous));}
    }
}
pub(crate) fn check_scope(command:&str, location:Value, depth:usize)->CheckGuard {
    if !recording_decisions(){return CheckGuard(None);}
    let seq=STORE.with_borrow_mut(|s| {
        let t=s.trace.as_mut()?;
        let parent=t.stack.get(depth).map(|v|v.1).filter(|n|*n!=0);
        // A Check content already executing normally has its own row.
        if !location.is_null() && t.last_location==location {return None;}
        Some(add(t,json!({"kind":"content","command":command,"location":location,
            "depth":depth,"parent":parent,"check_only":true})))
    });
    CheckGuard(seq.map(|seq|DETAIL_PARENT.with(|v|v.replace(Some(seq)))))
}
pub(crate) fn compare_references(kind:&str, a:(&str,&str,Value), b:(&str,&str,Value), result:Value) {
    if !recording_decisions(){return;}
    reference(kind,a.0,a.1,a.2.clone());
    reference(kind,b.0,b.1,b.2.clone());
    decision(if kind=="flag" {"compare_flags"} else {"compare_steps"},result,
        json!({"first":short(a.1),"first_scope":a.0,"first_value":a.2,
               "second":short(b.1),"second_scope":b.0,"second_value":b.2}));
}
pub(crate) fn short(text:&str)->String {
    let mut chars=text.chars();
    let mut result:String=chars.by_ref().take(48).collect();
    if chars.next().is_some(){result.push('…');}
    result
}
pub(crate) fn variable_decision(kind:&str, scope:&str, name:&str, actual:Value, operator:&str, expected:Value, result:Value) {
    if recording() {
        reference(kind,scope,name,actual.clone());
        decision(kind,result,json!({"name":short(name),"scope":scope,"actual":actual,"operator":operator,"expected":expected}));
    }
}
pub(crate) fn reference(kind:&str,scope:&str,name:&str,value:Value) {
    if recording() {
        detail(json!({"kind":"reference","variable_kind":kind,"scope":scope,"name":short(name),"name_truncated":name.chars().take(49).count()>48,"value":value}),false);
    }
}
pub(crate) fn decision(kind:&str,result:Value,fields:Value) {
    crate::debug_cases::coverage_decision(kind,&result);
    if recording() {
        detail(json!({"kind":"decision","condition":kind,"result":result,"values":fields}),false);
    }
}

pub(crate) fn target_id(value:Option<crate::scenario_runtime::Selected>)->Value {
    use crate::scenario_runtime::Selected::*;
    match value {
        Some(Party(slot))=>json!({"kind":"party","slot":slot}),
        Some(Enemy(slot))=>json!({"kind":"enemy","slot":slot}),
        Some(Companion(id))=>json!({"kind":"companion","id":id}),
        None=>Value::Null,
    }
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
                crate::debug_step::observe(json!({"kind":"selection","before":before,"after":value}));
                add(t,json!({"kind":"selection","before":before,"after":value,"source":"between_contents","location":null}));
            }
        }
    });
}
pub(crate) fn selection(node: u64, before: Value, after: Value) {
    if !identity_equal(&before, &after) {
        crate::debug_step::observe(json!({"kind":"selection","before":before,"after":after}));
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
        crate::debug_step::observe(json!({"kind":"variable","variable_kind":kind,"scope":scope,"name":name,"before":before,"after":after}));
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
