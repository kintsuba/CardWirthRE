use crate::wsn::{self, Files};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_CARD_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const MAX_XML_BYTES: usize = 8 * 1024 * 1024;

/// Only scenario-local material bytes are retained. Missing names remain absent;
/// callers must not resolve them from the active (unrelated) scenario.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct MaterialSet {
    files: BTreeMap<String, Arc<[u8]>>,
}

impl MaterialSet {
    pub(crate) fn bytes(&self) -> usize {
        self.files.values().map(|v| v.len()).sum()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.files.len() > MAX_ENTRIES
            || self.bytes() > MAX_CARD_BYTES
            || self
                .files
                .keys()
                .any(|k| normalize(k).as_deref() != Some(k.as_str()))
        {
            return Err("invalid retained card materials".into());
        }
        Ok(())
    }

    pub(crate) fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(&normalize(path)?).map(|v| v.as_ref())
    }

    pub(crate) fn keep(
        &mut self,
        path: &str,
        loader: impl FnOnce(&str, usize) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<(), String> {
        let Some(path) = normalize(path) else {
            return Ok(());
        };
        if self.files.contains_key(&path) {
            return Ok(());
        }
        let max = MAX_CARD_BYTES.saturating_sub(self.bytes());
        if let Some(data) = loader(&path, max)? {
            if data.len() > max || self.files.len() >= MAX_ENTRIES {
                return Err("retained card materials exceed size limit".into());
            }
            self.files.insert(path, data.into());
        }
        Ok(())
    }
}

pub(crate) fn read_local(
    root: &std::path::Path,
    name: &str,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    use std::{fs, io::Read};
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = match root.join(name).canonicalize() {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !path.starts_with(&root) || !path.is_file() {
        return Err("invalid owned card resource path".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("retained card material exceeds size limit".into());
    }
    Ok(Some(bytes))
}

fn normalize(path: &str) -> Option<String> {
    let path = crate::material::normalized_path(path).ok()?;
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "bmp"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "wav"
            | "wave"
            | "ogg"
            | "mp3"
            | "mid"
            | "midi"
            | "rmi"
            | "jpy1"
            | "jptx"
            | "jpdc"
    )
    .then_some(path)
}

/// Replace authored LinkId beast references with the actual inline XML, so the
/// saved card no longer needs the scenario's resource index after acquisition.
fn inline_links(
    xml: &str,
    files: &Files,
    depth: u8,
    active: &mut BTreeSet<i32>,
    budget: &mut usize,
) -> Result<String, String> {
    if depth > 16 || xml.len() > *budget {
        return Err("linked owned card exceeds supported depth or size".into());
    }
    *budget -= xml.len();
    let doc = wsn::parse(xml, "owned WSN card")?;
    let mut replacements = Vec::new();
    for node in doc
        .root_element()
        .descendants()
        .skip(1)
        .filter(|n| n.has_tag_name("BeastCard"))
    {
        let Some(props) = wsn::child(node, "Property") else {
            continue;
        };
        let link = wsn::text(props, "LinkId").trim();
        if matches!(link, "" | "0") {
            continue;
        }
        if node.ancestors().skip(1).any(|n| {
            n.has_tag_name("BeastCard")
                && wsn::child(n, "Property")
                    .is_some_and(|p| !matches!(wsn::text(p, "LinkId").trim(), "" | "0"))
        }) {
            continue;
        }
        let id = link
            .parse::<i32>()
            .map_err(|_| "invalid owned beast link")?;
        if !active.insert(id) {
            return Err("cyclic owned beast link".into());
        }
        let (_, source) = files
            .resource("BeastCard", id)?
            .ok_or("missing linked owned beast")?;
        let inline = inline_links(&source, files, depth + 1, active, budget)?;
        active.remove(&id);
        let doc = wsn::parse(&inline, "linked owned beast")?;
        let root = doc.root_element();
        replacements.push((node.range(), inline[root.range()].to_owned()));
    }
    let mut out = xml.to_owned();
    replacements.sort_by_key(|(r, _)| r.start);
    for (range, replacement) in replacements.into_iter().rev() {
        out.replace_range(range, &replacement);
        if out.len() > MAX_XML_BYTES {
            return Err("linked owned card XML exceeds size limit".into());
        }
    }
    Ok(out)
}

pub(crate) fn capture_wsn(files: &Files, xml: &str) -> Result<(Arc<str>, MaterialSet), String> {
    let mut budget = MAX_XML_BYTES;
    let xml = inline_links(xml, files, 0, &mut BTreeSet::new(), &mut budget)?;
    let materials = capture_xml_assets(&xml, |path, limit| files.read(path, limit))?;
    Ok((xml.into(), materials))
}

pub(crate) fn capture_xml_assets(
    xml: &str,
    loader: impl Fn(&str, usize) -> Result<Option<Vec<u8>>, String>,
) -> Result<MaterialSet, String> {
    let mut materials = MaterialSet::default();
    let doc = wsn::parse(&xml, "owned WSN card")?;
    let mut optional = Vec::new();
    for node in doc.root_element().descendants().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        let scaled = node.ancestors().find(|n| matches!(n.tag_name().name(),
            "SkillCard" | "ItemCard" | "BeastCard" | "CastCard"))
            .is_some_and(crate::wsn_art::scaled_enabled);
        if matches!(name, "ImagePath" | "SoundPath" | "SoundPath2" | "MusicPath") {
            if let Some(path) = node.text() {
                materials.keep(path, &loader)?;
                if scaled && name == "ImagePath" { optional.push(path); }
            }
        }
        if matches!(name, "Play" | "Talk" | "Effect") {
            if let Some(path) = node.attribute("path") {
                materials.keep(path, &loader)?;
                if scaled && name == "Talk" { optional.push(path); }
            }
        }
    }
    // Reserve mandatory material budget first. Optional high-density art
    // cannot prevent a playable card with lots of audio from being acquired.
    let mut optional_budget = crate::wsn_art::MAX_LAYER_BYTES;
    for path in optional {
        for density in crate::wsn_art::DENSITIES {
            if optional_budget == 0 { break; }
            if let Some(high) = crate::wsn_art::scaled_path_for(path, density) {
                let before = materials.bytes();
                let _ = materials.keep(&high, |name, limit| loader(name, limit.min(optional_budget)));
                optional_budget = optional_budget.saturating_sub(materials.bytes() - before);
            }
        }
    }
    Ok(materials)
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct AttachmentMaterials {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) classic: Vec<Option<MaterialSet>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) next: Vec<Option<MaterialSet>>,
}

impl AttachmentMaterials {
    pub(crate) fn is_empty(&self) -> bool {
        self.classic.iter().chain(&self.next).all(Option::is_none)
    }

    pub(crate) fn push(&mut self, classic: bool, index: usize, materials: Option<MaterialSet>) {
        let list = if classic {
            &mut self.classic
        } else {
            &mut self.next
        };
        list.resize(index, None);
        list.push(materials);
    }

    pub(crate) fn remove(&mut self, classic: bool, index: usize) -> Option<MaterialSet> {
        let list = if classic {
            &mut self.classic
        } else {
            &mut self.next
        };
        if index < list.len() {
            list.remove(index)
        } else {
            None
        }
    }
}
