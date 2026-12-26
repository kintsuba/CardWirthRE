//! Staged, bounded scenario imports. Archive metadata never supplies an output
//! path directly, and archives are never run or registered by this module.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::{event, scenario, wsn};

pub(crate) const ENTRY_LIMIT: usize = 8192;
const SCENARIO_LIMIT: usize = 64;
const DEPTH_LIMIT: usize = 24;
pub(crate) const FILE_LIMIT: u64 = 128 * 1024 * 1024;
pub(crate) const ARCHIVE_LIMIT: u64 = 512 * 1024 * 1024;
pub(crate) const EXPANDED_LIMIT: u64 = 768 * 1024 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);

type ImportResult<T> = Result<T, String>;

#[derive(Clone, Copy)]
enum SourceKind {
    Directory,
    Wsn,
    Zip,
    Cab,
    SevenZ,
    Lzh,
}

impl SourceKind {
    fn label(self) -> &'static str {
        match self {
            Self::Directory => "directory",
            Self::Wsn => "WSN",
            Self::Zip => "ZIP",
            Self::Cab => "CAB",
            Self::SevenZ => "7z",
            Self::Lzh => "LZH",
        }
    }
}

pub(crate) struct Stage(pub(crate) PathBuf);

impl Stage {
    pub(crate) fn new(root: &Path) -> ImportResult<Self> {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "cannot allocate temporary import name")?
            .as_nanos();
        for _ in 0..32 {
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!(
                ".reiwa-import-{}-{epoch:x}-{serial:x}.partial",
                std::process::id()
            ));
            let builder = stage_builder();
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(format!("cannot create import staging directory: {e}")),
            }
        }
        Err("cannot allocate temporary import directory".into())
    }
}

fn stage_builder() -> fs::DirBuilder {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    }
    #[cfg(not(unix))]
    fs::DirBuilder::new()
}

pub(crate) fn is_stage_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| name.starts_with(".reiwa-import-") && name.ends_with(".partial"))
}

impl Drop for Stage {
    fn drop(&mut self) {
        // Only this exact, uniquely created directory is owned by this guard.
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryType {
    File,
    Directory,
}

#[derive(Default)]
struct Entries {
    names: HashMap<String, (String, EntryType, bool)>,
    count: usize,
}

impl Entries {
    fn register(&mut self, value: &str, kind: EntryType) -> ImportResult<PathBuf> {
        self.count += 1;
        if self.count > ENTRY_LIMIT {
            return Err("archive or folder has too many entries".into());
        }
        let normalized = value.replace('\\', "/");
        let normalized = if kind == EntryType::Directory {
            normalized.strip_suffix('/').unwrap_or(&normalized)
        } else {
            &normalized
        };
        let parts: Vec<_> = normalized.split('/').collect();
        if parts.len() > DEPTH_LIMIT || normalized.len() > 2048 {
            return Err("scenario entry path is too long".into());
        }
        let mut path = PathBuf::new();
        let mut relative = String::new();
        for (index, part) in parts.iter().enumerate() {
            safe_component(part)?;
            let last = index + 1 == parts.len();
            let current_kind = if last { kind } else { EntryType::Directory };
            if !relative.is_empty() {
                relative.push('/');
            }
            relative.push_str(part);
            path.push(part);
            let folded = relative.to_uppercase();
            match self.names.get_mut(&folded) {
                Some((previous, previous_kind, explicit))
                    if previous == &relative
                        && *previous_kind == EntryType::Directory
                        && current_kind == EntryType::Directory
                        && !(last && *explicit) =>
                {
                    *explicit |= last;
                }
                Some(_) => {
                    return Err(format!(
                        "scenario contains duplicate or conflicting entry: {relative}"
                    ))
                }
                None => {
                    self.names
                        .insert(folded, (relative.clone(), current_kind, last));
                }
            }
        }
        Ok(path)
    }
}

fn safe_component(part: &str) -> ImportResult<()> {
    if part.is_empty()
        || part == "."
        || part == ".."
        || is_stage_name(std::ffi::OsStr::new(part))
        || part.ends_with(['.', ' '])
        || part.encode_utf16().count() > 255
        || part.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\')
        })
    {
        return Err("scenario contains an unsafe file or folder name".into());
    }
    // Device names are reserved even with extensions or spaces before the dot.
    let stem = part
        .split('.')
        .next()
        .unwrap()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || ["COM", "LPT"]
        .iter()
        .filter_map(|name| stem.strip_prefix(name))
        .any(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    {
        return Err("scenario contains a reserved Windows device name".into());
    }
    Ok(())
}

fn checked_metadata(path: &Path) -> ImportResult<Metadata> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_type().is_symlink()
        || has_reparse_point(&meta)
        || !(meta.is_dir() || meta.is_file())
    {
        return Err(
            "scenario import does not follow symbolic links, reparse points, or special files"
                .into(),
        );
    }
    Ok(meta)
}

#[cfg(windows)]
fn has_reparse_point(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn has_reparse_point(_: &Metadata) -> bool {
    false
}

fn requested_path<'a>(request: &'a Value, key: &str) -> ImportResult<&'a Path> {
    let path = request[key]
        .as_str()
        .map(Path::new)
        .ok_or_else(|| format!("missing {key}"))?;
    if !path.is_absolute() {
        return Err(format!("{key} must be an absolute local path"));
    }
    Ok(path)
}

pub(crate) fn canonical(path: &Path) -> ImportResult<PathBuf> {
    fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn is_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}

fn has_name(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case(name))
}

fn source(path: &Path) -> ImportResult<(PathBuf, SourceKind)> {
    let meta = checked_metadata(path)?;
    let canonical_path = canonical(path)?;
    if meta.is_dir() {
        return Ok((canonical_path, SourceKind::Directory));
    }
    if has_name(path, "Summary.wsm") || has_name(path, "Summary.xml") {
        return Ok((
            canonical_path
                .parent()
                .ok_or("missing scenario folder")?
                .to_owned(),
            SourceKind::Directory,
        ));
    }
    if meta.len() > ARCHIVE_LIMIT {
        return Err("scenario archive exceeds the input size limit".into());
    }
    let kind = if is_extension(path, "wsn") {
        SourceKind::Wsn
    } else if is_extension(path, "zip") {
        SourceKind::Zip
    } else if is_extension(path, "7z") {
        SourceKind::SevenZ
    } else if is_extension(path, "cab") {
        SourceKind::Cab
    } else if is_extension(path, "lzh") || is_extension(path, "lha") {
        SourceKind::Lzh
    } else {
        return Err("unsupported scenario input; select a folder, Summary.wsm, Summary.xml, WSN, ZIP, 7z, CAB, LZH or LHA".into());
    };
    Ok((canonical_path, kind))
}

struct Unpack<'a> {
    root: &'a Path,
    entries: Entries,
    remaining: u64,
}

impl<'a> Unpack<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            entries: Entries::default(),
            remaining: EXPANDED_LIMIT,
        }
    }

    fn directory(&mut self, name: &str) -> ImportResult<()> {
        let rel = self.entries.register(name, EntryType::Directory)?;
        ensure_stage_directory(&self.root.join(rel))
    }

    fn file(&mut self, name: &str, size: u64, input: impl Read) -> ImportResult<()> {
        let rel = self.entries.register(name, EntryType::File)?;
        check_size(size, self.remaining)?;
        let path = self.root.join(rel);
        ensure_stage_directory(path.parent().ok_or("missing entry directory")?)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("cannot stage scenario file: {e}"))?;
        copy_exact(input, &mut out, size)?;
        self.remaining -= size;
        Ok(())
    }

    fn directory_tree(&mut self, input: &Path, prefix: &str, depth: usize) -> ImportResult<()> {
        if depth >= DEPTH_LIMIT {
            return Err("scenario directory tree is too deep".into());
        }
        for item in fs::read_dir(input).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            let file_name = item.file_name();
            let component = file_name
                .to_str()
                .ok_or("scenario has a non-Unicode file name")?;
            safe_component(component)?;
            let name = if prefix.is_empty() {
                component.to_owned()
            } else {
                format!("{prefix}/{component}")
            };
            let path = item.path();
            let meta = checked_metadata(&path)?;
            if meta.is_dir() {
                self.directory(&name)?;
                self.directory_tree(&path, &name, depth + 1)?;
            } else {
                let input = File::open(&path).map_err(|e| e.to_string())?;
                self.file(&name, meta.len(), input)?;
            }
        }
        Ok(())
    }
}

fn ensure_stage_directory(path: &Path) -> ImportResult<()> {
    fs::create_dir_all(path).map_err(|e| format!("cannot stage scenario directory: {e}"))?;
    // Also detect filesystem-specific aliases (for example Windows 8.3
    // short names) that need not compare equal as strings in the manifest.
    if canonical(path)? != path || !checked_metadata(path)?.is_dir() {
        return Err("scenario directory resolves to a conflicting name".into());
    }
    Ok(())
}

fn check_size(size: u64, remaining: u64) -> ImportResult<()> {
    if size > FILE_LIMIT || size > remaining {
        Err("scenario exceeds the expanded size limit".into())
    } else {
        Ok(())
    }
}

pub(crate) fn copy_exact(input: impl Read, out: &mut impl io::Write, size: u64) -> ImportResult<()> {
    // The extra read verifies end-of-stream and decoder checksum while bounding
    // disk writes. A changed source or dishonest size field invalidates the stage.
    let actual =
        io::copy(&mut input.take(size.saturating_add(1)), out).map_err(|e| e.to_string())?;
    if actual != size {
        return Err("scenario entry has a different size than declared".into());
    }
    Ok(())
}

pub(crate) fn file_at(path: &Path) -> ImportResult<File> {
    let meta = checked_metadata(path)?;
    if !meta.is_file() || meta.len() > ARCHIVE_LIMIT {
        return Err("invalid or oversized scenario archive".into());
    }
    File::open(path).map_err(|e| e.to_string())
}

fn decode_legacy(bytes: &[u8]) -> ImportResult<String> {
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(std::borrow::Cow::into_owned)
        .ok_or_else(|| "archive file name is neither valid UTF-8 nor Japanese CP932".into())
}

fn decode_name(bytes: &[u8]) -> ImportResult<String> {
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .or_else(|_| decode_legacy(bytes))
}

pub(crate) fn zip_archive(path: &Path) -> ImportResult<ZipArchive<File>> {
    let mut file = file_at(path)?;
    let mut head = [0; 4];
    file.read_exact(&mut head).map_err(|e| e.to_string())?;
    if !matches!(&head, b"PK\x03\x04" | b"PK\x05\x06") {
        return Err("input is not a supported ZIP or WSN archive".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let archive = ZipArchive::new(file).map_err(|e| format!("invalid ZIP archive: {e}"))?;
    if archive.len() > ENTRY_LIMIT || archive.is_empty() {
        return Err("ZIP archive is empty or has too many entries".into());
    }
    Ok(archive)
}

/// Validate names, file kinds and declared expansion of all ZIP entries before
/// any poster is shown. During indexing, only poster resources are decoded;
/// full streaming/CRC validation is required before mounting an adventure.
pub(crate) fn zip_manifest(path: &Path) -> ImportResult<(ZipArchive<File>, HashMap<String, usize>)> {
    let mut archive = zip_archive(path)?;
    let mut manifest = Entries::default();
    let mut remaining = EXPANDED_LIMIT;
    let mut files = HashMap::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(|e| format!("cannot read ZIP entry: {e}"))?;
        let (name, directory, size) = zip_entry_info(&file)?;
        manifest.register(&name, if directory { EntryType::Directory } else { EntryType::File })?;
        if !directory {
            check_size(size, remaining)?;
            remaining -= size;
            files.insert(name.replace('\\', "/"), index);
        }
    }
    Ok((archive, files))
}

fn zip_entry_info(file: &zip::read::ZipFile<'_, File>) -> ImportResult<(String, bool, u64)> {
    let directory = file.is_dir();
    let mode = file.unix_mode().unwrap_or(0) & 0o170000;
    if file.is_symlink() || !(mode == 0 || mode == if directory { 0o040000 } else { 0o100000 }) {
        return Err("ZIP contains a symbolic link or special entry".into());
    }
    let raw_name = file.name_raw();
    let name = if raw_name.is_ascii() && file.name() != std::str::from_utf8(raw_name).unwrap() {
        file.name().to_owned()
    } else {
        decode_name(raw_name)?
    };
    let size = file.size();
    if directory && size != 0 {
        return Err("ZIP directory entry unexpectedly contains data".into());
    }
    Ok((name, directory, size))
}

/// Bounded archive mount, using precisely the import decoder/path policy.
/// Staging is disposable and never writes to the user's original directory.
pub(crate) fn stage_archive(path: &Path) -> ImportResult<Stage> {
    let (path, kind) = source(path)?;
    if matches!(kind, SourceKind::Directory | SourceKind::Wsn) {
        return Err("expected a general scenario archive".into());
    }
    let root = canonical(&std::env::temp_dir())?;
    let stage = Stage::new(&root)?;
    let mut remaining = stage_input(&path, kind, &stage.0)?;
    // Include inner WSNs in the shared expansion budget. Only the selected
    // adventure's parser validates its start area, as for a loose scenario.
    let mut count = 0usize;
    for (relative, directory) in manifest_paths(&stage.0)? {
        if directory { continue; }
        if is_extension(&relative, "wsn") || has_name(&relative, "Summary.xml") || has_name(&relative, "Summary.wsm") {
            count += 1;
            if count > SCENARIO_LIMIT { return Err("scenario input contains too many scenarios".into()); }
            if is_extension(&relative, "wsn") { zip_entries(&stage.0.join(relative), None, &mut remaining)?; }
        }
    }
    if count == 0 { return Err("no readable CardWirth scenario was found; expected Summary.wsm, Summary.xml, or WSN".into()); }
    Ok(stage)
}

fn zip_entries(
    path: &Path,
    mut output: Option<&mut Unpack<'_>>,
    remaining: &mut u64,
) -> ImportResult<()> {
    let mut archive = zip_archive(path)?;
    // For a native WSN, validate entries without extracting them.
    let mut manifest = Entries::default();
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|e| format!("cannot read ZIP entry: {e}"))?;
        let (name, directory, size) = zip_entry_info(&file)?;
        if let Some(out) = output.as_deref_mut() {
            if directory {
                out.directory(&name)?;
            } else {
                out.file(&name, size, &mut file)?;
            }
        } else {
            if file.name().replace('\\', "/") != name.replace('\\', "/") {
                return Err("native WSN entry names must be UTF-8".into());
            }
            manifest.register(
                &name,
                if directory {
                    EntryType::Directory
                } else {
                    EntryType::File
                },
            )?;
            if !directory {
                check_size(size, *remaining)?;
                copy_exact(&mut file, &mut io::sink(), size)?;
                *remaining -= size;
            }
        }
    }
    Ok(())
}

fn unpack_cab(path: &Path, out: &mut Unpack<'_>) -> ImportResult<()> {
    // CAB library lookup is lossy UTF-8 for legacy names. Use the bounded
    // CFFILE table for the raw names and refuse ambiguous decoder keys.
    let mut input = BufReader::new(file_at(path)?);
    let mut header = [0u8; 36];
    input.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header[..4] != b"MSCF" {
        return Err("input is not a CAB archive".into());
    }
    let count = u16::from_le_bytes(header[28..30].try_into().unwrap()) as usize;
    let flags = u16::from_le_bytes(header[30..32].try_into().unwrap());
    if count == 0 || count > ENTRY_LIMIT || flags & 3 != 0 {
        return Err("CAB is empty, has too many entries, or spans multiple files".into());
    }
    let first = u32::from_le_bytes(header[16..20].try_into().unwrap());
    input
        .seek(SeekFrom::Start(u64::from(first)))
        .map_err(|e| e.to_string())?;
    let mut entries = Vec::with_capacity(count);
    let mut names = HashSet::new();
    let mut seek_work = 0u64;
    for _ in 0..count {
        let mut record = [0u8; 16];
        input.read_exact(&mut record).map_err(|e| e.to_string())?;
        let size = u64::from(u32::from_le_bytes(record[..4].try_into().unwrap()));
        let offset = u64::from(u32::from_le_bytes(record[4..8].try_into().unwrap()));
        let attributes = u16::from_le_bytes(record[14..16].try_into().unwrap());
        seek_work += offset + size;
        // The decoder may restart at the first block for every file.
        if seek_work > 2 * 1024 * 1024 * 1024 || offset + size > EXPANDED_LIMIT {
            return Err("CAB exceeds the decompression work limit".into());
        }
        if attributes & 0x10 != 0 {
            return Err("unexpected directory record in CAB".into());
        }
        let mut raw = Vec::new();
        loop {
            let mut byte = [0];
            input.read_exact(&mut byte).map_err(|e| e.to_string())?;
            if byte[0] == 0 {
                break;
            }
            if raw.len() >= 1024 {
                return Err("CAB entry name is too long".into());
            }
            raw.push(byte[0]);
        }
        let key = String::from_utf8_lossy(&raw).into_owned();
        if !names.insert(key.clone()) {
            return Err("CAB entry names are ambiguous".into());
        }
        let name = if attributes & 0x80 != 0 {
            std::str::from_utf8(&raw)
                .map_err(|_| "invalid UTF-8 CAB path")?
                .to_owned()
        } else {
            decode_legacy(&raw)?
        };
        entries.push((key, name, size));
    }
    input.rewind().map_err(|e| e.to_string())?;
    let mut archive = cab::Cabinet::new(input).map_err(|e| format!("invalid CAB archive: {e}"))?;
    for (key, name, size) in entries {
        if archive
            .get_file_entry(&key)
            .is_none_or(|entry| u64::from(entry.uncompressed_size()) != size)
        {
            return Err("CAB directory does not match its file records".into());
        }
        let mut reader = archive
            .read_file(&key)
            .map_err(|e| format!("cannot read CAB entry: {e}"))?;
        out.file(&name, size, &mut reader)?;
    }
    Ok(())
}

fn lzh_name(header: &delharc::LhaHeader) -> ImportResult<String> {
    let mut filename = None;
    let mut directory = None;
    for extra in header.iter_extra() {
        match extra {
            [0x01, raw @ ..] if filename.is_none() => filename = Some(raw),
            [0x02, raw @ ..] if directory.is_none() => directory = Some(raw),
            [0x01 | 0x02, ..] => return Err("LZH has ambiguous path metadata".into()),
            [0x50, lo, hi] => {
                let mode = u16::from_le_bytes([*lo, *hi]) & 0o170000;
                if !(mode == 0
                    || mode
                        == if header.is_directory() {
                            0o040000
                        } else {
                            0o100000
                        })
                {
                    return Err("LZH contains a symbolic link or special entry".into());
                }
            }
            [0x50, ..] => return Err("LZH has invalid file type metadata".into()),
            _ => {}
        }
    }
    let mut prefix = String::new();
    if let Some(raw) = directory {
        let normalized = raw
            .iter()
            .map(|&byte| if byte == 0xff { b'/' } else { byte })
            .collect::<Vec<_>>();
        prefix = decode_name(&normalized)?;
        if !prefix.is_empty() && !prefix.ends_with(['/', '\\']) {
            prefix.push('/');
        }
    }
    let filename = decode_name(filename.unwrap_or(&header.filename))?;
    prefix.push_str(&filename);
    Ok(prefix)
}

fn unpack_lzh(path: &Path, out: &mut Unpack<'_>) -> ImportResult<()> {
    let mut input = BufReader::new(file_at(path)?);
    let mut head = [0u8; 7];
    input.read_exact(&mut head).map_err(|e| e.to_string())?;
    if head[2] != b'-' || head[6] != b'-' {
        return Err("input is not a supported LZH archive".into());
    }
    input.rewind().map_err(|e| e.to_string())?;
    let mut archive =
        delharc::LhaDecodeReader::new(input).map_err(|e| format!("invalid LZH archive: {e}"))?;
    if archive.is_absent() {
        return Err("LZH archive is empty".into());
    }
    loop {
        let header = archive.header();
        let name = lzh_name(header)?;
        let size = header.original_size;
        if header.is_directory() {
            if size != 0 || header.compressed_size != 0 {
                return Err("invalid LZH directory entry".into());
            }
            out.directory(&name)?;
        } else {
            if !archive.is_decoder_supported() {
                return Err("LZH archive uses an unsupported compression method".into());
            }
            out.file(&name, size, &mut archive)?;
            archive
                .crc_check()
                .map_err(|e| format!("invalid LZH entry checksum: {e}"))?;
        }
        if !archive
            .next_file()
            .map_err(|e| format!("cannot read LZH entry: {e}"))?
        {
            break;
        }
    }
    Ok(())
}

fn unpack_7z(path: &Path, out: &mut Unpack<'_>) -> ImportResult<()> {
    crate::sevenz::for_each_entry(file_at(path)?, |name, directory, size, reader| {
        if directory {
            out.directory(name)
        } else {
            out.file(name, size, reader)
        }
    })
}

fn stage_input(path: &Path, kind: SourceKind, root: &Path) -> ImportResult<u64> {
    let mut out = Unpack::new(root);
    match kind {
        SourceKind::Directory => out.directory_tree(path, "", 0)?,
        SourceKind::Wsn => {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("invalid WSN file name")?;
            let input = file_at(path)?;
            let size = input.metadata().map_err(|e| e.to_string())?.len();
            out.file(name, size, input)?;
        }
        SourceKind::Zip => zip_entries(path, Some(&mut out), &mut 0)?,
        SourceKind::Cab => unpack_cab(path, &mut out)?,
        SourceKind::SevenZ => unpack_7z(path, &mut out)?,
        SourceKind::Lzh => unpack_lzh(path, &mut out)?,
    }
    Ok(out.remaining)
}

struct Found {
    relative: PathBuf,
    title: String,
    format: scenario::Format,
}

pub(crate) fn manifest_paths(root: &Path) -> ImportResult<Vec<(PathBuf, bool)>> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let is_directory = checked_metadata(&path)?.is_dir();
            paths.push((
                path.strip_prefix(root)
                    .map_err(|_| "staged path escaped")?
                    .to_owned(),
                is_directory,
            ));
            if is_directory {
                pending.push(path);
            }
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

fn validate(root: &Path, mut remaining: u64) -> ImportResult<(String, Vec<Found>)> {
    let mut digest = Sha256::new();
    let mut scenarios = Vec::new();
    digest.update(b"cardwirth-scenario-import-v1\0");
    for (relative, directory) in manifest_paths(root)? {
        let text = relative.to_str().ok_or("invalid Unicode stage path")?;
        digest.update((text.len() as u64).to_le_bytes());
        digest.update(text.as_bytes());
        digest.update([u8::from(directory)]);
        if directory {
            continue;
        }
        let path = root.join(&relative);
        let mut input = File::open(&path).map_err(|e| e.to_string())?;
        let size = input.metadata().map_err(|e| e.to_string())?.len();
        digest.update(size.to_le_bytes());
        let mut chunk = [0; 32 * 1024];
        loop {
            let count = input.read(&mut chunk).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            digest.update(&chunk[..count]);
        }
        let wsn_archive = is_extension(&path, "wsn");
        if !wsn_archive && !has_name(&path, "Summary.wsm") && !has_name(&path, "Summary.xml") {
            continue;
        }
        if scenarios.len() >= SCENARIO_LIMIT {
            return Err("scenario input contains too many scenarios".into());
        }
        if wsn_archive {
            zip_entries(&path, None, &mut remaining)?;
        }
        let summary =
            validate_summary(&path).map_err(|e| format!("{}: {e}", relative.display()))?;
        scenarios.push(Found {
            relative,
            title: summary.title,
            format: summary.format,
        });
    }
    if scenarios.is_empty() {
        return Err(
            "no readable CardWirth scenario was found; expected Summary.wsm, Summary.xml, or WSN"
                .into(),
        );
    }
    Ok((format!("{:x}", digest.finalize()), scenarios))
}

fn validate_summary(path: &Path) -> ImportResult<scenario::Summary> {
    if wsn::is_path(path) {
        let files = wsn::Files::open(path)?;
        let summary = wsn::inspect_files(&files)?;
        let mut scene = event::Scene::new(Ok(Default::default()));
        let (_, cards) = wsn::open_area(&files, summary.start_area, &mut scene)?
            .ok_or("missing WSN start area")?;
        cards?;
        return Ok(summary);
    }
    let summary = scenario::inspect(path)?;
    match summary.format {
        scenario::Format::Next => crate::scenario_runtime::validate_import_area(path, &summary)?,
        scenario::Format::Classic => {
            let mut scene = event::Scene::new(Ok(Default::default()));
            let directory = path.parent().ok_or("missing scenario directory")?;
            let (_, (_, cards)) = crate::open_area(directory, summary.start_area, &mut scene)?
                .ok_or("missing Classic start area")?;
            cards?;
        }
        scenario::Format::Wsn => return Err("invalid binary scenario format".into()),
    }
    Ok(summary)
}

fn install_name(title: &str) -> String {
    let sanitized: String = title
        .chars()
        .take(48)
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let title = sanitized.trim().trim_end_matches(['.', ' ']);
    if safe_component(title).is_ok() && !title.starts_with('.') {
        title.to_owned()
    } else {
        "CardWirth scenario".to_owned()
    }
}

fn install(stage: &mut Stage, dir: &Path, title: &str) -> ImportResult<PathBuf> {
    let base = install_name(title);
    for number in 1..=1000 {
        let name = if number == 1 {
            base.clone()
        } else {
            format!("{base} ({number})")
        };
        let candidate = dir.join(name);
        match fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
        match rename_new(&stage.0, &candidate) {
            Ok(()) => {
                stage.0.clear();
                return Ok(candidate);
            }
            Err(_) if fs::symlink_metadata(&candidate).is_ok() => continue,
            Err(e) => {
                return Err(format!(
                    "cannot install scenario without replacing existing files: {e}"
                ))
            }
        }
    }
    Err("too many copies of this scenario already exist".into())
}

#[cfg(windows)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    let existing: Vec<u16> = from.as_os_str().encode_wide().chain([0]).collect();
    let new: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: Both buffers are owned and NUL terminated for this call. Win32
    // MoveFileW refuses existing targets; no replace/copy flag is requested.
    if unsafe { MoveFileW(existing.as_ptr(), new.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: The two owned NUL-terminated paths live through the OS call.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "atomic no-replace install is unavailable",
    ))
}

/// Import a single user-selected local Py skin. Reuse the scenario import's
/// bounded unpacker, private staging directory and atomic no-replace publish;
/// the package is data only and is never executed.
pub(crate) fn handle_skin(command: &str, request: &Value) -> ImportResult<Value> {
    let requested = requested_path(request, "path")?;
    checked_metadata(requested)?;
    let (source, kind) = if requested.is_dir() {
        (canonical(requested)?, SourceKind::Directory)
    } else if has_name(requested, "Skin.xml") {
        (canonical(requested.parent().ok_or("missing skin directory")?)?, SourceKind::Directory)
    } else if is_extension(requested, "zip") {
        let meta = checked_metadata(requested)?;
        if meta.len() > ARCHIVE_LIMIT { return Err("skin ZIP exceeds the input size limit".into()); }
        (canonical(requested)?, SourceKind::Zip)
    } else { return Err("select a skin folder, Skin.xml or ZIP".into()); };
    let configured = crate::skin::root().ok_or("skin root is not configured")?;
    let install = command == "import_skin";
    let expected = if install {
        let value = request["source_revision"].as_str().ok_or("inspect the skin first")?;
        if value.len() != 64 || !value.bytes().all(|b|b.is_ascii_hexdigit()) {return Err("invalid skin source_revision".into());}
        Some(value)
    } else {None};
    // The configured root is the sole destination; never accept a ZIP path as
    // an arbitrary destination or stage inside the source tree.
    let destination = if install {
        if !configured.exists() {
            let parent=configured.parent().ok_or("missing skin root parent")?;
            if !checked_metadata(parent)?.is_dir() {return Err("skin root parent is not a directory".into());}
            fs::create_dir(&configured).map_err(|e|format!("cannot create skin root: {e}"))?;
        }
        if !checked_metadata(&configured)?.is_dir() {return Err("skin root is not a directory".into());}
        Some(canonical(&configured)?)
    } else {None};
    let root = destination.clone().unwrap_or(canonical(&std::env::temp_dir())?);
    if root.starts_with(&source) {return Err("cannot stage a skin import inside its source folder".into());}
    let mut stage = Stage::new(&root)?;
    stage_input(&source,kind,&stage.0)?;
    let paths=manifest_paths(&stage.0)?;
    let mut definitions=paths.iter().filter(|(path,dir)| !*dir && has_name(path,"Skin.xml"));
    let (definition_path,_)=definitions.next().ok_or("no Skin.xml found in the selected skin")?;
    if definitions.next().is_some() {return Err("multiple Skin.xml files found; select one skin folder".into());}
    let relative=definition_path.parent().ok_or("missing skin definition directory")?;
    let skin_root=stage.0.join(relative);
    if paths.iter().any(|(path,dir)| !*dir && !path.starts_with(relative)) {
        return Err("archive contains files outside its skin folder; select the unpacked skin folder to avoid losing package files".into());
    }
    let id=if relative.as_os_str().is_empty() {
        match kind { SourceKind::Zip=>source.file_stem(), _=>source.file_name() }
    } else {relative.file_name()}.and_then(|s|s.to_str()).ok_or("invalid skin folder name")?;
    safe_component(id)?;
    let xml=crate::skin::read_skin_xml(&stage.0.join(definition_path))?;
    let definition=crate::skin::parse(id,&xml)?;
    crate::material::read_skin_actions(&[skin_root.clone()])?;
    // Hash every staged byte, including wrapper names and the chosen ID.
    // Reject executable/script files; resources are static WSN XML and media.
    let mut digest=Sha256::new();
    digest.update(b"cardwirth-skin-import-v1\0");
    digest.update((id.len() as u64).to_le_bytes());digest.update(id.as_bytes());
    for (path,dir) in &paths {
        let text=path.to_str().ok_or("invalid Unicode skin path")?;
        digest.update((text.len() as u64).to_le_bytes());digest.update(text.as_bytes());digest.update([u8::from(*dir)]);
        if *dir {continue;}
        if path.extension().and_then(|s|s.to_str()).is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(),"exe"|"dll"|"com"|"bat"|"cmd"|"ps1"|"msi"|"scr"|"vbs"|"js"|"jse"|"wsf"|"lnk"|"url"|"py"|"pyd"|"reg"|"hta"|"cpl")) {
            return Err(format!("skin import refuses executable/script file: {}",path.display()));
        }
        let mut input=file_at(&stage.0.join(path))?;
        digest.update(input.metadata().map_err(|e|e.to_string())?.len().to_le_bytes());
        let mut chunk=[0;32768];
        loop {let count=input.read(&mut chunk).map_err(|e|e.to_string())?;if count==0{break;}digest.update(&chunk[..count]);}
    }
    let revision=format!("{:x}",digest.finalize());
    let mut result=json!({"source_revision":revision,"definition":definition,"skin_id":id,"source_kind":kind.label()});
    if let Some(destination)=destination {
        if expected!=Some(&revision) {return Err("skin source changed after inspection; inspect it again".into());}
        if canonical(&configured)?!=destination || !checked_metadata(&destination)?.is_dir() {return Err("skin destination changed during import".into());}
        let target=destination.join(id);
        // Also prevent case-folded alias conflicts on case-sensitive platforms.
        for entry in fs::read_dir(&destination).map_err(|e|e.to_string())? {
            let entry=entry.map_err(|e|e.to_string())?;
            if entry.file_name().to_string_lossy().to_uppercase()==id.to_uppercase() {
                return Err("skin with this ID is already installed; no files replaced".into());
            }
        }
        if !skin_root.join("Skin.xml").is_file() {
            fs::rename(stage.0.join(definition_path),skin_root.join("Skin.xml")).map_err(|e|e.to_string())?;
        }
        rename_new(&skin_root,&target).map_err(|e|format!("cannot install skin without replacing files: {e}"))?;
        if skin_root==stage.0 {stage.0=PathBuf::new();}
        result["installed_path"]=json!(target);
    }
    Ok(result)
}

/// Snapshot an archive before inspection/copy. The bounded, private copy is
/// the exact byte sequence we validate; neither a same-size source edit nor a
/// change to container metadata can bypass the later byte-digest check.
fn snapshot_archive(source: &Path, stage: &Stage) -> ImportResult<(PathBuf, String)> {
    let name = source.file_name().and_then(|name| name.to_str()).ok_or("invalid archive file name")?;
    safe_component(name)?;
    let path = stage.0.join(name);
    let input = file_at(source)?;
    let size = input.metadata().map_err(|e| e.to_string())?.len();
    if size > ARCHIVE_LIMIT { return Err("scenario archive exceeds the input size limit".into()); }
    let mut output = OpenOptions::new().write(true).create_new(true).open(&path)
        .map_err(|e| format!("cannot stage source archive: {e}"))?;
    copy_exact(input, &mut output, size)?;
    output.sync_all().map_err(|e| e.to_string())?;
    drop(output);
    let mut input = file_at(&path)?;
    let mut digest = Sha256::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let count = input.read(&mut chunk).map_err(|e| e.to_string())?;
        if count == 0 { break; }
        digest.update(&chunk[..count]);
    }
    Ok((path, format!("{:x}", digest.finalize())))
}

/// Publish the checked snapshot without replacing any prior archive or folder.
fn install_archive(snapshot: &Path, destination: &Path) -> ImportResult<PathBuf> {
    let filename = snapshot.file_name().and_then(|name| name.to_str()).ok_or("invalid archive file name")?;
    safe_component(filename)?;
    let extension = snapshot.extension().and_then(|name| name.to_str()).ok_or("invalid archive extension")?;
    let stem = snapshot.file_stem().and_then(|name| name.to_str()).ok_or("invalid archive file name")?;
    let base = install_name(stem);
    for number in 1..=1000 {
        let name = if number == 1 { filename.to_owned() } else { format!("{base} ({number}).{extension}") };
        let candidate = destination.join(name);
        match fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
        match rename_new(snapshot, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(_) if fs::symlink_metadata(&candidate).is_ok() => continue,
            Err(e) => return Err(format!("cannot install scenario without replacing existing files: {e}")),
        }
    }
    Err("too many copies of this scenario already exist".into())
}

pub(crate) fn handle(command: &str, request: &Value) -> ImportResult<Value> {
    let (source, kind) = source(requested_path(request, "path")?)?;
    let copy_archive = command == "import_scenario_archive";
    if copy_archive && matches!(kind, SourceKind::Directory) {
        return Err("archive copy requires a packed scenario".into());
    }
    let destination = if command == "import_scenario" || copy_archive {
        let expected = request["source_revision"]
            .as_str()
            .ok_or("missing source_revision; inspect the scenario first")?;
        if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("invalid source_revision; inspect the scenario first".into());
        }
        let path = requested_path(request, "destination_directory")?;
        if !checked_metadata(path)?.is_dir() {
            return Err("destination_directory must be an existing scenario folder".into());
        }
        Some(canonical(path)?)
    } else {
        None
    };
    let stage_root = if let Some(destination) = &destination {
        destination.clone()
    } else {
        canonical(&std::env::temp_dir())?
    };
    if stage_root.starts_with(&source) {
        return Err("cannot stage an import inside its source folder".into());
    }
    let snapshot_stage = if !matches!(kind, SourceKind::Directory) && (copy_archive || destination.is_none()) {
        Some(Stage::new(&stage_root)?)
    } else { None };
    let snapshot = snapshot_stage.as_ref().map(|stage| snapshot_archive(&source, stage)).transpose()?;
    if copy_archive {
        if request["archive_source_revision"].as_str() != snapshot.as_ref().map(|(_, revision)| revision.as_str()) {
            return Err("scenario source changed after inspection; inspect it again".into());
        }
    }
    let mut stage = Stage::new(&stage_root)?;
    let validation_source = snapshot.as_ref().map(|(path, _)| path.as_path()).unwrap_or(&source);
    let remaining = stage_input(validation_source, kind, &stage.0)?;
    let (revision, scenarios) = validate(&stage.0, remaining)?;
    let installed = if let Some(destination) = &destination {
        if request["source_revision"].as_str() != Some(&revision) {
            return Err("scenario source changed after inspection; inspect it again".into());
        }
        if canonical(destination)? != *destination || !checked_metadata(destination)?.is_dir() {
            return Err("scenario destination changed during import".into());
        }
        if copy_archive {
            Some(install_archive(validation_source, destination)?)
        } else {
            let base = if scenarios.len() == 1 {
                scenarios[0].title.as_str()
            } else {
                source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("CardWirth scenarios")
            };
            Some(install(&mut stage, destination, base)?)
        }
    } else {
        None
    };
    let scenarios = scenarios
        .into_iter()
        .map(|entry| {
            let mut value = json!({"title":entry.title,"format":entry.format.label()});
            if let Some(root) = &installed {
                if copy_archive {
                    value["path"] = json!(root);
                    if !matches!(kind, SourceKind::Wsn) {
                        value["archive_member"] = json!(entry.relative.to_string_lossy().replace('\\', "/"));
                        value["archive_revision"] = json!(snapshot.as_ref().unwrap().1);
                    }
                } else {
                    value["path"] = json!(root.join(entry.relative));
                }
            }
            value
        })
        .collect::<Vec<_>>();
    let mut response =
        json!({"source_kind":kind.label(),"source_revision":revision,"scenarios":scenarios});
    if let Some((_, revision)) = snapshot {
        response["archive_source_revision"] = json!(revision);
    }
    if let Some(path) = installed {
        response["installed_path"] = json!(path);
    }
    Ok(response)
}
