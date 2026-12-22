//! Py-compatible ordered ImagePaths on authored cards. Image decoding is left to the UI.
use roxmltree::Node as Xml;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

const MAX_LAYERS: usize = 16;
const MAX_LAYER_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Position {
    #[default]
    Default,
    TopLeft,
    Center,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Layer {
    #[serde(default)]
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) pc_number: Option<u8>,
    #[serde(default)]
    pub(crate) position: Position,
    pub(crate) image: Rc<[u8]>,
    // The chosen source's logical pixels per physical pixel. Old saves without the
    // field are 1x; authored .x2 resources do not need a different position.
    #[serde(default = "unit_density")]
    pub(crate) density: u8,
}

fn unit_density() -> u8 {
    1
}

enum Source {
    File(String),
    Party(u8),
}

fn position(node: Xml<'_, '_>) -> Position {
    match node.attribute("positiontype") {
        Some("TopLeft") => Position::TopLeft,
        Some("Center") => Position::Center,
        _ => Position::Default,
    }
}

fn members<'a, 'input>(property: Xml<'a, 'input>) -> Vec<Xml<'a, 'input>> {
    let mut result = Vec::new();
    // Reboot reads the legacy ImagePath first and then ImagePaths in document order.
    // Imported/converted XML may contain both forms; do not ignore either.
    for node in property.children().filter(|n| n.is_element()) {
        if matches!(node.tag_name().name(), "ImagePath" | "PCNumber") {
            result.push(node);
        }
    }
    for paths in property.children().filter(|n| n.has_tag_name("ImagePaths")) {
        result.extend(paths.children().filter(|n| n.is_element()));
    }
    result
}

pub(crate) fn scaled_enabled(node: Xml<'_, '_>) -> bool {
    node.attribute("scaledimage")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

pub(crate) fn scaled_path(path: &str) -> Option<String> {
    let (stem, ext) = path.rsplit_once('.')?;
    if !["png", "bmp", "gif", "jpg", "jpeg", "webp"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
    {
        return None;
    }
    Some(format!("{stem}.x2.{ext}"))
}

#[cfg(test)]
pub(crate) fn read_layers(
    property: Xml<'_, '_>,
    allow_party: bool,
    load: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Layer>, String> {
    read_layers_scaled(property, allow_party, false, load, |_| Ok(None))
}

pub(crate) fn read_layers_scaled(
    property: Xml<'_, '_>,
    allow_party: bool,
    scaled: bool,
    mut load: impl FnMut(&str) -> Result<Vec<u8>, String>,
    mut variant: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
) -> Result<Vec<Layer>, String> {
    let definitions: Vec<_> = members(property)
        .into_iter()
        .filter_map(|n| {
            let value = n.text().unwrap_or_default();
            let source = match n.tag_name().name() {
                "ImagePath" if !value.is_empty() => Source::File(value.replace('\\', "/")),
                "PCNumber" if allow_party => {
                    Source::Party(value.parse::<u8>().ok().filter(|v| (1..=6).contains(v))?)
                }
                _ => return None,
            };
            Some((source, position(n)))
        })
        .collect();
    if definitions.is_empty() {
        return Ok(Vec::new());
    }
    let single_default = matches!(
        definitions.as_slice(),
        [(Source::File(_), Position::Default)]
    );
    if single_default && !scaled {
        return Ok(Vec::new());
    }
    if definitions.len() > MAX_LAYERS {
        return Err("WSN image layer count exceeds supported limit".into());
    }
    // Keep the original single-image API when no eligible sidecar exists.
    if single_default {
        let [(Source::File(path), position)] = definitions.as_slice() else {
            unreachable!()
        };
        let Some(high) = scaled_path(path)
            .and_then(|name| variant(&name).ok().flatten())
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= MAX_LAYER_BYTES)
        else {
            return Ok(Vec::new());
        };
        return Ok(vec![Layer {
            path: path.clone(),
            pc_number: None,
            position: *position,
            image: high.into(),
            density: 2,
        }]);
    }
    // Load the normal composite first. A high-density substitute must not
    // make a previously valid scene exceed the aggregate image transport cap.
    let mut total = 0usize;
    let mut layers = Vec::with_capacity(definitions.len());
    for (source, position) in definitions {
        let (path, pc_number, image) = match source {
            Source::File(path) => {
                let image = load(&path)?;
                (path, None, image)
            }
            Source::Party(slot) => (String::new(), Some(slot), Vec::new()),
        };
        total = total
            .checked_add(image.len())
            .ok_or("WSN image layer bytes exceed limit")?;
        if total > MAX_LAYER_BYTES {
            return Err("WSN image layer bytes exceed supported limit".into());
        }
        layers.push(Layer {
            path,
            pc_number,
            position,
            image: image.into(),
            density: 1,
        });
    }
    if scaled {
        for layer in &mut layers {
            let Some(high) = scaled_path(&layer.path)
                .and_then(|name| variant(&name).ok().flatten())
                .filter(|bytes| {
                    !bytes.is_empty()
                        && bytes.len() <= MAX_LAYER_BYTES.saturating_sub(total - layer.image.len())
                })
            else {
                continue;
            };
            total = total - layer.image.len() + high.len();
            layer.image = high.into();
            layer.density = 2;
        }
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_legacy_first_and_authored_positions() {
        let doc = roxmltree::Document::parse(r#"<Property><ImagePath>one.bmp</ImagePath><ImagePaths><ImagePath positiontype="Center">two\x.png</ImagePath><PCNumber>3</PCNumber><ImagePath positiontype="TopLeft">three.png</ImagePath></ImagePaths></Property>"#).unwrap();
        let layers = read_layers(doc.root_element(), true, |path| {
            Ok(path.as_bytes().to_vec())
        })
        .unwrap();
        assert_eq!(
            layers.iter().map(|l| l.position).collect::<Vec<_>>(),
            [
                Position::Default,
                Position::Center,
                Position::Default,
                Position::TopLeft
            ]
        );
        assert_eq!(layers[1].image.as_ref(), b"two/x.png");
        assert_eq!(layers[2].pc_number, Some(3));
        assert_eq!(layers[3].path, "three.png");
        let without_party = read_layers(doc.root_element(), false, |_| Ok(vec![])).unwrap();
        assert_eq!(without_party.len(), 3);
        assert_eq!(
            serde_json::from_value::<Vec<Layer>>(serde_json::to_value(&layers).unwrap()).unwrap(),
            layers
        );
    }
    #[test]
    fn single_ordinary_image_uses_existing_renderer() {
        let doc = roxmltree::Document::parse(
            "<Property><ImagePaths><ImagePath>one.bmp</ImagePath></ImagePaths></Property>",
        )
        .unwrap();
        assert!(read_layers(doc.root_element(), false, |_| panic!())
            .unwrap()
            .is_empty());
        let doc = roxmltree::Document::parse(
            "<Property><ImagePath positiontype='Center'>one.bmp</ImagePath></Property>",
        )
        .unwrap();
        assert_eq!(
            read_layers(doc.root_element(), false, |_| Ok(vec![1])).unwrap()[0].position,
            Position::Center
        );
    }
    #[test]
    fn missing_layers_and_limits() {
        let doc = roxmltree::Document::parse("<Property><ImagePaths><ImagePath>missing.png</ImagePath><ImagePath>found.png</ImagePath></ImagePaths></Property>").unwrap();
        let layers = read_layers(doc.root_element(), false, |p| {
            Ok(if p == "found.png" { vec![1] } else { vec![] })
        })
        .unwrap();
        assert!(layers[0].image.is_empty());
        assert_eq!(layers[1].image.as_ref(), &[1]);
        assert!(read_layers(doc.root_element(), false, |_| Ok(vec![0; MAX_LAYER_BYTES])).is_err());
        let text = format!(
            "<Property>{}</Property>",
            "<ImagePath>a.bmp</ImagePath>".repeat(MAX_LAYERS + 1)
        );
        let doc = roxmltree::Document::parse(&text).unwrap();
        assert!(read_layers(doc.root_element(), false, |_| panic!()).is_err());
    }
}
