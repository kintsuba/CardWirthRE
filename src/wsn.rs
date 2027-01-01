use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node as Xml};
use zip::ZipArchive;

use crate::cards::{Card, CardPlacement};
use crate::event::{
    self, Conversation, DialogueLine, DialogueSpeaker, Kind, Node, Scene, StepChange,
    StepComparison,
};
use crate::event_commands::{InnRecord, InnRecordCommand};
use crate::scenario::{ClassicStep, Flag, Format, NextVariables, Summary, MAX_IMAGE_BYTES};
use crate::scenario_runtime::{BackgroundCell, BackgroundContent, WsnText};

const MAX_XML_BYTES: usize = 8 * 1024 * 1024;
const MAX_EVENT_DEPTH: usize = 64;
// Bounds actual card instances created by a single instruction, not execution steps.
pub(crate) const MAX_CARD_OPERATION_QUANTITY: usize = 16_384;

pub(crate) fn is_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
        || path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("Summary.xml"))
}

pub(crate) struct Files {
    path: PathBuf,
    source: Source,
    skin_roots: Option<Vec<PathBuf>>,
    indexes: RefCell<HashMap<String, HashMap<i32, String>>>,
    scaled_images: std::cell::Cell<Option<bool>>,
    #[cfg(test)]
    resource_header_parses: std::cell::Cell<usize>,
}

enum Source {
    Directory {
        root: PathBuf,
        summary: String,
    },
    Archive {
        zip: RefCell<ZipArchive<File>>,
        entries: HashMap<String, usize>,
        prefix: String,
        summary: String,
    },
}

impl Files {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let source = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
        {
            let file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
            let mut zip =
                ZipArchive::new(file).map_err(|err| format!("{}: {err}", path.display()))?;
            let entries = archive_entries(&mut zip);
            let mut candidates: Vec<_> = entries
                .keys()
                .filter(|name| {
                    safe_path(name)
                        && name
                            .rsplit('/')
                            .next()
                            .is_some_and(|file| file.eq_ignore_ascii_case("Summary.xml"))
                })
                .collect();
            candidates.sort_by_key(|name| name.matches('/').count());
            let summary = candidates.first().ok_or("WSN archive has no Summary.xml")?;
            if candidates
                .get(1)
                .is_some_and(|other| other.matches('/').count() == summary.matches('/').count())
            {
                return Err("WSN archive has more than one scenario at the same depth".into());
            }
            let prefix = summary
                .rsplit_once('/')
                .map_or(String::new(), |(dir, _)| format!("{dir}/"));
            let summary = summary[prefix.len()..].to_owned();
            Source::Archive {
                zip: RefCell::new(zip),
                entries,
                prefix,
                summary,
            }
        } else {
            let dir = path
                .parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let root = dir
                .canonicalize()
                .map_err(|err| format!("{}: {err}", dir.display()))?;
            let summary = path
                .file_name()
                .ok_or("missing WSN summary filename")?
                .to_string_lossy()
                .into_owned();
            Source::Directory { root, summary }
        };
        Ok(Self {
            path: path.to_owned(),
            source,
            skin_roots: None,
            indexes: RefCell::new(HashMap::new()),
            scaled_images: std::cell::Cell::new(None),
            #[cfg(test)]
            resource_header_parses: std::cell::Cell::new(0),
        })
    }

    /// Present a validated outer ZIP's one Summary.xml to the ordinary WSN
    /// poster reader. Paths remain separate from OS paths.
    pub(crate) fn outer_zip(path: &Path, zip: ZipArchive<File>, entries: HashMap<String, usize>, member: &str) -> Result<Self, String> {
        if !entries.contains_key(member) || !safe_path(member) { return Err("invalid archive Summary.xml reference".into()); }
        let (prefix, summary) = member.rsplit_once('/').map_or((String::new(), member.to_owned()), |(dir, name)| (format!("{dir}/"), name.to_owned()));
        Ok(Self { path: path.to_owned(), source: Source::Archive { zip: RefCell::new(zip), entries, prefix, summary }, skin_roots: None,
            indexes: RefCell::new(HashMap::new()), scaled_images: std::cell::Cell::new(None), #[cfg(test)] resource_header_parses: std::cell::Cell::new(0) })
    }

    /// Document names are always scoped to the selected Summary's directory.
    pub(crate) fn documents(&self) -> Result<Vec<String>, String> {
        let mut names: Vec<String> = match &self.source {
            Source::Directory { root, .. } => fs::read_dir(root).map_err(|e| e.to_string())?.filter_map(|entry| {
                let entry = entry.ok()?;
                if entry.file_type().ok()?.is_file() { entry.file_name().into_string().ok() } else { None }
            }).collect(),
            Source::Archive { entries, prefix, .. } => entries.keys().filter_map(|name| name.strip_prefix(prefix).filter(|name| !name.contains('/')).map(str::to_owned)).collect(),
        };
        names.retain(|name| crate::scenario_archive::is_document(name));
        crate::scenario_archive::sort_documents(&mut names);
        Ok(names)
    }

    /// A system area is read from the selected skin, never the active scenario.
    pub(crate) fn open_skin(selection: &crate::skin::Selection) -> Result<Self, String> {
        let roots = crate::skin::material_directories(selection)?;
        let root = roots.first().ok_or("skin system resources are not installed")?.clone();
        let mut files = Self::open(&root.join("Skin.xml"))?;
        files.skin_roots = Some(roots);
        Ok(files)
    }

    pub(crate) fn is_skin(&self) -> bool { self.skin_roots.is_some() }

    fn skin_path(&self, name: &str) -> Result<Option<PathBuf>, String> {
        for root in self.skin_roots.as_deref().unwrap_or_default() {
            match root.join(name).canonicalize() {
                Ok(p) if p.starts_with(root) && p.is_file() => return Ok(Some(p)),
                Ok(_) => return Err(format!("invalid skin resource path: {name}")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(None)
    }

    pub(crate) fn glyph_directory(&self) -> Option<&Path> {
        match &self.source {
            Source::Directory { root, .. } => Some(root),
            Source::Archive { .. } => None,
        }
    }

    pub(crate) fn visit_archive_glyph_names(&self, mut visit: impl FnMut(&str)) {
        if let Source::Archive {
            entries, prefix, ..
        } = &self.source
        {
            for name in entries
                .keys()
                .filter_map(|name| name.strip_prefix(prefix.as_str()))
            {
                if safe_path(name) {
                    visit(name);
                }
            }
        }
    }

    pub(crate) fn canonicalize_path(&mut self) -> Result<(), String> {
        self.path = self
            .path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        Ok(())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn summary(&self) -> Result<String, String> {
        let name = match &self.source {
            Source::Directory { summary, .. } | Source::Archive { summary, .. } => summary.clone(),
        };
        let xml=self.xml(&name)?;
        if crate::debug_trace::source_tracking() {
            if let Source::Directory{root,..}=&self.source {crate::debug_trace::source_loaded(&root.join(&name),"summary",xml.as_bytes());}
        }
        Ok(xml)
    }

    pub(crate) fn scaled_images(&self) -> Result<bool, String> {
        if let Some(value) = self.scaled_images.get() { return Ok(value); }
        let xml = self.summary()?;
        let doc = parse(&xml, "Summary.xml")?;
        let value = crate::wsn_art::scaled_enabled(doc.root_element());
        self.scaled_images.set(Some(value));
        Ok(value)
    }

    pub(crate) fn xml(&self, name: &str) -> Result<String, String> {
        let bytes = self
            .read(name, MAX_XML_BYTES)?
            .ok_or_else(|| format!("missing WSN resource {name}"))?;
        String::from_utf8(bytes).map_err(|err| format!("{name}: {err}"))
    }

    pub(crate) fn read(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        if !safe_path(name) {
            return Err(format!("invalid WSN resource path: {name}"));
        }
        if self.is_skin() {
            let Some(path) = self.skin_path(name)? else { return Ok(None); };
            let mut bytes = Vec::new();
            File::open(path).map_err(|e| e.to_string())?.take(limit as u64 + 1)
                .read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if bytes.len() > limit { return Err(format!("skin resource {name} exceeds {limit} bytes")); }
            return Ok(Some(bytes));
        }
        let mut archive;
        let mut reader: Box<dyn Read + '_> = match &self.source {
            Source::Directory { root, .. } => {
                let path = match root.join(name).canonicalize() {
                    Ok(path) => path,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(err) => return Err(format!("{name}: {err}")),
                };
                if !path.starts_with(root.as_path()) || !path.is_file() {
                    return Err(format!("invalid WSN resource file: {name}"));
                }
                Box::new(File::open(path).map_err(|err| format!("{name}: {err}"))?)
            }
            Source::Archive {
                zip,
                entries,
                prefix,
                ..
            } => {
                let Some(&index) = entries.get(&format!("{prefix}{name}")) else {
                    return Ok(None);
                };
                archive = zip.borrow_mut();
                let file = archive
                    .by_index(index)
                    .map_err(|err| format!("{name}: {err}"))?;
                if !file.is_file() || file.is_symlink() {
                    return Err(format!("invalid WSN resource file: {name}"));
                }
                Box::new(file)
            }
        };
        let mut bytes = Vec::new();
        reader
            .by_ref()
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| format!("{name}: {err}"))?;
        if bytes.len() > limit {
            return Err(format!("WSN resource {name} exceeds {limit} bytes"));
        }
        Ok(Some(bytes))
    }

    fn has_local(&self, name: &str) -> Result<bool, String> {
        if !safe_path(name) { return Err("invalid WSN resource path".into()); }
        if self.is_skin() { return Ok(self.skin_path(name)?.is_some()); }
        match &self.source {
            Source::Directory { root, .. } => match root.join(name).canonicalize() {
                Ok(path) if path.starts_with(root) && path.is_file() => Ok(true),
                Ok(_) => Err("invalid WSN resource file".into()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(err) => Err(err.to_string()),
            },
            Source::Archive { entries, prefix, .. } => Ok(entries.contains_key(&format!("{prefix}{name}"))),
        }
    }

    pub(crate) fn resources(&self, kind: &str) -> Result<Vec<String>, String> {
        if let Some(roots) = &self.skin_roots {
            let kinds: &[&str] = match kind {
                "Area" => &["Yado", "Area"],
                "Package" => &["Package"],
                _ => return Ok(Vec::new()),
            };
            let mut files = Vec::new();
            // The lower priority base is indexed first, selected IDs win.
            for root in roots.iter().rev() {
                for k in kinds {
                    let directory = match root.join("Resource/Xml").join(k).canonicalize() {
                        Ok(p) if p.starts_with(root) && p.is_dir() => p,
                        Ok(_) => return Err("invalid skin system resource directory".into()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e.to_string()),
                    };
                    let mut names = fs::read_dir(directory).map_err(|e| e.to_string())?
                        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()).map_err(|e| e.to_string()))
                        .collect::<Result<Vec<_>,_>>()?;
                    names.sort();
                    for name in names {
                        if safe_path(&name) && Path::new(&name).extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")) {
                            files.push(format!("Resource/Xml/{k}/{name}"));
                        }
                    }
                }
            }
            return Ok(files);
        }
        let folder = format!("{kind}/");
        let mut names: Vec<_> = match &self.source {
            Source::Directory { root, .. } => {
                let directory = root.join(kind);
                let directory = match directory.canonicalize() {
                    Ok(directory) if directory.starts_with(root) => directory,
                    Ok(_) => return Err(format!("invalid WSN resource directory: {kind}")),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(err) => return Err(format!("{}: {err}", directory.display())),
                };
                let entries = fs::read_dir(&directory)
                    .map_err(|err| format!("{}: {err}", directory.display()))?;
                entries
                    .map(|entry| {
                        entry
                            .map(|entry| format!("{folder}{}", entry.file_name().to_string_lossy()))
                            .map_err(|err| err.to_string())
                    })
                    .collect::<Result<_, _>>()?
            }
            Source::Archive {
                entries, prefix, ..
            } => entries
                .keys()
                .filter_map(|name| name.strip_prefix(prefix.as_str()))
                .filter(|name| {
                    name.strip_prefix(&folder)
                        .is_some_and(|file| !file.contains('/'))
                })
                .map(str::to_owned)
                .collect(),
        };
        names.retain(|name| {
            safe_path(name)
                && Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
        });
        names.sort();
        Ok(names)
    }

    pub(crate) fn resource(&self, kind: &str, id: i32) -> Result<Option<(String, String)>, String> {
        if !self.indexes.borrow().contains_key(kind) {
            // Publish only after every header has been validated. A failed
            // lookup can be retried without using a partial index.
            let index = self.index_resources(kind)?;
            self.indexes.borrow_mut().insert(kind.to_owned(), index);
        }
        let indexes = self.indexes.borrow();
        indexes[kind]
            .get(&id)
            .map(|file| {
                let xml=self.xml(file)?;
                if crate::debug_trace::source_tracking() {
                    if let Source::Directory{root,..}=&self.source {
                        crate::debug_trace::source_loaded(&root.join(file),&format!("{}:id:{id}",kind.to_ascii_lowercase()),xml.as_bytes());
                    }
                }
                Ok((file.clone(),xml))
            })
            .transpose()
    }

    fn index_resources(&self, kind: &str) -> Result<HashMap<i32, String>, String> {
        let mut index = HashMap::new();
        for file in self.resources(kind)? {
            let xml = self.xml(&file)?;
            #[cfg(test)]
            self.resource_header_parses.update(|count| count + 1);
            let doc = parse(&xml, &file)?;
            let root = doc.root_element();
            let header = if self.is_skin() && kind == "Area" && root.has_tag_name("System") {
                property(root, "System")?
            } else { property(root, kind)? };
            let id = number(text(header, "Id"), "resource ID")?;
            // Py Reboot overwrites duplicate IDs in scan order. Both source
            // formats use the same sorted order.
            index.insert(id, file);
        }
        Ok(index)
    }
}

fn archive_entries(zip: &mut ZipArchive<File>) -> HashMap<String, usize> {
    let mut entries = HashMap::with_capacity(zip.len());
    let mut legacy_names = Vec::new();
    for index in 0..zip.len() {
        let Some(name) = zip.name_for_index(index).map(str::to_owned) else {
            continue;
        };
        // The ZIP reader uses CP437 for unflagged names. Try the raw bytes in
        // Py Reboot's UTF-8, then CP932 order before falling back to that name.
        let alternate = if name.is_ascii() {
            None
        } else {
            zip.by_index_raw(index).ok().and_then(|file| {
                let raw = file.name_raw();
                std::str::from_utf8(raw)
                    .map(|name| name.trim_start_matches('\u{feff}').to_owned())
                    .or_else(|_| event::decode(raw))
                    .ok()
                    .filter(|decoded| *decoded != name)
            })
        };
        if let Some(decoded) = alternate {
            legacy_names.push((decoded, index));
        } else {
            entries.insert(name, index);
        }
    }
    // A directly decoded Unicode name takes precedence over a legacy alias.
    for (name, index) in legacy_names {
        entries.entry(name).or_insert(index);
    }
    entries
}

fn safe_path(name: &str) -> bool {
    !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub(crate) fn parse<'a>(xml: &'a str, name: &str) -> Result<Document<'a>, String> {
    Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|err| format!("{name}: {err}"))
}

pub(crate) fn child<'a, 'input>(node: Xml<'a, 'input>, name: &str) -> Option<Xml<'a, 'input>> {
    node.children().find(|node| node.has_tag_name(name))
}

pub(crate) fn card_dealing_speed(value: &str) -> Result<Option<u8>, String> {
    if matches!(value, "" | "Default" | "-1") {
        Ok(None)
    } else {
        Ok(Some(number(value, "card dealing speed")?.clamp(0, 10) as u8))
    }
}

pub(crate) fn card_layer(property: Xml<'_, '_>) -> Result<Option<u32>, String> {
    match text(property, "Layer").trim() {
        "" => Ok(None),
        value => Ok(u32::try_from(number(value, "card layer")?)
            .ok()
            .map(|n| n.min(0x000f_ffff))),
    }
}

pub(crate) fn text<'a>(node: Xml<'a, '_>, name: &str) -> &'a str {
    child(node, name)
        .and_then(|node| node.text())
        .unwrap_or_default()
}

pub(crate) fn elements<'a, 'input>(
    node: Option<Xml<'a, 'input>>,
) -> impl Iterator<Item = Xml<'a, 'input>> {
    node.into_iter()
        .flat_map(|node| node.children().filter(Xml::is_element))
}

pub(crate) fn property<'a, 'input>(
    root: Xml<'a, 'input>,
    expected: &str,
) -> Result<Xml<'a, 'input>, String> {
    if !root.has_tag_name(expected) {
        return Err(format!("expected WSN {expected} document"));
    }
    child(root, "Property").ok_or_else(|| format!("WSN {expected} has no Property"))
}

pub(crate) fn number(value: &str, label: &str) -> Result<i32, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid WSN {label}: {value}"))
}

pub(crate) fn bool_value(value: &str, label: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("invalid WSN {label}: {value}")),
    }
}

pub(crate) fn display_text(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('n') => text.push('\n'),
                Some(escaped) => text.push(escaped),
                None => break,
            },
            ch => text.push(ch),
        }
    }
    text
}

pub(crate) fn image_path(property: Xml<'_, '_>) -> String {
    child(property, "ImagePaths")
        .map_or_else(
            || text(property, "ImagePath"),
            |paths| text(paths, "ImagePath"),
        )
        .replace('\\', "/")
}

pub(crate) fn image(files: &Files, path: &str) -> Result<Vec<u8>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    // Embedded scripts and local nonstandard image encodings retain their
    // existing exact-path behavior. Only an actually absent raster may use
    // the explicitly configured original/skin material directories.
    let normalized = crate::material::normalized_path(path)?;
    if let Some(bytes) = files.read(&normalized, MAX_IMAGE_BYTES)? {
        return Ok(bytes);
    }
    Ok(crate::material::read_shared_image(&normalized, MAX_IMAGE_BYTES)?.unwrap_or_default())
}

pub(crate) fn image_layers(
    files: &Files, property: Xml<'_, '_>, allow_party: bool, scaled: bool,
) -> Result<Vec<crate::wsn_art::Layer>, String> {
    crate::wsn_art::read_layers_scaled(property, allow_party, true, |path| image(files, path),
        |path, density| image_variant(files, path, density, scaled))
}

fn image_variant(files: &Files, path: &str, density: u8, scaled: bool)
    -> Result<Option<Vec<u8>>, String> {
    let path = crate::material::normalized_path(path)?;
    let variant_path = crate::wsn_art::scaled_path_for(&path, density);
    // A scenario-local base owns its siblings. If the base is missing, a
    // declared local sidecar can still be used at its eligible scale, but must
    // not be mixed with unrelated shared art.
    if files.has_local(&path)? {
        return match (scaled, variant_path.as_deref()) {
            (true, Some(variant_path)) => files.read(variant_path, MAX_IMAGE_BYTES),
            _ => Ok(None),
        };
    }
    if let (true, Some(variant_path)) = (scaled, variant_path) {
        if let Some(high) = files.read(&variant_path, MAX_IMAGE_BYTES)? {
            // Only if there is no shared base to conflict with this local variant.
            if crate::material::read_shared_image(&path, MAX_IMAGE_BYTES)?.is_none() {
                return Ok(Some(high));
            }
        }
    }
    crate::material::read_shared_image_variant(&path, density, MAX_IMAGE_BYTES)
}

pub(crate) fn inspect(path: &Path) -> Result<Summary, String> {
    inspect_files(&Files::open(path)?)
}

/// Local image candidates for a loose poster. Cache stamps track even missing
/// candidates, so a picture added without editing Summary.xml is noticed.
pub(crate) fn catalogue_image_paths(path: &Path) -> Result<Vec<String>, String> {
    let files = Files::open(path)?;
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let root = doc.root_element();
    let property = property(root, "Summary")?;
    let Ok(image) = crate::material::normalized_path(&image_path(property)) else { return Ok(Vec::new()) };
    let mut paths = vec![image.clone()];
    if crate::wsn_art::scaled_enabled(root) {
        paths.extend(crate::wsn_art::DENSITIES.into_iter().filter_map(|density| crate::wsn_art::scaled_path_for(&image, density)));
    }
    Ok(paths)
}

pub(crate) fn inspect_files(files: &Files) -> Result<Summary, String> {
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let root = doc.root_element();
    let property = property(root, "Summary")?;
    let level_range = child(property, "Level").and_then(|level| {
        let min = level.attribute("min")?.parse().ok()?;
        let max = level.attribute("max")?.parse().ok()?;
        (max > 0 && min <= max).then_some((min, max))
    });
    let required = child(property, "RequiredCoupons");
    let required_coupons = crate::scenario::coupon_lines(&display_text(required.and_then(|node| node.text()).unwrap_or("")));
    let required_coupon_count = required.and_then(|node| node.attribute("number"))
        .map(|value| value.parse::<i32>().map_err(|_| "invalid WSN required coupon count"))
        .transpose()?.unwrap_or(0);
    let title_path = image_path(property);
    let has_image = image(files, &title_path).is_ok_and(|image| !image.is_empty())
        || (crate::wsn_art::scaled_enabled(root) && crate::wsn_art::DENSITIES.into_iter().any(|density|
            image_variant(files, &title_path, density, true).ok().flatten().is_some_and(|bytes| !bytes.is_empty())));
    Ok(Summary {
        title: text(property, "Name").to_owned(),
        description: display_text(text(property, "Description")),
        author: text(property, "Author").to_owned(),
        level_range,
        skin_type: child(property, "Type").and_then(|node|node.text()).map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned),
        skin_name: child(property, "Type").and_then(|node|node.attribute("skinname")).map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned),
        required_coupons,
        required_coupon_count,
        has_image,
        start_area: number(text(property, "StartAreaId"), "start area")?,
        format: Format::Wsn,
        next_variables: Ok(NextVariables::default()),
        flags: flags(root),
        steps: steps(root),
    })
}

pub(crate) fn read_portrait(files: &Files, name: &str) -> Result<Vec<u8>, String> {
    image(files, name)
}

pub(crate) fn portrait_variants(files: &Files, name: &str, scaled: bool)
    -> Result<(Vec<u8>, Vec<crate::wsn_art::Variant>), String> {
    let image = image(files, name)?;
    let mut budget = crate::wsn_art::MAX_LAYER_BYTES.saturating_sub(image.len());
    let variants = crate::wsn_art::variants(name, &mut budget,
        |path, density| image_variant(files, path, density, scaled));
    Ok((image, variants))
}

pub(crate) fn scenario_identity(files: &Files) -> Result<[String; 2], String> {
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let props = property(doc.root_element(), "Summary")?;
    Ok([
        text(props, "Name").to_owned(),
        text(props, "Author").to_owned(),
    ])
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct PartyEnvironment {
    pub(crate) disable_backpack: bool,
    pub(crate) disable_game_over: bool,
    pub(crate) disable_run_away: bool,
}

impl PartyEnvironment {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn read(files: &Files) -> Result<Self, String> {
        let xml = files.summary()?;
        let doc = parse(&xml, "Summary.xml")?;
        let props = property(doc.root_element(), "Summary")?;
        let Some(environment) = child(props, "PartyEnvironment") else {
            return Ok(Self::default());
        };
        Ok(Self {
            disable_backpack: text(environment, "Backpack") == "Disable",
            disable_game_over: text(environment, "GameOver") == "Disable",
            disable_run_away: text(environment, "RunAway") == "Disable",
        })
    }

    pub(crate) fn check_backpack(self) -> Result<(), String> {
        if self.disable_backpack {
            return Err("the scenario has disabled backpack access".into());
        }
        Ok(())
    }

    pub(crate) fn check_pocket_action(self, action: crate::skill::PocketAction) -> Result<(), String> {
        if action != crate::skill::PocketAction::Use {
            self.check_backpack()?;
        }
        Ok(())
    }

    pub(crate) fn can_game_over(self, status: &[crate::skill::MemberStatus]) -> bool {
        !self.disable_game_over || status.iter().all(|member| member.vanished)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EnvironmentChange {
    backpack: Option<bool>,
    game_over: Option<bool>,
    run_away: Option<bool>,
}

impl EnvironmentChange {
    fn read(xml: Xml<'_, '_>) -> Self {
        // Each field is a disable flag; any unspecified/unrecognized value is unchanged,
        // as in Reboot's ChangeEnvironmentContent.
        let disable = |name| match xml.attribute(name) {
            Some("Enable") => Some(false),
            Some("Disable") => Some(true),
            _ => None,
        };
        Self {
            backpack: disable("backpack"),
            game_over: disable("gameover"),
            run_away: disable("runaway"),
        }
    }

    pub(crate) fn apply(self, environment: &mut PartyEnvironment) {
        if let Some(value) = self.backpack {
            environment.disable_backpack = value;
        }
        if let Some(value) = self.game_over {
            environment.disable_game_over = value;
        }
        if let Some(value) = self.run_away {
            environment.disable_run_away = value;
        }
    }
}

pub(crate) fn read_variables(files: &Files) -> Result<crate::wsn_expression::Variables, String> {
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    Ok(crate::wsn_variables::variants(doc.root_element(), false))
}

pub(crate) fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let files = Files::open(path)?;
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let property = property(doc.root_element(), "Summary")?;
    image(&files, &image_path(property))
}

pub(crate) fn read_image_variants(path: &Path) -> Result<(Vec<u8>, Vec<crate::wsn_art::Variant>), String> {
    read_image_variants_files(&Files::open(path)?)
}

pub(crate) fn read_image_variants_files(files: &Files) -> Result<(Vec<u8>, Vec<crate::wsn_art::Variant>), String> {
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let property = property(doc.root_element(), "Summary")?;
    portrait_variants(files, &image_path(property), files.scaled_images()?)
}

pub(crate) fn read_info_card(files: &Files, id: u32) -> Result<Option<(String, String)>, String> {
    let id = i32::try_from(id).map_err(|_| "invalid WSN info card ID")?;
    let Some((file, xml)) = files.resource("InfoCard", id)? else {
        return Ok(None);
    };
    let doc = parse(&xml, &file)?;
    let property = property(doc.root_element(), "InfoCard")?;
    Ok(Some((
        text(property, "Name").to_owned(),
        display_text(text(property, "Description")),
    )))
}

pub(crate) fn flags(root: Xml<'_, '_>) -> Result<HashMap<String, Flag>, String> {
    elements(child(root, "Flags"))
        .map(|flag| {
            let value = bool_value(flag.attribute("default").unwrap_or("False"), "flag default")?;
            Ok((
                text(flag, "Name").to_owned(),
                Flag {
                    value,
                    on: text(flag, "True").to_owned(),
                    off: text(flag, "False").to_owned(),
                    expand_label: bool_value(
                        flag.attribute("spchars").unwrap_or("False"),
                        "flag spchars",
                    )?,
                },
            ))
        })
        .collect()
}

pub(crate) fn steps(root: Xml<'_, '_>) -> Result<HashMap<String, ClassicStep>, String> {
    elements(child(root, "Steps"))
        .map(|step| {
            let value = number(step.attribute("default").unwrap_or("0"), "step default")?;
            let mut labels: Vec<_> = step
                .children()
                .filter(|node| node.is_element() && node.tag_name().name().starts_with("Value"))
                .map(|node| node.text().unwrap_or_default().to_owned())
                .collect();
            if labels.is_empty() {
                labels.push(String::new());
            }
            let value = value.clamp(0, labels.len() as i32 - 1);
            Ok((
                text(step, "Name").to_owned(),
                ClassicStep {
                    value,
                    labels,
                    expand_label: bool_value(
                        step.attribute("spchars").unwrap_or("False"),
                        "step spchars",
                    )?,
                },
            ))
        })
        .collect()
}

fn system_action(kind: Kind) -> Conversation {
    event::conversation(vec![Node { name: String::new(), kind, children: Vec::new(),
        selection_columns: 1, message_layout: Default::default(), message_layers: Vec::new() }], vec![0])
}

pub(crate) fn skin_background(files: &Files, id: i32, party: bool) -> Result<Conversation, String> {
    if !files.is_skin() { return Err("not a skin system area".into()); }
    let home = if party { 2 } else { 1 };
    if (-3..=-1).contains(&id) {
        if files.resource("Area", home)?.is_none() { return Err("missing skin home area".into()); }
        return Ok(system_action(Kind::ChangeArea(home)));
    }
    if matches!(id, 1 | 3) {
        return Ok(system_action(Kind::SkinPost("ShowDialog".into(), "RETURNTITLE".into())));
    }
    if id == 2 {
        return Ok(system_action(Kind::SkinPost("LoadParty".into(), String::new())));
    }
    if !(10001..=20000).contains(&id) { return Err("no skin background action".into()); }
    let (file, xml) = files.resource("Area", id)?.ok_or("missing skin area")?;
    let doc = parse(&xml, &file)?;
    let prop = child(doc.root_element(), "Property").ok_or("missing skin area property")?;
    let action = child(prop, "BackgroundAction").ok_or("no skin background action")?;
    let target = |kind| {
        let id = number(action.attribute("id").unwrap_or(""), "background action ID")?;
        if id == 0 || files.resource(kind, id)?.is_none() { return Err("missing background action target".into()); }
        Ok::<i32, String>(id)
    };
    Ok(system_action(match action.text().unwrap_or("").trim() {
        "ChangeArea" => Kind::ChangeArea(target("Area")?),
        "CallPackage" => Kind::Package { id: target("Package")?, call: true },
        "ReturnSystemArea" if files.resource("Area", home)?.is_some() => Kind::ChangeArea(home),
        "ReturnTitle" => Kind::SkinPost("ShowDialog".into(), "RETURNTITLE".into()),
        "Close" => Kind::SkinPost("ShowDialog".into(), "CLOSE".into()),
        _ => return Err("no skin background action".into()),
    }))
}

pub(crate) fn open_area(
    files: &Files,
    id: i32,
    scene: &mut Scene,
) -> Result<Option<crate::AreaContent>, String> {
    let Some((file, xml)) = files.resource("Area", id)? else {
        return Ok(None);
    };
    let doc = parse(&xml, &file)?;
    let root = doc.root_element();
    let stamp = event::conversation_stamp(xml.as_bytes());
    let mut entry = triggered(root)?.unwrap_or_else(|| event::conversation(Vec::new(), Vec::new()));
    entry.set_source(event::ConversationSource::Entry(stamp));
    let menu = child(root, "MenuCards");
    let custom_position = menu.and_then(|node| node.attribute("spreadtype")) == Some("Custom");
    let cards = elements(menu)
        .filter(|card| !files.is_skin() || !card.attribute("debugOnly").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1"))
        .enumerate()
        .map(|(id, card)| {
            let property = property(card, if files.is_skin() && card.has_tag_name("LargeMenuCard") {
                "LargeMenuCard"
            } else { "MenuCard" })?;
            let image_path = image_path(property);
            let placement = if custom_position {
                let location = child(property, "Location");
                let scale = child(property, "Size").and_then(|node| node.attribute("scale"));
                match (location.and_then(|node| node.attribute("left")),
                    location.and_then(|node| node.attribute("top"))) {
                    (Some(x), Some(y)) => Some(CardPlacement {
                        x: number(x, "menu card left")?,
                        y: number(y, "menu card top")?,
                        scale: number(scale.unwrap_or("100").trim_end_matches('%'), "menu card scale")?,
                    }),
                    _ => None,
                }
            } else {
                None
            };
            Ok(Card {
                large_menu: files.is_skin() && card.has_tag_name("LargeMenuCard"),
                name: text(property, "Name").to_owned(),
                expand_variables: bool_value(
                    child(property, "Name")
                        .and_then(|name| name.attribute("spchars"))
                        .unwrap_or("False"),
                    "menu card name spchars",
                )?,
                description: display_text(text(property, "Description")),
                flag: text(property, "Flag").to_owned(),
                image: image(files, &image_path)?,
                image_layers: image_layers(files, property, true, files.scaled_images()?)?,
                layer: card_layer(property)?,
                placement,
                group: text(property, "CardGroup").to_owned(),
                dealing_speed: card_dealing_speed(text(property, "DealingSpeed"))?,
                image_path,
                click: if files.is_skin() && card.attribute("command").is_some_and(|s| !s.is_empty()) {
                    let command = card.attribute("command").unwrap();
                    let arg = card.attribute("arg").unwrap_or_default();
                    Some(system_action(if command == "ChangeToSpecialArea" && matches!(arg, "-1" | "-2" | "-3")
                        && files.resource("Area", number(arg, "special area")?)?.is_some() {
                        Kind::ChangeArea(number(arg, "special area")?)
                    } else { Kind::SkinPost(command.to_owned(), arg.to_owned()) }))
                } else { triggered(card)? }.map(|mut event| {
                    event.set_source(crate::event::ConversationSource::Menu(id, stamp));
                    event
                }),
            })
        })
        .collect::<Result<Vec<_>, String>>();
    if let Ok(cards) = &cards { scene.wsn_card_layout.install_area(cards); }
    scene.area_id = id;
    let cells = elements(child(root, "BgImages"))
        .filter(|cell| Background::supports(*cell))
        .map(|cell| Background::parse(cell)?.load(files))
        .collect::<Result<Vec<_>, _>>()?;
    entry.prepare_initial_background(scene, cells);
    Ok(Some((entry, cards)))
}

#[derive(Clone)]
pub(crate) struct Background {
    flag: String,
    name: String,
    content: CellContent,
    bounds: (i32, i32, u32, i32),
    mask: bool,
    layer: i32,
    text_update: Option<WsnText>,
}

#[derive(Clone)]
enum CellContent {
    Image(String),
    Ready(BackgroundContent),
}

impl Background {
    fn supports(cell: Xml<'_, '_>) -> bool {
        matches!(
            cell.tag_name().name(),
            "BgImage" | "ColorCell" | "TextCell" | "PCCell"
        )
    }

    fn parse(cell: Xml<'_, '_>) -> Result<Self, String> {
        let location = child(cell, "Location");
        let size = child(cell, "Size");
        let coord = |node: Option<Xml<'_, '_>>, key| {
            number(
                node.and_then(|node| node.attribute(key)).unwrap_or("0"),
                key,
            )
        };
        let (content, mask) = match cell.tag_name().name() {
            "BgImage" => (
                CellContent::Image(image_path(cell)),
                bool_value(cell.attribute("mask").unwrap_or("False"), "background mask")?,
            ),
            "PCCell" => {
                let member = match text(cell, "PCNumber").trim() {
                    "" => 0,
                    value => number(value, "WSN background party member")?,
                };
                let number = u8::try_from(member)
                    .ok()
                    .filter(|n| (1..=6).contains(n))
                    .unwrap_or(0);
                let read_bool = |value: &str, label| match value {
                    "1" => Ok(true),
                    "0" => Ok(false),
                    value => bool_value(value, label),
                };
                let expand =
                    read_bool(cell.attribute("expand").unwrap_or("False"), "PCCell expand")?;
                let smoothing = match cell.attribute("smoothing").unwrap_or("Default") {
                    value if value.eq_ignore_ascii_case("Default") => None,
                    value => Some(read_bool(value, "PCCell smoothing")?),
                };
                (
                    CellContent::Ready(BackgroundContent::WsnPartyPortrait {
                        number,
                        expand,
                        smoothing,
                    }),
                    false,
                )
            }
            "ColorCell" => (CellContent::Ready(parse_color_cell(cell)?), false),
            "TextCell" => (CellContent::Ready(parse_text_cell(cell)?), false),
            tag => return Err(format!("unsupported WSN background cell {tag}")),
        };
        Ok(Self {
            flag: text(cell, "Flag").to_owned(),
            name: cell.attribute("cellname").unwrap_or_default().to_owned(),
            content,
            bounds: (
                coord(location, "left")?,
                coord(location, "top")?,
                u32::try_from(coord(size, "width")?)
                    .map_err(|_| "negative WSN background width")?,
                coord(size, "height")?,
            ),
            mask,
            layer: text(cell, "Layer").trim().parse::<i32>().unwrap_or(0),
            text_update: match (cell.tag_name().name(), text(cell, "UpdateType")) {
                ("TextCell", "" | "Variables") => Some(WsnText::new(false)),
                ("TextCell", "All") => Some(WsnText::new(true)),
                _ => None,
            },
        })
    }

    fn load(&self, files: &Files) -> Result<std::rc::Rc<BackgroundCell>, String> {
        let content = match &self.content {
            CellContent::Image(path) if crate::scenario_runtime::is_effect_booster_path(path) => {
                // EffectBooster files are recipes, not raster bytes. The client requests
                // the static image for visible layers through the bounded rendering API.
                BackgroundContent::Image(path.clone())
            }
            CellContent::Image(path) => {
                // The authored cell dimensions determine the logical size, so
                // the selected 2x raster can fill the same cell without moving it.
                let (data, variants) = portrait_variants(files, path, files.scaled_images()?)?;
                if data.is_empty() && variants.is_empty() {
                    BackgroundContent::Image(path.clone())
                } else {
                    BackgroundContent::EmbeddedImage {
                        data: data.into(),
                        path: Some(path.clone()),
                        variants,
                    }
                }
            }
            CellContent::Ready(content) => content.clone(),
        };
        Ok(std::rc::Rc::new(BackgroundCell::wsn(
            self.flag.clone(),
            self.name.clone(),
            content,
            self.bounds,
            self.mask,
            self.layer,
            self.text_update.clone(),
        )))
    }
}

fn parse_text_cell(cell: Xml<'_, '_>) -> Result<BackgroundContent, String> {
    let font = child(cell, "Font");
    let font_attr = |name| font.and_then(|node| node.attribute(name));
    let size = u32::try_from(number(
        font_attr("size").unwrap_or("12"),
        "text cell font size",
    )?)
    .map_err(|_| "negative WSN text cell font size")?;
    let mut style = 0;
    for (bit, name) in ["bold", "italic", "underline", "strike"]
        .into_iter()
        .enumerate()
    {
        if bool_value(font_attr(name).unwrap_or("False"), name)? {
            style |= 1 << bit;
        }
    }
    if bool_value(
        child(cell, "Vertical")
            .and_then(|node| node.text())
            .unwrap_or("False"),
        "text cell vertical",
    )? {
        style |= 0x20;
    }
    let antialias = bool_value(
        child(cell, "Antialias")
            .and_then(|node| node.text())
            .unwrap_or("False"),
        "text cell antialias",
    )?;
    let mut border = None;
    if let Some(node) = child(cell, "Bordering") {
        let kind = match node.attribute("type").unwrap_or("None") {
            "None" => None,
            "Outline" => Some(0),
            "Inline" => Some(1),
            value => return Err(format!("unsupported WSN text cell border type {value}")),
        };
        if let Some(kind) = kind {
            let width = u32::try_from(number(
                node.attribute("width").unwrap_or("1"),
                "text cell border width",
            )?)
            .map_err(|_| "negative WSN text cell border width")?;
            border = Some((kind, color_channels(child(node, "Color"), [255; 4])?, width));
            style |= 0x10;
        }
    }
    Ok(BackgroundContent::Text {
        text: display_text(text(cell, "Text")),
        font: text(cell, "Font").to_owned(),
        size,
        rgba: color_channels(child(cell, "Color"), [0, 0, 0, 255])?,
        style,
        border,
        antialias,
    })
}

fn parse_color_cell(cell: Xml<'_, '_>) -> Result<BackgroundContent, String> {
    let blend = match text(cell, "BlendMode") {
        "" | "Normal" => 0,
        "Add" => 2,
        "Subtract" => 3,
        "Multiply" => 4,
        value => return Err(format!("unsupported WSN color cell blend mode {value}")),
    };
    let gradient_element = child(cell, "Gradient");
    let gradient = match gradient_element.and_then(|gradient| gradient.attribute("direction")) {
        None | Some("None") => 0,
        Some("LeftToRight") => 1,
        Some("TopToBottom") => 2,
        Some(value) => return Err(format!("unsupported WSN color cell gradient {value}")),
    };
    let rgba = color_channels(child(cell, "Color"), [255; 4])?;
    let end_rgba = (gradient != 0)
        .then(|| {
            color_channels(
                gradient_element.and_then(|element| child(element, "EndColor")),
                [0, 0, 0, 255],
            )
        })
        .transpose()?;
    Ok(BackgroundContent::Color {
        blend,
        gradient,
        rgba,
        end_rgba,
    })
}

fn color_channels(element: Option<Xml<'_, '_>>, defaults: [u8; 4]) -> Result<[u8; 4], String> {
    let mut rgba = defaults;
    for (channel, name) in rgba.iter_mut().zip(["r", "g", "b", "a"]) {
        if let Some(value) = element.and_then(|element| element.attribute(name)) {
            *channel = value
                .trim()
                .parse()
                .map_err(|_| format!("invalid WSN color cell channel {name}: {value}"))?;
        }
    }
    Ok(rgba)
}

pub(crate) fn read_backgrounds(
    files: &Files,
    cells: &[Background],
    ignore_effect_booster: bool,
) -> Result<Vec<std::rc::Rc<BackgroundCell>>, String> {
    cells
        .iter()
        .filter(|cell| {
            !ignore_effect_booster
                || !matches!(&cell.content, CellContent::Image(path)
            if crate::scenario_runtime::is_effect_booster_path(path))
        })
        .map(|cell| cell.load(files))
        .collect()
}

pub(crate) fn read_package(files: &Files, id: i32) -> Result<Option<Conversation>, String> {
    let (file, xml) = files
        .resource("Package", id)?
        .ok_or_else(|| format!("no WSN package with ID {id}"))?;
    let doc = parse(&xml, &file)?;
    let first = elements(child(doc.root_element(), "Events")).next();
    let stamp = event::conversation_stamp(xml.as_bytes());
    first.map(event).transpose().map(|event| {
        event.map(|mut event| {
            event.set_source(crate::event::ConversationSource::Package(id, stamp));
            event.set_event_index(0);
            event
        })
    })
}

fn triggered(node: Xml<'_, '_>) -> Result<Option<Conversation>, String> {
    let entry = elements(child(node, "Events")).enumerate().find(|(_,event)| {
        child(*event, "Ignitions").is_some_and(|ignitions| {
            display_text(text(ignitions, "Number"))
                .split_whitespace()
                .any(|token| token == "1")
        })
    });
    entry.map(|(index,xml)|{let mut conversation=event(xml)?;conversation.set_event_index(index);Ok(conversation)}).transpose()
}

pub(crate) fn event(xml: Xml<'_, '_>) -> Result<Conversation, String> {
    let mut nodes = Vec::new();
    let roots = elements(child(xml, "Contents"))
        .map(|xml| content(xml, &mut nodes, None, 0))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(event::conversation(nodes, roots))
}

fn content(
    xml: Xml<'_, '_>,
    nodes: &mut Vec<Node>,
    next: Option<usize>,
    depth: usize,
) -> Result<usize, String> {
    if depth >= MAX_EVENT_DEPTH {
        return Err("WSN event content exceeds supported nesting depth".into());
    }
    if xml.has_tag_name("ContentsLine") {
        return elements(Some(xml))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .try_fold(next, |next, xml| {
                content(xml, nodes, next, depth + 1).map(Some)
            })?
            .ok_or_else(|| "empty WSN ContentsLine".into());
    }
    let children = if let Some(next) = next {
        vec![next]
    } else {
        elements(child(xml, "Contents"))
            .map(|child| content(child, nodes, None, depth + 1))
            .collect::<Result<Vec<_>, _>>()?
    };
    let id = nodes.len();
    let selection_columns = if xml.has_tag_name("Talk") {
        xml.attribute("columns")
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(1)
            .clamp(1, i64::from(u32::MAX)) as u32
    } else {
        1
    };
    let message_layout = if xml.has_tag_name("Talk")
        && matches!(xml.attribute("type"), Some("Message" | "Dialog"))
    {
        let layout_flag = |name| {
            bool_value(
                xml.attribute(name)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("False"),
                name,
            )
        };
        event::MessageLayout {
            centering_x: layout_flag("centeringx")?,
            centering_y: layout_flag("centeringy")?,
            boundary_check: layout_flag("boundarycheck")?,
            monospace: layout_flag("monospace")?,
        }
    } else {
        event::MessageLayout::default()
    };
    nodes.push(Node {
        name: xml.attribute("name").unwrap_or_default().to_owned(),
        kind: kind(xml)?,
        children,
        selection_columns,
        message_layout,
        message_layers: if xml.has_tag_name("Talk") && xml.attribute("type") == Some("Message") {
            let specs = event::talk_portraits::specs(xml)?;
            if event::talk_portraits::needs_layers(&specs) {
                specs
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        },
    });
    Ok(id)
}

pub(crate) fn life_status(name: &str) -> Option<crate::skill::LifeStatus> {
    [
        "Active",
        "Inactive",
        "Alive",
        "Dead",
        "Fine",
        "Injured",
        "HeavyInjured",
        "Unconscious",
        "Poison",
        "Sleep",
        "Bind",
        "Paralyze",
        "Confuse",
        "Overheat",
        "Brave",
        "Panic",
        "Silence",
        "FaceUp",
        "AntiMagic",
        "UpAction",
        "UpAvoid",
        "UpResist",
        "UpDefense",
        "DownAction",
        "DownAvoid",
        "DownResist",
        "DownDefense",
    ]
    .iter()
    .position(|value| value.eq_ignore_ascii_case(name))
    .and_then(|status| crate::skill::LifeStatus::read(status as u8).ok())
}

#[derive(Clone, Copy)]
pub(crate) enum Adjustment {
    Keep,
    Absolute(i32),
    Relative(i32),
    Percentage(i32),
}

impl Adjustment {
    pub(crate) fn apply(self, current: i64) -> i64 {
        match self {
            Self::Keep => current,
            Self::Absolute(n) => i64::from(n),
            Self::Relative(n) => current + i64::from(n),
            Self::Percentage(n) => (current * i64::from(n) + 50).div_euclid(100),
        }
    }
}

#[derive(Clone)]
pub(crate) struct BackgroundMove {
    pub name: String,
    pub position: [Adjustment; 2],
    pub size: [Adjustment; 2],
    pub ignore_effect_booster: bool,
}

fn kind(xml: Xml<'_, '_>) -> Result<Kind, String> {
    let tag = xml.tag_name().name();
    let attr = |name| xml.attribute(name).unwrap_or_default();
    let ty = attr("type");
    let flag = || attr("flag").to_owned();
    let value = |label| number(attr("value"), label);
    let card_scope = || match attr("targets") {
        "Selected" => Some(0),
        "Random" => Some(1),
        "Party" => Some(2),
        "Backpack" => Some(3),
        "PartyAndBackpack" => Some(4),
        "Field" => Some(5),
        _ => None,
    };
    let unsupported = || {
        Kind::WsnUnsupported(if ty.is_empty() {
            tag.to_owned()
        } else {
            format!("{tag}/{ty}")
        })
    };
    Ok(match (tag, ty) {
        ("Start", "") => Kind::Start,
        ("Start", "Battle") => Kind::Battle(
            u32::try_from(number(attr("id"), "battle ID")?)
                .map_err(|_| "negative WSN battle ID")?,
        ),
        ("Effect", "Break") => Kind::BreakEffect {
            consume: bool_value(xml.attribute("consumecard").unwrap_or("True"), "effect break consumecard")?,
        },
        ("Post", "Event") => Kind::SkinPost(attr("command").to_owned(), attr("arg").to_owned()),
        ("Branch", "Area") => Kind::BranchArea,
        ("Branch", "Battle") => Kind::WsnBranchBattle,
        ("Move", "Card") => {
            use crate::wsn_card_move::{CardMove, CoordinateMode};
            let mode = match xml.attribute("positiontype").unwrap_or("None") {
                "None" => CoordinateMode::Keep,
                "Absolute" => CoordinateMode::Absolute,
                "Relative" => CoordinateMode::Relative,
                "Percentage" => CoordinateMode::Percentage,
                _ => return Ok(unsupported()),
            };
            let x = number(xml.attribute("x").unwrap_or("0"), "card move x")?;
            let y = number(xml.attribute("y").unwrap_or("0"), "card move y")?;
            let scale = number(xml.attribute("scale").unwrap_or("-1"), "card move scale")?;
            let layer = number(xml.attribute("layer").unwrap_or("-1"), "card move layer")?;
            let speed = card_dealing_speed(attr("cardspeed"))?;
            Kind::WsnMoveCard(CardMove {
                group: attr("cardgroup").to_owned(),
                mode, x, y,
                scale: (scale != -1).then(|| if scale > 0 { scale.clamp(1, 1000) as u32 } else { 100 }),
                layer: u32::try_from(layer).ok().map(|n| n.min(0x000f_ffff)),
                speed,
                force_speed: bool_value(xml.attribute("overridecardspeed").unwrap_or("False"), "override card speed")?,
            })
        }
        ("Branch", "IsBattle") => Kind::BranchIsBattle,
        ("Get", "Cast") => {
            use crate::scenario_runtime::CompanionStart;
            let timing = match xml.attribute("startaction").unwrap_or("Now") {
                "Now" => CompanionStart::Now,
                "CurrentRound" => CompanionStart::CurrentRound,
                "NextRound" => CompanionStart::NextRound,
                _ => return Ok(unsupported()),
            };
            let id = number(xml.attribute("id").unwrap_or("0"), "companion cast ID")?;
            Kind::WsnJoinCast(
                u32::try_from(id).map_err(|_| "negative WSN cast ID")?,
                timing,
            )
        }
        ("Branch", "Cast") => Kind::BranchCast(number(
            xml.attribute("id").unwrap_or("0"),
            "companion cast ID",
        )?),
        ("Lose", "Cast") => Kind::ChangeCast {
            id: number(xml.attribute("id").unwrap_or("0"), "companion cast ID")?,
            join: false,
        },
        ("Branch" | "Get" | "Lose", "Info") => {
            let id = u32::try_from(number(xml.attribute("id").unwrap_or("0"), "info card ID")?)
                .map_err(|_| "negative WSN info card ID")?;
            match tag {
                "Branch" => Kind::BranchInfo(id),
                "Get" => Kind::GiveInfo(id),
                _ => Kind::RemoveInfo(id),
            }
        }
        ("Branch", "Status") => {
            let Some(status) = life_status(attr("status")) else {
                return Ok(unsupported());
            };
            let target = match attr("targetm") {
                "Selected" => event::StatusTarget::Selected,
                "Random" => event::StatusTarget::AnyPartyMember,
                "Party" => event::StatusTarget::AllPartyMembers,
                _ => return Ok(unsupported()),
            };
            Kind::BranchStatus(
                status,
                target,
                bool_value(xml.attribute("invert").unwrap_or("False"), "status invert")?,
            )
        }
        ("Lose", "Skill" | "Item" | "Beast") if attr("targets") == "SelectedCard" => {
            use crate::scenario_runtime::WsnCardKind;
            Kind::LoseWsnSelectedCard(match ty {
                "Skill" => WsnCardKind::Skill,
                "Item" => WsnCardKind::Item,
                _ => WsnCardKind::Beast,
            })
        }
        ("Lose" | "Get", "Beast") =>
        {
            Kind::BeastCard {
                operation: match tag {
                    "Get" => crate::scenario_runtime::CardOperation::Grant,
                    _ => crate::scenario_runtime::CardOperation::Remove,
                },
                id: number(attr("id"), "beast ID")?
                    .try_into()
                    .map_err(|_| "negative beast ID")?,
                quantity: number(xml.attribute("number").unwrap_or("1"), "beast quantity")?
                    .try_into()
                    .map_err(|_| "negative beast quantity")?,
                scope: match card_scope().or_else(|| if tag == "Get" { match attr("targets") { "Enemy" => Some(6), "Npc" => Some(7), "FieldCasts" => Some(8), _ => None } } else { None }) {
                    Some(scope) => scope,
                    None => return Ok(unsupported()),
                },
            }
        }
        ("Branch", "MultiRandom") => Kind::WsnMultiRandom,
        ("Branch", "Random") => Kind::BranchRandom(value("random branch")?.clamp(0, 100) as u32),
        ("Branch", "RandomSelect") => {
            let ranges = elements(child(xml, "CastRanges")).fold(0, |ranges, range| {
                ranges
                    | match range.text().unwrap_or_default() {
                        "Party" => 1,
                        "Enemy" => 2,
                        "Npc" => 4,
                        _ => 0,
                    }
            });
            let status = match attr("status") {
                "" | "None" => None,
                name => {
                    let Some(status) = life_status(name) else {
                        return Ok(unsupported());
                    };
                    Some(status)
                }
            };
            Kind::SelectRandomCast(event::ClassicRandomCast {
                ranges,
                levels: Some((
                    number(xml.attribute("minLevel").unwrap_or("0"), "minimum level")?,
                    number(xml.attribute("maxLevel").unwrap_or("0"), "maximum level")?,
                )),
                status,
                invert: bool_value(
                    xml.attribute("invert").unwrap_or("False"),
                    "selection invert",
                )?,
            })
        }
        ("Branch", "Round") => Kind::BranchRound(
            number(attr("round"), "round")?,
            match attr("comparison") {
                "=" | "" => std::cmp::Ordering::Equal,
                "<" => std::cmp::Ordering::Less,
                ">" => std::cmp::Ordering::Greater,
                _ => return Ok(unsupported()),
            },
        ),
        ("Talk", "Message") => {
            let portrait = event::talk_portraits::specs(xml)?
                .into_iter()
                .next()
                .map(|spec| spec.path)
                .unwrap_or_default();
            let text = display_text(text(xml, "Text"));
            crate::event::message_kind(text, portrait)
        }
        ("Talk", "Dialog") => {
            let speaker = match attr("targetm") {
                "Selected" => DialogueSpeaker::Selected,
                "Random" => DialogueSpeaker::Random,
                "Unselected" => DialogueSpeaker::Unselected,
                "Valued" => DialogueSpeaker::Rated {
                    initial: number(
                        xml.attribute("initialValue").unwrap_or("0"),
                        "dialogue score",
                    )?,
                    weights: elements(child(xml, "Coupons"))
                        .map(|coupon| {
                            Ok((
                                coupon.text().unwrap_or_default().to_owned(),
                                number(coupon.attribute("value").unwrap_or("0"), "coupon score")?,
                            ))
                        })
                        .collect::<Result<_, String>>()?,
                },
                _ => return Ok(unsupported()),
            };
            let lines = elements(child(xml, "Dialogs"))
                .map(|line| {
                    DialogueLine::new(
                        &display_text(text(line, "RequiredCoupons")),
                        display_text(text(line, "Text")),
                    )
                })
                .collect();
            Kind::Dialogue(speaker, lines)
        }
        ("End", "") => Kind::End {
            complete: bool_value(
                xml.attribute("complete").unwrap_or("False"),
                "completion value",
            )?,
        },
        ("End", "BadEnd") => Kind::BadEnd,
        ("Move", "BgImage") => {
            let adjustment = |mode: &str, field: &str| -> Result<Adjustment, String> {
                let value = || number(xml.attribute(field).unwrap_or("0"), field);
                Ok(match xml.attribute(mode).unwrap_or_default() {
                    "Absolute" => Adjustment::Absolute(value()?),
                    "Relative" => Adjustment::Relative(value()?),
                    "Percentage" => Adjustment::Percentage(value()?),
                    _ => Adjustment::Keep,
                })
            };
            Kind::WsnMoveBackground(BackgroundMove {
                name: attr("cellname").to_owned(),
                position: [
                    adjustment("positiontype", "x")?,
                    adjustment("positiontype", "y")?,
                ],
                size: [
                    adjustment("sizetype", "width")?,
                    adjustment("sizetype", "height")?,
                ],
                ignore_effect_booster: bool_value(
                    xml.attribute("ignoreeffectbooster").unwrap_or("False"),
                    "background effect booster setting",
                )?,
            })
        }
        ("Change" | "Lose" | "Replace", "BgImage") => {
            let name = attr("cellname");
            let cells: Vec<_> = if tag == "Change" || (tag == "Replace" && !name.is_empty()) {
                elements(child(xml, "BgImages")).collect()
            } else {
                Vec::new()
            };
            if let Some(cell) = cells.iter().find(|cell| !Background::supports(**cell)) {
                return Ok(Kind::WsnUnsupported(format!(
                    "{tag}/BgImage ({})",
                    cell.tag_name().name()
                )));
            }
            let cells = cells
                .into_iter()
                .map(Background::parse)
                .collect::<Result<_, _>>()?;
            if tag == "Change" {
                Kind::WsnBackground(cells)
            } else {
                Kind::WsnReplaceBackground {
                    name: name.to_owned(),
                    cells,
                    ignore_effect_booster: bool_value(
                        xml.attribute("ignoreeffectbooster").unwrap_or("False"),
                        "background effect booster setting",
                    )?,
                }
            }
        }
        ("Change", "Area") => Kind::ChangeArea(number(attr("id"), "area ID")?),
        ("Change", "Environment") => Kind::WsnChangeEnvironment(EnvironmentChange::read(xml)),
        ("Redisplay", "") => Kind::Redisplay,
        ("Play", "Bgm") => Kind::WsnAudio(crate::wsn_audio::Audio::read(
            xml,
            crate::wsn_audio::Kind::Bgm,
        )?),
        ("Play", "Sound") => Kind::WsnAudio(crate::wsn_audio::Audio::read(
            xml,
            crate::wsn_audio::Kind::Sound,
        )?),
        ("Effect", "") => {
            crate::scenario_runtime::read_wsn_effect(xml)?.map_or_else(unsupported, Kind::Effect)
        }
        ("Wait", "") => Kind::Wait(value("wait value")?),
        ("Elapse", "Time") => Kind::ElapseTime,
        ("Branch", "Flag") => Kind::BranchFlag(flag()),
        ("Branch", "FlagValue") => {
            Kind::WsnCompareFlags(attr("from").to_owned(), attr("to").to_owned())
        }
        ("Check", "Flag") => Kind::CheckFlag(flag()),
        ("Set", "Variant") => Kind::SetWsnVariable(crate::wsn_expression::Assignment {
            expression: text(xml, "Expression").to_owned(),
            variable: attr("variant").to_owned(),
            step: attr("step").to_owned(),
            flag: flag(),
        }),
        ("Branch", "Variant") => Kind::BranchWsnVariable(text(xml, "Expression").to_owned()),
        ("Check", "Variant") => Kind::CheckWsnVariable(text(xml, "Expression").to_owned()),
        ("Check", "Step") => Kind::CheckStep(
            attr("step").to_owned(),
            value("step value")?,
            match attr("comparison") {
                "=" => StepComparison::Equal,
                "<>" => StepComparison::NotEqual,
                "<" => StepComparison::Less,
                ">" => StepComparison::Greater,
                _ => return Ok(unsupported()),
            },
        ),
        ("Set", "Flag") => Kind::ChangeFlag(flag(), Some(bool_value(attr("value"), "flag value")?)),
        ("Reverse", "Flag") => Kind::ChangeFlag(flag(), None),
        ("Substitute", "Flag") => {
            Kind::WsnSubstituteFlag(attr("from").to_owned(), attr("to").to_owned())
        }
        ("Substitute", "Step") => {
            Kind::WsnSubstituteStep(attr("from").to_owned(), attr("to").to_owned())
        }
        ("Set", "Step") => Kind::ChangeStep(
            attr("step").to_owned(),
            StepChange::Set(value("step value")?),
        ),
        ("Set", "StepUp") => Kind::ChangeStep(attr("step").to_owned(), StepChange::Up),
        ("Set", "StepDown") => Kind::ChangeStep(attr("step").to_owned(), StepChange::Down),
        ("Branch", "MultiStep") => Kind::BranchStep(attr("step").to_owned()),
        ("Branch", "StepValue") => {
            Kind::CompareSteps(attr("from").to_owned(), attr("to").to_owned())
        }
        ("Branch", "PartyNumber") => Kind::BranchPartyNumber(value("minimum party size")?),
        ("Branch", "Level") => Kind::BranchLevel {
            minimum: value("minimum level")?,
            average: bool_value(xml.attribute("average").unwrap_or("False"), "average level")?,
        },
        ("Branch", "Ability") => {
            if bool_value(xml.attribute("invert").unwrap_or("False"), "ability invert")? {
                return Ok(unsupported());
            }
            let target = match attr("targetm") {
                "Selected" => 0,
                "Random" => 1,
                "Party" => 2,
                "SelectedSleep" => 3,
                "RandomSleep" => 4,
                "PartySleep" => 5,
                _ => return Ok(unsupported()),
            };
            let Some(physical) = ["Dex", "Agl", "Int", "Str", "Vit", "Min"]
                .iter()
                .position(|&name| name == attr("physical"))
            else {
                return Ok(unsupported());
            };
            let mental = attr("mental");
            let Some(mental) = [
                ("Aggressive", "Unaggressive"),
                ("Cheerful", "Uncheerful"),
                ("Brave", "Unbrave"),
                ("Cautious", "Uncautious"),
                ("Trickish", "Untrickish"),
            ]
            .iter()
            .enumerate()
            .find_map(|(index, &(positive, negative))| {
                let value = index as i32 + 1;
                if mental == positive {
                    Some(value)
                } else if mental == negative {
                    Some(-value)
                } else {
                    None
                }
            }) else {
                return Ok(unsupported());
            };
            Kind::BranchAbility(event::AbilityCheck::new(
                number(xml.attribute("value").unwrap_or("0"), "ability level")?,
                target,
                physical as i32,
                mental,
            ))
        }
        ("Branch", "Select") if matches!(attr("method"), "Manual" | "Random") => {
            Kind::SelectMember {
                all: bool_value(
                    xml.attribute("targetall").unwrap_or("False"),
                    "select all members",
                )?,
                random: attr("method") == "Random",
            }
        }
        ("Branch", "Select") if attr("method") == "Valued" => {
            Kind::SelectRatedMember(crate::event::RatedMemberSelection {
                all: bool_value(
                    xml.attribute("targetall").unwrap_or("True"),
                    "select all members",
                )?,
                initial: number(xml.attribute("initialValue").unwrap_or("0"), "member score")?,
                weights: elements(child(xml, "Coupons"))
                    .map(|coupon| {
                        Ok((
                            coupon.text().unwrap_or_default().to_owned(),
                            number(coupon.attribute("value").unwrap_or("0"), "coupon score")?,
                        ))
                    })
                    .collect::<Result<_, String>>()?,
            })
        }
        ("Lose", "Skill") | ("Get", "Skill")
            if tag == "Lose" || card_scope().is_some() || matches!(attr("targets"), "Enemy" | "Npc" | "FieldCasts") =>
        {
            Kind::SkillCard {
                operation: if tag == "Get" {
                    crate::scenario_runtime::CardOperation::Grant
                } else {
                    crate::scenario_runtime::CardOperation::Remove
                },
                id: number(attr("id"), "skill ID")?
                    .try_into()
                    .map_err(|_| "negative skill ID")?,
                quantity: number(xml.attribute("number").unwrap_or("1"), "skill quantity")?
                    .try_into()
                    .map_err(|_| "negative skill quantity")?,
                scope: match card_scope().or_else(|| if tag == "Get" { match attr("targets") { "Enemy" => Some(6), "Npc" => Some(7), "FieldCasts" => Some(8), _ => None } } else { None }) {
                    Some(scope) => scope,
                    None => return Ok(unsupported()),
                },
            }
        }
        ("Get", "Item") => Kind::GetItem {
            id: number(attr("id"), "item ID")?,
            quantity: number(xml.attribute("number").unwrap_or("1"), "item quantity")?,
            scope: match card_scope() {
                Some(scope) => scope,
                None => return Ok(unsupported()),
            },
        },
        ("Branch", "Item" | "Skill" | "Beast") => {
            use crate::scenario_runtime::{WsnCardBranch, WsnCardKind, WsnCardScope};
            let scope = match attr("targets") {
                "Selected" => WsnCardScope::Selected,
                "Random" => WsnCardScope::Random,
                "Party" => WsnCardScope::Party,
                "Backpack" => WsnCardScope::Backpack,
                "PartyAndBackpack" => WsnCardScope::PartyAndBackpack,
                "Field" => WsnCardScope::Field,
                "Enemy" => WsnCardScope::Enemy,
                "Npc" => WsnCardScope::Companions,
                "FieldCasts" => WsnCardScope::FieldCasts,
                _ => return Ok(unsupported()),
            };
            if bool_value(
                xml.attribute("selectcard").unwrap_or("False"),
                "select item",
            )? {
                return Ok(unsupported());
            }
            Kind::WsnCardBranch(WsnCardBranch {
                kind: match ty { "Skill" => WsnCardKind::Skill, "Beast" => WsnCardKind::Beast, _ => WsnCardKind::Item },
                id: number(xml.attribute("id").unwrap_or("0"), "item ID")? as u32,
                quantity: number(xml.attribute("number").unwrap_or("0"), "item quantity")?.max(0)
                    as u32,
                scope,
                invert: bool_value(
                    xml.attribute("invert").unwrap_or("False"),
                    "invert item branch",
                )?,
            })
        }
        ("Lose", "Item") => Kind::SearchItem {
            remove: true,
            id: number(xml.attribute("id").unwrap_or("0"), "item ID")?
                .try_into()
                .map_err(|_| "negative item ID")?,
            quantity: number(xml.attribute("number").unwrap_or("0"), "item quantity")?
                .try_into()
                .map_err(|_| "negative item quantity")?,
            scope: match card_scope() {
                Some(scope) => scope,
                None => return Ok(unsupported()),
            },
        },
        // WSN gossip uses the XML attribute default of an empty name.
        ("Branch", "CompleteStamp") => Kind::InnRecord(InnRecordCommand::Branch(
            InnRecord::CompletionStamp(attr("scenario").to_owned()),
        )),
        ("Get" | "Lose", "CompleteStamp") if !attr("scenario").is_empty() => {
            Kind::InnRecord(InnRecordCommand::Change {
                record: InnRecord::CompletionStamp(attr("scenario").to_owned()),
                add: tag == "Get",
            })
        }
        ("Get" | "Lose", "CompleteStamp") => Kind::Start,
        ("Branch", "Gossip") => Kind::InnRecord(InnRecordCommand::Branch(InnRecord::Gossip(
            attr("gossip").to_owned(),
        ))),
        ("Get" | "Lose", "Gossip") => Kind::InnRecord(InnRecordCommand::Change {
            record: InnRecord::Gossip(attr("gossip").to_owned()),
            add: tag == "Get",
        }),
        ("Branch", "Money") => Kind::BranchMoney(number(
            xml.attribute("value").unwrap_or("0"),
            "money threshold",
        )?),
        ("Get" | "Lose", "Money") => {
            let amount = i64::from(value("money value")?);
            Kind::ChangeMoney(if tag == "Get" { amount } else { -amount })
        }
        ("Branch", "Step") => {
            Kind::BranchStepThreshold(attr("step").to_owned(), value("step value")?)
        }
        ("Link", "Start") => Kind::Local {
            target: attr("link").to_owned(),
            call: false,
        },
        ("Call", "Start") => Kind::Local {
            target: attr("call").to_owned(),
            call: true,
        },
        ("Link", "Package") => Kind::Package {
            id: number(attr("link"), "package ID")?,
            call: false,
        },
        ("Call", "Package") => Kind::Package {
            id: number(attr("call"), "package ID")?,
            call: true,
        },
        ("Branch", "KeyCode") => {
            use crate::scenario_runtime::{WsnKeycodeBranch, WsnKeycodeScope};
            let scope = match xml.attribute("targetkc").unwrap_or("Selected") {
                "Selected" => WsnKeycodeScope::Selected,
                "Random" => WsnKeycodeScope::Party,
                "Backpack" => WsnKeycodeScope::Backpack,
                "PartyAndBackpack" => WsnKeycodeScope::PartyAndBackpack,
                "SelectedCard" => WsnKeycodeScope::SelectedCard,
                _ => return Ok(unsupported()),
            };
            let category = xml.attribute("effectCardType").unwrap_or("All");
            let enabled = |field, default| {
                xml.attribute(field)
                    .map_or(Ok(default), |value| bool_value(value, field))
            };
            Kind::WsnKeycodeBranch(WsnKeycodeBranch {
                scope,
                keycode: attr("keyCode").to_owned(),
                skill: enabled("skill", matches!(category, "All" | "Skill"))?,
                item: enabled("item", matches!(category, "All" | "Item"))?,
                beast: enabled("beast", matches!(category, "All" | "Beast"))?,
                hand: enabled("hand", false)?,
                select_card: enabled("selectcard", false)?,
                invert: enabled("invert", false)?,
                has_not: attr("condition") == "HasNot",
            })
        }
        ("Branch", "Coupon" | "MultiCoupon") => {
            use crate::scenario_runtime::{WsnCouponBranch, WsnCouponScope};
            let scope = match xml.attribute("targets").unwrap_or("Selected") {
                "Selected" => WsnCouponScope::Selected,
                "Random" => WsnCouponScope::Random,
                "Party" => WsnCouponScope::Party,
                "Field" | "FieldCasts" => WsnCouponScope::Field,
                "Enemy" => WsnCouponScope::Enemy,
                "Npc" => WsnCouponScope::Companions,
                _ => return Ok(unsupported()),
            };
            let names = std::iter::once(attr("coupon"))
                .chain(child(xml, "Coupons").into_iter().flat_map(|node| {
                    node.children()
                        .filter(Xml::is_element)
                        .filter_map(|node| node.text())
                }))
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect();
            Kind::WsnCouponBranch(WsnCouponBranch {
                scope,
                names,
                all: attr("matchingtype") == "And",
                invert: bool_value(xml.attribute("invert").unwrap_or("False"), "coupon invert")?,
                spchars: bool_value(
                    xml.attribute("spchars").unwrap_or("False"),
                    "coupon spchars",
                )?,
                multi: ty == "MultiCoupon",
            })
        }
        ("Get" | "Lose", "Coupon")
            if bool_value(
                xml.attribute("spchars").unwrap_or("False"),
                "coupon spchars",
            )? =>
        {
            use crate::scenario_runtime::{EffectTargetScope, WsnCouponChange};
            if attr("targets") == "Backpack" {
                return Ok(Kind::Start);
            }
            let Some(scope) = EffectTargetScope::read(attr("targets")) else {
                return Ok(unsupported());
            };
            Kind::ChangeWsnExpandedCoupon(WsnCouponChange {
                scope,
                name: attr("coupon").to_owned(),
                holding: attr("holdingcoupon").to_owned(),
                value: (tag == "Get")
                    .then(|| number(xml.attribute("value").unwrap_or("0"), "coupon value"))
                    .transpose()?,
            })
        }
        ("Get" | "Lose", "Coupon") => {
            let name = attr("coupon").to_owned();
            if name == crate::scenario_runtime::EFFECT_TARGET {
                return Ok(
                    crate::scenario_runtime::EffectTargetScope::read(attr("targets")).map_or(
                        Kind::Start,
                        |scope| Kind::ChangeEffectTargets {
                            scope,
                            holding: attr("holdingcoupon").to_owned(),
                            add: tag == "Get",
                        },
                    ),
                );
            }
            let value = (tag == "Get")
                .then(|| number(xml.attribute("value").unwrap_or("0"), "coupon value"))
                .transpose()?;
            match attr("targets") {
                "Selected" | "Random" | "Party" => Kind::ChangeCoupon {
                    name,
                    value,
                    scope: match attr("targets") {
                        "Selected" => 0,
                        "Random" => 1,
                        _ => 2,
                    },
                },
                "CouponHolder"
                    if !name.is_empty()
                        && !name.starts_with('＠')
                        && !attr("holdingcoupon").is_empty() =>
                {
                    Kind::ChangeWsnCouponHolders {
                        holding: attr("holdingcoupon").to_owned(),
                        name,
                        value,
                    }
                }
                "CouponHolder" => Kind::Start,
                _ => unsupported(),
            }
        }
        ("Hide", "Party") => Kind::PartyVisibility(false),
        ("Show", "Party") => Kind::PartyVisibility(true),
        _ => unsupported(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zip::{write::SimpleFileOptions, ZipWriter};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "cardwirth-wsn-index-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn write(&self, archive: bool, entries: &[(&str, &str)]) -> PathBuf {
            if archive {
                let path = self.0.join("fixture.wsn");
                let mut zip = ZipWriter::new(File::create(&path).unwrap());
                for (name, xml) in entries {
                    zip.start_file(format!("scenario/{name}"), SimpleFileOptions::default())
                        .unwrap();
                    zip.write_all(xml.as_bytes()).unwrap();
                }
                zip.finish().unwrap();
                path
            } else {
                for (name, xml) in entries {
                    let path = self.0.join(name);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, xml).unwrap();
                }
                self.0.join("Summary.xml")
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn indexes_each_resource_kind_once_per_source() {
        let old = "<ItemCard><Property><Id>7</Id><Name>old</Name></Property></ItemCard>";
        let new = "<ItemCard><Property><Id>7</Id><Name>new</Name></Property></ItemCard>";
        let other = "<ItemCard><Property><Id>20</Id></Property></ItemCard>";
        for archive in [false, true] {
            let fixture = Fixture::new();
            let path = fixture.write(
                archive,
                &[
                    ("Summary.xml", "<Summary/>"),
                    ("ItemCard/Z.XML", new),
                    ("ItemCard/M.xml", other),
                    ("ItemCard/A.xml", old),
                    (
                        "SkillCard/A.xml",
                        "<SkillCard><Property><Id>7</Id></Property></SkillCard>",
                    ),
                    (
                        "Battle/A.xml",
                        "<Battle><Property><Id>7</Id></Property></Battle>",
                    ),
                    ("Battle/Z.xml", "<broken"),
                ],
            );
            let files = Files::open(&path).unwrap();
            assert_eq!(files.summary().unwrap(), "<Summary/>");
            assert_eq!(files.resource_header_parses.get(), 0);
            for id in [7, 20, 99, 7] {
                let found = files.resource("ItemCard", id).unwrap();
                match id {
                    7 => assert_eq!(found.unwrap(), ("ItemCard/Z.XML".into(), new.into())),
                    20 => assert_eq!(found.unwrap().1, other),
                    _ => assert!(found.is_none()),
                }
            }
            // Four scans of three headers previously meant 12 header parses.
            assert_eq!(files.resource_header_parses.get(), 3);
            assert_eq!(
                files.resource("SkillCard", 7).unwrap().unwrap().0,
                "SkillCard/A.xml"
            );
            assert_eq!(files.resource_header_parses.get(), 4);

            // A valid match before a malformed file still fails on the first
            // lookup of that kind, even if a different ID was requested.
            for id in [7, 99] {
                let error = files.resource("Battle", id).unwrap_err();
                assert!(error.starts_with("Battle/Z.xml:"), "{error}");
            }
            assert!(!files.indexes.borrow().contains_key("Battle"));

            let next_fixture = Fixture::new();
            let next_path = next_fixture.write(
                archive,
                &[("Summary.xml", "<Summary/>"), ("ItemCard/A.xml", old)],
            );
            let next = Files::open(&next_path).unwrap();
            assert_eq!(next.resource("ItemCard", 7).unwrap().unwrap().1, old);
            assert_eq!(next.resource_header_parses.get(), 1);
        }
    }

    #[test]
    fn resource_indexes_preserve_path_and_size_checks() {
        for archive in [false, true] {
            let fixture = Fixture::new();
            let oversized = " ".repeat(MAX_XML_BYTES + 1);
            let mut entries = vec![
                ("Summary.xml", "<Summary/>"),
                ("ItemCard/A.xml", oversized.as_str()),
            ];
            if archive {
                entries.push(("SkillCard/../A.xml", "<broken"));
            }
            let path = fixture.write(archive, &entries);
            let files = Files::open(&path).unwrap();
            assert!(files.resource("SkillCard", 7).unwrap().is_none());
            assert_eq!(
                files.resource("ItemCard", 7).unwrap_err(),
                format!("WSN resource ItemCard/A.xml exceeds {MAX_XML_BYTES} bytes"),
            );
            assert_eq!(
                files.read("SkillCard/../A.xml", MAX_XML_BYTES).unwrap_err(),
                "invalid WSN resource path: SkillCard/../A.xml",
            );
        }
    }
}
