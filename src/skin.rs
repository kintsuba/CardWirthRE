//! Py skin identity and read-only definition discovery. No resource path is trusted.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const DEFAULT_TYPE: &str = "MedievalFantasy";
const MAX_XML: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub id: String,
    #[serde(rename = "type")]
    pub world: String,
}

impl Selection {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id) || self.world.trim().is_empty() || self.world.len() > 256 {
            return Err("invalid skin identity".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Definition {
    #[serde(flatten)]
    pub selection: Selection,
    pub name: String,
    pub author: String,
    pub description: String,
    pub data_version: u8,
    pub initial_cash: u32,
    pub cw120_vocation_level: bool,
    pub variables_key: String,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && id != "."
        && id != ".."
        && !id.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        && !id.ends_with(['.', ' '])
        && id.trim() == id
}

fn plain(path: &Path, dir: bool) -> Result<(), String> {
    let m = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("skin link is not supported".into());
        }
    }
    if m.file_type().is_symlink() || (dir && !m.is_dir()) || (!dir && !m.is_file()) {
        return Err("invalid skin file or directory".into());
    }
    Ok(())
}

fn root() -> Option<PathBuf> {
    std::env::var_os("CARDWIRTH_SKIN_ROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn builtin() -> Definition {
    Definition {
        selection: Selection {
            id: "Classic".into(),
            world: DEFAULT_TYPE.into(),
        },
        name: "Classic".into(),
        author: String::new(),
        description: "中世ファンタジーⅠ型".into(),
        data_version: 12,
        initial_cash: 4000,
        cw120_vocation_level: false,
        variables_key: String::new(),
    }
}

pub fn load(id: &str) -> Result<Definition, String> {
    if !valid_id(id) {
        return Err("invalid skin ID".into());
    }
    let Some(root) = root() else {
        return if id == "Classic" {
            Ok(builtin())
        } else {
            Err("skin is not installed".into())
        };
    };
    let dir = root.join(id);
    if !dir.exists() && id == "Classic" {
        return Ok(builtin());
    }
    plain(&root, true)?;
    plain(&dir, true)?;
    let path = dir.join("Skin.xml");
    plain(&path, false)?;
    let mut xml = String::new();
    fs::File::open(&path)
        .and_then(|f| f.take(MAX_XML + 1).read_to_string(&mut xml))
        .map_err(|e| format!("invalid Skin.xml: {e}"))?;
    if xml.len() as u64 > MAX_XML {
        return Err("Skin.xml exceeds limit".into());
    }
    parse(id, &xml)
}

fn parse(id: &str, xml: &str) -> Result<Definition, String> {
    let document = roxmltree::Document::parse(xml).map_err(|e| format!("invalid Skin.xml: {e}"))?;
    let skin = document.root_element();
    if !skin.has_tag_name("Skin") {
        return Err("expected Skin root".into());
    }
    let data_version = skin
        .attribute("dataVersion")
        .unwrap_or("0")
        .parse::<u8>()
        .map_err(|_| "invalid skin dataVersion")?;
    if !(10..=12).contains(&data_version) {
        return Err(format!("unsupported skin dataVersion {data_version}"));
    }
    let property = crate::wsn::child(skin, "Property").ok_or("missing skin Property")?;
    let value = |key| crate::wsn::text(property, key).to_owned();
    let selection = Selection {
        id: id.into(),
        world: value("Type"),
    };
    selection.validate()?;
    let name = value("Name");
    if name.trim().is_empty() {
        return Err("missing skin name".into());
    }
    let initial_cash = crate::wsn::child(property, "InitialCash")
        .map(|n| n.text().unwrap_or("").parse::<u32>())
        .transpose()
        .map_err(|_| "invalid InitialCash")?
        .unwrap_or(4000);
    if initial_cash > crate::event::MAX_PARTY_MONEY {
        return Err("invalid InitialCash".into());
    }
    let cw120_vocation_level = match value("CW120VocationLevel").to_ascii_lowercase().as_str() {
        "" | "false" => false,
        "true" => true,
        _ => return Err("invalid CW120VocationLevel".into()),
    };
    Ok(Definition {
        selection,
        name,
        author: value("Author"),
        description: value("Description"),
        data_version,
        initial_cash,
        cw120_vocation_level,
        variables_key: value("VariablesKey"),
    })
}

pub fn list() -> Result<Value, String> {
    let mut defs = Vec::new();
    let mut errors = Vec::new();
    if let Some(root) = root().filter(|p| p.exists()) {
        plain(&root, true)?;
        for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !entry.path().join("Skin.xml").exists() {
                continue;
            }
            match load(&id) {
                Ok(def) => defs.push(def),
                Err(error) => errors.push(json!({"id":id,"error":error})),
            }
            if defs.len() + errors.len() > 1024 {
                return Err("too many skins".into());
            }
        }
    }
    if !defs.iter().any(|d| d.selection.id == "Classic") {
        defs.push(builtin());
    }
    defs.sort_by(|a, b| a.selection.id.cmp(&b.selection.id));
    Ok(json!({"skins":defs,"errors":errors,"support_level":"definition_only"}))
}

pub fn view(selection: &Selection) -> Value {
    match load(&selection.id) {
        Ok(def) if def.selection.world == selection.world => {
            json!({"selection":selection,"definition":def,"available":true,"support_level":"definition_only"})
        }
        Ok(_) => json!({"selection":selection,"available":false,"error":"skin type changed"}),
        Err(error) => json!({"selection":selection,"available":false,"error":error}),
    }
}

pub fn validate_variables_xml(xml: &str) -> Result<(), String> {
    if xml.len() as u64 > MAX_XML {
        return Err("SkinVariables.xml exceeds limit".into());
    }
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| format!("invalid SkinVariables.xml: {e}"))?;
    if !doc.root_element().has_tag_name("SkinVariables") {
        return Err("invalid SkinVariables root".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn definition_identity_and_version() {
        let d = parse("test", r#"<Skin dataVersion="11"><Property><Name>都市</Name><Type>Modern</Type><InitialCash>0</InitialCash><VariablesKey>city</VariablesKey></Property></Skin>"#).unwrap();
        assert_eq!(d.initial_cash, 0);
        assert_eq!(d.selection.world, "Modern");
        assert_eq!(d.variables_key, "city");
        assert!(parse("../bad",r#"<Skin dataVersion="12"><Property><Name>x</Name><Type>Modern</Type></Property></Skin>"#).is_err());
        assert!(parse("future",r#"<Skin dataVersion="13"><Property><Name>x</Name><Type>Modern</Type></Property></Skin>"#).is_err());
    }
}
