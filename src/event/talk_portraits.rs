//! Authored WSN message portraits in their original drawing order.
use crate::scenario_runtime::Selected;
use crate::wsn_art::Position;
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(crate) const MAX_LAYERS: usize = 16;
pub(crate) const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Spec {
    pub(crate) path: String,
    pub(crate) position: Position,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) enum Source {
    Static,
    Character(Selected),
    Card,
    Missing,
}

impl Spec {
    pub(crate) fn token(&self) -> &str {
        ["??Selected", "??Random", "??Unselected", "??Card"]
            .into_iter()
            .find(|token| self.path.ends_with(token))
            .unwrap_or(&self.path)
    }

    pub(crate) fn view_density(
        &self,
        source: Source,
        image: Vec<u8>,
        party: Option<u8>,
        density: u8,
    ) -> Value {
        let dynamic = matches!(source, Source::Character(_) | Source::Card);
        json!({"path": self.path, "position": self.position, "image": image,
            "pc_number": party.map(|slot| slot + 1), "density": density,
            "base_card_type": if dynamic { Some("large") } else { None }})
    }
}

pub(crate) fn specs(node: Node<'_, '_>) -> Result<Vec<Spec>, String> {
    if node
        .attribute("singleline")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return Ok(Vec::new());
    }
    let mut specs = Vec::new();
    let mut add = |path: &str, position: Option<&str>| {
        if !path.is_empty() {
            specs.push(Spec {
                path: path.replace('\\', "/"),
                position: match position {
                    Some("Center") => Position::Center,
                    Some("TopLeft") => Position::TopLeft,
                    _ => Position::Default,
                },
            });
        }
    };
    // Py considers a legacy path attribute, then the single ImagePath,
    // then ImagePaths' children, in that order.
    add(
        node.attribute("path").unwrap_or_default(),
        node.attribute("positiontype"),
    );
    for path in node
        .children()
        .filter(|child| child.has_tag_name("ImagePath"))
    {
        add(
            path.text().unwrap_or_default(),
            path.attribute("positiontype"),
        );
    }
    for group in node
        .children()
        .filter(|child| child.has_tag_name("ImagePaths"))
    {
        for path in group
            .children()
            .filter(|child| child.has_tag_name("ImagePath"))
        {
            add(
                path.text().unwrap_or_default(),
                path.attribute("positiontype"),
            );
        }
    }
    if specs.len() > MAX_LAYERS {
        return Err("WSN message portrait layer count exceeds supported limit".into());
    }
    Ok(specs)
}

pub(crate) fn needs_layers(specs: &[Spec]) -> bool {
    specs.len() > 1
        || specs
            .first()
            .is_some_and(|s| s.position != Position::Default)
}

pub(crate) fn cast_image(files: &crate::wsn::Files, id: u32) -> Result<Vec<u8>, String> {
    let Some((path, xml)) = files.resource("CastCard", id as i32)? else {
        return Ok(Vec::new());
    };
    let doc = crate::wsn::parse(&xml, &path)?;
    let property = crate::wsn::property(doc.root_element(), "CastCard")?;
    crate::wsn::image(files, &crate::wsn::image_path(property))
}

/// A resolved checkpoint stores only dynamic selections, not file paths or
/// executable content. The authored sources are read from the unchanged event.
pub(crate) fn valid_sources(specs: &[Spec], sources: &[Source], party_size: usize) -> bool {
    specs.len() == sources.len()
        && specs
            .iter()
            .zip(sources)
            .all(|(spec, source)| match (spec.token(), source) {
                ("??Card", Source::Card | Source::Missing) => true,
                (
                    "??Selected" | "??Random" | "??Unselected",
                    Source::Character(Selected::Party(slot)),
                ) => usize::from(*slot) < party_size,
                ("??Selected", Source::Character(Selected::Companion(_))) => true,
                ("??Selected" | "??Random" | "??Unselected", Source::Missing) => true,
                ("??Card" | "??Selected" | "??Random" | "??Unselected", _) => false,
                (_, Source::Static) => true,
                _ => false,
            })
}
