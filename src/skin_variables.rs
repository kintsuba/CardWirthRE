//! Py SystemData variables: persisted per inn and VariablesKey, never per scenario.
use crate::wsn::{self, child, elements, text};
use crate::wsn_expression::Value;
use crate::wsn_variables::{Local, SavedValues};
use roxmltree::Node;
use std::fmt::Write;

#[derive(Clone)]
pub(crate) struct SkinVariables {
    pub(crate) key: String,
    pub(crate) local: Local,
}

impl SkinVariables {
    pub(crate) fn load(
        selection: &crate::skin::Selection,
        saved: Option<&str>,
    ) -> Result<Option<Self>, String> {
        let directories = crate::skin::material_directories(selection)?;
        let Some(directory) = directories.first() else {
            return Ok(None);
        };
        let xml = crate::skin::read_skin_xml(&directory.join("Skin.xml"))?;
        Self::read(&xml, saved)
    }

    fn read(xml: &str, saved: Option<&str>) -> Result<Option<Self>, String> {
        let doc = wsn::parse(xml, "Skin.xml")?;
        let root = doc.root_element();
        let key = child(root, "Property")
            .map(|p| text(p, "VariablesKey"))
            .unwrap_or_default();
        // Reboot disables all system state variables without VariablesKey.
        if key.is_empty() {
            return Ok(None);
        }
        let Some(mut local) = Local::read(root)? else {
            return Ok(None);
        };
        if let Some(saved) = saved {
            crate::skin::validate_variables_xml(saved)?;
            let doc = wsn::parse(saved, "SkinVariables.xml")?;
            let mut matching = doc
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("Variables") && n.attribute("key") == Some(key));
            if let Some(block) = matching.next() {
                if matching.next().is_some() {
                    return Err("duplicate skin VariablesKey in save".into());
                }
                let mut values = SavedValues::default();
                for node in elements(child(block, "Flags")) {
                    let name = node.text().unwrap_or_default();
                    if node.has_tag_name("Flag") && local.flags.contains_key(name) {
                        values.flags.insert(
                            name.to_owned(),
                            wsn::bool_value(
                                node.attribute("value").unwrap_or("False"),
                                "saved skin flag",
                            )?,
                        );
                    }
                }
                for node in elements(child(block, "Steps")) {
                    let name = node.text().unwrap_or_default();
                    if node.has_tag_name("Step") && local.steps.contains_key(name) {
                        values.steps.insert(
                            name.to_owned(),
                            wsn::number(node.attribute("value").unwrap_or("0"), "saved skin step")?,
                        );
                    }
                }
                for node in elements(child(block, "Variants")) {
                    let name = variable_name(node);
                    if node.has_tag_name("Variant") && local.variants.contains_key(name) {
                        let value = crate::wsn_variables::variant_value(node, "type", "value", 64)
                            .ok_or_else(|| format!("unsupported saved skin variant {name}"))?;
                        values.variants.insert(name.to_owned(), value);
                    }
                }
                local.apply(&values);
            }
        }
        Ok(Some(Self {
            key: key.to_owned(),
            local,
        }))
    }

    pub(crate) fn values(&self) -> SavedValues {
        self.local.values()
    }

    // Update only the selected VariablesKey, and only variables in its current
    // definition. Keep records for other (possibly uninstalled) skins and
    // unknown data, rather than silently dropping them during a Py round trip.
    pub(crate) fn save(&self, previous: Option<&str>) -> Result<String, String> {
        let previous = previous.unwrap_or("<SkinVariables/>");
        crate::skin::validate_variables_xml(previous)?;
        let doc = wsn::parse(previous, "SkinVariables.xml")?;
        let root = doc.root_element();
        let mut matching = root.children().filter(|n| {
            n.has_tag_name("Variables") && n.attribute("key") == Some(self.key.as_str())
        });
        let old = matching.next();
        if matching.next().is_some() {
            return Err("duplicate skin VariablesKey in save".into());
        }
        let values = self.values();
        let mut result = String::new();
        write!(result, "<Variables key=\"{}\">", escape(&self.key)).unwrap();
        if let Some(block) = old {
            for node in block.children().filter(|n| {
                n.is_element() && !matches!(n.tag_name().name(), "Flags" | "Steps" | "Variants")
            }) {
                result.push_str(&previous[node.range()]);
            }
        }
        for (group, tag) in [
            ("Flags", "Flag"),
            ("Steps", "Step"),
            ("Variants", "Variant"),
        ] {
            write!(result, "<{group}>").unwrap();
            if let Some(block) = old {
                let mut groups = block.children().filter(|n| n.has_tag_name(group));
                if let Some(old_group) = groups.next() {
                    if groups.next().is_some() {
                        return Err(format!("duplicate skin variable group {group}"));
                    }
                    for node in old_group
                        .children()
                        .filter(|n| n.is_element() || n.is_comment())
                    {
                        let name = variable_name(node);
                        let replaced = node.has_tag_name(tag)
                            && match group {
                                "Flags" => values.flags.contains_key(name),
                                "Steps" => values.steps.contains_key(name),
                                _ => values.variants.contains_key(name),
                            };
                        if !replaced {
                            result.push_str(&previous[node.range()]);
                        }
                    }
                }
            }
            match group {
                "Flags" => {
                    for (name, value) in &values.flags {
                        write!(
                            result,
                            "<Flag value=\"{}\">{}</Flag>",
                            if *value { "True" } else { "False" },
                            escape(name)
                        )
                        .unwrap();
                    }
                }
                "Steps" => {
                    for (name, value) in &values.steps {
                        write!(result, "<Step value=\"{value}\">{}</Step>", escape(name)).unwrap();
                    }
                }
                _ => {
                    for (name, value) in &values.variants {
                        write_variant(&mut result, "Variant", Some(name), value, 64)?;
                    }
                }
            }
            write!(result, "</{group}>").unwrap();
        }
        result.push_str("</Variables>");
        let updated = if let Some(old) = old {
            let range = old.range();
            format!(
                "{}{}{}",
                &previous[..range.start],
                result,
                &previous[range.end..]
            )
        } else {
            let range = root.range();
            let raw = &previous[range.clone()];
            if raw.ends_with("/>") {
                format!(
                    "{}>{}</SkinVariables>{}",
                    &previous[..range.end - 2],
                    result,
                    &previous[range.end..]
                )
            } else {
                let closing = raw
                    .rfind("</SkinVariables")
                    .ok_or("invalid SkinVariables closing tag")?
                    + range.start;
                format!("{}{}{}", &previous[..closing], result, &previous[closing..])
            }
        };
        crate::skin::validate_variables_xml(&updated)?;
        Ok(updated)
    }
}

fn variable_name<'a, 'input>(node: Node<'a, 'input>) -> &'a str {
    child(node, "Name")
        .and_then(|n| n.text())
        .or_else(|| node.text())
        .unwrap_or_default()
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

fn write_variant(
    out: &mut String,
    tag: &str,
    name: Option<&str>,
    value: &Value,
    depth: u8,
) -> Result<(), String> {
    let depth = depth.checked_sub(1).ok_or("skin variable nesting limit")?;
    match value {
        Value::List(items) => {
            write!(out, "<{tag} type=\"List\">").unwrap();
            if let Some(name) = name {
                write!(out, "<Name>{}</Name>", escape(name)).unwrap();
            }
            for item in items.iter() {
                write_variant(out, "Value", None, item, depth)?;
            }
            write!(out, "</{tag}>").unwrap();
        }
        Value::CardInfo([cast, card, action]) => {
            write!(out, "<{tag} type=\"Structure\">").unwrap();
            if let Some(name) = name {
                write!(out, "<Name>{}</Name>", escape(name)).unwrap();
            }
            out.push_str("<StructureName>CARDINFO</StructureName>");
            for (key, val) in [
                ("CASTINDEX", cast),
                ("CARDINDEX", card),
                ("ACTIONCARDID", action),
            ] {
                write!(
                    out,
                    "<Member name=\"{key}\" type=\"Number\" value=\"{val}\"/>"
                )
                .unwrap();
            }
            write!(out, "</{tag}>").unwrap();
        }
        _ => {
            let (kind, value) = match value {
                Value::Number(n) => (
                    "Number",
                    serde_json::to_string(n).map_err(|e| e.to_string())?,
                ),
                Value::Boolean(b) => ("Boolean", if *b { "True" } else { "False" }.to_owned()),
                Value::Text(t) => ("String", escape(t)),
                _ => unreachable!(),
            };
            write!(
                out,
                "<{tag} type=\"{kind}\" value=\"{value}\">{}</{tag}>",
                escape(name.unwrap_or_default())
            )
            .unwrap();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const SKIN: &str = r#"<Skin><Property><VariablesKey>shared</VariablesKey></Property><Flags><Flag default="True"><Name>Flag</Name><True>Y</True><False>N</False></Flag></Flags><Steps><Step default="1"><Name>Step</Name><Value0>zero</Value0><Value1>one</Value1></Step></Steps><Variants><Variant defaulttype="String" defaultvalue="new"><Name>Text</Name></Variant><Variant defaulttype="Number" defaultvalue="0"><Name>Decimal</Name></Variant><Variant defaulttype="List"><Name>List</Name></Variant></Variants></Skin>"#;
    const SAVE: &str = r#"<?xml version="1.0"?><SkinVariables><Variables key="other"><Flags><Flag value="True">Flag</Flag></Flags></Variables><Variables key="shared"><Flags><Flag value="False">Flag</Flag><Flag value="True">unknown</Flag></Flags><Steps><Step value="0">Step</Step></Steps><Variants><Variant type="String" value="a&amp;b&#10;c">Text</Variant><Variant type="Number" value="1.00000000000000000001">Decimal</Variant><Variant type="List"><Name>List</Name><Value type="Boolean" value="True"/><Value type="String" value="x"/></Variant><Variant type="Unknown" value="opaque">FutureType</Variant></Variants></Variables></SkinVariables>"#;
    #[test]
    fn key_shared_saved_values_roundtrip_and_other_data_preserved() {
        let mut state = SkinVariables::read(SKIN, Some(SAVE)).unwrap().unwrap();
        assert_eq!(state.key, "shared");
        let before = state.values();
        assert!(!before.flags["Flag"]);
        assert_eq!(before.steps["Step"], 0);
        assert_eq!(before.variants["Text"], Value::Text("a&b\nc".into()));
        assert_eq!(
            before.variants["Decimal"],
            Value::from_default("Number", "1.00000000000000000001").unwrap()
        );
        state.local.flags.get_mut("Flag").unwrap().value = true;
        let updated = state.save(Some(SAVE)).unwrap();
        assert!(updated.contains(
            r#"<Variables key="other"><Flags><Flag value="True">Flag</Flag></Flags></Variables>"#
        ));
        assert!(updated.contains(r#"<Flag value="True">unknown</Flag>"#));
        assert!(updated.contains(r#"<Variant type="Unknown" value="opaque">FutureType</Variant>"#));
        let restored = SkinVariables::read(SKIN, Some(&updated)).unwrap().unwrap();
        assert_eq!(restored.values().variants, before.variants);
        assert!(restored.local.flags["Flag"].value);
        let different = SkinVariables::read(&SKIN.replace("shared", "third"), Some(&updated))
            .unwrap()
            .unwrap();
        assert_eq!(different.local.variants["Text"], Value::Text("new".into()));
        assert!(
            SkinVariables::read(&SKIN.replace("shared", ""), Some(&updated))
                .unwrap()
                .is_none()
        );
        let created = different.save(None).unwrap();
        assert_eq!(
            SkinVariables::read(&SKIN.replace("shared", "third"), Some(&created))
                .unwrap()
                .unwrap()
                .values()
                .variants,
            different.values().variants
        );
    }
}
