use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

// Private, bounded evidence. Never include local paths or hashes in the wire history.
const MAX_FILES: usize = 4096;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
type Manifest = BTreeMap<PathBuf, [u8; 32]>;
fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn snapshot(root: &Path, wsn: bool) -> Option<Manifest> {
    let mut map = Manifest::new();
    let mut directories = vec![root.to_path_buf()];
    let mut ids = HashSet::new();
    let mut inspected = 0usize;
    let mut size = 0u64;
    // Only the scenario definition locations used by the interpreter. Do not
    // descend into arbitrary asset folders (or other projects under a root).
    if wsn {
        for kind in [
            "Area",
            "Battle",
            "Package",
            "CastCard",
            "ItemCard",
            "SkillCard",
            "BeastCard",
            "InfoCard",
        ] {
            let dir = root.join(kind);
            if dir.exists() {
                if fs::symlink_metadata(&dir).ok()?.file_type().is_symlink() {
                    return None;
                }
                let dir = dir.canonicalize().ok()?;
                if !dir.starts_with(root) {
                    return None;
                }
                directories.push(dir);
            }
        }
    }
    for dir in directories {
        if !dir.starts_with(root) {
            return None;
        }
        for item in fs::read_dir(&dir).ok()? {
            let item = item.ok()?;
            inspected += 1;
            if inspected > MAX_FILES {
                return None;
            }
            let path = item.path();
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let relevant = if wsn {
                extension.eq_ignore_ascii_case("xml")
                    && (dir != root
                        || path
                            .file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case("Summary.xml")))
            } else {
                ["wid", "wsm"]
                    .iter()
                    .any(|ext| extension.eq_ignore_ascii_case(ext))
            };
            if !relevant {
                continue;
            }
            let ty = item.file_type().ok()?;
            if ty.is_symlink() {
                return None;
            }
            if !ty.is_file() {
                continue;
            }
            let actual = path.canonicalize().ok()?;
            if !actual.starts_with(root) {
                return None;
            }
            let mut bytes = Vec::new();
            fs::File::open(&actual)
                .ok()?
                .take(MAX_TOTAL - size + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            size += bytes.len() as u64;
            if size > MAX_TOTAL {
                return None;
            }
            if wsn && dir != root {
                let xml = std::str::from_utf8(&bytes).ok()?;
                let doc = roxmltree::Document::parse(xml).ok()?;
                let element = doc.root_element();
                let prop = element.children().find(|n| n.has_tag_name("Property"))?;
                let id = prop
                    .children()
                    .find(|n| n.has_tag_name("Id"))?
                    .text()?
                    .trim()
                    .parse::<i32>()
                    .ok()?;
                let kind = dir.file_name()?.to_str()?.to_ascii_lowercase();
                if !ids.insert((kind, id)) {
                    return None;
                } // an ID may select another definition in the editor
            }
            map.insert(actual, digest(&bytes));
        }
    }
    Some(map)
}
pub(crate) struct Origin {
    root: PathBuf,
    wsn: bool,
    summary: PathBuf,
    manifest: Manifest,
    known: HashSet<String>,
    invalid: bool,
}
impl Origin {
    pub(crate) fn new(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        if !["Summary.wsm", "Summary.xml"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
        {
            return None;
        }
        if fs::symlink_metadata(path).ok()?.file_type().is_symlink() {
            return None;
        }
        let summary = path.canonicalize().ok()?;
        let root = summary.parent()?.to_path_buf();
        let wsn = name.eq_ignore_ascii_case("Summary.xml");
        let manifest = snapshot(&root, wsn)?;
        if !manifest.contains_key(&summary) {
            return None;
        }
        Some(Self {
            root,
            wsn,
            summary,
            manifest,
            known: HashSet::new(),
            invalid: false,
        })
    }
    pub(crate) fn loaded(&mut self, path: &Path, key: &str, bytes: &[u8]) {
        self.loaded_digest(path, key, digest(bytes));
    }
    pub(crate) fn loaded_digest(&mut self, path: &Path, key: &str, hash: [u8; 32]) {
        let Some(path) = path
            .canonicalize()
            .ok()
            .filter(|p| p.starts_with(&self.root))
        else {
            return;
        };
        if (key == "summary" && path != self.summary) || self.manifest.get(&path) != Some(&hash) {
            self.invalid = true;
            return;
        }
        self.known.insert(key.to_owned());
    }
    pub(crate) fn invalid(&self) -> bool { self.invalid }
    pub(crate) fn unchanged(&self) -> bool {
        !self.invalid
            && self.known.contains("summary")
            && snapshot(&self.root, self.wsn).is_some_and(|m| m == self.manifest)
    }
    fn verify_prefix(&self, resource: &str, prefix: String) -> Option<String> {
        (self.known.contains("summary") && self.known.contains(resource)).then_some(prefix)
    }
    pub(crate) fn content(&self, location: &Value) -> Option<String> {
        let area = location["area_id"].as_i64()?;
        let source = location["source"].as_object()?;
        let (kind, v) = source.iter().next()?;
        let base = format!("area:id:{area}");
        let prefix = match kind.as_str() {
            // Classic/WSN entry and menu have the actual original event index.
            "Entry" => format!("{base}/event:{}", location["event_index"].as_u64()?),
            "Area" => format!("{base}/event:{}", v.as_u64()?),
            "Menu" if v.is_array() => format!(
                "{base}/menucard:{}/event:{}",
                v[0].as_u64()?,
                location["event_index"].as_u64()?
            ),
            "FieldMenu" => format!(
                "{base}/menucard:{}/event:{}",
                v[0].as_u64()?,
                v[1].as_u64()?
            ),
            "Package" | "ClassicPackage" => {
                let id = if v.is_array() {
                    v[0].as_i64()?
                } else {
                    v.as_i64()?
                };
                format!("package:id:{id}/event:0")
            }
            "Battle" => format!("battle:id:{}/event:{}", v[0].as_u64()?, v[1].as_u64()?),
            "Enemy" => format!(
                "battle:id:{}/enemycard:{}/event:{}",
                v[0].as_u64()?,
                v[1].as_u64()?,
                v[2].as_u64()?
            ),
            // A NEXT click source lacks the original event index; don't guess.
            _ => return None,
        };
        let resource = prefix.split('/').next()?;
        let path = location
            .get("editor_path")
            .unwrap_or(&location["path"])
            .as_array()?;
        if path.is_empty() {
            return None;
        }
        let mut cwxpath = prefix.clone();
        // Explicitly include the start root index; never collapse or invent a root.
        for component in path {
            cwxpath.push_str(&format!("/:{}", component.as_u64()?));
        }
        self.verify_prefix(resource, cwxpath)
    }
    pub(crate) fn candidate(&self, detail: &Value, candidate: u64) -> Option<String> {
        if detail["kind"] != "keycode_ignition"
            || candidate >= detail["candidate_count"].as_u64()?
        {
            return None;
        }
        let target = &detail["target"];
        match target["stage"].as_str()? {
            "menu" => {
                let resource = format!("area:id:{}", target["area_id"].as_i64()?);
                self.verify_prefix(
                    &resource,
                    format!(
                        "{resource}/menucard:{}/event:{candidate}",
                        target["id"].as_u64()?
                    ),
                )
            }
            "global" => {
                let resource = if let Some(id) = target["battle_id"].as_u64() {
                    format!("battle:id:{id}")
                } else {
                    format!("area:id:{}", target["area_id"].as_i64()?)
                };
                self.verify_prefix(&resource, format!("{resource}/event:{candidate}"))
            }
            "target" | "outcome" if target["target"]["side"] == "enemy" => {
                let resource = format!("battle:id:{}", target["battle_id"].as_u64()?);
                self.verify_prefix(
                    &resource,
                    format!(
                        "{resource}/enemycard:{}/event:{candidate}",
                        target["target"]["id"].as_u64()?
                    ),
                )
            }
            _ => None,
        }
    }
}
