use super::*;
use crate::scenario_runtime::search;
use std::collections::VecDeque;

const PAGE_BYTES: usize = 1024 * 1024;
const FRAGMENT_BYTES: usize = 256 * 1024;
const MAX_RECORDS: usize = 32;
const INDEX_KINDS: [&str; 2] = ["definitions", "terms"];

thread_local! { static ACTIVE_PAGES: RefCell<Option<PageScan>> = const { RefCell::new(None) }; }

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Counts {
    pub(super) indexed: usize,
    pub(super) index_reused: usize,
    pub(super) unconfirmed: usize,
}

#[derive(Default, Clone)]
struct Progress {
    processed: usize,
    parsed: usize,
    reused: usize,
    counts: Counts,
    persistent: bool,
}

#[derive(Default)]
struct Page {
    records: Vec<Value>,
    fragments: Vec<Value>,
    remove: Vec<Value>,
    errors: Vec<String>,
    snapshot_done: bool,
    complete: bool,
    progress: Progress,
}

struct PageScan {
    id: u64,
    sequence: u64,
    cursor: Option<u64>,
    snapshot_done: bool,
    complete: bool,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Page>,
    progress: Progress,
}
impl Drop for PageScan {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Release); }
}
impl PageScan {
    fn response(&mut self, page: Page) -> Value {
        self.progress = page.progress;
        self.snapshot_done |= page.snapshot_done;
        self.complete |= page.complete;
        let seq = self.sequence;
        self.sequence += 1;
        self.cursor = (!self.snapshot_done).then_some(self.sequence);
        let p = &self.progress;
        let mut value = json!({
            "scan_id":self.id,"generation":self.id,"sequence":seq,
            "snapshot_done":self.snapshot_done,"complete":self.complete,
            "records":page.records,"fragments":page.fragments,"remove":page.remove,
            "scenarios":[],"upsert":[],"errors":page.errors,
            "processed":p.processed,"parsed":p.parsed,"reused":p.reused,
            "indexed":p.counts.indexed,"index_reused":p.counts.index_reused,
            "unconfirmed":p.counts.unconfirmed,"persistent":p.persistent
        });
        if let Some(cursor) = self.cursor { value["cursor"] = json!(cursor); }
        value
    }
    fn next(&mut self, wait_ms: u64) -> Result<Value,String> {
        let received = self.receiver.recv_timeout(Duration::from_millis(wait_ms)).map_err(|e|
            match e { mpsc::RecvTimeoutError::Timeout => mpsc::TryRecvError::Empty,
                mpsc::RecvTimeoutError::Disconnected => mpsc::TryRecvError::Disconnected });
        let page = match received {
            Ok(page) => page,
            Err(mpsc::TryRecvError::Empty) => Page { progress: self.progress.clone(), ..Page::default() },
            Err(mpsc::TryRecvError::Disconnected) if !self.complete =>
                return Err("scenario scan stopped before completion".into()),
            Err(mpsc::TryRecvError::Disconnected) =>
                Page { progress: self.progress.clone(), snapshot_done: true, complete: true, ..Page::default() },
        };
        Ok(self.response(page))
    }
}

pub(super) fn clear() { ACTIVE_PAGES.with_borrow_mut(|a| *a = None); }

pub(super) fn poll(req: &Value) -> Option<Result<Value, String>> {
    let id = match get_id(req) { Ok(id) => id, Err(e) => return Some(Err(e)) };
    ACTIVE_PAGES.with_borrow_mut(|a| {
        let scan = a.as_mut().filter(|scan| scan.id == id)?;
        let supplied = req.get("cursor");
        if supplied.map(Value::as_u64) != scan.cursor.map(Some) {
            return Some(Err("invalid scenario scan cursor".into()));
        }
        Some(scan.next(if scan.snapshot_done { 40 } else { 200 }))
    })
}
pub(super) fn cancel(id: u64) {
    ACTIVE_PAGES.with_borrow_mut(|a| {
        if a.as_ref().is_some_and(|s| s.id == id) { *a = None; }
    });
}

struct Snapshot {
    version: String,
    poster_version: String,
    kinds: HashSet<String>,
}
struct IndexValue {
    stamp: String,
    value: Value,
}

fn key(kind: &str, path: &str, member: Option<&str>) -> String {
    serde_json::to_string(&(kind, path, member)).expect("index key")
}
fn valid_index(kind: &str, value: &Value) -> bool {
    value["partial"] == false && match kind {
        "definitions" => value["cards"].is_array() && value["people"].is_array(),
        "terms" => value["fields"].is_object() && value["relations"].is_object(),
        _ => false,
    }
}
fn read_index(store: &Store, kind: &str, path: &str, member: Option<&str>,
    stamp: Option<&str>, source_stamp: Option<&str>) -> Option<IndexValue>
{
    let key = key(kind, path, member);
    let (saved_stamp, result): (String, String) = if let Some(stamp) = stamp {
        store.0.query_row("SELECT stamp,result FROM informant WHERE key=?1 AND stamp=?2",
            params![key, stamp], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten()?
    } else {
        // Only entries previously associated with this exact poster edition
        // qualify for unvalidated use. Old rows are migrated after checking the source.
        store.0.query_row("SELECT i.stamp,i.result FROM informant i JOIN informant_links l ON l.key=i.key AND l.stamp=i.stamp WHERE i.key=?1 AND l.source_stamp=?2",
            params![key, source_stamp?], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten()?
    };
    if !saved_stamp.starts_with("informant-2:") { return None; }
    let value = serde_json::from_str::<Value>(&result).ok()?;
    valid_index(kind, &value).then_some(IndexValue { stamp: saved_stamp, value })
}

fn write_indexes(store: &Store, path: &str, source_stamp: &str,
    rows: &[(String, String, Option<Value>)], invalid: &[String]) -> rusqlite::Result<()> {
    let tx = store.0.unchecked_transaction()?;
    for key in invalid {
        tx.execute("DELETE FROM informant_links WHERE key=?1", [key])?;
        tx.execute("DELETE FROM informant WHERE key=?1", [key])?;
    }
    for (key, stamp, result) in rows {
        if let Some(value) = result {
            let text = value.to_string();
            tx.execute("INSERT INTO informant(key,stamp,result) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET stamp=excluded.stamp,result=excluded.result",
                params![key,stamp,text])?;
        }
        tx.execute("INSERT INTO informant_links(key,source_path,source_stamp,stamp) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET source_path=excluded.source_path,source_stamp=excluded.source_stamp,stamp=excluded.stamp",
            params![key,path,source_stamp,stamp])?;
    }
    tx.commit()
}

/// A bounded page writer. No page is more than 32 work records or about 1 MiB.
pub(super) struct Pages {
    kinds: Vec<String>,
    inn: Option<search::SearchParty>,
    tx: mpsc::SyncSender<Page>,
    cancel: Arc<AtomicBool>,
    page: Page,
    bytes: usize,
    next_fragment: u64,
    warm: HashMap<(String,Option<String>), Snapshot>,
    pub(super) counts: Counts,
    persistent: bool,
}

impl Pages {
    pub(super) fn storage_failed(&mut self) { self.persistent=false; }
    fn live(&self) -> bool { !self.cancel.load(Ordering::Acquire) }
    fn flush(&mut self, snapshot_done: bool, complete: bool) -> bool {
        self.page.snapshot_done = snapshot_done;
        self.page.complete = complete;
        self.page.progress.counts = self.counts;
        self.page.progress.persistent = self.persistent;
        let mut next = Page::default();
        next.progress = self.page.progress.clone();
        self.bytes = 0;
        self.tx.send(std::mem::replace(&mut self.page, next)).is_ok()
    }
    fn record(&mut self, record: Value) -> bool {
        let serialized = record.to_string();
        if serialized.len() >= PAGE_BYTES - 4096 {
            if !self.page.records.is_empty() || !self.page.remove.is_empty() {
                if !self.flush(false, false) { return false; }
            }
            let mut chunks = Vec::new();
            let mut start = 0;
            while start < serialized.len() {
                let mut end = (start + FRAGMENT_BYTES).min(serialized.len());
                while !serialized.is_char_boundary(end) { end -= 1; }
                chunks.push(&serialized[start..end]);
                start = end;
            }
            let id = self.next_fragment.to_string();
            self.next_fragment += 1;
            let count = chunks.len();
            for (index, data) in chunks.into_iter().enumerate() {
                if !self.live() { return false; }
                self.page.fragments.push(json!({"id":id,"index":index,"count":count,"data":data}));
                if !self.flush(false, false) { return false; }
            }
            return true;
        }
        if self.page.records.len() >= MAX_RECORDS || self.bytes + serialized.len() >= PAGE_BYTES - 4096 {
            if !self.flush(false, false) { return false; }
        }
        self.bytes += serialized.len() + 1;
        self.page.records.push(record);
        true
    }
    fn index_response(&self, kind: &str, path: &Path, mut value: Value, cached: bool) -> Value {
        value["cached"] = json!(cached);
        if kind == "definitions" {
            if let Some(party) = &self.inn { party.decorate(&mut value, path); }
        }
        value
    }
    fn allowed(work: &Work, party: Option<&Party>) -> bool {
        let Ok(poster) = &work.poster else { return false; };
        if let Some(party) = party {
            let type_matches = match (&poster.skin_type,&party.skin) { (Some(a),Some(b)) => a==b, _=>true };
            type_matches && (poster.required_coupons.is_empty() || poster.required_coupon_count<=0 ||
                poster.required_coupons.iter().filter(|c|party.coupons.contains(*c)).count() >= poster.required_coupon_count as usize)
        } else { poster.required_coupon_count <= 0 || poster.required_coupons.is_empty() }
    }
    fn record_base(path: &str, work: &Work, file: &CachedFile, party: Option<&Party>, version: &str) -> Value {
        let mut value = identity(path, work);
        if let Some(revision) = &work.revision { value["archive_revision"] = json!(revision); }
        value["version"] = json!(version);
        value["poster_version"] = json!(poster_version(file));
        value["poster"] = row(path, work, party);
        if work.poster.is_ok() && !Self::allowed(work,party) { value["denied"] = json!(true); }
        value
    }
    pub(super) fn snapshot(&mut self, store: Option<&Store>, warm: &HashMap<String, CachedFile>, party: Option<&Party>) -> bool {
        let mut sources: Vec<_> = warm.iter().collect();
        sources.sort_by(|a,b| a.0.cmp(b.0));
        for (path, file) in sources {
            for work in &file.works {
                if !self.live() { return false; }
                let mut indexes = Vec::new();
                for kind in self.kinds.iter().filter(|_|Self::allowed(work,party)) {
                    if let Some(saved) = store.and_then(|s| read_index(s, kind, path, work.member.as_deref(), None, Some(&file.stamp))) {
                        // An archive can be replaced without altering its length or mtime.
                        // Never attach an older internal revision to a newer poster.
                        if file.source_revision.as_ref().or(work.revision.as_ref())
                            .is_some_and(|revision| saved.stamp != format!("informant-2:{revision}")) { continue; }
                        indexes.push((kind.clone(), saved));
                    }
                }
                // Never combine internal fields from different editions.
                let version = indexes.first().map(|(_,v)| v.stamp.clone())
                    .unwrap_or_else(|| poster_version(file));
                let mut record = Self::record_base(path, work, file, party, &version);
                let mut kinds = HashSet::new();
                for (kind, saved) in indexes {
                    if saved.stamp != version { continue; }
                    record[&kind] = self.index_response(&kind, Path::new(path), saved.value, true);
                    kinds.insert(kind);
                }
                self.warm.insert((path.clone(),work.member.clone()), Snapshot {
                    version, poster_version: poster_version(file), kinds,
                });
                if !self.record(record) { return false; }
            }
        }
        self.flush(true, false)
    }

    pub(super) fn indexes(&mut self, store: Option<&Store>, path: &str, file: &CachedFile, party: Option<&Party>, force: bool, poster_changed: bool) {
        // The source stamp for expanded resources is shared across both kinds.
        let target = Path::new(path);
        let first = file.works.iter().find(|w| Self::allowed(w,party));
        let first_req = first.map(|w| row(path,w,party)).unwrap_or_default();
        let stamp = if self.kinds.is_empty() || first.is_none() { None }
                    else if let Some(revision) = &file.source_revision { Some(Ok(format!("informant-2:{revision}"))) }
                    else { Some(informant_stamp(target, &first_req)) };
        let mut writes = Vec::new();
        let mut any_parsed = false;
        let mut invalid = Vec::new();
        let mut results = VecDeque::new();
        let mut buffered_bytes = 0usize;
        const SOURCE_INDEX_BYTES: usize = 64*1024*1024;
        for work in &file.works {
            if !self.live() { return; }
            let old = self.warm.remove(&(path.to_owned(),work.member.clone()));
            let poster_version = poster_version(file);
            let mut version = poster_version.clone();
            let mut desired = HashSet::new();
            let mut errors = Vec::new();
            let mut payloads = Vec::new();
            let mut parsed = false;
            let mut reused = false;
            let mut unconfirmed = false;
            if !self.kinds.is_empty() && (Self::allowed(work,party) || work.poster.is_err()) {
                if let (Ok(_), Some(Ok(s))) = (&work.poster, &stamp) {
                    version = s.clone();
                    let req = row(path,work,party);
                    // Lazily open the archive once per work. The shared archive
                    // stage in scenario_archive is retained for adjacent members.
                    let mut mounted = None;
                    for kind in &self.kinds {
                        if !self.live() { return; }
                        let k = key(kind,path,work.member.as_deref());
                        if buffered_bytes >= SOURCE_INDEX_BYTES {
                            invalid.push(k);
                            errors.push(format!("{kind}: source index size limit"));
                            unconfirmed = true;
                            continue;
                        }
                        let cached = (!force).then(|| store.and_then(|db| read_index(db,kind,path,work.member.as_deref(),Some(s),None))).flatten();
                        let (value, was_cached) = if let Some(value) = cached {
                            reused = true;
                            (Ok(value.value), true)
                        } else {
                            parsed = true;
                            let archive = mounted.get_or_insert_with(|| scenario_archive::request(target, &req));
                            let parsed = archive.as_ref().map_err(Clone::clone).and_then(|archive|
                                if kind == "definitions" {
                                    search::definitions(archive.as_ref().map_or(target, |w| w.path()), None)
                                } else { search::terms(archive.as_ref().map_or(target, |w| w.path())) });
                            (parsed, false)
                        };
                        match value {
                            Ok(value) => {
                                let estimated = value.to_string().len();
                                if buffered_bytes.saturating_add(estimated) > SOURCE_INDEX_BYTES {
                                    invalid.push(k);
                                    errors.push(format!("{kind}: source index size limit"));
                                    buffered_bytes = SOURCE_INDEX_BYTES;
                                    unconfirmed = true;
                                    continue;
                                }
                                // Only retained data contribute to the source buffer; unchanged
                                // rows need not be cloned or serialized into another page.
                                if valid_index(kind,&value) {
                                    desired.insert(kind.clone());
                                    if !was_cached || old.as_ref().is_none_or(|o|o.version!=*s || !o.kinds.contains(kind)) {
                                        if !was_cached { buffered_bytes += estimated; }
                                        writes.push((k,s.clone(),(!was_cached).then_some(value.clone())));
                                    }
                                } else {
                                    unconfirmed = true;
                                    invalid.push(k);
                                    errors.push(format!("{kind}: incomplete index"));
                                }
                                let send = force || !was_cached || old.as_ref().is_none_or(|o| o.version != version || !o.kinds.contains(kind));
                                if send {
                                    buffered_bytes = buffered_bytes.saturating_add(estimated);
                                    payloads.push((kind.clone(), self.index_response(kind,target,value,was_cached)));
                                }
                            }
                            Err(e) => {
                                unconfirmed = true;
                                invalid.push(k);
                                errors.push(format!("{kind}: {e}"));
                            }
                        }
                    }
                } else {
                    unconfirmed = true;
                    errors.push(stamp.as_ref().and_then(|v|v.as_ref().err()).cloned().unwrap_or_else(|| "scenario unavailable".into()));
                    invalid.extend(self.kinds.iter().map(|kind|key(kind,path,work.member.as_deref())));
                }
            }
            if parsed { self.counts.indexed += 1; any_parsed = true; }
            else if reused && !unconfirmed { self.counts.index_reused += 1; }
            if unconfirmed { self.counts.unconfirmed += 1; }
            let changed = force || poster_changed || old.as_ref().is_none_or(|o| o.poster_version != poster_version || o.version != version);
            let mut record = Self::record_base(path,work,file,party,&version);
            let invalidated: Vec<_> = old.iter().flat_map(|o| o.kinds.iter())
                .filter(|kind| !desired.contains(*kind)).cloned().collect();
            if !invalidated.is_empty() { record["invalidated"] = json!(invalidated); }
            if !errors.is_empty() { record["errors"] = json!(errors); }
            for (kind,value) in payloads { record[&kind] = value; }
            if changed || record.get("invalidated").is_some() || record.get("errors").is_some()
                || self.kinds.iter().any(|kind|record.get(kind).is_some()) {
                results.push_back(record);
            }
        }
        // Detect changes while parsing before recording any complete index.
        let stable = (!any_parsed || stamp.as_ref().is_none_or(|s| s.as_ref().is_ok_and(|s| informant_stamp(target,&first_req).ok().as_ref() == Some(s))))
            && crate::scenario_catalog::stamp(target).ok().as_ref() == Some(&file.stamp);
        if !stable {
            if self.kinds.is_empty() { return; }
            results.clear();
            writes.clear();
            for work in &file.works {
                let mut record = Self::record_base(path,work,file,party,&poster_version(file));
                record["invalidated"] = json!(self.kinds);
                record["errors"] = json!(["scenario changed during indexing; retry"]);
                results.push_back(record);
                invalid.extend(self.kinds.iter().map(|kind|key(kind,path,work.member.as_deref())));
                self.counts.unconfirmed += 1;
            }
        }
        if !writes.is_empty() || !invalid.is_empty() {
            if store.is_none_or(|db| {
                let attempt = write_indexes(db,path,&file.stamp,&writes,&invalid);
                if attempt.as_ref().is_err_and(|e| is_full(e)) && db.reclaim_search() {
                    write_indexes(db,path,&file.stamp,&writes,&invalid).is_err()
                } else { attempt.is_err() }
            }) { self.persistent = false; }
        }
        while let Some(record) = results.pop_front() {
            if !self.record(record) { break; }
        }
    }
    pub(super) fn source_failed(&mut self, path: &str, file: &CachedFile, party: Option<&Party>, error: &str) {
        for work in &file.works {
            self.warm.remove(&(path.to_owned(),work.member.clone()));
            self.counts.unconfirmed += 1;
            let mut record = Self::record_base(path,work,file,party,&poster_version(file));
            record["invalidated"] = json!(self.kinds);
            record["errors"] = json!([error]);
            if !self.record(record) { return; }
        }
    }

    pub(super) fn publish(&mut self, delta: &mut Delta, complete: bool) -> bool {
        self.page.progress.processed = delta.processed;
        self.page.progress.parsed = delta.parsed;
        self.page.progress.reused = delta.reused;
        for row in delta.remove.drain(..) {
            let size = row.to_string().len()+1;
            if self.bytes+size >= PAGE_BYTES-4096 || self.page.remove.len() >= MAX_RECORDS {
                if !self.flush(false,false) { return false; }
            }
            self.bytes += size;
            self.page.remove.push(row);
        }
        self.page.errors.append(&mut delta.errors);
        if self.page.records.is_empty() && self.page.fragments.is_empty() && self.page.remove.is_empty()
            && self.page.errors.is_empty() && !complete && delta.processed % (BATCH*4) != 0 { return true; }
        self.flush(false,complete)
    }
}

pub(super) fn begin(req: &Value, id: u64, store: Option<Store>, root: Option<String>, additional: Vec<String>,
    changed_paths: HashSet<String>, warm: HashMap<String,CachedFile>, inn: Option<&inn::InnState>) -> Result<Value,String>
{
    let mut kinds: Vec<String> = serde_json::from_value(req["cache_kinds"].clone()).map_err(|_|"cache_kinds must be an array")?;
    if kinds.iter().any(|k| k != "poster" && !INDEX_KINDS.contains(&k.as_str())) { return Err("invalid cache kind".into()); }
    kinds.retain(|k| k != "poster");
    kinds.sort(); kinds.dedup();
    if let Some(priority) = req.get("priority_kind") {
        let priority = priority.as_str().ok_or("invalid priority_kind")?;
        if priority != "poster" && !INDEX_KINDS.contains(&priority) { return Err("invalid priority_kind".into()); }
        kinds.sort_by_key(|k| k != priority);
    }
    let (tx, rx) = mpsc::sync_channel(4);
    let cancel = Arc::new(AtomicBool::new(false));
    let persistent = store.is_some();
    let pages = Pages { kinds, inn: inn.map(search::SearchParty::new), tx, cancel: cancel.clone(), page: Page::default(), bytes:0,
        next_fragment:0,warm:HashMap::new(),counts:Counts::default(),persistent };
    // The legacy fields remain unchanged; expanded output goes only to the bounded page channel.
    let (legacy_tx, _) = mpsc::channel();
    let worker = Walker { cancel:cancel.clone(),tx:legacy_tx,store,party:inn.map(Party::from),
        force:req["force"]==true,changed_paths,warm,seen:HashSet::new(),roots:HashSet::new(),
        poster_total:0,limit_reached:false,batch:Delta::default(),pages:Some(pages),root_key:None };
    std::thread::Builder::new().name("scenario-cache-pages".into()).stack_size(4*1024*1024)
        .spawn(move || worker.run(root,additional)).map_err(|e|e.to_string())?;
    let mut scan = PageScan{id,sequence:0,cursor:None,snapshot_done:false,complete:false,cancel,receiver:rx,
        progress:Progress{persistent,..Progress::default()}};
    let first = scan.next(200)?;
    ACTIVE_PAGES.with_borrow_mut(|a| *a=Some(scan));
    Ok(first)
}
