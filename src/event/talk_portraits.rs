//! Authored WSN message portraits in their original drawing order.
use crate::scenario_runtime::{PortraitArt, Selected};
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
        self.view_variants(source, image, party, density, Vec::new())
    }

    pub(crate) fn view_variants(
        &self, source: Source, image: Vec<u8>, party: Option<u8>, density: u8,
        variants: Vec<crate::wsn_art::Variant>,
    ) -> Value {
        let dynamic = matches!(source, Source::Character(_) | Source::Card);
        let mut view = json!({"path": self.path, "position": self.position, "image": image,
            "pc_number": party.map(|slot| slot + 1), "density": density,
            "base_card_type": if dynamic { Some("large") } else { None }});
        if !variants.is_empty() { view["variants"] = json!(variants); }
        view
    }
}

/// Reserve base portrait bytes first; only optional high-density siblings
/// may be dropped. This also bounds combined dynamic+static layers.
pub(crate) fn cap_views(views: &mut [Value]) -> Result<(), String> {
    if views.len() > MAX_LAYERS {
        return Err("WSN message portrait layer count exceeds supported limit".into());
    }
    let base: usize = views.iter().map(|v| v["image"].as_array().map_or(0, Vec::len)).sum();
    if base > MAX_BYTES {
        return Err("WSN message portrait bytes exceed supported limit".into());
    }
    let mut budget = MAX_BYTES - base;
    for view in views {
        if let Some(variants) = view.get_mut("variants").and_then(Value::as_array_mut) {
            variants.retain(|v| {
                let len = v["image"].as_array().map_or(0, Vec::len);
                if len == 0 || len > budget { return false; }
                budget -= len;
                true
            });
        }
    }
    Ok(())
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

pub(crate) fn cast_art(files: &crate::wsn::Files, id: u32) -> Result<PortraitArt, String> {
    let Some((path, xml)) = files.resource("CastCard", id as i32)? else {
        return Ok(PortraitArt::default());
    };
    let doc = crate::wsn::parse(&xml, &path)?;
    let property = crate::wsn::property(doc.root_element(), "CastCard")?;
    let image = crate::wsn::image(files, &crate::wsn::image_path(property))?;
    let layers = crate::wsn::image_layers(files, property, false,
        crate::wsn_art::scaled_enabled(doc.root_element()))?;
    Ok(PortraitArt { image: (!image.is_empty()).then_some(image), layers })
}

/// Reboot expands a pseudo-speaker into the actual selected header's ordered
/// artwork. Its own position types survive; all render on the large-card basis.
pub(crate) fn dynamic_views(spec: &Spec, source: Source, art: PortraitArt,
    party_slot: Option<u8>) -> Vec<Value> {
    if art.layers.is_empty() {
        return vec![spec.view_density(source, art.image.unwrap_or_default(), party_slot, 1)];
    }
    art.layers.into_iter().map(|layer| {
        let actual = Spec { path: spec.path.clone(), position: layer.position };
        let mut view = actual.view_variants(source, layer.image.to_vec(),
            layer.pc_number.and_then(|pc| pc.checked_sub(1)), layer.density, layer.variants);
        view["source_path"] = json!(layer.path);
        if matches!(source, Source::Character(Selected::Party(_))) {
            view["party_portrait"] = json!(true);
        }
        view
    }).collect()
}

pub(crate) fn add_dynamic_art(view: &mut Value, path: &str, source: Source, art: PortraitArt)
    -> Result<(), String> {
    if art.layers.is_empty() {
        if let Some(image) = art.image.filter(|bytes| !bytes.is_empty()) {
            view["portrait_image"] = json!(image);
        }
    } else {
        let spec = Spec { path: path.into(), position: Position::Default };
        let mut layers = dynamic_views(&spec, source, art, None);
        cap_views(&mut layers)?;
        view["portrait_layers"] = json!(layers);
    }
    Ok(())
}

pub(crate) fn party_art(party: &crate::event::Party, slot: u8) -> PortraitArt {
    let Some(member) = party.members.as_deref().and_then(|members| members.get(usize::from(slot)))
        else { return PortraitArt::default(); };
    if member.registration.as_ref().and_then(|r| r.profile.as_ref()).is_some() { return PortraitArt::default(); }
    let Some(profile) = member.source_profile.as_ref() else { return PortraitArt::default(); };
    if profile.portrait_layers.is_empty() { return PortraitArt::default(); }
    PortraitArt { image: profile.portraits.first().cloned(), layers: profile.portrait_layers.clone() }
}

/// PCNumber is valid in menu cards and EnemyCard overrides (not in native
/// CastCard/SkillCard image declarations). Expand imported character layers
/// in their own order. Native registrations remain a client portrait reference.
pub(crate) fn expand_pc_layers(layers: &[crate::wsn_art::Layer], party: &crate::event::Party)
    -> Vec<Value> {
    let mut resolved = Vec::new();
    let mut expanded = false;
    for layer in layers {
        if let Some(slot) = layer.pc_number.and_then(|pc| pc.checked_sub(1)) {
            let art = party_art(party, slot);
            if !art.layers.is_empty() {
                expanded = true;
                for actual in art.layers {
                    let mut view = json!(actual);
                    view["base_card_type"] = json!("large");
                    view["party_portrait"] = json!(true);
                    resolved.push(view);
                }
                continue;
            }
        }
        let mut view = json!(layer);
        if layer.pc_number.is_some() { view["base_card_type"] = json!("large"); }
        resolved.push(view);
    }
    if expanded && cap_views(&mut resolved).is_err() {
        // Retain a working client portrait reference rather than exploding a
        // repeated PCNumber beyond the established per-card transport budget.
        return layers.iter().map(|layer| {
            let mut view = json!(layer);
            if layer.pc_number.is_some() { view["base_card_type"] = json!("large"); }
            view
        }).collect();
    }
    resolved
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
