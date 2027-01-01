use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MaterialKind {
    Image,
    Music,
    Sound,
    Wave,
    TableWave,
    EffectScript,
}

impl MaterialKind {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Image => &["png", "bmp", "gif", "jpg", "jpeg", "webp"],
            Self::Music => &["ogg", "mp3", "mid", "wav", "midi", "rmi"],
            Self::Sound => &["wav", "ogg", "mp3", "mid", "midi", "rmi"],
            Self::Wave | Self::TableWave => &["wav", "wave"],
            Self::EffectScript => &["jpy1", "jptx", "jpdc"],
        }
    }
    fn is_reset(self, path: &Path) -> bool {
        self == Self::Music
            && path
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case("DefReset"))
    }
}

pub(crate) struct MaterialData {
    pub(crate) bytes: Vec<u8>,
    pub(crate) extension: String,
    pub(crate) file_path: Option<PathBuf>,
}

/// Large compressed audio is extracted only to files this engine created, in
/// a private process-lifetime directory. The client may stream them until
/// the process exits normally. No authored file names become output paths.
const MAX_ARCHIVE_AUDIO: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE_AUDIO_TOTAL: usize = 128 * 1024 * 1024;
const MAX_ARCHIVE_AUDIO_ENTRIES: usize = 64;

#[derive(Default)]
pub(crate) struct ArchiveAudioCache {
    directory: Option<PathBuf>,
    files: BTreeMap<([u8; 32], String), PathBuf>,
    total: usize,
}

impl ArchiveAudioCache {
    fn directory(&mut self) -> Result<&Path, String> {
        if self.directory.is_none() {
            use std::hash::{BuildHasher, RandomState};
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let temp = std::env::temp_dir()
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            for _ in 0..16 {
                let serial = NEXT.fetch_add(1, Ordering::Relaxed);
                let random = RandomState::new().hash_one((epoch, serial));
                let candidate = temp.join(format!(
                    "reiwa-audio-{}-{random:016x}-{serial:x}",
                    std::process::id()
                ));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&candidate) {
                    Ok(()) => {
                        let path = candidate.canonicalize().map_err(|e| e.to_string())?;
                        if path != candidate || !path.starts_with(&temp) {
                            return Err("invalid temporary audio directory".into());
                        }
                        self.directory = Some(path);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        let path = self
            .directory
            .as_deref()
            .ok_or("cannot create temporary audio directory")?;
        if path.canonicalize().ok().as_deref() != Some(path) {
            return Err("temporary audio directory changed".into());
        }
        Ok(path)
    }

    fn keep(
        &mut self,
        bytes: &[u8],
        extension: &str,
        kind: MaterialKind,
    ) -> Result<PathBuf, String> {
        if !kind.extensions().contains(&extension) || bytes.len() > MAX_ARCHIVE_AUDIO {
            return Err("invalid or oversized archived audio".into());
        }
        let key = (Sha256::digest(bytes).into(), extension.to_owned());
        if let Some(path) = self.files.get(&key) {
            let directory = self
                .directory
                .as_deref()
                .ok_or("missing temporary audio directory")?;
            if path.canonicalize().ok().as_deref() != Some(path.as_path())
                || !path.starts_with(directory)
                || !path.is_file()
            {
                return Err("temporary audio file changed".into());
            }
            return Ok(path.clone());
        }
        if self.files.len() >= MAX_ARCHIVE_AUDIO_ENTRIES
            || bytes.len() > MAX_ARCHIVE_AUDIO_TOTAL.saturating_sub(self.total)
        {
            return Err("temporary audio cache exceeds supported limit".into());
        }
        let name = format!("audio-{:04}.{extension}", self.files.len());
        let path = self.directory()?.join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        if let Err(error) = file.write_all(bytes).and_then(|_| file.flush()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(error.to_string());
        }
        drop(file);
        self.total += bytes.len();
        self.files.insert(key, path.clone());
        Ok(path)
    }
}

impl Drop for ArchiveAudioCache {
    fn drop(&mut self) {
        let Some(directory) = &self.directory else {
            return;
        };
        // Never recurse or follow a substituted directory. Remove only our
        // exact generated files, then our directory if it is still empty.
        if directory.canonicalize().ok().as_deref() != Some(directory.as_path()) {
            return;
        }
        for path in self.files.values() {
            if path.parent() == Some(directory.as_path()) {
                let _ = fs::remove_file(path);
            }
        }
        let _ = fs::remove_dir(directory);
    }
}
/// The root is selected by the owner/client when launching the engine, never
/// by a scenario or an API request. Do not search other installations.
const ROOT_ENV: &str = "CARDWIRTH_MATERIAL_ROOT";

// A request owns its material context. Never change process environment
// variables: a second inn, a preview or an import may use the same RE process.
#[derive(Clone)]
pub(crate) struct SkinAction {
    pub name: String,
    pub description: String,
    pub image_path: String,
    pub xml: Rc<str>,
    pub copies: usize,
    pub keycodes: Vec<String>,
}
#[derive(Default)]
struct SkinMaterialContext {
    directories: Vec<PathBuf>,
    actions: BTreeMap<i8,SkinAction>,
    vocation120: bool,
    penalty_keycode: Option<String>,
    definition_revision: Option<String>,
}
thread_local! {
    static SKIN_MATERIAL_DIRS: std::cell::RefCell<SkinMaterialContext> = std::cell::RefCell::new(SkinMaterialContext::default());
}
pub(crate) struct SkinMaterialScope(SkinMaterialContext);

pub(crate) fn read_skin_actions(directories:&[PathBuf])->Result<BTreeMap<i8,SkinAction>,String>{
    let mut actions=BTreeMap::new();
    for root in directories {
        let directory=match root.join("Resource/Xml/ActionCard").canonicalize(){
            Ok(p) if p.starts_with(root) && p.is_dir()=>p,
            Ok(_)=>return Err("skin action directory outside authorized root".into()),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>continue,
            Err(e)=>return Err(e.to_string()),
        };
        let mut ids=std::collections::BTreeSet::new();
        let mut total=0usize;
        for entry in fs::read_dir(&directory).map_err(|e|e.to_string())?{
            let path=entry.map_err(|e|e.to_string())?.path();
            if !path.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("xml")){continue;}
            let canonical=path.canonicalize().map_err(|e|e.to_string())?;
            if !canonical.starts_with(&directory)||!canonical.is_file(){return Err("invalid skin action XML path".into());}
            let mut xml=String::new();
            File::open(canonical).and_then(|f|f.take(512*1024+1).read_to_string(&mut xml)).map_err(|e|e.to_string())?;
            total=total.saturating_add(xml.len());
            if xml.len()>512*1024||total>4*1024*1024{return Err("skin action XML limit exceeded".into());}
            let doc=crate::wsn::parse(&xml,"skin action card")?;
            let card=doc.root_element();
            if !card.has_tag_name("ActionCard"){return Err("invalid skin ActionCard root".into());}
            let props=crate::wsn::child(card,"Property").ok_or("missing skin action Property")?;
            let text=|key|crate::wsn::text(props,key);
            let id=text("Id").parse::<i8>().map_err(|_|"invalid skin action ID")?;
            if !(-1..=7).contains(&id){return Err("unsupported skin action ID".into());}
            if !ids.insert(id){return Err(format!("duplicate skin action ID {id}"));}
            let copies=text("UseLimit").parse::<usize>().map_err(|_|"invalid skin action UseLimit")?;
            if copies>1024{return Err("skin action distribution exceeds limit".into());}
            let name=text("Name").to_owned();
            if name.trim().is_empty(){return Err("empty skin action name".into());}
            let image_path=crate::wsn::image_path(props);
            if !image_path.is_empty(){normalized_path(&image_path)?;}
            let keycodes=text("KeyCodes").replace("\\n","\n").lines().filter(|v|!v.is_empty()).map(str::to_owned).collect();
            actions.entry(id).or_insert(SkinAction{name,description:text("Description").to_owned(),image_path,xml:xml.clone().into(),copies,keycodes});
        }
    }
    Ok(actions)
}

pub(crate) fn skin_action(id:i8)->Option<SkinAction>{
    SKIN_MATERIAL_DIRS.with(|cell|cell.borrow().actions.get(&id).cloned())
}
pub(crate) fn has_skin_actions()->bool {
    SKIN_MATERIAL_DIRS.with(|cell|!cell.borrow().actions.is_empty())
}
pub(crate) fn skin_definition_revision() -> Option<String> {
    SKIN_MATERIAL_DIRS.with(|cell| cell.borrow().definition_revision.clone())
}
pub(crate) fn is_skin_penalty_keycode(code: &str) -> bool {
    SKIN_MATERIAL_DIRS.with(|cell| code == cell.borrow().penalty_keycode.as_deref().unwrap_or("ペナルティ"))
}
pub(crate) fn skin_vocation120() -> bool {
    SKIN_MATERIAL_DIRS.with(|cell| cell.borrow().vocation120)
}
impl SkinMaterialScope {
    pub(crate) fn enter(selection: Option<&crate::skin::Selection>) -> Result<Self,String> {
        let directories = selection.map(crate::skin::material_directories).transpose()?.unwrap_or_default();
        let actions=read_skin_actions(&directories)?;
        let mut vocation120 = false;
        let mut penalty_keycode = None;
        let definition_revision = if let Some(selection) = selection {
            // Definition bytes, not timestamps or absolute installation paths.
            // Pin both Skin.xml files and every effective action definition.
            let mut digest = Sha256::new();
            digest.update(b"reiwa-skin-definition-v1");
            let put = |digest: &mut Sha256, bytes: &[u8]| {
                digest.update((bytes.len() as u64).to_le_bytes());
                digest.update(bytes);
            };
            put(&mut digest, selection.id.as_bytes());
            put(&mut digest, selection.world.as_bytes());
            digest.update((directories.len() as u64).to_le_bytes());
            for (i, directory) in directories.iter().enumerate() {
                let xml = crate::skin::read_skin_xml(&directory.join("Skin.xml"))?;
                put(&mut digest, xml.as_bytes());
                let doc = crate::wsn::parse(&xml, "Skin.xml")?;
                if penalty_keycode.is_none() {
                    penalty_keycode = crate::wsn::elements(crate::wsn::child(doc.root_element(), "Messages"))
                        .find(|node| node.has_tag_name("Message") && node.attribute("key") == Some("penalty_keycode"))
                        .and_then(|node| node.text()).map(str::to_owned);
                }
                if i == 0 {
                    let value = crate::wsn::child(doc.root_element(), "Property")
                        .map(|p| crate::wsn::text(p, "CW120VocationLevel")).unwrap_or_default();
                    vocation120 = !value.is_empty() && crate::wsn::bool_value(value,"CW120VocationLevel")?;
                }
            }
            digest.update((actions.len() as u64).to_le_bytes());
            for (id, card) in &actions {
                digest.update(id.to_le_bytes());
                put(&mut digest, card.xml.as_bytes());
            }
            Some(format!("{:x}", digest.finalize()))
        } else { None };
        Ok(Self(SKIN_MATERIAL_DIRS.with(|cell|cell.replace(SkinMaterialContext{directories,actions,vocation120,penalty_keycode,definition_revision}))))
    }
}
impl Drop for SkinMaterialScope {
    fn drop(&mut self) { SKIN_MATERIAL_DIRS.with(|cell| { cell.replace(std::mem::take(&mut self.0)); }); }
}
struct MaterialRoots {
    skin: Vec<PathBuf>,
    selected: Option<PathBuf>,
    bundled: Option<PathBuf>,
}

impl MaterialRoots {
    fn configured() -> Self {
        Self {
            skin: SKIN_MATERIAL_DIRS.with(|cell|cell.borrow().directories.clone()),
            selected: std::env::var_os(ROOT_ENV)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute()),
            bundled: std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf)),
        }
    }

    fn directories(&self, kind: MaterialKind) -> Vec<(PathBuf, PathBuf)> {
        let mut result = Vec::new();
        // Skin and SkinBase precedence is per resource kind, after the
        // scenario-local or owned-card material lookup in resolve_scenario_data.
        let skin_subdirs: &[&str] = match kind {
            MaterialKind::Image | MaterialKind::EffectScript | MaterialKind::TableWave => &["Table"],
            MaterialKind::Music => &["Bgm","BgmAndSound"],
            MaterialKind::Sound | MaterialKind::Wave => &["Sound","BgmAndSound"],
        };
        // Py checks Bgm/Sound, including its SkinBase fallback, before BgmAndSound.
        for subdir in skin_subdirs {
            for root in &self.skin {
                if let Ok(directory) = root.join(subdir).canonicalize() {
                    if directory.starts_with(root) && directory.is_dir() && !result.iter().any(|(_,d)|d == &directory) {
                        result.push((root.clone(),directory));
                    }
                }
            }
        }
        if let Some(root) = self.selected.as_ref().and_then(|p| p.canonicalize().ok()) {
            let add = |result: &mut Vec<_>, base: &Path, relative: &str| {
                if let Ok(directory) = base.join(relative).canonicalize() {
                    if directory.starts_with(&root)
                        && directory.is_dir()
                        && !result.iter().any(|(_, old)| old == &directory)
                    {
                        result.push((root.clone(), directory));
                    }
                }
            };
            let (native, subdirs): (&str, &[&str]) = match kind {
                MaterialKind::Image | MaterialKind::EffectScript | MaterialKind::TableWave => {
                    ("Table", &["Table"])
                }
                MaterialKind::Music => ("Midi", &["Bgm", "BgmAndSound"]),
                MaterialKind::Sound | MaterialKind::Wave => ("Wave", &["Sound", "BgmAndSound"]),
            };
            add(&mut result, &root, &format!("Data/{native}"));
            add(&mut result, &root, native);
            // Py installation root and directly selected skin are both supported.
            for subdir in subdirs {
                for prefix in ["", "Data/Skin/Classic/", "Data/SkinBase/"] {
                    add(&mut result, &root, &format!("{prefix}{subdir}"));
                }
            }
            add(
                &mut result,
                &root,
                match kind {
                    MaterialKind::Image | MaterialKind::EffectScript | MaterialKind::TableWave => {
                        "ClassicTable"
                    }
                    _ => "ClassicAudio",
                },
            );
            // Some users select a standalone Table / Bgm / Sound directory.
            add(&mut result, &root, "");
            // Py also checks Data/Materials/<pack>. Limit directory enumeration
            // and keep it under the selected canonical root. Sort deterministically.
            if let Ok(materials) = root.join("Data/Materials").canonicalize() {
                if materials.starts_with(&root) {
                    let mut packs = fs::read_dir(materials)
                        .into_iter()
                        .flatten()
                        .take(256)
                        .filter_map(Result::ok)
                        .map(|entry| entry.path())
                        .collect::<Vec<_>>();
                    packs.sort();
                    for pack in packs {
                        for subdir in subdirs {
                            add(&mut result, &pack, subdir);
                        }
                    }
                }
            }
        }
        if let Some(root) = self.bundled.as_ref().and_then(|p| p.canonicalize().ok()) {
            let subdir = match kind {
                MaterialKind::Image | MaterialKind::EffectScript | MaterialKind::TableWave => {
                    "ClassicTable"
                }
                _ => "ClassicAudio",
            };
            if let Ok(directory) = root.join(subdir).canonicalize() {
                if directory.starts_with(&root) && directory.is_dir() {
                    result.push((root, directory));
                }
            }
        }
        result
    }

    fn read_shared(
        &self,
        path: &str,
        kind: MaterialKind,
        limit: usize,
    ) -> Result<Option<MaterialData>, String> {
        self.read_shared_inner(path, kind, limit, false, false)
    }

    fn read_shared_inner(
        &self,
        path: &str,
        kind: MaterialKind,
        limit: usize,
        relative: bool,
        as_path: bool,
    ) -> Result<Option<MaterialData>, String> {
        let normalized = normalized_path(path)?;
        let path = Path::new(&normalized);
        if kind.is_reset(path) {
            return Ok(None);
        }
        let file = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("invalid material file name")?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("invalid material file name")?;
        let extension = validate_extension(path, kind)?;
        let mut candidates = Vec::new();
        if !extension.is_empty() && (self.skin.is_empty() || relative || kind == MaterialKind::EffectScript) {
            candidates.push(file.to_owned());
        }
        if kind != MaterialKind::EffectScript {
            for ext in kind.extensions() {
                let candidate = format!("{stem}.{ext}");
                if !candidates
                    .iter()
                    .any(|old| old.eq_ignore_ascii_case(&candidate))
                {
                    candidates.push(candidate);
                }
            }
        }
        // Keep the original four bundled system MIDI tracks as in IWA's prior
        // audio resolver; a scenario-local track still takes precedence.
        let mut directories = self.directories(kind);
        if self.skin.is_empty() && kind == MaterialKind::Music
            && matches!(
                file.to_ascii_lowercase().as_str(),
                "defopen.mid" | "definn.mid" | "defbattle.mid" | "defover.mid"
            )
        {
            if let Some(root) = self.bundled.as_ref().and_then(|p| p.canonicalize().ok()) {
                if let Some(index) = directories
                    .iter()
                    .position(|(_, d)| d == &root.join("ClassicAudio"))
                {
                    let bundled = directories.remove(index);
                    directories.insert(0, bundled);
                }
            }
        }
        for (_root, directory) in directories {
            for name in &candidates {
                let lookup = if relative {
                    path.parent().unwrap_or_else(|| Path::new("")).join(name)
                } else {
                    PathBuf::from(name)
                };
                if let Some(data) =
                    resolve_file(&directory, &directory.join(lookup), kind, limit, as_path)?
                {
                    return Ok(Some(data));
                }
            }
        }
        // Black/White are standard 4x4 solid-color Table images in Classic/Py.
        // Supply equivalent pixels without distributing original art. Real files
        // (including a user's customized skin) always take priority.
        if kind == MaterialKind::Image && path.components().count() == 1 {
            let shade = match stem.to_ascii_lowercase().as_str() {
                "black" => Some(0),
                "white" => Some(255),
                _ => None,
            };
            if let Some(shade) = shade {
                let bytes = solid_table_bmp(shade);
                if bytes.len() > limit {
                    return Err("material resource exceeds byte limit".into());
                }
                return Ok(Some(MaterialData {
                    bytes,
                    extension: "bmp".into(),
                    file_path: None,
                }));
            }
        }
        Ok(None)
    }
}

fn solid_table_bmp(shade: u8) -> Vec<u8> {
    // BITMAPFILEHEADER + BITMAPINFOHEADER, 4x4 BGR24 (12 bytes per row).
    const HEADER: usize = 54;
    const PIXELS: usize = 4 * 4 * 3;
    let mut bytes = vec![0; HEADER + PIXELS];
    bytes[0..2].copy_from_slice(b"BM");
    bytes[2..6].copy_from_slice(&((HEADER + PIXELS) as u32).to_le_bytes());
    bytes[10..14].copy_from_slice(&(HEADER as u32).to_le_bytes());
    bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&4i32.to_le_bytes());
    bytes[22..26].copy_from_slice(&4i32.to_le_bytes());
    bytes[26..28].copy_from_slice(&1u16.to_le_bytes());
    bytes[28..30].copy_from_slice(&24u16.to_le_bytes());
    bytes[34..38].copy_from_slice(&(PIXELS as u32).to_le_bytes());
    bytes[HEADER..].fill(shade);
    bytes
}

/// Reject traversal (including otherwise-normalizable parents), absolute/UNC,
/// NTFS ADS, device paths and ambiguous Windows names on every platform.
pub(crate) fn normalized_path(path: &str) -> Result<String, String> {
    if path.is_empty() || path.len() > 1024 || path.starts_with(['/', '\\']) {
        return Err("invalid material path".into());
    }
    let mut parts = Vec::new();
    let replaced = path.replace('\\', "/");
    for part in replaced.split('/') {
        if part == "." {
            continue;
        }
        if part.is_empty()
            || part == ".."
            || part.ends_with(['.', ' '])
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err("invalid material path".into());
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem[3..].chars().count() == 1
            && stem[3..]
                .chars()
                .any(|c| "123456789\u{b9}\u{b2}\u{b3}".contains(c)))
        {
            return Err("invalid material path".into());
        }
        parts.push(part);
    }
    if parts.is_empty() || replaced.ends_with('/') || replaced.ends_with("/.") {
        return Err("invalid material path".into());
    }
    Ok(parts.join("/"))
}

fn validate_extension(path: &Path, kind: MaterialKind) -> Result<String, String> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if (ext.is_empty() && kind != MaterialKind::EffectScript)
        || kind.extensions().contains(&ext.as_str())
    {
        return Ok(ext);
    }
    Err("unsupported material extension".into())
}

fn read_file(
    root: &Path,
    candidate: &Path,
    kind: MaterialKind,
    limit: usize,
) -> Result<Option<MaterialData>, String> {
    resolve_file(root, candidate, kind, limit, false)
}

fn resolve_file(
    root: &Path,
    candidate: &Path,
    kind: MaterialKind,
    limit: usize,
    as_path: bool,
) -> Result<Option<MaterialData>, String> {
    let path = match candidate.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !path.starts_with(root) || !path.is_file() {
        return Err("material resource lies outside its authorized directory".into());
    }
    let extension = validate_extension(candidate, kind)?;
    let input = File::open(&path).map_err(|e| e.to_string())?;
    if as_path {
        // Return the canonical target, never the authored path or the symlink
        // by which it was found. Require an actual recognized audio suffix.
        let actual = validate_extension(&path, kind)?;
        if actual.is_empty()
            || path.to_str().is_none()
            || !input.metadata().map_err(|e| e.to_string())?.is_file()
        {
            return Err("invalid loose audio material".into());
        }
        return Ok(Some(MaterialData {
            bytes: Vec::new(),
            extension: actual,
            file_path: Some(path),
        }));
    }
    let mut bytes = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("material resource exceeds byte limit".into());
    }
    Ok(Some(MaterialData {
        bytes,
        extension,
        file_path: None,
    }))
}

pub(crate) fn read_shared(
    path: &str,
    kind: MaterialKind,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    Ok(MaterialRoots::configured()
        .read_shared(path, kind, limit)?
        .map(|data| data.bytes))
}

pub(crate) fn read_shared_relative(
    path: &str,
    kind: MaterialKind,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    Ok(MaterialRoots::configured()
        .read_shared_inner(path, kind, limit, true, false)?
        .map(|data| data.bytes))
}

/// EffectBooster dirtype=3 is a separate skin directory, not Table or a
/// scenario-relative lookup. Resolve only within an explicitly selected skin.
pub(crate) fn read_skin_effect_relative(
    path: &str, kind: MaterialKind, limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    let normalized = normalized_path(path)?;
    let path = Path::new(&normalized);
    let extension = validate_extension(path, kind)?;
    let stem = path.file_stem().and_then(|s| s.to_str()).ok_or("invalid EffectBooster file name")?;
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let roots = MaterialRoots::configured();
    let mut names = Vec::new();
    if kind == MaterialKind::EffectScript && !extension.is_empty() {
        names.push(path.file_name().and_then(|s| s.to_str()).ok_or("invalid EffectBooster file name")?.to_owned());
    } else {
        names.extend(kind.extensions().iter().map(|ext| format!("{stem}.{ext}")));
    }
    for root in &roots.skin {
        let directory = match root.join("EffectBooster").canonicalize() {
            Ok(dir) if dir.starts_with(root) && dir.is_dir() => dir,
            Ok(_) => return Err("skin EffectBooster directory outside authorized root".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        for name in &names {
            let candidate = directory.join(parent).join(name);
            if let Some(data) = resolve_file(&directory, &candidate, kind, limit, false)? {
                return Ok(Some(data.bytes));
            }
        }
    }
    Ok(None)
}

pub(crate) fn read_shared_image(path: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
    let normalized = normalized_path(path)?;
    if validate_extension(Path::new(&normalized), MaterialKind::Image).is_err() {
        return Ok(None);
    }
    read_shared(&normalized, MaterialKind::Image, limit)
}

// Resolve the same base shared raster first, then look beside that exact
// canonical file. Never combine lower-priority packs or another scenario's art.
pub(crate) fn read_shared_image_variant(path: &str, density: u8, limit: usize)
    -> Result<Option<Vec<u8>>, String>
{
    let normalized = normalized_path(path)?;
    if validate_extension(Path::new(&normalized), MaterialKind::Image).is_err() {
        return Ok(None);
    }
    let Some(base) = MaterialRoots::configured()
        .read_shared_inner(&normalized, MaterialKind::Image, limit, false, true)?
        .and_then(|asset| asset.file_path) else { return Ok(None); };
    let Some(directory) = base.parent() else { return Ok(None); };
    let Some(name) = base.file_name().and_then(|p| p.to_str()) else { return Ok(None); };
    let Some(variant) = crate::wsn_art::scaled_path_for(name, density) else { return Ok(None); };
    Ok(resolve_file(directory, &directory.join(variant), MaterialKind::Image, limit, false)?
        .map(|data| data.bytes))
}

/// The fixed system-action identifiers are engine-owned, unlike an authored
/// pathname. Restrict this lookup to known card-art locations and names.
pub(crate) fn read_shared_action_card_variants(id: i8) -> Option<(Vec<u8>, Vec<crate::wsn_art::Variant>)> {
    let number = match id {
        -1 => 7,
        0..=6 => id,
        7 => 9,
        _ => return None,
    };
    let roots = MaterialRoots::configured();
    if let Some(action)=skin_action(id).filter(|a|!a.image_path.is_empty()){
        let path=normalized_path(&action.image_path).ok()?;
        for root in &roots.skin {
            let relative=Path::new(&path);
            let stem=relative.with_extension("");
            // A skin action points at an explicit path, not a scenario path.
            for ext in MaterialKind::Image.extensions(){
                let candidate=root.join(stem.with_extension(ext));
                if let Ok(Some(data))=read_file(root,&candidate,MaterialKind::Image,crate::scenario::MAX_IMAGE_BYTES){
                    let base=candidate.file_name()?.to_str()?;
                    let directory=candidate.parent()?;
                    let mut budget=crate::wsn_art::MAX_LAYER_BYTES.saturating_sub(data.bytes.len());
                    let variants=crate::wsn_art::variants(base,&mut budget,|name,density|{
                        let Some(high)=crate::wsn_art::scaled_path_for(name,density) else{return Ok(None);};
                        Ok(read_file(root,&directory.join(high),MaterialKind::Image,crate::scenario::MAX_IMAGE_BYTES)?.map(|d|d.bytes))
                    });
                    return Some((data.bytes,variants));
                }
            }
        }
    }
    let mut dirs = Vec::new();
    for root in &roots.skin {
        if let Ok(directory) = root.join("Resource/Image/Card").canonicalize() {
            if directory.starts_with(root) && directory.is_dir() {
                dirs.push(directory);
            }
        }
    }
    if let Some(root) = roots.selected.and_then(|p| p.canonicalize().ok()) {
        for relative in [
            "Resource/Image/Card",
            "Data/Skin/Classic/Resource/Image/Card",
            "Data/SkinBase/Resource/Image/Card",
            "ClassicTitle",
        ] {
            if let Ok(directory) = root.join(relative).canonicalize() {
                if directory.starts_with(&root) && directory.is_dir() {
                    dirs.push(directory);
                }
            }
        }
    }
    if let Some(root) = roots.bundled.and_then(|p| p.canonicalize().ok()) {
        if let Ok(directory) = root.join("ClassicTitle").canonicalize() {
            if directory.starts_with(&root) && directory.is_dir() {
                dirs.push(directory);
            }
        }
    }
    for directory in dirs {
        for extension in MaterialKind::Image.extensions() {
            let path = directory.join(format!("ACTION{number}.{extension}"));
            match read_file(
                &directory,
                &path,
                MaterialKind::Image,
                crate::scenario::MAX_IMAGE_BYTES,
            ) {
                Ok(Some(data)) => {
                    let name = path.file_name()?.to_str()?;
                    let mut budget = crate::wsn_art::MAX_LAYER_BYTES.saturating_sub(data.bytes.len());
                    let variants = crate::wsn_art::variants(name, &mut budget, |base, density| {
                        let Some(high) = crate::wsn_art::scaled_path_for(base, density) else { return Ok(None); };
                        Ok(read_file(&directory, &directory.join(high), MaterialKind::Image,
                            crate::scenario::MAX_IMAGE_BYTES)?.map(|asset| asset.bytes))
                    });
                    return Some((data.bytes, variants));
                },
                Ok(None) => {}
                Err(_) => return None,
            }
        }
    }
    None
}

pub(crate) fn read_scenario_data(
    summary: &Path,
    files: Option<&crate::wsn::Files>,
    path: &str,
    kind: MaterialKind,
    limit: usize,
) -> Result<Option<MaterialData>, String> {
    resolve_scenario_data(summary, files, path, kind, limit, None)
}

/// Archive resources still use bounded bytes; ordinary files are returned as
/// verified canonical paths so even very long authored WAV/MIDI can stream.
pub(crate) fn resolve_scenario_audio(
    summary: &Path,
    files: Option<&crate::wsn::Files>,
    path: &str,
    kind: MaterialKind,
    limit: usize,
    cache: &mut ArchiveAudioCache,
) -> Result<Option<MaterialData>, String> {
    if !matches!(kind, MaterialKind::Music | MaterialKind::Sound) {
        return Err("unsupported audio material kind".into());
    }
    resolve_scenario_data(summary, files, path, kind, limit, Some(cache))
}

fn resolve_scenario_data(
    summary: &Path,
    files: Option<&crate::wsn::Files>,
    path: &str,
    kind: MaterialKind,
    limit: usize,
    cache: Option<&mut ArchiveAudioCache>,
) -> Result<Option<MaterialData>, String> {
    let as_path = cache.is_some();
    let normalized = normalized_path(path)?;
    let relative = Path::new(&normalized);
    if kind.is_reset(relative) {
        return Ok(None);
    }
    let extension = validate_extension(relative, kind)?;
    if let Some(files) = files {
        if as_path {
            // Files::glyph_directory is Some only for a loose WSN, never a ZIP.
            if let Some(root) = files.glyph_directory() {
                if let Some(data) = resolve_file(root, &root.join(&normalized), kind, limit, true)?
                {
                    return Ok(Some(data));
                }
            } else if let Some(bytes) = files.read(&normalized, MAX_ARCHIVE_AUDIO)? {
                if bytes.len() > limit {
                    let file_path = cache
                        .ok_or("temporary audio cache unavailable")?
                        .keep(&bytes, &extension, kind)?;
                    return Ok(Some(MaterialData {
                        bytes: Vec::new(),
                        extension,
                        file_path: Some(file_path),
                    }));
                }
                return Ok(Some(MaterialData {
                    bytes,
                    extension,
                    file_path: None,
                }));
            }
        } else if let Some(bytes) = files.read(&normalized, limit)? {
            return Ok(Some(MaterialData {
                bytes,
                extension,
                file_path: None,
            }));
        }
    } else {
        let root = summary
            .parent()
            .ok_or("scenario has no directory")?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if let Some(data) = resolve_file(&root, &root.join(&normalized), kind, limit, as_path)? {
            return Ok(Some(data));
        }
    }
    let result = MaterialRoots::configured().read_shared_inner(&normalized, kind, limit, false, as_path);
    if matches!(&result, Ok(Some(_))) {
        let category = match kind {
            MaterialKind::Image => "image", MaterialKind::Music => "music",
            MaterialKind::Sound => "sound", MaterialKind::Wave => "wave",
            MaterialKind::TableWave => "table_wave", MaterialKind::EffectScript => "effect_script",
        };
        crate::debug_diagnostics::warning(category, &normalized, "shared_fallback");
    }
    result
}

/// Audio is larger than images: encode to one string instead of allocating
/// millions of JSON numbers. No extra dependency needed.
pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as usize;
        let b = chunk.get(1).copied().unwrap_or(0) as usize;
        let c = chunk.get(2).copied().unwrap_or(0) as usize;
        result.push(ALPHABET[a >> 2] as char);
        result.push(ALPHABET[(a & 3) << 4 | b >> 4] as char);
        result.push(if chunk.len() >= 2 {
            ALPHABET[(b & 15) << 2 | c >> 6] as char
        } else {
            '='
        });
        result.push(if chunk.len() == 3 {
            ALPHABET[c & 63] as char
        } else {
            '='
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_audio_cache_is_bounded_and_cleans_only_its_own_files() {
        let temp = {
            let mut cache = ArchiveAudioCache::default();
            let path = cache.keep(b"abc", "wav", MaterialKind::Sound).unwrap();
            let directory = path.parent().unwrap().to_owned();
            assert_eq!(fs::read(&path).unwrap(), b"abc");
            assert_eq!(
                cache.keep(b"abc", "wav", MaterialKind::Sound).unwrap(),
                path
            );
            assert_eq!(cache.total, 3);
            assert!(cache.keep(b"abc", "exe", MaterialKind::Sound).is_err());
            cache.total = MAX_ARCHIVE_AUDIO_TOTAL - 1;
            assert!(cache.keep(b"xx", "wav", MaterialKind::Sound).is_err());
            // Unrelated files prevent directory removal but must never be removed.
            fs::write(directory.join("unrelated"), b"keep").unwrap();
            (directory, path)
        };
        assert!(!temp.1.exists());
        assert_eq!(fs::read(temp.0.join("unrelated")).unwrap(), b"keep");
        fs::remove_file(temp.0.join("unrelated")).unwrap();
        fs::remove_dir(temp.0).unwrap();
    }
    #[test]
    fn rejects_unsafe_paths_and_normalizes_backslashes() {
        for p in [
            "../x.bmp",
            "a/../x.bmp",
            "/x.bmp",
            "C:\\x.bmp",
            "a:x.bmp",
            "a//x.bmp",
            "CON.bmp",
            "COM1.png",
            "LPT\u{b2}.jpg",
            "x. /y.bmp",
            "x.bmp:foo",
            "a\0.bmp",
        ] {
            assert!(normalized_path(p).is_err(), "{p}");
        }
        assert_eq!(
            normalized_path("./Data\\Frame.bmp").unwrap(),
            "Data/Frame.bmp"
        );
    }

    #[test]
    fn built_in_solid_tables_are_exact_bounded_and_do_not_hide_other_missing_files() {
        let roots = MaterialRoots { skin: Vec::new(), selected: None, bundled: None };
        for (name, shade) in [("Black.bmp", 0), ("wHiTe.PNG", 255)] {
            let image = roots.read_shared(name, MaterialKind::Image, 102).unwrap().unwrap();
            assert_eq!(image.extension, "bmp");
            assert_eq!(&image.bytes[0..2], b"BM");
            assert_eq!(&image.bytes[18..26], &[4, 0, 0, 0, 4, 0, 0, 0]);
            assert_eq!(&image.bytes[54..], &[shade; 48]);
            assert!(image.file_path.is_none());
            assert!(roots.read_shared(name, MaterialKind::Image, 101).is_err());
        }
        for name in ["Unknown.bmp", "folder/Black.bmp"] {
            assert!(roots.read_shared(name, MaterialKind::Image, 102).unwrap().is_none());
        }
        assert!(roots.read_shared("../White.bmp", MaterialKind::Image, 102).is_err());
        assert!(roots.read_shared("Black.wav", MaterialKind::Wave, 102).unwrap().is_none());
    }

    #[test]
    fn shared_type_order_alternate_extensions_and_limits() {
        let root = std::env::temp_dir().join(format!("reiwa-material-test-{}", std::process::id()));
        let selected = root.join("selected");
        let bundled = root.join("bundled");
        for dir in [
            "Data/Table",
            "Data/Midi",
            "Data/Wave",
            "Data/Materials/Test/Table",
        ] {
            fs::create_dir_all(selected.join(dir)).unwrap();
        }
        fs::create_dir_all(bundled.join("ClassicTable")).unwrap();
        fs::create_dir_all(bundled.join("ClassicAudio")).unwrap();
        fs::write(selected.join("Data/Table/Frame.png"), b"selected").unwrap();
        fs::write(selected.join("Data/Table/Black.bmp"), b"skin black").unwrap();
        fs::write(bundled.join("ClassicTable/Frame.bmp"), b"bundle").unwrap();
        fs::write(selected.join("Data/Midi/Frame.mid"), b"music").unwrap();
        fs::write(selected.join("Data/Wave/Frame.wav"), b"sound").unwrap();
        fs::write(
            selected.join("Data/Materials/Test/Table/Extra.bmp"),
            b"pack",
        )
        .unwrap();
        fs::write(selected.join("Data/Table/Frame.jpy1"), b"recipe").unwrap();
        fs::write(selected.join("Data/Midi/DefOpen.mid"), b"new").unwrap();
        fs::write(bundled.join("ClassicAudio/DefOpen.mid"), b"old").unwrap();
        let roots = MaterialRoots {
            skin: Vec::new(),
            selected: Some(selected),
            bundled: Some(bundled),
        };
        let resolve = |path, kind| roots.read_shared(path, kind, 64).unwrap().unwrap().bytes;
        assert_eq!(
            resolve("unused/Frame.bmp", MaterialKind::Image),
            b"selected"
        );
        assert_eq!(resolve("Black.bmp", MaterialKind::Image), b"skin black");
        assert_eq!(resolve("Frame.wav", MaterialKind::Music), b"music");
        assert_eq!(resolve("Frame.mid", MaterialKind::Sound), b"sound");
        assert_eq!(resolve("Extra.bmp", MaterialKind::Image), b"pack");
        assert_eq!(resolve("Frame.jpy1", MaterialKind::EffectScript), b"recipe");
        assert_eq!(resolve("DefOpen.mid", MaterialKind::Music), b"old");
        assert!(roots
            .read_shared("DefReset.mid", MaterialKind::Music, 64)
            .unwrap()
            .is_none());
        assert!(roots
            .read_shared("Frame.bmp", MaterialKind::Image, 1)
            .is_err());
        assert!(roots
            .read_shared("Frame.jpy1", MaterialKind::Image, 64)
            .is_err());
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        // All files were written to this test's uniquely named temporary root.
        fs::remove_dir_all(root).unwrap();
    }
}
