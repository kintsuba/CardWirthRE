use crate::{Session, debug_rng, debug_trace, inn::Inn, material::ArchiveAudioCache};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    hash::{BuildHasher, RandomState},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_FILE: u64 = 128 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
const FORMAT: u32 = 1;
fn err(reason: &str) -> String {
    format!("debug checkpoint: {reason}")
}
fn io(e: std::io::Error) -> String {
    err(&format!("storage failure ({e})"))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn id() -> String {
    format!(
        "{:016x}{:016x}",
        RandomState::new().hash_one(0u8),
        RandomState::new().hash_one(1u8)
    )
}
pub(crate) fn valid_id(v: &str) -> bool {
    v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit())
}
fn key(req: &Value, field: &str) -> Result<String, String> {
    req[field]
        .as_str()
        .filter(|v| valid_id(v))
        .map(str::to_owned)
        .ok_or_else(|| err("invalid identifier"))
}
pub(crate) fn safe_meta(p: &Path) -> Result<fs::Metadata, String> {
    let m = fs::symlink_metadata(p).map_err(io)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(err("unsafe link"));
        }
    }
    if m.file_type().is_symlink() {
        return Err(err("unsafe link"));
    }
    Ok(m)
}
pub(crate) fn safe_dir(p: &Path) -> Result<PathBuf, String> {
    for a in p.ancestors() {
        if !safe_meta(a)?.is_dir() {
            return Err(err("unsafe directory"));
        }
    }
    p.canonicalize().map_err(io)
}
pub(crate) fn root() -> Result<PathBuf, String> {
    let p = std::env::var_os("CARDWIRTH_DEBUG_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| err("debug root not configured"))?;
    if !p.is_absolute() {
        return Err(err("invalid debug root"));
    }
    // Existing ancestors must be real directories, including on Windows.
    for a in p.ancestors().filter(|a| a.exists()) {
        safe_dir(a)?;
    }
    fs::create_dir_all(&p).map_err(io)?;
    safe_dir(&p)
}
pub(crate) fn read(p: &Path) -> Result<Vec<u8>, String> {
    let m = safe_meta(p)?;
    if !m.is_file() || m.len() > MAX_FILE {
        return Err(err("invalid or oversized file"));
    }
    let mut b = Vec::new();
    File::open(p)
        .map_err(io)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut b)
        .map_err(io)?;
    if b.len() as u64 > MAX_FILE {
        return Err(err("capacity exceeded"));
    }
    Ok(b)
}
pub(crate) fn write_new(p: &Path, b: &[u8]) -> Result<(), String> {
    if b.len() as u64 > MAX_FILE {
        return Err(err("capacity exceeded"));
    }
    safe_dir(p.parent().ok_or_else(|| err("invalid destination"))?)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)
        .map_err(io)?;
    let result = file.write_all(b).and_then(|_| file.sync_all()).map_err(io);
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(p);
    }
    result
}
pub(crate) fn atomic(p: &Path, b: &[u8]) -> Result<(), String> {
    let tmp = p.with_file_name(format!(".{}.tmp", id()));
    write_new(&tmp, b)?;
    let result = fs::rename(&tmp, p).map_err(io);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
fn encode<T: Serialize>(v: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec(v).map_err(|_| err("invalid data"))
}
fn decode<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T, String> {
    serde_json::from_slice(b).map_err(|_| err("corrupt data"))
}
pub(crate) fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
pub(crate) fn fingerprint(req: &Value) -> Result<String, String> {
    let original = PathBuf::from(req["path"].as_str().ok_or_else(|| err("missing source"))?);
    let original = original.canonicalize().map_err(io)?;
    let is_summary = original
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| {
            n.eq_ignore_ascii_case("Summary.xml") || n.eq_ignore_ascii_case("Summary.wsm")
        });
    let base = if is_summary {
        original.parent().unwrap().to_owned()
    } else {
        original.clone()
    };
    let mut todo = vec![base.clone()];
    let mut files = Vec::new();
    let mut inspected = 0;
    while let Some(p) = todo.pop() {
        inspected += 1;
        if inspected > 8192 {
            return Err(err("source too large to verify"));
        }
        let m = safe_meta(&p)?;
        if m.is_dir() {
            for e in fs::read_dir(&p).map_err(io)? {
                todo.push(e.map_err(io)?.path());
            }
        } else if m.is_file() {
            files.push(p);
        } else {
            return Err(err("unsafe source"));
        }
    }
    files.sort();
    let mut h = Sha256::new();
    let mut sum = 0;
    for p in files {
        let label = p
            .strip_prefix(&base)
            .map_err(|_| err("unsafe source"))?
            .to_string_lossy();
        h.update((label.len() as u64).to_le_bytes());
        h.update(label.as_bytes());
        let b = read(&p)?;
        sum += b.len() as u64;
        if sum > MAX_TOTAL {
            return Err(err("source too large to verify"));
        }
        h.update((b.len() as u64).to_le_bytes());
        h.update(&b);
    }
    Ok(format!("{:x}", h.finalize()))
}

#[derive(Clone, Serialize, Deserialize)]
struct Run {
    request: Value,
    fingerprint: String,
    engine: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Meta {
    version: u32,
    name: String,
    created: u64,
    preparation_sha: String,
    run: Option<Run>,
}
#[derive(Clone, Serialize, Deserialize)]
struct PointMeta {
    id: String,
    name: String,
    created: u64,
    order: u128,
    automatic: bool,
    phase: String,
    location: Value,
    trace: Value,
    intervened: bool,
    fingerprint: String,
}
#[derive(Serialize, Deserialize)]
struct Point {
    version: u32,
    meta: PointMeta,
    run: Run,
    rng: debug_rng::State,
    inn: Value,
    presentation: Value,
    sha: String,
}
pub(crate) struct DebugEnvironment {
    id: String,
    dir: PathBuf,
    _lock: File,
    meta: Meta,
    generation: u64,
    work: Option<PathBuf>,
    view: Value,
    last_auto: Option<String>,
    intervened: bool,
    interaction: u64,
    source_tainted: bool,
    source_warning_reported: bool,
    recording: Option<crate::debug_cases::Recording>,
}
fn env_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    let p = safe_dir(&root.join(id))?;
    if p.parent() != Some(root) {
        return Err(err("unsafe directory"));
    }
    Ok(p)
}
fn point_count(dir: &Path) -> Result<u64, String> {
    let mut count = 0;
    for e in fs::read_dir(dir).map_err(io)? {
        let p = e.map_err(io)?.path();
        if p.extension().and_then(|s| s.to_str()) == Some("point")
            && p.file_stem().and_then(|s| s.to_str()).is_some_and(valid_id)
        {
            count += 1;
        }
    }
    Ok(count)
}
fn delete_environment(root: &Path, req: &Value) -> Result<Value, String> {
    let id = key(req, "environment_id")?;
    let dir = env_dir(root, &id)?;
    let lock_path = dir.join("session.lock");
    if lock_path.exists() {
        safe_meta(&lock_path)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(io)?;
    lock.try_lock()
        .map_err(|_| err("environment already open"))?;
    let meta = meta_at(&dir)?;
    let count = point_count(&dir)?;
    if req["point_count"].as_u64() != Some(count) || req["name"].as_str() != Some(&meta.name) {
        return Err(err("environment contents changed"));
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).map_err(io)? {
        let p = entry.map_err(io)?.path();
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| err("unexpected environment file"))?;
        if !safe_meta(&p)?.is_file() {
            return Err(err("unexpected environment file"));
        }
        let allowed = matches!(name, "session.lock" | "prepared.json" | "environment.json")
            || name.strip_suffix(".point").is_some_and(valid_id)
            || name
                .strip_prefix("work-")
                .and_then(|n| n.strip_suffix(".json"))
                .is_some_and(valid_id)
            || name
                .strip_prefix(".work-")
                .and_then(|n| n.strip_suffix(".json.lock"))
                .is_some_and(valid_id)
            || name
                .strip_prefix('.')
                .and_then(|n| n.strip_suffix(".tmp"))
                .is_some_and(valid_id);
        if !allowed {
            return Err(err("unexpected environment file"));
        }
        if !matches!(name, "environment.json" | "session.lock") {
            files.push(p);
        }
    }
    // Unpublish first under the lock. No other connection can open this directory
    // after the existence marker has been removed.
    fs::remove_file(dir.join("environment.json")).map_err(io)?;
    for p in files {
        fs::remove_file(p).map_err(io)?;
    }
    drop(lock);
    fs::remove_file(lock_path).map_err(io)?;
    fs::remove_dir(dir).map_err(io)?;
    Ok(json!({"deleted":true,"point_count":count}))
}
fn meta_at(p: &Path) -> Result<Meta, String> {
    let m: Meta = decode(&read(&p.join("environment.json"))?)?;
    if m.version != FORMAT {
        return Err(err("unsupported environment version"));
    }
    Ok(m)
}
fn step_max(v: &Value) -> Value {
    if let Some(labels) = v["labels"].as_array() {
        json!(labels.len().saturating_sub(1))
    } else {
        v["count"]
            .as_u64()
            .map_or(Value::Null, |n| json!(n.saturating_sub(1)))
    }
}
fn generation() -> u64 {
    RandomState::new().hash_one(2u8) & ((1u64 << 53) - 1)
}
impl DebugEnvironment {
    fn open(id: String, dir: PathBuf) -> Result<Self, String> {
        let path = dir.join("session.lock");
        if path.exists() {
            safe_meta(&path)?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(io)?;
        lock.try_lock()
            .map_err(|_| err("environment already open"))?;
        let meta = meta_at(&dir)?;
        for entry in fs::read_dir(&dir).map_err(io)? {
            let p = entry.map_err(io)?.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("work-"))
                .and_then(|n| n.strip_suffix(".json"))
                .is_some_and(valid_id)
                && safe_meta(&p).is_ok_and(|m| m.is_file())
            {
                Self::discard_work(&p);
            }
        }
        let bytes = read(&dir.join("prepared.json"))?;
        if digest(&bytes) != meta.preparation_sha {
            return Err(err("corrupt preparation"));
        }
        Ok(Self {
            id,
            dir,
            _lock: lock,
            meta,
            generation: generation(),
            work: None,
            view: Value::Null,
            last_auto: None,
            intervened: false,
            interaction: 0,
            source_tainted: false,
            source_warning_reported: false,
            recording: None,
        })
    }
    fn describe(&self) -> Value {
        json!({"environment_id":self.id,"debug_generation":self.generation,"name":self.meta.name,
        "created":self.meta.created,"has_run":self.meta.run.is_some(),"active":self.work.is_some()})
    }
    fn verify(&self, req: &Value) -> Result<(), String> {
        if req["environment_id"].as_str() != Some(&self.id)
            || req["debug_generation"].as_u64() != Some(self.generation)
        {
            return Err(err("stale generation"));
        }
        Ok(())
    }
    fn points(&self) -> Result<Vec<PointMeta>, String> {
        let mut list = Vec::new();
        for e in fs::read_dir(&self.dir).map_err(io)? {
            let p = e.map_err(io)?.path();
            if p.extension().and_then(|e| e.to_str()) != Some("point") {
                continue;
            }
            if let Ok(point) = read(&p).and_then(|b| decode::<Point>(&b)) {
                if point.version == FORMAT
                    && p.file_stem().and_then(|n| n.to_str()) == Some(&point.meta.id)
                {
                    list.push(point.meta);
                }
            }
        }
        list.sort_by(|a, b| b.order.cmp(&a.order).then_with(|| b.id.cmp(&a.id)));
        Ok(list)
    }
    fn listed_points(&self) -> Result<Vec<Value>, String> {
        let engine = engine_revision()?;
        let mut cache = std::collections::HashMap::<String, Result<String, String>>::new();
        let mut items = Vec::new();
        for e in fs::read_dir(&self.dir).map_err(io)? {
            let p = e.map_err(io)?.path();
            if p.extension().and_then(|e| e.to_str()) != Some("point") {
                continue;
            }
            let Some(id) = p
                .file_stem()
                .and_then(|v| v.to_str())
                .filter(|v| valid_id(v))
            else {
                continue;
            };
            let mut row = json!({"id":id,"name":"Unreadable checkpoint","created":0,"order":0,"automatic":false,"restorable":false,"reason":"corrupt"});
            if let Ok(point) = read(&p).and_then(|b| decode::<Point>(&b)) {
                row = json!(point.meta);
                row["id"] = json!(id);
                let intact = point.version == FORMAT
                    && point.rng.version == 1
                    && point.meta.id == id
                    && encode(&(
                        &point.meta,
                        &point.run,
                        &point.rng,
                        &point.inn,
                        &point.presentation,
                    ))
                    .is_ok_and(|bytes| digest(&bytes) == point.sha);
                let reason = if !intact {
                    Some("corrupt")
                } else if point.run.engine != engine {
                    Some("engine_changed")
                } else {
                    let source = point.run.request["path"].to_string();
                    let fp = cache
                        .entry(source)
                        .or_insert_with(|| fingerprint(&point.run.request));
                    if fp.as_ref().is_ok_and(|fp| fp == &point.run.fingerprint) {
                        None
                    } else {
                        Some("source_changed")
                    }
                };
                row["restorable"] = json!(reason.is_none());
                row["reason"] = json!(reason);
            }
            items.push(row);
        }
        items.sort_by(|a, b| b["order"].as_u64().cmp(&a["order"].as_u64()));
        Ok(items)
    }
    fn fresh_work(&self, bytes: &[u8]) -> Result<PathBuf, String> {
        let path = self.dir.join(format!("work-{}.json", id()));
        write_new(&path, bytes)?;
        Ok(path)
    }
    fn discard_work(path: &Path) {
        let _ = fs::remove_file(path);
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let _ = fs::remove_file(path.with_file_name(format!(".{name}.lock")));
        }
    }
    fn update_work(&mut self, path: PathBuf) {
        if let Some(old) = self.work.replace(path) {
            Self::discard_work(&old);
        }
    }
    fn save_meta(&mut self, meta: Meta) -> Result<(), String> {
        atomic(&self.dir.join("environment.json"), &encode(&meta)?)?;
        self.meta = meta;
        Ok(())
    }
    // A trial may lazily load definitions on later commands. Once any
    // mismatch is observed, reverting files alone cannot make its state safe.
    // Only a successfully constructed fresh trial or restored clean point
    // clears the latch. An unreadable source is treated as a mismatch.
    fn check_source(&mut self) -> bool {
        if self.source_tainted {
            return false;
        }
        let Some(run) = self.meta.run.as_ref() else {
            return false;
        };
        let verified = fingerprint(&run.request).is_ok_and(|fp| fp == run.fingerprint);
        if !verified && self.work.is_some() {
            self.source_tainted = true;
        }
        verified
    }
    fn supported_boundary(view: &Value) -> bool {
        view["can_save"] == true
            && view["finished"] != true
            && matches!(
                view["phase"].as_str(),
                Some("area" | "battle" | "message" | "member_selection")
            )
    }
    fn can_save(&self, session: &Option<Session>) -> bool {
        session.is_some() && !self.source_tainted && Self::supported_boundary(&self.view)
    }
    fn can_edit(&self, session: &Option<Session>) -> bool {
        self.can_save(session) && self.view["phase"] == "area" && self.view["battle"].is_null()
    }
    fn decorate_view(&mut self, session: &Option<Session>, result: &mut Value) {
        result["can_save"] = json!(self.can_save(session));
        result["source_verified"] = json!(!self.source_tainted);
        if self.source_tainted && !self.source_warning_reported {
            result["debug_checkpoint_warning"] = json!("debug checkpoint: source changed");
            self.source_warning_reported = true;
        }
        self.decorate(result);
    }
    fn capture_inn(&self, session: &Option<Session>) -> Result<Value, String> {
        let bytes = match session.as_ref() {
            Some(Session::Area(s)) => s
                .inn
                .as_ref()
                .ok_or_else(|| err("missing inn"))?
                .debug_baseline(Some(&crate::wsn_checkpoint::data(s)?))?,
            Some(Session::Next { session, .. }) => session.debug_inn_bytes()?,
            None => return Err(err("no active trial")),
        };
        decode(&bytes)
    }
    fn variables(&self, session: &Option<Session>) -> Result<Value, String> {
        if self.view["phase"] != "area"
            || self.view["can_save"] != true
            || self.view["battle"].is_object()
        {
            return Err(err("current interaction cannot be saved"));
        }
        let inn = self.capture_inn(session)?;
        let cp = &inn["next_checkpoint"];
        let container = if cp.get("format").is_some() {
            cp
        } else {
            &cp["variables"]
        };
        let mut rows = Vec::new();
        for kind in ["flags", "steps", "variants"] {
            if let Some(map) = container[kind].as_object() {
                for (name, v) in map {
                    let (value, max) = match kind {
                        "flags" => (v["value"].clone(), Value::Null),
                        "steps" => (v["value"].clone(), step_max(v)),
                        _ => (v.clone(), Value::Null),
                    };
                    rows.push(json!({"kind":kind,"name":name,"value":value,"maximum":max}));
                }
            }
        }
        Ok(json!({"variables":rows,"unsupported":["area_move","battle_start","package_execute"]}))
    }
    fn intervene(
        &mut self,
        req: &Value,
        session: &mut Option<Session>,
        audio: &mut ArchiveAudioCache,
    ) -> Result<Value, String> {
        if self.view["phase"] != "area"
            || self.view["can_save"] != true
            || self.view["battle"].is_object()
        {
            return Err(err("current interaction cannot be saved"));
        }
        let kind = req["variable_kind"]
            .as_str()
            .filter(|s| matches!(*s, "flags" | "steps" | "variants"))
            .ok_or_else(|| err("invalid variable kind"))?;
        let name = req["name"]
            .as_str()
            .ok_or_else(|| err("invalid variable name"))?;
        let value = req
            .get("value")
            .ok_or_else(|| err("missing variable value"))?;
        let run = self.meta.run.clone().ok_or_else(|| err("no trial"))?;
        if !self.check_source() {
            return Err(err("source changed"));
        }
        let mut inn = self.capture_inn(session)?;
        let cp = &mut inn["next_checkpoint"];
        let container = if cp.get("format").is_some() {
            cp
        } else {
            &mut cp["variables"]
        };
        let target = container[kind]
            .get_mut(name)
            .ok_or_else(|| err("unknown variable"))?;
        let before = if kind == "variants" {
            target.clone()
        } else {
            target["value"].clone()
        };
        match kind {
            "flags" if value.is_boolean() => target["value"] = value.clone(),
            "steps"
                if value
                    .as_u64()
                    .is_some_and(|v| step_max(target).as_u64().is_some_and(|max| v <= max)) =>
            {
                target["value"] = value.clone()
            }
            "variants" => {
                let old: crate::wsn_expression::Value = serde_json::from_value(target.clone())
                    .map_err(|_| err("invalid variable value"))?;
                let new: crate::wsn_expression::Value = serde_json::from_value(value.clone())
                    .map_err(|_| err("invalid variable value"))?;
                if std::mem::discriminant(&old) != std::mem::discriminant(&new)
                    || !matches!(
                        new,
                        crate::wsn_expression::Value::Number(_)
                            | crate::wsn_expression::Value::Boolean(_)
                            | crate::wsn_expression::Value::Text(_)
                    )
                {
                    return Err(err("unsupported variable type"));
                }
                *target = value.clone();
            }
            _ => return Err(err("invalid variable value")),
        }
        let pre = self.save(session, "Before intervention", false)?;
        let rng = debug_rng::get().ok_or_else(|| err("missing random state"))?;
        let path = self.fresh_work(&encode(&inn)?)?;
        let mut request = run.request.clone();
        request["command"] = json!("resume");
        request.as_object_mut().unwrap().remove("path");
        let diagnostic=json!({"_diagnostics":crate::debug_diagnostics::checkpoint()});
        let mut result =
            self.run_candidate(request, path, run, rng, Some(&pre), Some(&diagnostic), session, audio)?;
        crate::debug_diagnostics::begin(false,None);
        crate::debug_diagnostics::variable_intervention(kind,name);
        crate::debug_diagnostics::operation("intervention",&Value::Null);
        crate::debug_diagnostics::finish(true);
        self.intervened = true;
        debug_trace::intervention(&pre.id, kind, name, &before, value);
        result["debug_intervened"] = json!(true);
        Ok(result)
    }
    fn save(
        &mut self,
        session: &Option<Session>,
        name: &str,
        automatic: bool,
    ) -> Result<PointMeta, String> {
        if !Self::supported_boundary(&self.view) || session.is_none() {
            return Err(err("current interaction cannot be saved"));
        }
        let run = self.meta.run.clone().ok_or_else(|| err("no trial"))?;
        if !self.check_source() {
            return Err(err("source changed"));
        }
        let rng = debug_rng::get().ok_or_else(|| err("missing random state"))?;
        let inn = self.capture_inn(session)?;
        if !self.check_source() {
            return Err(err("source changed"));
        }
        let meta = PointMeta {
            id: id(),
            name: name.to_owned(),
            created: now(),
            order: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            automatic,
            phase: self.view["phase"].as_str().unwrap_or("").to_owned(),
            location: json!({"area":inn["next_checkpoint"]["area"],"round":self.view["battle_round"],"title":self.view["title"],"battle_instance":crate::debug_diagnostics::battle_identity().map(|v|v.0)}),
            trace: debug_trace::position(),
            intervened: self.intervened,
            fingerprint: run.fingerprint.clone(),
        };
        let mut presentation = if self.view["phase"] == "message" {
            json!({"message":self.view["message"],"spans":self.view["spans"],"choices":self.view["choices"]})
        } else {
            Value::Null
        };
        presentation["_diagnostics"]=crate::debug_diagnostics::checkpoint();
        presentation["_diagnostic_comparison"]=crate::debug_diagnostics::comparison_values(&self.view,&inn);
        let sha = digest(&encode(&(&meta, &run, &rng, &inn, &presentation))?);
        let point = Point {
            version: FORMAT,
            meta: meta.clone(),
            run,
            rng,
            inn,
            presentation,
            sha,
        };
        let bytes = encode(&point)?;
        let mut total = 0;
        for e in fs::read_dir(&self.dir).map_err(io)? {
            let p = e.map_err(io)?.path();
            if p.extension().and_then(|e| e.to_str()) == Some("point") {
                total += safe_meta(&p)?.len();
            }
        }
        if total + bytes.len() as u64 > MAX_TOTAL {
            return Err(err("capacity exceeded"));
        }
        let dest = self.dir.join(format!("{}.point", meta.id));
        atomic(&dest, &bytes)?;
        // Published file must be readable before pruning anything.
        if read(&dest).and_then(|b| decode::<Point>(&b)).is_err() {
            let _ = fs::remove_file(&dest);
            return Err(err("corrupt data"));
        }
        let points = self.points()?;
        for old in points
            .iter()
            .filter(|p| p.automatic && p.id != meta.id)
            .skip(if automatic { 19 } else { 20 })
        {
            let _ = fs::remove_file(self.dir.join(format!("{}.point", old.id)));
        }
        crate::debug_diagnostics::note_point(&meta.id);
        Ok(meta)
    }
    fn run_candidate(
        &mut self,
        mut request: Value,
        path: PathBuf,
        run: Run,
        rng: debug_rng::State,
        restore: Option<&PointMeta>,
        presentation: Option<&Value>,
        session: &mut Option<Session>,
        audio: &mut ArchiveAudioCache,
    ) -> Result<Value, String> {
        request["inn_path"] = json!(path);
        request.as_object_mut().unwrap().remove("edit_id");
        request["debug_trace"] = json!(true);
        let old_rng = debug_rng::get();
        crate::REBOOT_AUTO_SELECTION.set(run.request["experimental_auto_selection"] == "reboot");
        debug_rng::set(Some(rng));
        let source = run.request["path"].as_str();
        debug_trace::prepare_start(true, source, run.request.get("archive_member").is_some());
        debug_trace::begin(
            if restore.is_some() {
                "debug_checkpoint_restore"
            } else {
                "start"
            },
            &request,
        );
        crate::debug_diagnostics::begin(true,None);
        if restore.is_none(){crate::debug_diagnostics::operation("start",&Value::Null);}
        let mut candidate = None;
        // Candidate audio/material resources are isolated until the response is valid.
        let mut candidate_audio = ArchiveAudioCache::default();
        if restore.is_none() {
            crate::debug_step::reset_candidate();
            crate::debug_step::begin(self.describe(),run.request.clone(),run.fingerprint.clone());
        }
        let mut handled=crate::handle(request, &mut candidate, &mut candidate_audio);
        if restore.is_none(){crate::debug_step::end(&mut handled);}
        let changed_while_stepping=crate::debug_trace::source_invalid() || (restore.is_none() && crate::debug_step::is_tainted());
        let loaded = handled.and_then(|r| {
            if !changed_while_stepping && fingerprint(&run.request)? == run.fingerprint {
                Ok(r)
            } else {
                Err(err("source changed"))
            }
        });
        let mut actual_restore_view=Value::Null;
        let loaded = loaded.and_then(|mut r| {
            if restore.is_some(){actual_restore_view=r.clone();}
            if let Some(saved) = presentation.filter(|p| p.get("choices").is_some()) {
                let ids = |v: &Value| {
                    v["choices"]
                        .as_array()
                        .map(|rows| rows.iter().map(|row| row["id"].clone()).collect::<Vec<_>>())
                };
                if r["phase"] != "message" || ids(&r) != ids(saved) {
                    return Err(err("restored interaction changed"));
                }
                for field in ["message", "spans", "choices"] {
                    if !saved[field].is_null() {
                        r[field] = saved[field].clone();
                    }
                }
            }
            let mut meta = self.meta.clone();
            meta.run = Some(run.clone());
            self.save_meta(meta)?;
            Ok(r)
        });
        debug_trace::finish(loaded.is_ok());
        debug_trace::finish_start(loaded.is_ok());
        match loaded {
            Ok(mut r) => {
                // Resuming a checkpoint may construct presentation state; it must not consume upcoming game RNG.
                if restore.is_some() {
                    debug_rng::set(Some(rng));
                }
                *session = candidate;
                *audio = candidate_audio;
                self.update_work(path);
                self.generation = self.generation.wrapping_add(1);
                self.view = r.clone();
                self.source_tainted = false;
                if restore.is_some(){crate::debug_step::reset_trial();}
                self.source_warning_reported = false;
                self.last_auto = None;
                self.intervened = restore.is_some_and(|p| p.intervened);
                if let Some(p) = restore {
                    debug_trace::checkpoint_restored(&p.id, &p.trace);
                }
                if r["scenario_format"].is_null() {
                    r["scenario_format"] = json!(match session.as_ref() {
                        Some(Session::Next { .. }) => "NEXT",
                        Some(Session::Area(s)) if s.scene.wsn_files.is_some() => "WSN",
                        _ => "Classic",
                    });
                }
                if r["scenario_path"].is_null() {
                    r["scenario_path"] = run.request["path"].clone();
                }
                if r["archive_member"].is_null() && run.request.get("archive_member").is_some() {
                    r["archive_member"] = run.request["archive_member"].clone();
                    r["archive_revision"] = run.request["archive_revision"].clone();
                }
                if restore.is_some(){
                    crate::debug_diagnostics::restore_checkpoint(presentation.and_then(|p|p.get("_diagnostics")));
                    if let Some(point)=restore{crate::debug_diagnostics::note_point(&point.id);}
                    crate::debug_diagnostics::operation("restore",&Value::Null);
                    if let Ok(inn)=self.capture_inn(session){
                        let actual=crate::debug_diagnostics::comparison_values(&actual_restore_view,&inn);
                        crate::debug_diagnostics::compare(presentation.and_then(|p|p.get("_diagnostic_comparison")),&actual);
                    }
                }
                crate::debug_diagnostics::outcome(&r);
                crate::debug_diagnostics::finish(true);
                self.decorate_view(session, &mut r);
                Ok(r)
            }
            Err(e) => {
                crate::debug_diagnostics::finish(false);
                debug_rng::set(old_rng);
                Self::discard_work(&path);
                Err(e)
            }
        }
    }
    fn start(
        &mut self,
        mut req: Value,
        session: &mut Option<Session>,
        audio: &mut ArchiveAudioCache,
    ) -> Result<Value, String> {
        if req.get("inn_path").is_some() || req.get("edit_id").is_some() {
            return Err(err("arbitrary inn path rejected"));
        }
        req["command"] = json!("start");
        for field in ["environment_id", "debug_generation"] {
            req.as_object_mut().unwrap().remove(field);
        }
        let fp = fingerprint(&req)?;
        let run = Run {
            request: req.clone(),
            fingerprint: fp,
            engine: engine_revision()?,
        };
        let prep = read(&self.dir.join("prepared.json"))?;
        if digest(&prep) != self.meta.preparation_sha {
            return Err(err("corrupt preparation"));
        }
        let p = self.fresh_work(&prep)?;
        let rng = debug_rng::initial();
        crate::debug_cases::reset_coverage();
        let mut recorder = crate::debug_cases::Recording::new(req.clone(),run.fingerprint.clone(),run.engine.clone(),prep,rng);
        if crate::debug_step::enabled(){recorder.invalidate("step_debugging");}
        let result=self.run_candidate(req,p,run,rng,None,None,session,audio);
        if let Ok(view)=&result {
            self.recording=Some(recorder);
            if let Some(recording)=&mut self.recording{recording.start(view,session);}
        }else{self.recording=None;}
        result
    }
    fn restore(
        &mut self,
        req: &Value,
        session: &mut Option<Session>,
        audio: &mut ArchiveAudioCache,
    ) -> Result<Value, String> {
        let id = key(req, "checkpoint_id")?;
        let point: Point = decode(&read(&self.dir.join(format!("{id}.point")))?)?;
        if point.version != FORMAT
            || point.rng.version != 1
            || point.meta.id != id
            || point.run.engine != engine_revision()?
            || point.sha
                != digest(&encode(&(
                    &point.meta,
                    &point.run,
                    &point.rng,
                    &point.inn,
                    &point.presentation,
                ))?)
        {
            return Err(err("corrupt or incompatible checkpoint"));
        }
        if fingerprint(&point.run.request)? != point.run.fingerprint {
            return Err(err("source changed"));
        }
        let p = self.fresh_work(&encode(&point.inn)?)?;
        let mut request = point.run.request.clone();
        request["command"] = json!("resume");
        request.as_object_mut().unwrap().remove("path");
        self.run_candidate(
            request,
            p,
            point.run,
            point.rng,
            Some(&point.meta),
            Some(&point.presentation),
            session,
            audio,
        )
    }
    fn decorate(&self, v: &mut Value) {
        v["debug_environment"] = self.describe();
    }
    fn auto(&mut self, session: &Option<Session>, result: &mut Value) {
        if result.get("phase").is_none() {
            return;
        }
        self.view = result.clone();
        self.interaction = self.interaction.wrapping_add(1);
        let phase = result["phase"].as_str().unwrap_or("");
        let area = match session.as_ref() {
            Some(Session::Area(s)) => i64::from(s.scene.area_id),
            Some(Session::Next { session, .. }) => i64::from(session.debug_area_id()),
            None => -1,
        };
        if self.can_save(session) {
            let key = if phase == "message" || phase == "member_selection" {
                format!("{}:{}", phase, self.interaction)
            } else {
                format!("{}:{}:{}", phase, area, result["battle_round"])
            };
            if self.last_auto.as_ref() != Some(&key) {
                self.last_auto = Some(key);
                match self.save(session, phase, true) {
                    Ok(p) => result["debug_auto_checkpoint"] = json!(p),
                    Err(e) => result["debug_checkpoint_warning"] = json!(e),
                }
            }
        }
        self.decorate_view(session, result);
    }
}
pub(crate) fn engine_revision() -> Result<String, String> {
    static REVISION: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();
    REVISION
        .get_or_init(|| {
            let p = std::env::current_exe().map_err(io)?;
            Ok(digest(&read(&p)?))
        })
        .clone()
}

pub(crate) fn dispatch(
    req: Value,
    env: &mut Option<DebugEnvironment>,
    session: &mut Option<Session>,
    audio: &mut ArchiveAudioCache,
) -> Option<Result<Value, String>> {
    let cmd = req["command"].as_str().unwrap_or("");
    if req["version"].as_u64() != Some(crate::protocol::VERSION) {
        return None;
    }
    if cmd == "debug_environment" {
        return Some((|| {
            if session.is_some() || env.is_some() {
                return Err(err("connection already active"));
            }
            let root = root()?;
            match req["debug_action"].as_str() {
                Some("list") => {
                    let mut items = Vec::new();
                    for e in fs::read_dir(&root).map_err(io)? {
                        let e = e.map_err(io)?;
                        let id = e.file_name().to_string_lossy().into_owned();
                        if valid_id(&id) {
                            if let Ok((m, count)) = env_dir(&root, &id)
                                .and_then(|p| Ok((meta_at(&p)?, point_count(&p)?)))
                            {
                                items.push(json!({"environment_id":id,"name":m.name,"created":m.created,"has_run":m.run.is_some(),"point_count":count}));
                            }
                        }
                    }
                    Ok(json!({"environments":items}))
                }
                Some("delete") => delete_environment(&root, &req),
                Some("create") => {
                    let name = req["name"]
                        .as_str()
                        .filter(|s| {
                            !s.trim().is_empty()
                                && s.chars().count() <= 80
                                && !s.chars().any(char::is_control)
                        })
                        .ok_or_else(|| err("invalid name"))?
                        .to_owned();
                    let source = PathBuf::from(
                        req["source_path"]
                            .as_str()
                            .ok_or_else(|| err("missing preparation inn"))?,
                    );
                    let source = if req.get("edit_id").is_some() {
                        crate::inn::edit::route(
                            "inn_get",
                            &json!({"inn_path":source,"edit_id":req["edit_id"]}),
                        )?
                    } else {
                        source
                    };
                    let source = source.canonicalize().map_err(io)?;
                    if source.starts_with(&root) {
                        return Err(err("source must be a normal preparation inn"));
                    }
                    let (inn, state) = Inn::open(&source, None)?;
                    if !inn.exists() || !state.has_party() {
                        return Err(err("preparation inn requires party"));
                    }
                    let bytes = inn.debug_baseline(None)?;
                    let id = id();
                    let dir = root.join(&id);
                    fs::create_dir(&dir).map_err(io)?;
                    let meta = Meta {
                        version: FORMAT,
                        name,
                        created: now(),
                        preparation_sha: digest(&bytes),
                        run: None,
                    };
                    write_new(&dir.join("prepared.json"), &bytes)?;
                    write_new(&dir.join("environment.json"), &encode(&meta)?)?;
                    let opened = DebugEnvironment::open(id, dir)?;
                    let mut r = opened.describe();
                    r["prepared_inn"] = crate::inn::manage(
                        "inn_get",
                        &json!({"inn_path":opened.dir.join("prepared.json")}),
                    )?;
                    *env = Some(opened);
                    Ok(r)
                }
                Some("open") => {
                    let id = key(&req, "environment_id")?;
                    let dir = env_dir(&root, &id)?;
                    let opened = DebugEnvironment::open(id, dir)?;
                    let mut r = opened.describe();
                    r["prepared_inn"] = crate::inn::manage(
                        "inn_get",
                        &json!({"inn_path":opened.dir.join("prepared.json")}),
                    )?;
                    *env = Some(opened);
                    Ok(r)
                }
                _ => Err(err("invalid environment action")),
            }
        })());
    }
    let Some(e) = env.as_mut() else {
        return matches!(cmd,"debug_checkpoint"|"debug_step"|"debug_diagnostics"|"debug_battle").then(|| Err(err("no debug environment")));
    };
    if cmd == "hello" {
        return None;
    }
    Some((|| {
        e.verify(&req)?;
        if req.get("inn_path").is_some() || req.get("edit_id").is_some() {
            return Err(err("arbitrary inn path rejected"));
        }
        if cmd == "debug_case" {
            return match req["debug_action"].as_str(){
                Some("status")=>Ok(e.recording.as_ref().map_or(json!({"available":false}),|r|r.status())),
                Some("save")=>{let valid=e.check_source();e.recording.as_ref().ok_or("debug case: no recording")?.save(&req,valid)},
                Some("cycle")=>{
                    if !e.check_source(){
                        if let Some(recording)=&mut e.recording{recording.invalidate("source_changed");}
                        return Err(err("source changed"));
                    }
                    if !e.can_save(session)||crate::debug_step::enabled(){return Err(err("current interaction cannot be saved"));}
                    let run=e.meta.run.clone().ok_or("debug case: no trial")?;
                    let work=e.work.clone().ok_or("debug case: no working inn")?;
                    let before=e.view.clone();
                    let result=crate::debug_cases::cycle(&run.request,&work,&before,session,audio);
                    let verified=e.check_source()&&!crate::debug_trace::source_invalid()&&!crate::debug_step::is_tainted();
                    if !verified{e.source_tainted=true;}
                    if let Some(recording)=&mut e.recording{
                        if !verified{recording.invalidate("source_changed");}
                        else if result.is_err(){recording.invalidate("resume_failed");}
                        else if let Ok(r)=&result{recording.record(&json!({"command":"cycle"}),&before,r,session);}
                    }
                    let mut r=result?;e.auto(session,&mut r);Ok(r)
                }
                _=>Err("debug case: invalid recording action".into())
            };
        }
        if cmd=="debug_battle" {
            if req["debug_action"]=="round_point" {
                let instance=req["battle_instance"].as_u64().ok_or("debug diagnostics: invalid battle instance")?;
                let target=req["round"].as_i64().filter(|n|*n>=1).ok_or("debug diagnostics: invalid round")?;
                let point=e.points()?.into_iter().filter(|p|p.phase=="battle"&&crate::debug_diagnostics::has_point(&p.id)&&p.location["battle_instance"]==instance&&p.location["round"].as_i64().is_some_and(|n|n<=target))
                    .max_by_key(|p|(p.location["round"].as_i64().unwrap_or(0),p.order));
                return Ok(json!({"checkpoint":point,"exact":point.as_ref().is_some_and(|p|p.location["round"]==target)}));
            }
            if e.view["phase"]!="battle"||!e.can_save(session){return Err(err("current interaction cannot be saved"));}
            let (instance,battle,round)=crate::debug_diagnostics::battle_identity().ok_or("debug diagnostics: no battle identity")?;
            let runtime=match session.as_ref(){
                Some(Session::Area(s))=>s.battle.as_ref(),
                Some(Session::Next{session,..})=>Some(session),
                None=>None
            }.ok_or("debug diagnostics: no battle")?;
            let mut options=runtime.diagnostic_battle_options()?;
            options["battle_instance"]=json!(instance);options["battle_id"]=json!(battle);options["round"]=json!(round);options["order_generation"]=json!(e.generation);
            return match req["debug_action"].as_str(){
                Some("read")=>Ok(options),
                Some("clear")=>{
                    if req["battle_instance"]!=instance||req["round"]!=round{return Err("debug diagnostics: stale battle".into());}
                    crate::debug_diagnostics::begin(false,None);crate::debug_diagnostics::clear_overrides();crate::debug_diagnostics::finish(true);Ok(json!({"cleared":true}))
                }
                Some("set")=>{
                    if req["order_generation"].as_u64()!=Some(e.generation){return Err("debug diagnostics: stale order generation".into());}
                    if req["battle_instance"]!=instance||req["battle_id"]!=battle||req["round"]!=round{return Err("debug diagnostics: stale battle".into());}
                    if !options["options"].as_array().is_some_and(|a|a.iter().any(|o|o["actor"]==req["actor"]&&o["hand_index"]==req["hand_index"]&&o["card"]==req["card"]&&o["targets"].as_array().is_some_and(|t|t.contains(&req["target"])))){return Err("debug diagnostics: invalid action".into());}
                    let pre=e.save(session,"Before battle intervention",false)?;
                    crate::debug_diagnostics::begin(false,None);
                    crate::debug_diagnostics::operation("debug_battle_set",&req);
                    crate::debug_diagnostics::set_override(json!({"actor":req["actor"],"hand_index":req["hand_index"],"card":req["card"],"target":req["target"],"checkpoint":pre.id}));
                    crate::debug_diagnostics::finish(true);
                    e.intervened=true;
                    if let Some(recording)=&mut e.recording{recording.invalidate("manual_intervention");}
                    Ok(json!({"accepted":true,"checkpoint":pre.id}))
                }
                _=>Err("debug diagnostics: invalid battle action".into())
            };
        }
        if cmd == "debug_diagnostics" {
            return match req["debug_action"].as_str(){
                Some("read")=>crate::debug_diagnostics::read(&req),
                Some("report")=>crate::debug_diagnostics::report(&req),
                Some("origin")=>crate::debug_diagnostics::read_origin(&req),
                _=>Err("debug diagnostics: invalid action".into()),
            };
        }
        if cmd == "debug_step" {
            let result=crate::debug_step::command(&req);
            // Status and rejected requests do not change the recording. A
            // successful enable is a debugging intervention even without a stop.
            if result.is_ok() && req["debug_action"]=="configure" && crate::debug_step::enabled(){
                if let Some(recording)=&mut e.recording{recording.invalidate("step_debugging");}
                crate::debug_trace::enable();
            }
            return result;
        }
        if cmd == "debug_trace_set" && req["enabled"]==false && crate::debug_step::enabled(){
            return Err(err("stepping requires trace"));
        }
        if cmd == "debug_checkpoint" {
            // Also latch changes discovered by an explicit list/save/restore
            // request, even if the user later reverts the edited files.
            let verified = e.check_source();
            return match req["debug_action"].as_str() {
                Some("variables") => e.variables(session),
                Some("intervene") => {let result=e.intervene(&req,session,audio);if result.is_ok(){if let Some(recording)=&mut e.recording{recording.invalidate("manual_intervention");}}result},
                Some("list") => {
                    let points = e.listed_points()?;
                    Ok(
                        json!({"debug_environment":e.describe(),"checkpoints":points,"can_save":verified&&e.can_save(session),"can_edit_variables":verified&&e.can_edit(session),"source_verified":verified,"source_tainted":e.source_tainted}),
                    )
                }
                Some("save") => {
                    let name = req["name"]
                        .as_str()
                        .filter(|s| {
                            !s.trim().is_empty()
                                && s.chars().count() <= 80
                                && !s.chars().any(char::is_control)
                        })
                        .ok_or_else(|| err("invalid name"))?;
                    Ok(json!({"checkpoint":e.save(session,name,false)?}))
                }
                Some("restore") => {let result=e.restore(&req,session,audio);if result.is_ok(){if let Some(recording)=&mut e.recording{recording.invalidate("checkpoint_restore");}}result},
                Some("restart") => {
                    let mut request = e
                        .meta
                        .run
                        .as_ref()
                        .ok_or_else(|| err("no trial"))?
                        .request
                        .clone();
                    request.as_object_mut().unwrap().remove("scenario_version");
                    crate::debug_step::reset_trial();
                    let mut r = e.start(request, session, audio)?;
                    e.auto(session, &mut r);
                    Ok(r)
                }
                Some("delete") => {
                    let id = key(&req, "checkpoint_id")?;
                    let path = e.dir.join(format!("{id}.point"));
                    safe_meta(&path)?;
                    fs::remove_file(path).map_err(io)?;
                    Ok(json!({"deleted":true}))
                }
                _ => Err(err("invalid checkpoint action")),
            };
        }
        if cmd == "start" {
            if e.work.is_some() {
                return Err(err("use restart or restore"));
            }
            let mut result = e.start(req.clone(), session, audio)?;
            e.auto(session, &mut result);
            return Ok(result);
        }
        // Dedicated connection only: no inn mutation, export, import, skin management or path redirection.
        if !matches!(
            cmd,
            "click"
                | "choose"
                | "ack_wait"
                | "ack_capture"
                | "ack_effect_booster_frame"
                | "scenario_material"
                | "effect_booster_image"
                | "numeric_snapshot"
                | "inspect_member"
                | "set_battle_action"
                | "start_battle_round"
                | "escape_battle"
                | "equip_skill"
                | "unequip_skill"
                | "use_skill"
                | "equip_item"
                | "unequip_item"
                | "use_item"
                | "open_camp"
                | "close_camp"
                | "adventure_inventory"
                | "adventure_rename_party"
                | "finish_skill_moves"
                | "save_adventure"
                | "suspend"
                | "accept_defeat"
                | "debug_trace_set"
                | "debug_trace_read"
                | "debug_trace_location"
                | "skin_background"
        ) {
            return Err(err("command not allowed in debug connection"));
        }
        if matches!(cmd, "save_adventure" | "suspend") {
            let p = e.save(
                session,
                if cmd == "suspend" {
                    "\u{4e2d}\u{65ad}"
                } else {
                    "\u{30bb}\u{30fc}\u{30d6}"
                },
                false,
            )?;
            if let Some(recording)=&mut e.recording{recording.invalidate("debug_checkpoint_save_or_suspend");}
            if cmd == "suspend" {
                crate::debug_diagnostics::begin(false,None);
                crate::debug_diagnostics::operation("suspend",&req);
                crate::debug_diagnostics::outcome(&json!({"phase":"suspended","finished":true}));
                crate::debug_diagnostics::finish(true);
                *session = None;
                e.view = Value::Null;
                debug_rng::set(None);
            }
            return Ok(
                json!({"adventure_saved":true,"finished":cmd=="suspend","phase":if cmd=="suspend"{Some("suspended")}else{None},"checkpoint":p,"debug_environment":e.describe()}),
            );
        }
        let trace = matches!(
            cmd,
            "click"
                | "choose"
                | "ack_wait"
                | "ack_capture"
                | "ack_effect_booster_frame"
                | "start_battle_round"
                | "escape_battle"
                | "use_skill"
                | "use_item"
                | "accept_defeat"
                | "open_camp"
                | "close_camp"
        );
        if trace {
            debug_trace::begin(cmd, &req);
        }
        let old_rng = debug_rng::get();
        if let Some(run) = &e.meta.run {
            crate::REBOOT_AUTO_SELECTION
                .set(run.request["experimental_auto_selection"] == "reboot");
        }
        // Check before and after every command that can load scenario
        // definitions or change gameplay, even if no checkpoint is due.
        let reads_source = !matches!(
            cmd,
            "numeric_snapshot"
                | "inspect_member"
                | "adventure_inventory"
                | "debug_trace_set"
                | "debug_trace_read"
                | "debug_trace_location"
        );
        if reads_source {
            e.check_source();
        }
        if let Some(run)=&e.meta.run {
            crate::debug_step::begin(e.describe(),run.request.clone(),run.fingerprint.clone());
            if e.source_tainted { crate::debug_step::source_changed(); }
        }
        let diagnostic = !matches!(cmd,"debug_trace_set"|"debug_trace_read"|"debug_trace_location"|"numeric_snapshot"|"adventure_inventory"|"inspect_member"|"skin_background");
        if diagnostic {crate::debug_diagnostics::begin(false,None);crate::debug_diagnostics::operation(cmd,&req);}
        let mut result = crate::handle(req.clone(), session, audio);
        crate::debug_step::end(&mut result);
        if crate::debug_step::is_tainted() || crate::debug_trace::source_invalid(){e.source_tainted=true;}
        if reads_source {
            e.check_source();
        }
        if result.is_err()
            || matches!(
                cmd,
                "scenario_material"
                    | "effect_booster_image"
                    | "numeric_snapshot"
                    | "inspect_member"
                    | "adventure_inventory"
                    | "debug_trace_set"
                    | "debug_trace_read"
                    | "debug_trace_location"
            )
        {
            debug_rng::set(old_rng);
        }
        if trace {
            debug_trace::finish(result.is_ok());
        }
        if diagnostic {
            if matches!(cmd,"scenario_material"|"effect_booster_image"){
                let kind=req["kind"].as_str().unwrap_or("image");
                let path=req["path"].as_str().unwrap_or("");
                let reason=match &result{
                    Err(_)=>Some("read_failed"),
                    Ok(r) if r["image"].as_array().is_some_and(Vec::is_empty)||(
                        r["data_base64"].as_str()==Some("")&&r["file_path"].is_null())=>Some("missing"),
                    _=>None
                };
                if let Some(reason)=reason{crate::debug_diagnostics::warning(kind,path,reason);}
            }
            if let Ok(r)=&result{
                if !matches!(cmd,"scenario_material"|"effect_booster_image"){ match session.as_ref(){
                    Some(Session::Area(s))=>{if let Some(b)=&s.battle{b.diagnostic_observe();}else if r["finished"]==true||s.terminal {s.inn_state.diagnostic_observe("operation",None);}else{s.inn_state.diagnostic_observe_live("operation",None,&s.scene.party_beasts);}},
                    Some(Session::Next{session,..})=>session.diagnostic_observe(),
                    None=>{}
                }}
                crate::debug_diagnostics::outcome(r);
            }
            crate::debug_diagnostics::finish(result.is_ok()||matches!(cmd,"scenario_material"|"effect_booster_image"));
        }
        let mut r = result?;
        if let Some(recording)=&mut e.recording{
            if crate::debug_cases::gameplay(cmd){recording.record(&req,&e.view,&r,session);}
        }
        if !matches!(
            cmd,
            "scenario_material"
                | "effect_booster_image"
                | "numeric_snapshot"
                | "inspect_member"
                | "adventure_inventory"
                | "debug_trace_set"
                | "debug_trace_read"
                | "debug_trace_location"
                | "set_battle_action"
        ) {
            e.auto(session, &mut r);
        }
        if cmd == "set_battle_action" && r.get("phase").is_some() {
            e.view = r.clone();
            e.decorate_view(session, &mut r);
        }
        Ok(r)
    })())
}
impl Drop for DebugEnvironment {
    fn drop(&mut self) {
        if let Some(p) = self.work.take() {
            Self::discard_work(&p);
        }
        debug_rng::set(None);
        crate::debug_diagnostics::clear();
    }
}
