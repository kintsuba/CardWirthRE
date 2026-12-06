use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node as Xml};
use zip::ZipArchive;

use crate::cards::Card;
use crate::event::{self, Conversation, Kind, Node, Scene, StepChange};
use crate::next::BackgroundCell;
use crate::scenario::{ClassicStep, Flag, Format, NextVariables, Summary, MAX_IMAGE_BYTES};

const MAX_XML_BYTES: usize = 8 * 1024 * 1024;
const MAX_EVENT_DEPTH: usize = 64;

pub(crate) fn is_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
        || path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("Summary.xml"))
}

enum Files {
    Directory {
        root: PathBuf,
        summary: String,
    },
    Archive {
        zip: ZipArchive<File>,
        prefix: String,
        summary: String,
    },
}

impl Files {
    fn open(path: &Path) -> Result<Self, String> {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wsn"))
        {
            let file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
            let zip = ZipArchive::new(file).map_err(|err| format!("{}: {err}", path.display()))?;
            let mut candidates: Vec<_> = zip
                .file_names()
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
            Ok(Self::Archive {
                zip,
                prefix,
                summary,
            })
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
            Ok(Self::Directory { root, summary })
        }
    }

    fn summary(&mut self) -> Result<String, String> {
        let name = match self {
            Self::Directory { summary, .. } | Self::Archive { summary, .. } => summary.clone(),
        };
        self.xml(&name)
    }

    fn xml(&mut self, name: &str) -> Result<String, String> {
        let bytes = self
            .read(name, MAX_XML_BYTES)?
            .ok_or_else(|| format!("missing WSN resource {name}"))?;
        String::from_utf8(bytes).map_err(|err| format!("{name}: {err}"))
    }

    fn read(&mut self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        if !safe_path(name) {
            return Err(format!("invalid WSN resource path: {name}"));
        }
        let mut reader: Box<dyn Read + '_> = match self {
            Self::Directory { root, .. } => {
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
            Self::Archive { zip, prefix, .. } => match zip.by_name(&format!("{prefix}{name}")) {
                Ok(file) if file.is_file() && !file.is_symlink() => Box::new(file),
                Ok(_) => return Err(format!("invalid WSN resource file: {name}")),
                Err(zip::result::ZipError::FileNotFound) => return Ok(None),
                Err(err) => return Err(format!("{name}: {err}")),
            },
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

    fn resources(&self, kind: &str) -> Result<Vec<String>, String> {
        let folder = format!("{kind}/");
        let mut names: Vec<_> = match self {
            Self::Directory { root, .. } => {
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
            Self::Archive { zip, prefix, .. } => zip
                .file_names()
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

    fn resource(&mut self, kind: &str, id: i32) -> Result<Option<(String, String)>, String> {
        let mut found = None;
        for file in self.resources(kind)? {
            let xml = self.xml(&file)?;
            let doc = parse(&xml, &file)?;
            let header = property(doc.root_element(), kind)?;
            if number(text(header, "Id"), "resource ID")? == id
                && found.replace((file, xml)).is_some()
            {
                return Err(format!("duplicate WSN {kind} ID {id}"));
            }
        }
        Ok(found)
    }
}

fn safe_path(name: &str) -> bool {
    !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn parse<'a>(xml: &'a str, name: &str) -> Result<Document<'a>, String> {
    Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|err| format!("{name}: {err}"))
}

fn child<'a, 'input>(node: Xml<'a, 'input>, name: &str) -> Option<Xml<'a, 'input>> {
    node.children().find(|node| node.has_tag_name(name))
}

fn text<'a>(node: Xml<'a, '_>, name: &str) -> &'a str {
    child(node, name)
        .and_then(|node| node.text())
        .unwrap_or_default()
}

fn elements<'a, 'input>(node: Option<Xml<'a, 'input>>) -> impl Iterator<Item = Xml<'a, 'input>> {
    node.into_iter()
        .flat_map(|node| node.children().filter(Xml::is_element))
}

fn property<'a, 'input>(root: Xml<'a, 'input>, expected: &str) -> Result<Xml<'a, 'input>, String> {
    if !root.has_tag_name(expected) {
        return Err(format!("expected WSN {expected} document"));
    }
    child(root, "Property").ok_or_else(|| format!("WSN {expected} has no Property"))
}

fn number(value: &str, label: &str) -> Result<i32, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid WSN {label}: {value}"))
}

fn bool_value(value: &str, label: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("invalid WSN {label}: {value}")),
    }
}

fn display_text(value: &str) -> String {
    value.replace("\\n", "\n")
}

fn image_path(property: Xml<'_, '_>) -> String {
    child(property, "ImagePaths")
        .map_or_else(
            || text(property, "ImagePath"),
            |paths| text(paths, "ImagePath"),
        )
        .replace('\\', "/")
}

fn image(files: &mut Files, path: &str) -> Result<Vec<u8>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    Ok(files.read(path, MAX_IMAGE_BYTES)?.unwrap_or_default())
}

pub(crate) fn inspect(path: &Path) -> Result<Summary, String> {
    let mut files = Files::open(path)?;
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let root = doc.root_element();
    let property = property(root, "Summary")?;
    let level_range = child(property, "Level").and_then(|level| {
        let min = level.attribute("min")?.parse().ok()?;
        let max = level.attribute("max")?.parse().ok()?;
        (max > 0 && min <= max).then_some((min, max))
    });
    Ok(Summary {
        title: text(property, "Name").to_owned(),
        description: display_text(text(property, "Description")),
        author: text(property, "Author").to_owned(),
        level_range,
        has_image: image(&mut files, &image_path(property)).is_ok_and(|image| !image.is_empty()),
        start_area: number(text(property, "StartAreaId"), "start area")?,
        format: Format::Wsn,
        next_variables: Ok(NextVariables::default()),
        flags: flags(root),
        steps: steps(root),
    })
}

pub(crate) fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let mut files = Files::open(path)?;
    let xml = files.summary()?;
    let doc = parse(&xml, "Summary.xml")?;
    let property = property(doc.root_element(), "Summary")?;
    image(&mut files, &image_path(property))
}

fn flags(root: Xml<'_, '_>) -> Result<HashMap<String, Flag>, String> {
    elements(child(root, "Flags"))
        .map(|flag| {
            let value = bool_value(flag.attribute("default").unwrap_or("False"), "flag default")?;
            Ok((
                text(flag, "Name").to_owned(),
                Flag {
                    value,
                    on: text(flag, "True").to_owned(),
                    off: text(flag, "False").to_owned(),
                },
            ))
        })
        .collect()
}

fn steps(root: Xml<'_, '_>) -> Result<HashMap<String, ClassicStep>, String> {
    elements(child(root, "Steps"))
        .map(|step| {
            let value = number(step.attribute("default").unwrap_or("0"), "step default")?;
            let mut labels: Vec<_> = step
                .children()
                .filter(|node| node.has_tag_name("Value"))
                .map(|node| node.text().unwrap_or_default().to_owned())
                .collect();
            if !(0..10).contains(&value) || labels.len() > 10 {
                return Err("WSN step exceeds the supported range 0–9".into());
            }
            while labels.len() < 10 {
                labels.push(labels.len().to_string());
            }
            Ok((text(step, "Name").to_owned(), ClassicStep { value, labels }))
        })
        .collect()
}

pub(crate) fn open_area(
    path: &Path,
    id: i32,
    scene: &mut Scene,
) -> Result<Option<crate::AreaContent>, String> {
    let mut files = Files::open(path)?;
    let Some((file, xml)) = files.resource("Area", id)? else {
        return Ok(None);
    };
    let doc = parse(&xml, &file)?;
    let root = doc.root_element();
    let entry = triggered(root)?.unwrap_or_else(|| event::conversation(Vec::new(), Vec::new()));
    let cards = elements(child(root, "MenuCards"))
        .map(|card| {
            let property = property(card, "MenuCard")?;
            let image_path = image_path(property);
            Ok(Card {
                name: text(property, "Name").to_owned(),
                description: display_text(text(property, "Description")),
                flag: text(property, "Flag").to_owned(),
                image: image(&mut files, &image_path)?,
                image_path,
                click: triggered(card)?,
            })
        })
        .collect();
    scene.area_id = id;
    scene.wsn_path = Some(path.to_owned());
    scene.backgrounds = backgrounds(root, &mut files)?;
    Ok(Some((entry, cards)))
}

fn backgrounds(
    root: Xml<'_, '_>,
    files: &mut Files,
) -> Result<Vec<std::rc::Rc<BackgroundCell>>, String> {
    elements(child(root, "BgImages"))
        .filter(|cell| cell.has_tag_name("BgImage"))
        .map(|cell| {
            let location = child(cell, "Location");
            let size = child(cell, "Size");
            let coord = |node: Option<Xml<'_, '_>>, key| {
                number(
                    node.and_then(|node| node.attribute(key)).unwrap_or("0"),
                    key,
                )
            };
            let width = u32::try_from(coord(size, "width")?)
                .map_err(|_| "negative WSN background width")?;
            let bounds = (
                coord(location, "left")?,
                coord(location, "top")?,
                width,
                coord(size, "height")?,
            );
            let path = image_path(cell);
            let data = image(files, &path)?;
            Ok(std::rc::Rc::new(BackgroundCell::wsn_image(
                text(cell, "Flag").to_owned(),
                cell.attribute("cellname").unwrap_or_default().to_owned(),
                path,
                data,
                bounds,
                bool_value(cell.attribute("mask").unwrap_or("False"), "background mask")?,
                child(cell, "Layer").is_some_and(|_| {
                    text(cell, "Layer")
                        .parse::<i32>()
                        .is_ok_and(|layer| layer > 200)
                }),
            )))
        })
        .collect()
}

pub(crate) fn read_package(path: &Path, id: i32) -> Result<Option<Conversation>, String> {
    let mut files = Files::open(path)?;
    let (file, xml) = files
        .resource("Package", id)?
        .ok_or_else(|| format!("no WSN package with ID {id}"))?;
    let doc = parse(&xml, &file)?;
    let first = elements(child(doc.root_element(), "Events")).next();
    first.map(event).transpose()
}

fn triggered(node: Xml<'_, '_>) -> Result<Option<Conversation>, String> {
    let entry = elements(child(node, "Events")).find(|event| {
        child(*event, "Ignitions").is_some_and(|ignitions| {
            display_text(text(ignitions, "Number"))
                .split_whitespace()
                .any(|token| token == "1")
        })
    });
    entry.map(event).transpose()
}

fn event(xml: Xml<'_, '_>) -> Result<Conversation, String> {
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
    nodes.push(Node {
        name: xml.attribute("name").unwrap_or_default().to_owned(),
        kind: kind(xml)?,
        children,
    });
    Ok(id)
}

fn kind(xml: Xml<'_, '_>) -> Result<Kind, String> {
    let tag = xml.tag_name().name();
    let attr = |name| xml.attribute(name).unwrap_or_default();
    let ty = attr("type");
    let flag = || attr("flag").to_owned();
    let value = |label| number(attr("value"), label);
    Ok(match (tag, ty) {
        ("Start", "") => Kind::Start,
        ("Talk", "Message") => Kind::Message(
            display_text(text(xml, "Text")),
            attr("path").replace('\\', "/"),
        ),
        ("End", "") => Kind::End {
            complete: bool_value(
                xml.attribute("complete").unwrap_or("False"),
                "completion value",
            )?,
        },
        ("End", "BadEnd") => Kind::BadEnd,
        ("Change", "Area") => Kind::ChangeArea(number(attr("id"), "area ID")?),
        ("Play", "Bgm") => Kind::Music(attr("path").replace('\\', "/")),
        ("Play", "Sound") => Kind::Sound(attr("path").replace('\\', "/")),
        ("Wait", "") => Kind::Wait(value("wait value")?),
        ("Branch", "Flag") => Kind::BranchFlag(flag()),
        ("Check", "Flag") => Kind::CheckFlag(flag()),
        ("Set", "Flag") => Kind::ChangeFlag(flag(), Some(bool_value(attr("value"), "flag value")?)),
        ("Reverse", "Flag") => Kind::ChangeFlag(flag(), None),
        ("Set", "Step") => Kind::ChangeStep(
            attr("step").to_owned(),
            StepChange::Set(value("step value")?),
        ),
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
        ("Branch", "Coupon")
            if matches!(attr("targets"), "Random" | "Party")
                && child(xml, "Coupons").is_none()
                && !bool_value(xml.attribute("invert").unwrap_or("False"), "coupon invert")?
                && !bool_value(
                    xml.attribute("spchars").unwrap_or("False"),
                    "coupon spchars",
                )? =>
        {
            Kind::BranchCoupon {
                name: attr("coupon").to_owned(),
                scope: if attr("targets") == "Party" { 2 } else { 1 },
            }
        }
        ("Hide", "Party") => Kind::PartyVisibility(false),
        ("Show", "Party") => Kind::PartyVisibility(true),
        _ => Kind::WsnUnsupported(if ty.is_empty() {
            tag.to_owned()
        } else {
            format!("{tag}/{ty}")
        }),
    })
}
