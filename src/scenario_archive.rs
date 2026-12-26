//! Archive posters and version-pinned, privately mounted adventures.
//!
//! The catalog reads ZIP central directories plus poster resources only. The
//! selected archive is then fully validated with the import decoder; a mounted
//! stage remains alive while the adventure owns it. No stage path is a public
//! scenario reference or a saved adventure identity.
use std::{cell::RefCell, fs::{self, File, OpenOptions}, io::Read, path::{Path, PathBuf}, rc::{Rc, Weak}};
use sha2::{Digest, Sha256};
use serde_json::{json, Value};
use crate::{scenario, scenario_import as imports, wsn};

const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_POSTER_BYTES: usize = 32 * 1024 * 1024;
const MAX_WORKS: usize = 64;

// Archive runtime stages have their own directory and lifetime lease. Do not
// scan or delete the normal import staging area or a user's scenario root.
const LEASE: &str = "lease.lock";
const CONTENTS: &str = "contents";

struct RuntimeStage {
    // Drop the lease first, then the Stage guard. An interrupted process only
    // releases the lock; the next runtime can safely reclaim this stage.
    _lease: File,
    _stage: imports::Stage,
    contents: PathBuf,
}

impl RuntimeStage {
    fn new() -> Result<Self, String> {
        let temp = imports::canonical(&std::env::temp_dir())?;
        let name = "CardWirthRE-archive-runtime-v1";
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let name = format!("{name}-{}", unsafe { libc::geteuid() });
        let root = temp.join(name);
        #[cfg(unix)]
        let builder = { use std::os::unix::fs::DirBuilderExt; let mut builder = fs::DirBuilder::new(); builder.mode(0o700); builder };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        if let Err(error) = builder.create(&root) {
            if error.kind() != std::io::ErrorKind::AlreadyExists { return Err(error.to_string()); }
        }
        let meta = imports::checked_metadata(&root)?;
        if !meta.is_dir() || imports::canonical(&root)? != root { return Err("invalid archive runtime storage".into()); }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 { return Err("archive runtime storage is not private".into()); }
        }
        Self::new_at(&root)
    }
    fn path(&self) -> &Path { &self.contents }
    fn new_at(root: &Path) -> Result<Self, String> {
        // Serializes stage creation and orphan checks, so a lease file cannot
        // be mistaken for an abandoned one while another process opens it.
        let registry = lock_file(&root.join("registry.lock"), true)?;
        let mut locked = false;
        for _ in 0..100 {
            match registry.try_lock() {
                Ok(()) => { locked = true; break; }
                Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(error) => return Err(format!("archive temporary storage lock: {error}")),
            }
        }
        if !locked { return Err("archive temporary storage is busy; retry".into()); }
        reclaim_orphans(root);
        let stage = imports::Stage::new(root)?;
        let lease = lock_file(&stage.0.join(LEASE), true)?;
        lease.try_lock().map_err(|error| format!("archive temporary stage lease: {error}"))?;
        let contents = stage.0.join(CONTENTS);
        fs::create_dir(&contents).map_err(|e| e.to_string())?;
        Ok(Self { _lease: lease, _stage: stage, contents })
    }
}

fn lock_file(path: &Path, create: bool) -> Result<File, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => if !imports::checked_metadata(path)?.is_file() || imports::canonical(path)? != path { return Err("invalid archive temporary storage lock file".into()); },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => (),
        Err(error) => return Err(error.to_string()),
    }
    OpenOptions::new().read(true).write(true).create(create).open(path).map_err(|e| e.to_string())
}

fn owned_runtime_stage(name: &str) -> bool {
    let Some(name) = name.strip_prefix(".reiwa-import-").and_then(|name| name.strip_suffix(".partial")) else { return false; };
    let mut components = name.split('-');
    components.next().and_then(|n| n.parse::<u32>().ok()).is_some_and(|pid| pid != 0)
        && components.next().and_then(|n| u128::from_str_radix(n, 16).ok()).is_some()
        && components.next().and_then(|n| u64::from_str_radix(n, 16).ok()).is_some()
        && components.next().is_none()
}

fn reclaim_orphans(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return; };
    for entry in entries.flatten().take(4096) {
        let path = entry.path();
        if !entry.file_name().to_str().is_some_and(owned_runtime_stage)
            || !imports::checked_metadata(&path).is_ok_and(|meta| meta.is_dir())
            || !imports::canonical(&path).is_ok_and(|canonical| canonical == path && canonical.parent() == Some(root)) { continue; }
        let lease = path.join(LEASE);
        let orphan = match fs::symlink_metadata(&lease) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Ok(_) => lock_file(&lease, false).is_ok_and(|file| file.try_lock().is_ok()),
            _ => false,
        };
        // The registry lock still excludes creation. remove_dir_all does not
        // follow links; only this exact verified child of the dedicated root
        // is ever considered. Failures (e.g. streaming audio) retry later.
        if orphan { let _ = fs::remove_dir_all(path); }
    }
}

pub(crate) fn is_path(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ["zip", "cab", "lzh", "lha", "7z"].iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
}

fn is_work(path: &str) -> bool {
    let p = Path::new(path);
    p.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Summary.wsm") || name.eq_ignore_ascii_case("Summary.xml")) || p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
}

fn revision(path: &Path) -> Result<String, String> {
    if fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) { return Err("scenario archive is missing".into()); }
    let mut file = imports::file_at(path)?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut read = 0u64;
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        read += n as u64;
        if read > size { return Err("scenario archive changed while reading".into()); }
        hash.update(&buffer[..n]);
    }
    if size != read { return Err("scenario archive changed while reading".into()); }
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(Debug)]
pub(crate) struct ArchiveInspection {
    pub(crate) revision: String,
    pub(crate) works: Vec<(String, scenario::Summary)>,
    /// Individual unreadable posters are distinct from an unsafe outer
    /// archive. Keep the other works discoverable even if one is malformed.
    pub(crate) errors: Vec<(String, String)>,
}

pub(crate) fn inspect(path: &Path) -> Result<ArchiveInspection, String> {
    if !path.is_absolute() || !is_path(path) { return Err("expected an absolute general scenario archive path".into()); }
    let before = revision(path)?;
    let mut works = Vec::new();
    let mut errors = Vec::new();
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        let (mut zip, entries) = imports::zip_manifest(path)?;
        let mut members: Vec<_> = entries.keys().filter(|name| is_work(name)).cloned().collect();
        members.sort();
        if members.len() > MAX_WORKS { return Err("scenario input contains too many scenarios".into()); }
        for member in members {
            let member_path = Path::new(&member);
            let summary = (|| -> Result<scenario::Summary, String> { if member_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn")) {
                // Nested WSN is native ZIP; only spool that entry, not the
                // surrounding material files. Actual decoder limits apply.
                let stage = RuntimeStage::new()?;
                let target = stage.path().join("nested.wsn");
                let mut entry = zip.by_index(entries[&member]).map_err(|e| e.to_string())?;
                let size = entry.size();
                imports::copy_exact(&mut entry, &mut File::create(&target).map_err(|e| e.to_string())?, size)?;
                imports::zip_manifest(&target)?;
                scenario::inspect(&target)
            } else if wsn::is_path(member_path) {
                let files = wsn::Files::outer_zip(path, imports::zip_archive(path)?, entries.clone(), &member)?;
                wsn::inspect_files(&files)
            } else {
                let mut entry = zip.by_index(entries[&member]).map_err(|e| e.to_string())?;
                let size = entry.size();
                if size > MAX_POSTER_BYTES as u64 { return Err("archive Summary is too large".into()); }
                let mut bytes = Vec::with_capacity(size as usize);
                imports::copy_exact(&mut entry, &mut bytes, size)?;
                scenario::parse_summary(&bytes)
            } })();
            match summary {
                Ok(summary) => works.push((member, summary)),
                Err(error) => errors.push((member, error)),
            }
        }
    } else {
        // CAB/LZH cannot always seek directly to an entry. The existing
        // bounded streaming import decoder provides the same validation.
        let stage = RuntimeStage::new()?;
        let _remaining = imports::stage_archive(path, stage.path())?;
        for (relative, dir) in imports::manifest_paths(stage.path())? {
            let member = relative.to_str().ok_or("non-Unicode scenario path")?.replace('\\', "/");
            if !dir && is_work(&member) {
                let target = stage.path().join(relative);
                let result = (|| {
                    if target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn")) { imports::zip_manifest(&target)?; }
                    scenario::inspect(&target)
                })();
                match result { Ok(summary) => works.push((member, summary)), Err(error) => errors.push((member, error)) }
            }
        }
    }
    if works.is_empty() && errors.is_empty() { return Err("no readable CardWirth scenario was found; expected Summary.wsm, Summary.xml, or WSN".into()); }
    if revision(path)? != before { return Err("scenario archive changed while reading".into()); }
    Ok(ArchiveInspection { revision: before, works, errors })
}

struct Storage { source: PathBuf, revision: String, stage: RuntimeStage, remaining: u64 }

// The one most recently opened archive can also serve the following poster
// image/document/start calls. An active game owns an independent strong
// reference so opening another poster cannot evict its assets.
thread_local! {
    static LAST: RefCell<Option<Rc<Storage>>> = const { RefCell::new(None) };
    static MOUNTS: RefCell<Vec<Weak<Storage>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
pub(crate) struct Work {
    storage: Rc<Storage>,
    source: PathBuf,
    member: String,
    path: PathBuf,
}
impl Work {
    pub(crate) fn path(&self) -> &Path { &self.path }
    pub(crate) fn source(&self) -> &Path { &self.source }
    pub(crate) fn member(&self) -> &str { &self.member }
    pub(crate) fn revision(&self) -> &str { &self.storage.revision }
    pub(crate) fn describe(&self, result: &mut Value) {
        result["scenario_path"] = json!(self.source());
        result["archive_member"] = json!(self.member());
        result["archive_revision"] = json!(self.revision());
    }
}

/// Embedded card definitions/materials are already self-contained. Their
/// provenance may refer to the original archive rather than the disposable
/// stage. Never expose the stage as the owned card's persisted origin.
pub(crate) fn persistent_origin(path: &Path) -> PathBuf {
    MOUNTS.with_borrow_mut(|mounts| {
        mounts.retain(|m| m.strong_count() > 0);
        for mount in mounts.iter().filter_map(Weak::upgrade) {
            if path.starts_with(mount.stage.path()) { return mount.source.clone(); }
        }
        path.to_owned()
    })
}

fn safe_member(member: &str) -> bool {
    !member.is_empty() && member.len() <= 2048 && !member.contains('\\') && !member.contains(':')
        && member.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.ends_with(['.', ' ']))
        && is_work(member)
}

pub(crate) fn validate_saved_reference(path: &Path, member: Option<&str>, rev: Option<&str>) -> Result<(), String> {
    match (member, rev) {
        (None, None) if !is_path(path) => Ok(()),
        (Some(member), Some(rev)) if path.is_absolute() && is_path(path) && safe_member(member) && rev.len() == 64 && rev.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(()),
        _ => Err("invalid archive scenario reference in checkpoint".into()),
    }
}

pub(crate) fn open(path: &Path, member: &str, expected: &str) -> Result<Rc<Work>, String> {
    if !path.is_absolute() || !is_path(path) || !safe_member(member)
        || expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid archive scenario reference".into());
    }
    // Always check the selected original, even if an earlier mount is cached.
    if revision(path)? != expected { return Err("scenario archive changed after inspection; select the scenario again".into()); }
    let source = imports::canonical(path)?;
    let cached = LAST.with_borrow(|last| last.as_ref().filter(|m| m.source == source && m.revision == expected).cloned());
    let storage = if let Some(storage) = cached { storage } else {
        let stage = RuntimeStage::new()?;
        let remaining = imports::stage_archive(&source, stage.path())?;
        if revision(path)? != expected { return Err("scenario archive changed while opening".into()); }
        let storage = Rc::new(Storage { source, revision: expected.to_owned(), stage, remaining });
        LAST.with_borrow_mut(|last| *last = Some(storage.clone()));
        MOUNTS.with_borrow_mut(|mounts| { mounts.retain(|m| m.strong_count() > 0); mounts.push(Rc::downgrade(&storage)); });
        storage
    };
    let selected = storage.stage.path().join(member);
    let real = imports::canonical(&selected)?;
    // In particular do not accidentally select a case-aliased or 8.3 name.
    let actual = real.strip_prefix(storage.stage.path()).ok().and_then(Path::to_str).map(|s| s.replace('\\', "/"));
    if actual.as_deref() != Some(member) || !real.is_file() { return Err("archive member no longer exists".into()); }
    if real.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn")) {
        imports::validate_nested_wsn(&real, storage.remaining)?;
    }
    Ok(Rc::new(Work { storage, source: path.to_owned(), member: member.to_owned(), path: real }))
}

pub(crate) fn request(path: &Path, req: &Value) -> Result<Option<Rc<Work>>, String> {
    saved(path, req.get("archive_member"), req.get("archive_revision"))
}

pub(crate) fn saved(path: &Path, member: Option<&Value>, rev: Option<&Value>) -> Result<Option<Rc<Work>>, String> {
    match (member, rev) {
        (None, None) if !is_path(path) => Ok(None),
        (Some(member), Some(rev)) => Ok(Some(open(path, member.as_str().ok_or("invalid archive_member")?, rev.as_str().ok_or("invalid archive_revision")?)?)),
        _ => Err("archive_member and archive_revision are required together".into()),
    }
}

pub(crate) fn is_document(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("md"))
}
pub(crate) fn sort_documents(names: &mut [String]) {
    names.sort_by(|a,b| {
        let priority = |s: &str| Path::new(s).file_stem().is_some_and(|name| name.eq_ignore_ascii_case("readme"));
        priority(b).cmp(&priority(a)).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())).then(a.cmp(b))
    });
}

fn document_text(bytes: &[u8]) -> Value {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes).0.into_owned()
    };
    json!({"text":text})
}

fn image_view(image: Vec<u8>, variants: Vec<crate::wsn_art::Variant>) -> Value {
    let mut view = json!({"image":image});
    if !variants.is_empty() { view["image_variants"] = json!(variants); }
    view
}

fn wsn_detail(files: &wsn::Files, req: &Value, image: bool, read: bool) -> Result<Value, String> {
    if image {
        let (image, variants) = wsn::read_image_variants_files(files)?;
        return Ok(image_view(image, variants));
    }
    let names = files.documents()?;
    if !read { return Ok(json!({"documents":names})); }
    let doc = req["document"].as_str().ok_or("missing document")?;
    if !names.iter().any(|name| name == doc) { return Err("unknown scenario document".into()); }
    let bytes = files.read(doc, MAX_DOCUMENT_BYTES)?.ok_or("scenario document no longer exists")?;
    Ok(document_text(&bytes))
}

/// Stored ZIP entries are seekable: read only the selected poster/document,
/// never mount the entire archive just to browse. Classic binary and a loose
/// WSN Summary.xml can be read in place; WSN nested in ZIP spools only itself.
pub(crate) fn zip_detail(path: &Path, req: &Value, image: bool, read: bool) -> Result<Option<Value>, String> {
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) { return Ok(None); }
    let member = req["archive_member"].as_str().ok_or("invalid archive_member")?;
    let expected = req["archive_revision"].as_str().ok_or("invalid archive_revision")?;
    validate_saved_reference(path, Some(member), Some(expected))?;
    if revision(path)? != expected { return Err("scenario archive changed after inspection; select the scenario again".into()); }
    let (mut zip, entries) = imports::zip_manifest(path)?;
    let index = *entries.get(member).ok_or("archive member no longer exists")?;
    let member_path = Path::new(member);
    let result = if member_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wsn")) {
        let stage = RuntimeStage::new()?;
        let target = stage.path().join("nested.wsn");
        let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
        let size = entry.size();
        imports::copy_exact(&mut entry, &mut File::create(&target).map_err(|e| e.to_string())?, size)?;
        imports::zip_manifest(&target)?;
        wsn_detail(&wsn::Files::open(&target)?, req, image, read)?
    } else if wsn::is_path(member_path) {
        wsn_detail(&wsn::Files::outer_zip(path, zip, entries, member)?, req, image, read)?
    } else if image {
        let bytes = zip_contents(&mut zip, index, MAX_POSTER_BYTES)?;
        let length = i32::from_le_bytes(bytes.get(..4).ok_or("invalid summary image length")?.try_into().unwrap());
        let length = usize::try_from(length).ok().filter(|len| *len <= scenario::MAX_IMAGE_BYTES).ok_or("invalid summary image length")?;
        image_view(bytes.get(4..4+length).ok_or("invalid summary image length")?.to_vec(), Vec::new())
    } else {
        let prefix = member.rsplit_once('/').map_or(String::new(), |(dir, _)| format!("{dir}/"));
        let mut names: Vec<String> = entries.keys().filter_map(|name| name.strip_prefix(&prefix).filter(|name| is_document(name)).map(str::to_owned)).collect();
        sort_documents(&mut names);
        if !read { json!({"documents":names}) }
        else {
            let doc = req["document"].as_str().ok_or("missing document")?;
            if !names.iter().any(|name| name == doc) { return Err("unknown scenario document".into()); }
            let index = entries[&format!("{prefix}{doc}")];
            document_text(&zip_contents(&mut zip, index, MAX_DOCUMENT_BYTES)?)
        }
    };
    if revision(path)? != expected { return Err("scenario archive changed while reading".into()); }
    Ok(Some(result))
}

fn zip_contents(zip: &mut zip::ZipArchive<File>, index: usize, limit: usize) -> Result<Vec<u8>, String> {
    let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
    let size = entry.size();
    if size > limit as u64 { return Err("archive resource exceeds the size limit".into()); }
    let mut bytes = Vec::with_capacity(size as usize);
    imports::copy_exact(&mut entry, &mut bytes, size)?;
    Ok(bytes)
}

pub(crate) fn documents(path: &Path, req: &Value, read: bool) -> Result<Value, String> {
    if let Some(result) = zip_detail(path, req, false, read)? { return Ok(result); }
    let mounted = request(path, req)?;
    let path = mounted.as_ref().map_or(path, |work| work.path());
    let (names, files) = if wsn::is_path(path) {
        let files = wsn::Files::open(path)?;
        (files.documents()?, Some(files))
    } else {
        if !is_work(path.file_name().and_then(|s| s.to_str()).unwrap_or("")) { return Err("expected scenario Summary path".into()); }
        let directory = path.parent().ok_or("missing scenario directory")?;
        let mut names = Vec::new();
        for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() { continue; }
            if let Ok(name) = entry.file_name().into_string() { if is_document(&name) { names.push(name); } }
        }
        sort_documents(&mut names);
        (names, None)
    };
    if !read { return Ok(json!({"documents":names})); }
    let doc = req["document"].as_str().ok_or("missing document")?;
    if !names.iter().any(|name| name == doc) { return Err("unknown scenario document".into()); }
    let bytes = if let Some(files) = files {
        files.read(doc, MAX_DOCUMENT_BYTES)?.ok_or("scenario document no longer exists")?
    } else {
        let root = imports::canonical(path.parent().ok_or("missing scenario directory")?)?;
        let file = imports::canonical(&root.join(doc))?;
        if file.parent() != Some(root.as_path()) { return Err("invalid scenario document path".into()); }
        let mut bytes = Vec::new();
        File::open(file).map_err(|e| e.to_string())?.take(MAX_DOCUMENT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_DOCUMENT_BYTES { return Err("scenario document exceeds the size limit".into()); }
        bytes
    };
    Ok(document_text(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn fixture(path: &Path, bad: bool) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        let props = |title: &str| format!(r#"<Summary dataVersion="4"><Property><Name>{title}</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property></Summary>"#);
        for (name, bytes) in [("a/Summary.xml", props("First")), ("b/Summary.xml", props("Second"))] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes.as_bytes()).unwrap();
        }
        if bad {
            zip.start_file("../outside.txt", SimpleFileOptions::default()).unwrap();
            zip.write_all(b"bad").unwrap();
        }
        zip.finish().unwrap();
    }
    #[test]
    fn runtime_storage_reclaims_only_abandoned_leases() {
        let root = imports::Stage::new(&imports::canonical(&std::env::temp_dir()).unwrap()).unwrap();
        let live = RuntimeStage::new_at(&root.0).unwrap();
        let unrelated = root.0.join("ordinary-user-folder");
        fs::create_dir(&unrelated).unwrap();
        let orphan = imports::Stage::new(&root.0).unwrap();
        let orphan_path = orphan.0.clone();
        let lock = lock_file(&orphan_path.join(LEASE), true).unwrap();
        lock.try_lock().unwrap();
        drop(lock);
        std::mem::forget(orphan); // model a process interrupted before Drop
        let next = RuntimeStage::new_at(&root.0).unwrap();
        assert!(live.path().is_dir());
        assert!(next.path().is_dir());
        assert!(unrelated.is_dir());
        assert!(!orphan_path.exists());
    }

    #[test]
    fn bad_poster_does_not_hide_unrelated_member() {
        let stage = imports::Stage::new(&imports::canonical(&std::env::temp_dir()).unwrap()).unwrap();
        let file = stage.0.join("bundle.zip");
        let mut zip = ZipWriter::new(File::create(&file).unwrap());
        zip.start_file("valid/Summary.xml", SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"<Summary><Property><Name>Valid</Name><StartAreaId>1</StartAreaId></Property></Summary>"#).unwrap();
        zip.start_file("bad/Summary.xml", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"malformed").unwrap();
        zip.start_file("bad.wsn", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"not a zip").unwrap();
        zip.finish().unwrap();
        let inspection = inspect(&file).unwrap();
        assert_eq!(inspection.works.len(), 1);
        assert_eq!(inspection.works[0].0, "valid/Summary.xml");
        assert_eq!(inspection.errors.len(), 2);
        assert!(open(&file, "valid/Summary.xml", &inspection.revision).is_ok());
        assert!(open(&file, "bad.wsn", &inspection.revision).is_err());
    }

    #[test]
    fn archive_posters_distinguish_members_and_reject_traversal() {
        let stage = imports::Stage::new(&imports::canonical(&std::env::temp_dir()).unwrap()).unwrap();
        let file = stage.0.join("bundle.zip");
        fixture(&file, false);
        let inspected = inspect(&file).unwrap();
        assert_eq!(inspected.revision.len(), 64);
        assert!(inspected.errors.is_empty());
        assert_eq!(inspected.works.iter().map(|(member, summary)| (member.as_str(), summary.title.as_str())).collect::<Vec<_>>(), vec![("a/Summary.xml", "First"), ("b/Summary.xml", "Second")]);
        fixture(&file, true);
        assert!(inspect(&file).is_err());
    }
}
