use crate::{error_code, inn, scenario, scenario_archive, scenario_import, wsn};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, UNIX_EPOCH};

#[path = "scenario_catalog_pages.rs"]
mod pages;

// Bump whenever Summary catalogue parsing or the cached fields change.
const PARSER: u32 = 2;
const MAX_SOURCES: usize = 20_000;
const MAX_POSTERS: usize = 20_000;
const BATCH: usize = 32;
const CACHE_BYTES: usize = 256 * 1024 * 1024;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
thread_local! { static ACTIVE: RefCell<Option<Scan>> = const { RefCell::new(None) }; }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Poster {
    title: String,
    author: String,
    description: String,
    level_range: Option<(u32, u32)>,
    has_image: bool,
    skin_type: Option<String>,
    skin_name: Option<String>,
    required_coupons: Vec<String>,
    required_coupon_count: i32,
    start_area: i32,
    format: String,
}
impl From<scenario::Summary> for Poster {
    fn from(s: scenario::Summary) -> Self {
        Self {
            title: s.title,
            author: s.author,
            description: s.description,
            level_range: s.level_range,
            has_image: s.has_image,
            skin_type: s.skin_type,
            skin_name: s.skin_name,
            required_coupons: s.required_coupons,
            required_coupon_count: s.required_coupon_count,
            start_area: s.start_area,
            format: s.format.label().into(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Work {
    member: Option<String>,
    revision: Option<String>,
    poster: Result<Poster, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct CachedFile {
    stamp: String,
    works: Vec<Work>,
    dependencies: Vec<(PathBuf, Option<String>)>,
    #[serde(default)]
    source_revision: Option<String>,
}
#[derive(Clone)]
struct Party {
    skin: Option<String>,
    coupons: HashSet<String>,
    stamps: std::collections::BTreeSet<String>,
    history: std::collections::BTreeSet<(String,String)>,
}
impl From<&inn::InnState> for Party {
    fn from(s: &inn::InnState) -> Self {
        Self {
            stamps: s.completion_stamps.clone(),
            history: s.adventure_history.clone(),
            skin: s.skin.as_ref().map(|skin| skin.world.clone()),
            coupons: s
                .party
                .members
                .iter()
                .flatten()
                .flat_map(|m| m.coupons.keys().cloned())
                .collect(),
        }
    }
}
impl Party {
    fn content_unlocked(&self, p: &Poster) -> bool {
        !p.title.is_empty() && (self.stamps.contains(&p.title) || self.history.contains(&(p.title.clone(),p.author.clone())))
    }
}
#[derive(Clone, Copy, PartialEq)]
enum ContentAccess { Legacy, Normal, Debug }
impl ContentAccess {
    fn parse(req: &Value, has_inn: bool) -> Result<Self,String> {
        match req.get("content_access") {
            None => Ok(Self::Legacy),
            Some(v) if v == "normal" && has_inn => Ok(Self::Normal),
            Some(v) if v == "debug" && has_inn => Ok(Self::Debug),
            _ => Err("content_access requires a selected inn and normal or debug mode".into())
        }
    }
    fn permits(self, work: &Work, party: Option<&Party>) -> bool {
        self != Self::Normal || work.poster.as_ref().is_ok_and(|p|party.is_some_and(|party|party.content_unlocked(p)))
    }
}
fn row(path: &str, work: &Work, party: Option<&Party>) -> Value {
    let mut result = json!({"path":path});
    if let Some(member) = &work.member {
        result["archive_member"] = json!(member);
    }
    if let Some(revision) = &work.revision {
        result["archive_revision"] = json!(revision);
    }
    match &work.poster {
        Ok(p) => {
            let (min, max) = p.level_range.unzip();
            result["title"] = json!(p.title);
            result["author"] = json!(p.author);
            result["description"] = json!(p.description);
            result["format"] = json!(p.format);
            result["level_min"] = json!(min);
            result["level_max"] = json!(max);
            result["has_image"] = json!(p.has_image);
            result["start_area"] = json!(p.start_area);
            if let Some(kind) = &p.skin_type {
                result["skin_type"] = json!(kind);
            }
            if let Some(name) = &p.skin_name {
                result["skin_name"] = json!(name);
            }
            if let Some(party) = party {
                let type_matches = match (&p.skin_type, &party.skin) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                };
                if p.skin_type.is_some() {
                    result["skin_type_matches"] = json!(type_matches);
                }
                let requires = !p.required_coupons.is_empty() && p.required_coupon_count > 0;
                result["requires_coupons"] = json!(requires);
                result["requirements_met"] = json!(
                    type_matches
                        && (!requires
                            || p.required_coupons
                                .iter()
                                .filter(|c| party.coupons.contains(*c))
                                .count()
                                >= p.required_coupon_count as usize)
                );
            }
        }
        Err(e) => error_code::attach(&mut result, e),
    }
    result
}
fn identity(path: &str, work: &Work) -> Value {
    let mut value = json!({"path":path});
    if let Some(member) = &work.member {
        value["archive_member"] = json!(member);
    }
    value
}
fn cache_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARDWIRTHRE_CATALOG_CACHE") {
        return Some(p.into());
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| {
                p.join("CardWirth REIWA")
                    .join("Cache")
                    .join("scenario-catalog-v1.sqlite3")
            })
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join(".cache"))
            })
            .map(|p| p.join("CardWirthRE").join("scenario-catalog-v1.sqlite3"))
    }
}
struct Store(Connection);
fn is_full(error: &rusqlite::Error) -> bool {
    matches!(error,rusqlite::Error::SqliteFailure(code,_) if code.code == rusqlite::ErrorCode::DiskFull)
}
impl Store {
    fn open_path(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_millis(100))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA trusted_schema=OFF;
            PRAGMA wal_autocheckpoint=256; PRAGMA journal_size_limit=8388608;
            CREATE TABLE IF NOT EXISTS sources (path TEXT PRIMARY KEY, stamp TEXT NOT NULL, works TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS root_members (root TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(root,path));
            CREATE INDEX IF NOT EXISTS root_members_path ON root_members(path);
            CREATE TABLE IF NOT EXISTS root_scans (root TEXT PRIMARY KEY, source_count INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS informant (key TEXT PRIMARY KEY, stamp TEXT NOT NULL, result TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS informant_links (key TEXT PRIMARY KEY, source_path TEXT NOT NULL, source_stamp TEXT NOT NULL, stamp TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS informant_links_source ON informant_links(source_path);")?;
        let page_size: u64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        db.pragma_update(
            None,
            "max_page_count",
            (CACHE_BYTES as u64 / page_size.max(1)).max(1024),
        )?;
        Ok(Self(db))
    }
    fn open() -> Option<Self> {
        let path = cache_path()?;
        fs::create_dir_all(path.parent()?).ok()?;
        match Self::open_path(&path) {
            Ok(store) => Some(store),
            Err(rusqlite::Error::SqliteFailure(code, _))
                if matches!(
                    code.code,
                    rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
                ) =>
            {
                // Preserve damaged data for inspection; never touch the inn or user library.
                // Refuse replacement if sidecars exist (another process may have it open).
                if ["-wal", "-shm"]
                    .iter()
                    .any(|suffix| PathBuf::from(format!("{}{suffix}", path.display())).exists())
                {
                    return None;
                }
                let suffix = std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()?
                    .as_nanos();
                fs::rename(&path, path.with_extension(format!("corrupt-{suffix}"))).ok()?;
                Self::open_path(&path).ok()
            }
            Err(_) => None,
        }
    }
    fn get(&self, path: &str) -> Option<CachedFile> {
        self.0
            .query_row(
                "SELECT stamp,works FROM sources WHERE path=?1",
                [path],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|(stamp, works)| {
                let file: CachedFile = serde_json::from_str(&works).ok()?;
                (file.stamp == stamp).then_some(file)
            })
            .filter(|f| f.stamp.starts_with(&format!("{PARSER}:")))
    }
    fn snapshot(&self, root: Option<&str>, additional: &[String]) -> HashMap<String, CachedFile> {
        let mut result = HashMap::new();
        let mut total = 0usize;
        if let Some(root) = root {
            if let Ok(mut stmt)=self.0.prepare("SELECT s.path,s.stamp,s.works FROM root_members r JOIN sources s ON r.path=s.path WHERE r.root=?1 LIMIT ?2"){
                if let Ok(rows)=stmt.query_map(params![root,MAX_SOURCES as i64],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))){
                    for (path,stamp,works) in rows.flatten(){
                        if !Path::new(&path).starts_with(root) || Path::new(&path).components().any(|c|matches!(c,std::path::Component::ParentDir)) { continue; }
                        if !stamp.starts_with(&format!("{PARSER}:")){continue;}
                        if let Ok(file)=serde_json::from_str::<CachedFile>(&works){if file.stamp != stamp {continue;} total+=file.works.len(); if total>MAX_POSTERS {break;} result.insert(path,file); }
                    }
                }
            }
        }
        for path in additional.iter().take(MAX_SOURCES) {
            if !result.contains_key(path) {
                if let Some(cached) = self.get(path) {
                    total += cached.works.len();
                    if total > MAX_POSTERS {
                        break;
                    }
                    result.insert(path.clone(), cached);
                }
            }
        }
        result
    }
    fn snapshot_complete(&self, root: Option<&str>, additional: &[String], cached: &HashMap<String, CachedFile>) -> bool {
        if let Some(root) = root {
            let Ok(Some(expected)) = self.0.query_row("SELECT source_count FROM root_scans WHERE root=?1", [root], |r| r.get::<_,usize>(0)).optional() else { return false; };
            let Ok(mut stmt) = self.0.prepare("SELECT path FROM root_members WHERE root=?1") else { return false; };
            let Ok(rows) = stmt.query_map([root], |r| r.get::<_,String>(0)) else { return false; };
            let mut count = 0;
            for entry in rows {
                let Ok(path) = entry else { return false; };
                if !cached.contains_key(&path) { return false; }
                count += 1;
            }
            if count != expected { return false; }
        }
        additional.iter().all(|path| cached.contains_key(path))
    }
    fn invalidate(&self, path: &str) {
        let _ = self.0.execute("DELETE FROM sources WHERE path=?1", [path]);
    }
    fn save(&self, path: &str, file: &CachedFile) -> bool {
        let Ok(works) = serde_json::to_string(file) else { return false; };
        let save = || -> rusqlite::Result<usize> {
            if let Some(old) = self.get(path).filter(|old|old.stamp==file.stamp && old.works!=file.works) {
                // A forced replacement may preserve metadata. Invalidate the older
                // associated internal rows atomically with the new poster.
                let tx = self.0.unchecked_transaction()?;
                for work in old.works.iter().chain(file.works.iter()) {
                    for kind in ["definitions","terms","list_rows-v1"] {
                        let key = serde_json::to_string(&(kind,path,work.member.as_deref())).expect("index key");
                        tx.execute("DELETE FROM informant_links WHERE key=?1",[&key])?;
                        tx.execute("DELETE FROM informant WHERE key=?1",[&key])?;
                    }
                }
                let count = tx.execute("INSERT INTO sources(path,stamp,works) VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET stamp=excluded.stamp,works=excluded.works",params![path,file.stamp,works])?;
                tx.commit()?;
                Ok(count)
            } else {
                self.0.execute("INSERT INTO sources(path,stamp,works) VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET stamp=excluded.stamp,works=excluded.works",params![path,file.stamp,works])
            }
        };
        let result = save();
        if result.as_ref().is_err_and(|e|is_full(e)) && self.reclaim_search() { save().is_ok() }
        else { result.is_ok() }
    }
    // Under space pressure reclaim obsolete links, then older search rows.
    // Poster rows are never evicted to make room for internal search data.
    fn reclaim_search(&self) -> bool {
        let run = || -> rusqlite::Result<()> {
            let tx = self.0.unchecked_transaction()?;
            tx.execute("DELETE FROM informant WHERE key IN (SELECT l.key FROM informant_links l WHERE NOT EXISTS(SELECT 1 FROM sources s WHERE s.path=l.source_path AND s.stamp=l.source_stamp))",[])?;
            let reclaimed = tx.execute("DELETE FROM informant WHERE rowid IN (SELECT rowid FROM informant WHERE key NOT LIKE '[\"list_rows-v1\",%' ORDER BY rowid LIMIT 64)",[])?;
            if reclaimed == 0 { tx.execute("DELETE FROM informant WHERE rowid IN (SELECT rowid FROM informant ORDER BY rowid LIMIT 64)",[])?; }
            tx.execute("DELETE FROM informant_links WHERE NOT EXISTS(SELECT 1 FROM informant i WHERE i.key=informant_links.key AND i.stamp=informant_links.stamp)",[])?;
            tx.commit()
        };
        run().is_ok()
    }
    fn associate(&self, root: &str, path: &str) -> bool {
        self.0.execute("INSERT OR IGNORE INTO root_members(root,path) VALUES(?1,?2)",params![root,path]).is_ok()
    }
    fn finish(
        &mut self,
        root: &str,
        paths: &HashSet<String>,
        seen: &HashSet<String>,
    ) -> rusqlite::Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM root_members WHERE root=?1", [root])?;
        {
            let mut stmt = tx.prepare("INSERT INTO root_members(root,path) VALUES(?1,?2)")?;
            for path in paths {
                stmt.execute(params![root, path])?;
            }
        }
        tx.execute("INSERT INTO root_scans(root,source_count) VALUES(?1,?2) ON CONFLICT(root) DO UPDATE SET source_count=excluded.source_count",params![root,paths.len()])?;
        // Reclaim sources no longer referenced by a successfully scanned root or
        // the current extra bookmarks. Do not prune on a failed/cancelled scan.
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS current_extras(path TEXT PRIMARY KEY); DELETE FROM current_extras;")?;
        {
            let mut stmt = tx.prepare("INSERT INTO current_extras(path) VALUES(?1)")?;
            for path in seen.difference(paths) {
                stmt.execute([path])?;
            }
        }
        tx.execute("DELETE FROM sources WHERE NOT EXISTS(SELECT 1 FROM root_members WHERE root_members.path=sources.path) AND NOT EXISTS(SELECT 1 FROM current_extras WHERE current_extras.path=sources.path)",[])?;
        tx.execute("DELETE FROM informant WHERE key IN (SELECT l.key FROM informant_links l WHERE NOT EXISTS(SELECT 1 FROM sources s WHERE s.path=l.source_path AND s.stamp=l.source_stamp))",[])?;
        tx.execute("DELETE FROM informant_links WHERE NOT EXISTS(SELECT 1 FROM sources s WHERE s.path=informant_links.source_path AND s.stamp=informant_links.source_stamp)",[])?;
        tx.commit()
    }
}
fn absolute(path: &str) -> Result<String, String> {
    std::path::absolute(path)
        .map_err(|e| e.to_string())
        .and_then(|p| {
            p.into_os_string()
                .into_string()
                .map_err(|_| "invalid Unicode path".into())
        })
}
fn is_source(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("summary.wsm"))
        || wsn::is_path(path)
        || scenario_archive::is_path(path)
}
fn reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}
fn stamp(path: &Path) -> Result<String, String> {
    let m = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !m.is_file() || reparse(&m) {
        return Err("not an ordinary scenario file".into());
    }
    let time = m.modified().map_err(|e| e.to_string())?;
    let modified = match time.duration_since(UNIX_EPOCH) {
        Ok(t) => t.as_nanos().to_string(),
        Err(e) => format!("-{}", e.duration().as_nanos()),
    };
    Ok(format!(
        "{PARSER}:{}:{modified}:{}",
        m.len(),
        std::env::var("CARDWIRTH_MATERIAL_ROOT").unwrap_or_default()
    ))
}
fn dependencies(path: &Path) -> Vec<(PathBuf, Option<String>)> {
    if !path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("Summary.xml"))
    {
        return Vec::new();
    }
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    wsn::catalogue_image_paths(path)
        .unwrap_or_default()
        .into_iter()
        .map(|name| {
            let candidate = parent.join(name);
            let version = stamp(&candidate).ok();
            (candidate, version)
        })
        .collect()
}
fn stamp_path(path: &Path) -> Option<String> {
    stamp(path).ok()
}
fn packed(path: &Path) -> bool {
    scenario_archive::is_path(path) || path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("wsn"))
}
fn poster_version(file: &CachedFile) -> String {
    use sha2::{Digest,Sha256};
    if let Some(revision) = &file.source_revision { return format!("poster:packed:{revision}"); }
    let data = serde_json::to_vec(&(&file.stamp,&file.dependencies)).expect("poster version");
    format!("poster:{:x}",Sha256::digest(data))
}
fn parse(path: &Path) -> Vec<Work> {
    if scenario_archive::is_path(path) {
        return match scenario_archive::inspect(path) {
            Ok(inspected) => {
                let revision = inspected.revision;
                inspected
                    .works
                    .into_iter()
                    .map(|(member, summary)| Work {
                        member: Some(member),
                        revision: Some(revision.clone()),
                        poster: Ok(Poster::from(summary)),
                    })
                    .chain(inspected.errors.into_iter().map(|(member, error)| Work {
                        member: Some(member),
                        revision: Some(revision.clone()),
                        poster: Err(error),
                    }))
                    .collect()
            }
            Err(error) => vec![Work {
                member: None,
                revision: None,
                poster: Err(error),
            }],
        };
    }
    vec![Work {
        member: None,
        revision: None,
        poster: scenario::inspect(path).map(Poster::from),
    }]
}

#[derive(Default)]
struct Delta {
    upsert: Vec<Value>,
    remove: Vec<Value>,
    processed: usize,
    parsed: usize,
    reused: usize,
    errors: Vec<String>,
    complete: bool,
}
impl Delta {
    fn append(&mut self, other: Delta) {
        self.upsert.extend(other.upsert);
        self.remove.extend(other.remove);
        self.errors.extend(other.errors);
        self.processed = other.processed;
        self.parsed = other.parsed;
        self.reused = other.reused;
        self.complete = other.complete;
    }
}
struct Scan {
    id: u64,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Delta>,
    progress: Delta,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
struct Walker {
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<Delta>,
    store: Option<Store>,
    party: Option<Party>,
    force: bool,
    changed_paths: HashSet<String>,
    warm: HashMap<String, CachedFile>,
    seen: HashSet<String>,
    roots: HashSet<String>,
    poster_total: usize,
    limit_reached: bool,
    batch: Delta,
    pages: Option<pages::Pages>,
    root_key: Option<String>,
}
impl Walker {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    fn publish(&mut self, complete: bool) -> bool {
        self.batch.complete = complete;
        if let Some(pages) = self.pages.as_mut() {
            return pages.publish(&mut self.batch, complete);
        }
        let next = Delta {
            processed: self.batch.processed,
            parsed: self.batch.parsed,
            reused: self.batch.reused,
            ..Delta::default()
        };
        self.tx
            .send(std::mem::replace(&mut self.batch, next))
            .is_ok()
    }
    fn error(&mut self, path: &Path, e: impl std::fmt::Display) {
        if self.batch.errors.len() < 16 {
            self.batch.errors.push(format!("{}: {e}", path.display()));
        }
    }
    fn source(&mut self, path: PathBuf, root: bool) {
        if self.stopped() || !is_source(&path) {
            return;
        }
        let Some(key) = path.to_str().map(str::to_owned) else {
            self.error(&path, "invalid Unicode path");
            return;
        };
        if root {
            self.roots.insert(key.clone());
        }
        if !self.seen.insert(key.clone()) {
            return;
        }
        let old = self.warm.remove(&key);
        let stamp = match stamp(&path) {
            Ok(s) => s,
            Err(e) => {
                let missing = fs::symlink_metadata(&path)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                if root || !missing {
                    self.error(&path, &e);
                }
                if !missing {
                    if let (Some(pages),Some(file)) = (self.pages.as_mut(),old.as_ref()) {
                        pages.source_failed(&key,file,self.party.as_ref(),&e);
                    }
                }
                if missing {
                    if let Some(s) = &self.store {
                        s.invalidate(&key);
                    }
                    if let Some(old) = old {
                        self.batch
                            .remove
                            .extend(old.works.iter().map(|w| identity(&key, w)));
                    }
                }
                return;
            }
        };
        let packed_revision = if self.pages.is_some() && packed(&path) {
            match scenario_archive::revision(&path) {
                Ok(revision) => Some(revision),
                Err(error) => {
                    self.error(&path, &error);
                    if let (Some(pages),Some(file)) = (self.pages.as_mut(),old.as_ref()) {
                        pages.source_failed(&key,file,self.party.as_ref(),&error);
                    }
                    return;
                }
            }
        } else { None };
        let existing = if self.force || self.changed_paths.contains(&key) {
            None
        } else {
            old.clone()
                .or_else(|| self.store.as_ref().and_then(|s| s.get(&key)))
        };
        let file = if let Some(mut f) = existing.filter(|f| {
            f.stamp == stamp && f.dependencies.iter().all(|(p, old)| stamp_path(p) == *old)
                && packed_revision.as_ref().is_none_or(|r| f.source_revision.as_ref()
                   .or_else(||f.works.iter().find_map(|w|w.revision.as_ref())) == Some(r))
        }) {
            self.batch.reused += 1;
            if packed_revision.is_some() && f.source_revision.is_none() {
                f.source_revision = packed_revision.clone();
                if let Some(store) = &self.store {
                    if !store.save(&key,&f) {
                        if let Some(pages) = self.pages.as_mut() { pages.storage_failed(); }
                    }
                }
            }
            f
        } else {
            let works = parse(&path);
            self.batch.parsed += 1;
            // Do not publish a partially copied source or persist its errors.
            if stamp
                != match crate::scenario_catalog::stamp(&path) {
                    Ok(s) => s,
                    Err(_) => String::new(),
                }
            {
                self.error(&path, "scenario changed during scan; retry");
                if let (Some(pages),Some(file)) = (self.pages.as_mut(),old.as_ref()) {
                    pages.source_failed(&key,file,self.party.as_ref(),"scenario changed during scan; retry");
                }
                return;
            }
            let source_revision = if let Some(revision) = packed_revision.as_ref() {
                if scenario_archive::revision(&path).ok().as_ref() != Some(revision) ||
                    works.iter().any(|w|w.revision.as_ref().is_some_and(|v|v!=revision)) {
                    self.error(&path, "scenario changed during scan; retry");
                    if let (Some(pages),Some(file)) = (self.pages.as_mut(),old.as_ref()) {
                        pages.source_failed(&key,file,self.party.as_ref(),"scenario changed during scan; retry");
                    }
                    return;
                }
                Some(revision.clone())
            } else { works.iter().find_map(|w|w.revision.clone()) };
            let f = CachedFile {
                stamp,
                works,
                dependencies: dependencies(&path),
                source_revision,
            };
            if let Some(s) = &self.store {
                if f.works
                    .iter()
                    .all(|w| w.poster.is_ok() || w.revision.is_some())
                {
                    if !s.save(&key, &f) {
                        if let Some(pages) = self.pages.as_mut() { pages.storage_failed(); }
                    }
                } else {
                    s.invalidate(&key);
                }
            }
            f
        };
        self.poster_total += file.works.len();
        if self.poster_total > MAX_POSTERS {
            self.limit_reached = true;
            self.error(&path, "scenario catalogue poster limit reached");
            return;
        }
        if let Some(old) = old.as_ref() {
            for w in &old.works {
                if !file.works.iter().any(|a| a.member == w.member) {
                    self.batch.remove.push(identity(&key, w));
                }
            }
        }
        let poster_changed = old.as_ref() != Some(&file);
        if let Some(pages) = self.pages.as_mut() {
            let force_index = self.force || self.changed_paths.contains(&key);
            pages.indexes(self.store.as_ref(), &key, &file, self.party.as_ref(), force_index, poster_changed);
        } else if poster_changed {
            self.batch.upsert.extend(file.works.iter().map(|w| row(&key, w, self.party.as_ref())));
        }
        if root {
            if let (Some(store), Some(root)) = (self.store.as_ref(), self.root_key.as_deref()) {
                if !store.associate(root, &key) {
                    if let Some(pages) = self.pages.as_mut() { pages.storage_failed(); }
                }
            }
        }
        self.batch.processed += 1;
        if self.batch.processed % BATCH == 0 {
            self.publish(false);
        }
    }
    fn run(mut self, root: Option<String>, additional: Vec<String>) {
        self.root_key = root.clone();
        if let Some(pages) = self.pages.as_mut() {
            if !pages.snapshot(self.store.as_ref(), &self.warm, self.party.as_ref()) { return; }
            if let Some(store) = &self.store { let _ = store.0.execute_batch("COMMIT"); }
            // Deterministic development gate for testing cached operation before verification.
            let delay = std::env::var("CARDWIRTHRE_CACHE_VALIDATE_DELAY_MS").ok()
                .and_then(|s|s.parse::<u64>().ok()).unwrap_or(0).min(30_000);
            for _ in 0..delay.div_ceil(25) {
                if self.stopped() { return; }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        let mut successful = true;
        let mut directories = 0usize;
        // Traverse and parse incrementally: a cold scan can publish before the
        // last directory is enumerated. Never follow a directory reparse point.
        let mut pending = root.iter().map(PathBuf::from).collect::<Vec<_>>();
        while let Some(dir) = pending.pop() {
            if self.stopped() {
                return;
            }
            directories += 1;
            if directories > 50_000 {
                successful = false;
                self.error(&dir, "scenario catalogue directory limit reached");
                break;
            }
            match fs::symlink_metadata(&dir) {
                Ok(m) if m.is_dir() && !reparse(&m) => {}
                Ok(_) => {
                    successful = false;
                    self.error(&dir, "not an ordinary directory");
                    continue;
                }
                Err(e) => {
                    successful = false;
                    self.error(&dir, e);
                    continue;
                }
            }
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    successful = false;
                    self.error(&dir, e);
                    continue;
                }
            };
            for item in entries {
                if self.stopped() {
                    return;
                }
                if self.limit_reached || self.seen.len() >= MAX_SOURCES {
                    successful = false;
                    self.error(&dir, "scenario catalogue source limit reached");
                    break;
                }
                let item = match item {
                    Ok(i) => i,
                    Err(e) => {
                        successful = false;
                        self.error(&dir, e);
                        continue;
                    }
                };
                let path = item.path();
                let kind = match item.file_type() {
                    Ok(k) => k,
                    Err(e) => {
                        successful = false;
                        self.error(&path, e);
                        continue;
                    }
                };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    if !scenario_import::is_stage_name(&item.file_name()) {
                        pending.push(path);
                    }
                } else if kind.is_file() && is_source(&path) {
                    self.source(path, true);
                }
            }
            if self.limit_reached || self.seen.len() >= MAX_SOURCES {
                successful = false;
                break;
            }
        }
        for path in additional {
            if self.stopped() {
                return;
            }
            if self.limit_reached || self.seen.len() >= MAX_SOURCES {
                successful = false;
                break;
            }
            self.source(path.into(), false);
        }
        if self.stopped() {
            return;
        }
        if successful {
            for (path, record) in &self.warm {
                self.batch
                    .remove
                    .extend(record.works.iter().map(|w| identity(path, w)));
            }
            if let (Some(store), Some(root)) = (self.store.as_mut(), root.as_deref()) {
                if let Err(e) = store.finish(root, &self.roots, &self.seen) {
                    self.batch
                        .errors
                        .push(format!("catalogue cache update failed: {e}"));
                }
            }
        }
        if !successful {
            if let Some(pages) = self.pages.as_mut() { pages.counts.unconfirmed += self.warm.values().map(|f|f.works.len()).sum::<usize>(); }
        }
        self.publish(true);
    }
}
fn get_id(req: &Value) -> Result<u64, String> {
    req["scan_id"]
        .as_u64()
        .ok_or_else(|| "missing scan_id".into())
}
pub(crate) fn begin(req: &Value, inn: Option<&inn::InnState>) -> Result<Value, String> {
    let root = req
        .get("directory")
        .map(|v| {
            v.as_str()
                .ok_or("invalid directory".into())
                .and_then(absolute)
        })
        .transpose()?;
    let paths: Vec<String> = req
        .get("additional_paths")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|_| "additional_paths must be an array of paths")?
        .unwrap_or_default();
    if root.is_none() && req.get("additional_paths").is_none() {
        return Err("missing directory".into());
    }
    if paths.len() > MAX_SOURCES {
        return Err("too many additional paths".into());
    }
    let additional = paths
        .iter()
        .map(|p| absolute(p))
        .collect::<Result<Vec<_>, _>>()?;
    let changed: Vec<String> = req
        .get("changed_paths")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|_| "changed_paths must be an array of paths")?
        .unwrap_or_default();
    if changed.len() > MAX_SOURCES {
        return Err("too many changed paths".into());
    }
    let changed_paths = changed
        .iter()
        .map(|p| absolute(p))
        .collect::<Result<HashSet<_>, _>>()?;
    ACTIVE.with_borrow_mut(|active| *active = None);
    pages::clear();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let force = req["force"] == true;
    let store = Store::open();
    let extended = req.get("cache_kinds").is_some();
    if !extended && req.get("content_access").is_some() { return Err("content_access requires cache_kinds for scenario_scan_begin".into()); }
    if extended {
        if let Some(store) = &store { let _ = store.0.execute_batch("BEGIN"); }
    }
    let party = inn.map(Party::from);
    let warm = store
        .as_ref()
        .map(|s| s.snapshot(root.as_deref(), &additional))
        .unwrap_or_default();
    if extended {
        return pages::begin(req,id,store,root,additional,changed_paths,warm,inn);
    }
    let scenarios = warm
        .iter()
        .flat_map(|(path, f)| f.works.iter().map(|w| row(path, w, party.as_ref())))
        .collect::<Vec<_>>();
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = Walker {
        cancel: cancel.clone(),
        tx,
        store,
        party,
        force,
        changed_paths,
        warm,
        seen: HashSet::new(),
        roots: HashSet::new(),
        poster_total: 0,
        limit_reached: false,
        batch: Delta::default(),
        pages: None,
        root_key: None,
    };
    std::thread::Builder::new()
        .name("scenario-catalogue".into())
        .stack_size(4 * 1024 * 1024)
        .spawn(move || worker.run(root, additional))
        .map_err(|e| e.to_string())?;
    ACTIVE.with_borrow_mut(|a| {
        *a = Some(Scan {
            id,
            cancel,
            receiver: rx,
            progress: Delta::default(),
        })
    });
    Ok(json!({"scan_id":id,"scenarios":scenarios,"complete":false}))
}
pub(crate) fn poll(req: &Value) -> Result<Value, String> {
    if let Some(result) = pages::poll(req) { return result; }
    let id = get_id(req)?;
    ACTIVE.with_borrow_mut(|active|{
    let scan=active.as_mut().filter(|s|s.id==id).ok_or("unknown scenario scan")?;
    let mut delta=Delta{processed:scan.progress.processed,parsed:scan.progress.parsed,reused:scan.progress.reused,complete:scan.progress.complete,..Delta::default()};
    for _ in 0..8{match scan.receiver.try_recv(){Ok(next)=>delta.append(next),Err(mpsc::TryRecvError::Empty)=>break,Err(mpsc::TryRecvError::Disconnected)=>{if !delta.complete{delta.errors.push("scenario scan stopped before completion".into());delta.complete=true;}break;}}}
    scan.progress=Delta{processed:delta.processed,parsed:delta.parsed,reused:delta.reused,complete:delta.complete,..Delta::default()};
    Ok(json!({"scan_id":id,"upsert":delta.upsert,"remove":delta.remove,"processed":delta.processed,"parsed":delta.parsed,"reused":delta.reused,"errors":delta.errors,"complete":delta.complete}))
})
}
pub(crate) fn cancel(req: &Value) -> Result<Value, String> {
    let id = get_id(req)?;
    pages::cancel(id);
    ACTIVE.with_borrow_mut(|a| {
        if a.as_ref().is_some_and(|s| s.id == id) {
            *a = None;
        }
    });
    Ok(json!({"scan_id":id,"cancelled":true}))
}

// The informant cache is separate from poster metadata and stores no
// inn-specific values or images. It can always be recreated from sources.
pub(crate) fn validate_index_access(path: &Path, req: &Value, inn: Option<&inn::InnState>) -> Result<Option<bool>,String> {
    let access = ContentAccess::parse(req, inn.is_some())?;
    if req.get("scenario_version").is_none() && access == ContentAccess::Legacy { return Ok(None); } // Legacy request.
    let archive = scenario_archive::request(path,req)?;
    let summary = scenario::inspect(archive.as_ref().map_or(path,|w|w.path()))?;
    if let Some(inn) = inn {
        if access == ContentAccess::Normal && !inn.content_unlocked(&summary.title,&summary.author) { return Err("scenario content is locked".into()); }
        if !summary.skin_matches(inn.skin.as_ref()) { return Err("scenario skin type does not match the selected inn".into()); }
        if !summary.requirements_met(inn.party.members.iter().flatten().flat_map(|m|m.coupons.keys()).map(String::as_str)) {
            return Err("scenario required coupons are not met".into());
        }
    } else if summary.required_coupon_count > 0 && !summary.required_coupons.is_empty() {
        return Err("scenario required coupons are not met".into());
    }
    Ok((access != ContentAccess::Legacy).then(|| inn.is_some_and(|inn|inn.content_unlocked(&summary.title,&summary.author))))
}

pub(crate) fn annotate_list_access(req: &Value, inn: Option<&inn::InnState>, value: &mut Value) -> Result<(),String> {
    if ContentAccess::parse(req,inn.is_some())? == ContentAccess::Legacy { return Ok(()); }
    if let Some(rows) = value["scenarios"].as_array_mut() {
        for row in rows {
            let unlocked = row["title"].as_str().is_some_and(|title| inn.is_some_and(|inn|inn.content_unlocked(title,row["author"].as_str().unwrap_or(""))));
            row["content_unlocked"] = json!(unlocked);
        }
    }
    Ok(())
}

pub(crate) fn validate_version(path: &Path, req: &Value) -> Result<(), String> {
    let Some(expected) = req.get("scenario_version") else { return Ok(()); };
    let expected = expected.as_str().ok_or("invalid scenario_version")?;
    let actual = if expected.starts_with("poster:packed:") {
        scenario_archive::revision(path).map(|r|format!("poster:packed:{r}"))
    } else if expected.starts_with("poster:") {
        stamp(path).map(|s| poster_version(&CachedFile {
            stamp:s, works: vec![], dependencies:dependencies(path), source_revision:None
        }))
    } else if expected.starts_with("informant-2:") {
        informant_stamp(path, req)
    } else { return Err("invalid scenario_version".into()); };
    if actual.ok().as_deref() == Some(expected) { Ok(()) }
    else { Err("scenario source changed after inspection; inspect it again".into()) }
}

pub(crate) fn informant_stamp(path: &Path, req: &Value) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    if scenario_archive::is_path(path) || path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn")) {
        let revision = scenario_archive::revision(path)?;
        if scenario_archive::is_path(path) && req["archive_revision"].as_str() != Some(&revision) {
            return Err("scenario archive changed; rescan before search".into());
        }
        return Ok(format!("informant-2:{revision}"));
    }
    let mut files = vec![path.to_owned()];
    let root = path.parent().ok_or("missing scenario directory")?;
    if path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Summary.xml")) {
        for kind in ["SkillCard","ItemCard","BeastCard","CastCard","Area","Package","Battle"] {
            let directory = root.join(kind);
            match fs::symlink_metadata(&directory) {
                Ok(meta) if meta.is_dir() && !reparse(&meta) => (),
                Ok(_) => return Err("unexpected scenario resource directory".into()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
            }
            for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
                let file = entry.map_err(|e| e.to_string())?.path();
                if file.extension().is_some_and(|ex| ex.eq_ignore_ascii_case("xml")) { files.push(file); }
                if files.len() > 10_001 { return Err("scenario resource limit".into()); }
            }
        }
    } else if path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Summary.wsm")) {
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let file = entry.map_err(|e| e.to_string())?.path();
            if file.extension().is_some_and(|ex| ex.eq_ignore_ascii_case("wid")) { files.push(file); }
            if files.len() > 10_001 { return Err("scenario resource limit".into()); }
        }
    } else { return Err("expected scenario summary".into()); }
    files.sort();
    let mut hash = Sha256::new();
    for file in files {
        let name = file.strip_prefix(root).map_err(|_| "invalid scenario resource")?.to_string_lossy();
        hash.update(name.as_bytes()); hash.update([0]);
        hash.update(stamp(&file)?.as_bytes()); hash.update([0]);
    }
    Ok(format!("informant-2:{:x}",hash.finalize()))
}

// Keep one connection per engine thread during the sequential informant scan.
// Unchanged entries still validate the source stamp, but do not reopen the
// database or parse the source for each card or work. A different configured
// cache path gets its own connection; a failed open is retried next request.
thread_local! {
    static INFORMANT_STORE: RefCell<Option<(PathBuf, Store)>> = const { RefCell::new(None) };
}

fn with_informant_store<T>(f: impl FnOnce(Option<&Store>) -> T) -> T {
    INFORMANT_STORE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let path = cache_path();
        if slot.as_ref().map(|(p, _)| p) != path.as_ref() {
            *slot = path.and_then(|p| Store::open().map(|store| (p, store)));
        }
        f(slot.as_ref().map(|(_,store)| store))
    })
}

pub(crate) fn informant_cached(path: &Path, req: &Value, command: &str,
    parse: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    use rusqlite::OptionalExtension;
    // For malformed or inaccessible loose resources, let the ordinary parser
    // return its partial result, but do not persist that result.
    let stamp = match informant_stamp(path, req) {
        Ok(value) => value,
        Err(_) => return parse(),
    };
    let key = serde_json::to_string(&(command, path.to_string_lossy(),req["archive_member"].as_str())).map_err(|e| e.to_string())?;
    let cached = with_informant_store(|store| {
        let store = store?;
        let row: String = store.0.query_row("SELECT result FROM informant WHERE key=?1 AND stamp=?2",
            params![key, stamp], |r| r.get(0)).optional().ok().flatten()?;
        serde_json::from_str::<Value>(&row).ok().filter(Value::is_object)
    });
    if let Some(mut value) = cached {
        value["cached"] = json!(true);
        return Ok(value);
    }
    let mut value = parse()?;
    if informant_stamp(path, req).ok().as_ref() != Some(&stamp) {
        return Err("scenario changed during indexing".into());
    }
    if value["partial"] == false {
        if let Ok(text) = serde_json::to_string(&value) {
            with_informant_store(|store| {
                if let Some(store) = store {
                    let _ = store.0.execute("INSERT INTO informant(key,stamp,result) VALUES(?1,?2,?3)
                        ON CONFLICT(key) DO UPDATE SET stamp=excluded.stamp,result=excluded.result",params![key,stamp,text]);
                }
            });
        }
    }
    value["cached"] = json!(false);
    Ok(value)
}
