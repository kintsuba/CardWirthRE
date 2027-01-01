//! Diagnostics are separate from the game and the optional trace ring.
//! Only the isolated verification connection opens a transaction. A failed
//! operation discards its observations, and a restored point restores its log.
use serde::{Deserialize, Serialize};
use serde_json::{Value,json};
use std::{cell::RefCell,collections::{BTreeMap,VecDeque}};
use sha2::{Digest,Sha256};

const MAX_ROWS:usize=512;
const MAX_ROW:usize=4096;
const MAX_REWARDS:usize=2048;
pub(crate) type Rewards=BTreeMap<String,i64>;

#[derive(Clone,Default,Serialize,Deserialize)]
pub(crate) struct Ledger {
    pub(crate) values: Rewards,
    pub(crate) incomplete: bool,
}
impl Ledger {
    pub(crate) fn add(&mut self, key:Value, amount:i64) {
        let key=key.to_string();
        if key.len()>512 || (!self.values.contains_key(&key)&&self.values.len()>=MAX_REWARDS) {
            self.incomplete=true;return;
        }
        *self.values.entry(key).or_default()+=amount;
    }
}
#[derive(Clone,Default,Serialize,Deserialize)]
struct State {
    rows:VecDeque<Value>, seq:u64, dropped:u64, bytes:usize,
    battle_instance:u64, battle:Option<u32>, round:i32, action:u64,
    baseline:Option<Ledger>, latest:Option<Ledger>, saved:Option<Ledger>,
    outcome:String, comparison:Value, partial:bool,
    #[serde(default)] format:Option<String>,
    #[serde(default)] warnings:BTreeMap<String,Value>,
    #[serde(skip)] overrides:Vec<Value>,
    #[serde(default)] points:Vec<String>,
    #[serde(default)] origins:BTreeMap<u64,Value>,
    #[serde(default)] active_actor:Value,
    #[serde(default)] intervention_types:BTreeMap<String,u64>,
    #[serde(default)] operations:VecDeque<Value>,
    #[serde(default)] operations_dropped:u64,
    #[serde(default)] reward_incomplete:bool,
    #[serde(default)] gains:BTreeMap<String,i64>,
    #[serde(default)] battle_outcomes:BTreeMap<String,u64>,
}
#[derive(Default)]
struct Store { committed:Option<State>, pending:Option<State> }
thread_local! {static STORE:RefCell<Store>=RefCell::new(Store::default());}
pub(crate) fn needs_baseline()->bool{STORE.with_borrow(|s|s.pending.as_ref().is_some_and(|p|p.baseline.is_none()))}
pub(crate) fn active()->bool {STORE.with_borrow(|s|s.pending.is_some())}
pub(crate) fn clear(){STORE.with_borrow_mut(|s|*s=Store::default());}
pub(crate) fn begin(fresh:bool,checkpoint:Option<&Value>){
    STORE.with_borrow_mut(|s|{
        let mut state=if fresh {
            checkpoint.and_then(|v|serde_json::from_value::<State>(v.clone()).ok()).unwrap_or_default()
        } else {s.committed.clone().unwrap_or_default()};
        if fresh && checkpoint.is_some_and(Value::is_null){state.partial=true;}
        s.pending=Some(state);
    });
}
pub(crate) fn finish(success:bool){
    STORE.with_borrow_mut(|s|{
        let pending=s.pending.take();
        if success {if pending.is_some(){s.committed=pending;}}
    });
}
pub(crate) fn case_values()->Value{
    STORE.with_borrow(|s|s.committed.as_ref().map_or(Value::Null,|p|json!({"ledger":p.latest,"saved":p.saved,"gains":p.gains,"incomplete":p.reward_incomplete,"battle_instance":p.battle_instance,"round":p.round,"battle_outcomes":p.battle_outcomes})))
}
pub(crate) fn checkpoint()->Value {
    STORE.with_borrow(|s|s.pending.as_ref().or(s.committed.as_ref()).map_or(Value::Null,|v|json!(v)))
}
pub(crate) fn restore_checkpoint(value:Option<&Value>){
    STORE.with_borrow_mut(|s|{
        let mut state=value.and_then(|v|serde_json::from_value::<State>(v.clone()).ok()).unwrap_or_default();
        if value.is_none()||value==Some(&Value::Null){state.partial=true;}
        s.pending=Some(state);
    });
}
fn actor(value:&Value)->Value{
    let kind=value["kind"].as_str().or_else(||value["side"].as_str());
    match kind{
        Some("party"|"enemy")=>value.get("slot").or_else(||value.get("id")).and_then(Value::as_u64).map_or(Value::Null,|slot|json!({"kind":kind,"slot":slot})),
        Some("companion")=>value["id"].as_u64().map_or(Value::Null,|id|json!({"kind":"companion","id":id})),
        _=>Value::Null,
    }
}
fn add(s:&mut State,kind:&str, mut data:Value)->u64{
    s.seq+=1;
    let direct=actor(&data["actor"]);
    if !direct.is_null(){data["actor"]=direct.clone();}
    let row_actor=if !direct.is_null(){direct}else if s.action>0{ s.active_actor.clone() }else{Value::Null};
    let mut row=json!({"seq":s.seq,"kind":kind,"battle_instance":s.battle_instance,"battle_id":s.battle,
        "round":s.round,"action":s.action,"data":data,"actor":row_actor});
    let bytes=row.to_string().len();
    if bytes>MAX_ROW {row["data"]=json!({"omitted":true});s.dropped+=1;}
    let bytes=row.to_string().len();
    s.bytes=s.bytes.saturating_add(bytes);s.rows.push_back(row);
    while s.rows.len()>MAX_ROWS || s.bytes>1024*1024 {
        if let Some(row)=s.rows.pop_front(){s.bytes=s.bytes.saturating_sub(row.to_string().len());if let Some(seq)=row["seq"].as_u64(){s.origins.remove(&seq);}s.dropped+=1;}else{break;}
    }
    s.seq
}
fn keep_origin(s:&mut State,seq:u64,origin:Value){
    if origin.to_string().len()<=8192&&s.rows.iter().any(|r|r["seq"]==seq&&r["data"]["omitted"]!=true){
        s.origins.insert(seq,origin);
        while s.origins.len()>MAX_ROWS {s.origins.pop_first();}
    }
}
pub(crate) fn in_battle()->bool{STORE.with_borrow(|s|s.pending.as_ref().is_some_and(|p|p.battle.is_some()))}
pub(crate) fn event(command:&str,origin:Value){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){if p.battle.is_some(){
        let seq=add(p,"event",json!({"trace_generation":origin["generation"],"trace_seq":origin["selected_seq"],"command":command}));
        keep_origin(p,seq,origin);
    }});
}
pub(crate) fn read_origin(req:&Value)->Result<Value,String>{
    let seq=req["diagnostic_seq"].as_u64().filter(|n|*n>0).ok_or("debug diagnostics: invalid diagnostic sequence")?;
    STORE.with_borrow(|s|Ok(s.committed.as_ref().and_then(|p|p.origins.get(&seq)).map_or(json!({"available":false}),|origin|json!({"available":true,"trace":origin}))))
}
fn count_intervention(p:&mut State,kind:&str){*p.intervention_types.entry(kind.to_owned()).or_default()+=1;}
pub(crate) fn variable_intervention(kind:&str,name:&str){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        let label=match kind{"flags"=>"variable_flag","steps"=>"variable_step","variants"=>"variable_common",_=>"variable"};
        count_intervention(p,label);
        add(p,"intervention",json!({"kind":kind,"name":name}));
    });
}
pub(crate) fn operation(command:&str,req:&Value){
    // Redacted reproduction data: no paths, free-form strings, identifiers or values.
    if !matches!(command,"start"|"restore"|"restart"|"suspend"|"click"|"choose"|"ack_wait"|"ack_capture"|"ack_effect_booster_frame"|"start_battle_round"|"escape_battle"|"use_skill"|"use_item"|"accept_defeat"|"open_camp"|"close_camp"|"set_battle_action"|"equip_skill"|"unequip_skill"|"equip_item"|"unequip_item"|"finish_skill_moves"|"intervention"|"debug_battle_set"){return;}
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        let mut row=json!({"command":command});
        for key in ["id","member_slot","hand_index","enemy_id","target_member_slot","card_id","item_index","skill_index","backpack_index"]{if let Some(v)=req[key].as_u64(){row[key]=json!(v);}}
        if p.operations.len()>=512{p.operations.pop_front();p.operations_dropped+=1;}p.operations.push_back(row);
    });
}
pub(crate) fn record(kind:&str,data:Value){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){add(p,kind,data);});
}
pub(crate) fn battle_start(id:u32){
    crate::debug_cases::coverage_hit(json!(["battle",id]));
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        p.battle_instance+=1;p.battle=Some(id);p.round=0;p.action=0;p.active_actor=Value::Null;p.overrides.clear();add(p,"battle_start",json!({}));
    });
}
pub(crate) fn battle_end(result:&str){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        if p.battle.is_some(){if matches!(result,"victory"|"defeat"|"escape"|"left_battle"){*p.battle_outcomes.entry(result.to_owned()).or_default()+=1;}add(p,"battle_end",json!({"result":result}));p.battle=None;p.round=0;p.action=0;p.active_actor=Value::Null;p.overrides.clear();}
    });
}
pub(crate) fn round(n:i32,data:Value){
    crate::debug_cases::coverage_hit(json!(["round",battle_identity().map(|(_,id,_)|id),n]));
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){p.round=n;p.action=0;p.active_actor=Value::Null;p.overrides.clear();add(p,"round",data);});
}
pub(crate) fn note_point(id:&str){
    STORE.with_borrow_mut(|s|{
        let state=if s.pending.is_some(){s.pending.as_mut()}else{s.committed.as_mut()};
        if let Some(p)=state{if !p.points.iter().any(|v|v==id){p.points.push(id.to_owned());if p.points.len()>256{p.points.remove(0);p.partial=true;}}}
    });
}
pub(crate) fn has_point(id:&str)->bool{STORE.with_borrow(|s|s.committed.as_ref().is_some_and(|p|p.points.iter().any(|v|v==id)))}
pub(crate) fn battle_identity()->Option<(u64,u32,i32)> {
    STORE.with_borrow(|s|s.pending.as_ref().or(s.committed.as_ref()).and_then(|p|Some((p.battle_instance,p.battle?,p.round))))
}
pub(crate) fn set_override(req:Value){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        p.overrides.retain(|v|v["actor"]!=req["actor"]);p.overrides.push(req.clone());count_intervention(p,"battle_action");add(p,"intervention",req);
    });
}
pub(crate) fn clear_overrides(){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){let n=p.overrides.len();p.overrides.clear();if n>0{add(p,"override_cleared",json!({"count":n}));}});
}
pub(crate) fn take_override(actor:&Value)->Option<Value>{
    STORE.with_borrow_mut(|s|{let p=s.pending.as_mut()?;let i=p.overrides.iter().position(|v|&v["actor"]==actor)?;Some(p.overrides.remove(i))})
}
pub(crate) fn action(data:Value){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){p.action+=1;p.active_actor=actor(&data["actor"]);add(p,"action",data);});
}
pub(crate) fn origin(path:&std::path::Path)->String{
    let h=Sha256::digest(path.to_string_lossy().as_bytes());
    format!("{:x}",h)[..16].to_owned()
}
fn diff(a:&Ledger,b:&Ledger)->Vec<Value>{
    let keys=a.values.keys().chain(b.values.keys()).collect::<std::collections::BTreeSet<_>>();
    let mut rows=keys.into_iter().filter_map(|k|{
        let x=a.values.get(k).copied();let y=b.values.get(k).copied();
        (x!=y).then(||json!({"key":serde_json::from_str::<Value>(k).unwrap_or(Value::Null),"before":x,"after":y,"delta":y.unwrap_or(0)-x.unwrap_or(0)}))
    }).collect::<Vec<_>>();
    let card_key=|v:&Value|{let mut k=v["key"].clone();k.as_object_mut().map(|o|o.remove("owner"));k.to_string()};
    let mut totals=BTreeMap::<String,i64>::new();
    for row in rows.iter().filter(|v|v["key"]["kind"]=="card"){*totals.entry(card_key(row)).or_default()+=row["delta"].as_i64().unwrap_or(0);}
    for row in rows.iter_mut().filter(|v|v["key"]["kind"]=="card"){
        let total=totals[&card_key(row)];
        row["total_delta_across_owners"]=json!(total);
        row["interpretation"]=json!(if total==0{"possible_transfer"}else{"net_change"});
    }
    rows
}
pub(crate) fn observe_rewards(ledger:Ledger,stage:&str,node:Option<u64>){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        p.reward_incomplete|=ledger.incomplete;
        if p.baseline.is_none(){p.baseline=Some(ledger.clone());}
        if let Some(old)=&p.latest {
            let changes=diff(old,&ledger);
            let origin=if changes.is_empty(){None}else{node.filter(|n|*n>0).and_then(crate::debug_trace::snapshot_origin)};
            let mut seen=std::collections::BTreeSet::new();
            for row in &changes{
                if row["key"]["kind"]=="card"{
                    let mut key=row["key"].clone();key.as_object_mut().unwrap().remove("owner");let key=key.to_string();
                    let delta=row["total_delta_across_owners"].as_i64().unwrap_or(0);
                    if delta>0&&seen.insert(key.clone()){
                        if p.gains.len()<MAX_REWARDS||p.gains.contains_key(&key){*p.gains.entry(key).or_default()+=delta;}else{p.reward_incomplete=true;}
                    }
                }
            }
            for row in changes{
                let seq=add(p,"reward",json!({"stage":stage,"trace_seq":node.filter(|n|*n>0),"trace_generation":origin.as_ref().map(|v|&v["generation"]),"change":row}));
                if let Some(origin)=origin.as_ref(){keep_origin(p,seq,origin.clone());}
            }
        }
        p.latest=Some(ledger);
    });
}
pub(crate) fn saved_rewards(ledger:Ledger){
    observe_rewards(ledger.clone(),"saved",None);
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){p.saved=Some(ledger);add(p,"inn_saved",json!({}));});
}
pub(crate) fn warning(kind:&str,path:&str,reason:&str){
    let path=std::path::Path::new(path);
    let relative=(!path.is_absolute()&&path.components().all(|c|matches!(c,std::path::Component::Normal(_)))&&path.to_string_lossy().len()<=256)
        .then(||path.to_string_lossy().into_owned());
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        let key=json!([kind,relative,reason]).to_string();
        if p.warnings.len()>=256&&!p.warnings.contains_key(&key){p.partial=true;return;}
        let entry=p.warnings.entry(key).or_insert(json!({"kind":kind,"path":relative,"reason":reason,"count":0,"first_seq":p.seq+1}));
        entry["count"]=json!(entry["count"].as_u64().unwrap_or(0)+1);entry["last_seq"]=json!(p.seq+1);
        add(p,"warning",json!({"kind":kind,"path":relative,"reason":reason}));
    });
}
pub(crate) fn outcome(view:&Value){
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){
        if let Some(format)=view["scenario_format"].as_str().filter(|v|matches!(*v,"Classic"|"NEXT"|"WSN")){p.format=Some(format.to_owned());}
        if p.outcome.is_empty(){p.outcome="running".into();}
        if view["finished"]==true || matches!(view["phase"].as_str(),Some("battle_defeat"|"game_over"|"suspended")){
            p.outcome=view["phase"].as_str().unwrap_or("finished").to_owned();
            add(p,"outcome",json!({"phase":p.outcome}));
        }
    });
}
fn digest_value(value:&Value)->Value {
    if value.is_null(){Value::Null}else{json!(format!("{:x}",Sha256::digest(value.to_string().as_bytes())))}
}
/// Only compare stable groups, not transient input ids, visuals or revision.
pub(crate) fn comparison_values(view:&Value,inn:&Value)->Value{
    let mut rows=serde_json::Map::new();
    for key in ["phase","area_id","money","shared_money","background_layers","members","skill_members","battle_round","battle_hands","battle_orders"] {
        rows.insert(key.into(),digest_value(&view[key]));
    }
    // Include persisted scenario variables and status/round fields only when present.
    let cp=&inn["next_checkpoint"];
    for key in ["area","flags","steps","variants","variables","selection","selected","status","member_progress","backpack_skill_uses","members","backpack_skills","battle_round","battle_decks","background","backgrounds","music","wsn_music","fighters","party_visible","card_positions"] {
        rows.insert(format!("checkpoint_{key}"),digest_value(&cp[key]));
    }
    // Selection id is transient; titles/text are compared locally by hash.
    rows.insert("message".into(),digest_value(&view["message"]));
    let choices=view["choices"].as_array().map(|a|a.iter().map(|c|c["label"].clone()).collect::<Vec<_>>());
    rows.insert("choice_labels".into(),digest_value(&json!(choices)));
    Value::Object(rows)
}
pub(crate) fn compare(saved:Option<&Value>,actual:&Value){
    let rows=actual.as_object().into_iter().flatten().map(|(key,value)|{
        let prior=saved.and_then(|v|v.get(key)).unwrap_or(&Value::Null);
        json!({"field":key,"status":if prior.is_null()||value.is_null(){"unavailable"}else if prior==value{"equal"}else{"different"}})
    }).collect::<Vec<_>>();
    STORE.with_borrow_mut(|s|if let Some(p)=s.pending.as_mut(){p.comparison=json!({"kind":"debug_checkpoint","fields":rows});});
}
fn matches(row:&Value,req:&Value)->bool{
    req.get("kind").is_none_or(|i|i==&row["kind"]) &&
    req.get("battle_instance").is_none_or(|i|i==&row["battle_instance"]) &&
    req.get("round").is_none_or(|i|i==&row["round"]) &&
    req.get("actor").is_none_or(|i|i==&row["actor"]||i==&actor(&row["data"]["actor"]))
}
pub(crate) fn read(req:&Value)->Result<Value,String>{
    let limit=req.get("limit").map_or(Some(64),Value::as_u64).filter(|n|*n>0&&*n<=100).ok_or("debug diagnostics: invalid limit")? as usize;
    let after=req.get("after").map_or(Some(0),Value::as_u64).ok_or("debug diagnostics: invalid cursor")?;
    STORE.with_borrow(|s|{
        let Some(c)=s.committed.as_ref() else{return Ok(json!({"available":false,"pending":s.pending.is_some()}));};
        let rows=c.rows.iter().filter(|r|r["seq"].as_u64().unwrap_or(0)>after&&matches(r,req)).take(limit).map(|row|{
            let mut row=row.clone();
            if req["include_origins"]==true {if let Some(origin)=row["seq"].as_u64().and_then(|seq|c.origins.get(&seq)){row["source_trace"]=origin.clone();}}
            row
        }).collect::<Vec<_>>();
        let cursor=if rows.len()<limit{c.seq}else{rows.last().and_then(|r|r["seq"].as_u64()).unwrap_or(after)};
        let oldest=c.rows.front().and_then(|r|r["seq"].as_u64()).unwrap_or(c.seq+1);
        let net=if let (Some(a),Some(b))=(&c.baseline,&c.latest){diff(a,b)}else{vec![]};
        let saved_net=if let (Some(a),Some(b))=(&c.baseline,&c.saved){Some(diff(a,b))}else{None};
        let reward_offset=req.get("reward_offset").map_or(Some(0),Value::as_u64).ok_or("debug diagnostics: invalid reward offset")? as usize;
        let has_more_rewards=net.len()>reward_offset.saturating_add(limit);
        Ok(json!({"available":true,"rows":rows,"cursor":cursor,"has_more":cursor<c.seq,
            "oldest":oldest,"latest":c.seq,"gap":after.saturating_add(1)<oldest,"dropped":c.dropped,
            "pending":s.pending.is_some(),"partial":c.partial,"outcome":c.outcome,"format":c.format,
            "battle_instance":c.battle_instance,"round":c.round,
            "reward_count":net.len(),"rewards":net.into_iter().skip(reward_offset).take(limit).collect::<Vec<_>>(),
            "saved_reward_count":saved_net.as_ref().map(Vec::len),
            "saved_rewards":saved_net.map(|v|v.into_iter().skip(reward_offset).take(limit).collect::<Vec<_>>()),
            "has_more_rewards":has_more_rewards,"warnings":c.warnings.values().collect::<Vec<_>>(),
            "reward_incomplete":c.reward_incomplete||c.baseline.as_ref().is_none_or(|v|v.incomplete)||c.latest.as_ref().is_none_or(|v|v.incomplete),"comparison":c.comparison}))
    })
}
/// Public report deliberately contains no scenario/user strings or raw diagnostic
/// payload. Only known kind tags, numeric measurements and coarse results.
pub(crate) fn report(req:&Value)->Result<Value,String>{
    let sections=req["sections"].as_array().ok_or("debug diagnostics: invalid report sections")?;
    if sections.iter().any(|v|!matches!(v.as_str(),Some("battle"|"reward"|"comparison"|"warning"|"operations"))){return Err("debug diagnostics: invalid report sections".into());}
    let section=|name:&str|sections.iter().any(|v|v==name);
    STORE.with_borrow(|s|{
        let c=s.committed.as_ref().ok_or("debug diagnostics: no trial")?;
        let mut report=json!({"version":1,"engine_version":env!("CARGO_PKG_VERSION"),"comparison_scope":"RE only; other engines unverified",
            "partial":c.partial||s.pending.is_some(),"dropped":c.dropped,"format":c.format});
        let total=c.intervention_types.values().copied().sum::<u64>();
        report["intervention"]=json!({"performed":total>0,"count":total,"types":c.intervention_types});
        if section("operations"){report["operations"]=json!({"entries":c.operations,"dropped":c.operations_dropped});}
        if section("battle"){
            report["battle"]=json!(c.rows.iter().filter(|r|matches!(r["kind"].as_str(),Some("battle_start"|"battle_end"|"round"|"queued_action"|"action"|"check_roll"|"effect_check"|"target_effect"|"death_event"|"battle_result"|"action_cancel"|"card_activation"|"override_applied"|"motion"))).map(|r|{
                let mut row=json!({"seq":r["seq"],"kind":r["kind"],"battle_instance":r["battle_instance"],"battle_id":r["battle_id"],"round":r["round"],"action":r["action"]});
                for key in ["before_hp","after_hp","roll","attacker_roll","defender_total","attacker_total","misfire","won","damage","initiative","resisted","allowed"]{
                    let v=&r["data"][key];if v.is_number()||v.is_boolean(){row[key]=v.clone();}
                }
                row
            }).collect::<Vec<_>>());
        }
        if section("reward"){
            let aggregate=|saved:Option<&Ledger>|->Value{
                if let (Some(base),Some(end))=(&c.baseline,saved){
                    let mut sums=BTreeMap::<String,i64>::new();
                    for row in diff(base,end){
                        let kind=row["key"]["kind"].as_str().unwrap_or("");
                        let label=match kind{"money" if row["key"]["owner"]=="party"=>"party_money","money" if row["key"]["owner"]=="shared"=>"shared_money","card"=>"card_count","card_uses"=>"card_uses","title"=>"title_points","gossip"=>"gossip_count","stamp"=>"stamp_count","member"=>"member_count","waiting_member"=>"waiting_count",_=>continue};
                        *sums.entry(label.to_owned()).or_default()+=row["delta"].as_i64().unwrap_or(0);
                    }
                    json!(sums)
                }else{Value::Null}
            };
            report["reward"]=json!({"changes":c.rows.iter().filter(|r|r["kind"]=="reward").count(),"saved":aggregate(c.saved.as_ref()),"current":aggregate(c.latest.as_ref()),"incomplete":c.reward_incomplete||c.baseline.as_ref().is_none_or(|x|x.incomplete)||c.latest.as_ref().is_none_or(|x|x.incomplete)});
        }
        if section("comparison"){report["comparison"]=c.comparison.clone();}
        if section("warning"){
            let mut categories=BTreeMap::<&str,u64>::new();
            for v in c.warnings.values(){
                let reason=match v["reason"].as_str(){Some("missing")=>"missing",Some("read_failed")=>"read_failed",Some("shared_fallback")=>"shared_fallback",Some("legacy_rule")=>"legacy_rule",_=>"other"};
                *categories.entry(reason).or_default()+=v["count"].as_u64().unwrap_or(0);
            }
            report["warning_count"]=json!(categories.values().sum::<u64>());
            report["warning_counts_by_reason"]=json!(categories);
        }
        Ok(report)
    })
}
