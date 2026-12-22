//! Py-compatible ordered ImagePaths on authored cards. Image decoding is left to the UI.
use roxmltree::Node as Xml;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

const MAX_LAYERS: usize = 16;
pub(crate) const MAX_LAYER_BYTES: usize = 2 * 1024 * 1024;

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) variants: Vec<Variant>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Variant {
    pub(crate) density: u8,
    pub(crate) image: Rc<[u8]>,
}

pub(crate) const DENSITIES: [u8; 4] = [2, 4, 8, 16];

/// Read optional sidecars in increasing order. A missing, oversized or
/// unreadable variant never invalidates an otherwise playable base raster.
pub(crate) fn variants(
    path: &str,
    budget: &mut usize,
    mut load: impl FnMut(&str, u8) -> Result<Option<Vec<u8>>, String>,
) -> Vec<Variant> {
    let mut result = Vec::new();
    for density in DENSITIES {
        if *budget == 0 {
            break;
        }
        if path.is_empty() {
            break;
        }
        if let Some(image) = load(path, density)
            .ok()
            .flatten()
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= *budget)
        {
            *budget -= image.len();
            result.push(Variant {
                density,
                image: image.into(),
            });
        }
    }
    result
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

pub(crate) fn scaled_path_for(path: &str, density: u8) -> Option<String> {
    if !DENSITIES.contains(&density) {
        return None;
    }
    let (stem, ext) = path.rsplit_once('.')?;
    if !["png", "bmp", "gif", "jpg", "jpeg", "webp"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
    {
        return None;
    }
    Some(format!("{stem}.x{density}.{ext}"))
}

#[cfg(test)]
pub(crate) fn read_layers(
    property: Xml<'_, '_>,
    allow_party: bool,
    load: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Layer>, String> {
    read_layers_scaled(property, allow_party, false, load, |_, _| Ok(None))
}

pub(crate) fn read_layers_scaled(
    property: Xml<'_, '_>,
    allow_party: bool,
    scaled: bool,
    mut load: impl FnMut(&str) -> Result<Vec<u8>, String>,
    mut variant: impl FnMut(&str, u8) -> Result<Option<Vec<u8>>, String>,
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
    // Load the authored base composite first. Optional sidecars may not
    // consume the bytes reserved for another base layer.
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
            variants: Vec::new(),
        });
    }
    if scaled {
        let mut budget = MAX_LAYER_BYTES - total;
        for layer in &mut layers {
            layer.variants = variants(&layer.path, &mut budget, &mut variant);
        }
    }
    if single_default && layers[0].variants.is_empty() {
        return Ok(Vec::new());
    }
    Ok(layers)
}

/// Rebuild legacy saved 2x-only card layers from retained original assets.
/// Old saves without retained base bytes still display their known raster;
/// no new file is read from a currently running unrelated scenario.
pub(crate) fn stored_card_layers(data: &crate::event::WsnItem) -> Vec<Layer> {
    if !data.image_layers.iter().any(|layer| layer.density > 1) {
        return data.image_layers.clone();
    }
    let Ok(doc) = crate::wsn::parse(&data.xml, "saved card art") else {
        return data.image_layers.clone();
    };
    let Some(property) = crate::wsn::child(doc.root_element(), "Property") else {
        return data.image_layers.clone();
    };
    let first = crate::wsn::image_path(property);
    let material = |path: &str| data.materials.as_ref().and_then(|set| set.get(path));
    let loaded = read_layers_scaled(
        property,
        false,
        scaled_enabled(doc.root_element()),
        |path| {
            if let Some(bytes) = material(path) {
                return Ok(bytes.to_vec());
            }
            if path == first && !data.image.is_empty() {
                return Ok(data.image.to_vec());
            }
            if let Some(layer) = data
                .image_layers
                .iter()
                .find(|l| l.path == path && l.density == 1)
            {
                return Ok(layer.image.to_vec());
            }
            Ok(Vec::new())
        },
        |path, density| {
            Ok(scaled_path_for(path, density)
                .and_then(|high| material(&high))
                .map(|b| b.to_vec())
                .or_else(|| {
                    data.image_layers
                        .iter()
                        .find(|l| l.path == path && l.density == density)
                        .map(|l| l.image.to_vec())
                }))
        },
    );
    match loaded {
        Ok(layers)
            if !layers.is_empty()
                && layers
                    .iter()
                    .all(|l| !l.image.is_empty() || l.pc_number.is_some()) =>
        {
            layers
        }
        _ => data.image_layers.clone(),
    }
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
    fn optional_density_budget_preserves_mandatory_base() {
        let doc = roxmltree::Document::parse(
            "<Property><ImagePaths><ImagePath>one.bmp</ImagePath><ImagePath>two.bmp</ImagePath></ImagePaths></Property>",
        ).unwrap();
        let layers = read_layers_scaled(
            doc.root_element(),
            false,
            true,
            |_| Ok(vec![1; 32]),
            |path, density| {
                Ok(match (path, density) {
                    ("one.bmp", 2) => Some(vec![2; 64]),
                    ("one.bmp", 4) => Some(vec![4; MAX_LAYER_BYTES]),
                    ("one.bmp", 16) => Some(vec![16; 256]),
                    ("two.bmp", 4) => Some(vec![4; 128]),
                    _ => None,
                })
            },
        )
        .unwrap();
        assert_eq!(
            layers.iter().map(|l| l.image.len()).collect::<Vec<_>>(),
            [32, 32]
        );
        assert_eq!(
            layers[0]
                .variants
                .iter()
                .map(|v| v.density)
                .collect::<Vec<_>>(),
            [2, 16]
        );
        assert_eq!(
            layers[1]
                .variants
                .iter()
                .map(|v| v.density)
                .collect::<Vec<_>>(),
            [4]
        );
        assert_eq!(
            scaled_path_for("Material/a.BMP", 16).as_deref(),
            Some("Material/a.x16.BMP")
        );
        assert_eq!(scaled_path_for("Material/a.jpy1", 2), None);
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
