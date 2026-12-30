//! Py skin identity and read-only definition discovery. No resource path is trusted.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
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
    pub registration: RegistrationRules,
    pub messages: BTreeMap<String, String>,
    pub sounds: BTreeMap<String, String>,
    pub system_coupons: Vec<SystemCoupon>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct RegistrationRules {
    pub races: Vec<Race>,
    pub sexes: Vec<Feature>,
    pub periods: Vec<Feature>,
    pub natures: Vec<Feature>,
    pub makings: Vec<Feature>,
    pub sample_types: Vec<Feature>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Feature {
    pub name: String,
    pub description: String,
    pub physical: [f64; 6],
    pub mental: [f64; 5],
    pub sub_name: String,
    pub abbr: String,
    pub attributes: BTreeMap<String, String>,
    pub coupons: Vec<(String, i32)>,
    pub base_natures: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Race {
    pub name: String,
    pub description: String,
    pub physical: [i32; 6],
    pub mental: [f64; 5],
    pub flags: u8,
    pub weaknesses: u8,
    pub enhance: [i32; 3],
    pub coupons: Vec<(String, i32)>,
    pub level_coefficient: f64,
    pub ep_coefficient: i32,
    pub coefficient_defined: bool,
    #[serde(skip)]
    pub level_coefficient_defined: bool,
    #[serde(skip)]
    pub ep_coefficient_defined: bool,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SystemCoupon {
    pub pattern: String,
    pub regex: bool,
    pub method: String,
    #[serde(skip)]
    compiled: Option<regex::Regex>,
}
/// A request to the client, not a method name to invoke in the engine. Only
/// the fixed Reboot system vocabulary can cross this boundary.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SystemCommand {
    pub command: String,
    pub arg: String,
}
impl SystemCommand {
    pub(crate) fn new(command: &str, arg: &str) -> Result<Self, String> {
        if !matches!(command, "MoveToYado" | "MoveToTitle" | "Exit" | "ShowDialog" | "MoveCard" |
            "ChangeToSpecialArea" | "LoadParty" | "InterruptAdventure" | "DissolveParty" | "Load" | "StartScenario") {
            return Err(format!("unsupported skin system command {command}"));
        }
        if arg.len() > 256 || arg.chars().any(char::is_control) { return Err("invalid skin system command argument".into()); }
        Ok(Self { command: command.to_owned(), arg: arg.to_owned() })
    }
}

const PHYSICAL: [&str; 6] = ["dex", "agl", "int", "str", "vit", "min"];
const MENTAL: [&str; 5] = ["aggressive", "cheerful", "brave", "cautious", "trickish"];

fn number<T: std::str::FromStr>(value: Option<&str>, default: T) -> Result<T, String> {
    value
        .map(|v| v.parse().map_err(|_| format!("invalid skin number: {v}")))
        .transpose()
        .map(|x| x.unwrap_or(default))
}
fn finite(value: Option<&str>, default: f64) -> Result<f64, String> {
    let n = number(value, default)?;
    if !n.is_finite() || n.abs() > 10_000.0 {
        return Err("skin numeric modifier out of range".into());
    }
    Ok(n)
}
fn boolean(value: Option<&str>) -> Result<bool, String> {
    match value.unwrap_or("False").to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("invalid skin boolean".into()),
    }
}
fn numbers<const N: usize>(
    node: Option<roxmltree::Node<'_, '_>>,
    keys: [&str; N],
    default: f64,
) -> Result<[f64; N], String> {
    let mut result = [default; N];
    for (slot, key) in result.iter_mut().zip(keys) {
        *slot = finite(node.and_then(|n| n.attribute(key)), default)?;
    }
    Ok(result)
}
fn coupons(node: roxmltree::Node<'_, '_>) -> Result<Vec<(String, i32)>, String> {
    crate::wsn::elements(crate::wsn::child(node, "Coupons"))
        .map(|n| {
            let name = n.text().unwrap_or("");
            if name.is_empty() {
                return Err("empty skin coupon".into());
            }
            Ok((name.to_owned(), number(n.attribute("value"), 0)?))
        })
        .collect()
}
fn feature(node: roxmltree::Node<'_, '_>) -> Result<Feature, String> {
    let name = crate::wsn::text(node, "Name").to_owned();
    if name.trim().is_empty() {
        return Err("empty skin feature name".into());
    }
    Ok(Feature {
        sub_name: node.attribute("subName").unwrap_or(&name).into(),
        abbr: node
            .attribute("abbr")
            .or_else(|| node.attribute("subName"))
            .unwrap_or(&name)
            .into(),
        name,
        description: crate::wsn::text(node, "Description").into(),
        physical: numbers(crate::wsn::child(node, "Physical"), PHYSICAL, 0.0)?,
        mental: numbers(crate::wsn::child(node, "Mental"), MENTAL, 0.0)?,
        attributes: node
            .attributes()
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect(),
        coupons: coupons(node)?,
        base_natures: crate::wsn::elements(crate::wsn::child(node, "BaseNatures"))
            .map(|n| n.text().unwrap_or("").to_owned())
            .collect(),
    })
}
fn race(node: roxmltree::Node<'_, '_>) -> Result<Race, String> {
    let name = crate::wsn::text(node, "Name").to_owned();
    if name.trim().is_empty() {
        return Err("empty skin race name".into());
    }
    let ability = crate::wsn::child(node, "Ability");
    let group = |name| ability.and_then(|n| crate::wsn::child(n, name));
    let physical_values = numbers(group("Physical"), PHYSICAL, 6.0)?;
    if physical_values
        .iter()
        .any(|n| n.fract() != 0.0 || !(1.0..=999.0).contains(n))
    {
        return Err("invalid race base ability".into());
    }
    let enhance = numbers(group("Enhance"), ["avoid", "resist", "defense"], 0.0)?;
    if enhance.iter().any(|n| n.fract() != 0.0) {
        return Err("invalid race enhancement".into());
    }
    let feature = crate::wsn::child(node, "Feature");
    let mut bits = 0u16;
    for (index, (key, attr)) in [
        ("NoEffect", "weapon"),
        ("NoEffect", "magic"),
        ("Type", "undead"),
        ("Type", "automaton"),
        ("Type", "unholy"),
        ("Type", "constructure"),
        ("Resist", "fire"),
        ("Resist", "ice"),
        ("Weakness", "fire"),
        ("Weakness", "ice"),
    ]
    .iter()
    .enumerate()
    {
        if boolean(
            feature
                .and_then(|f| crate::wsn::child(f, key))
                .and_then(|g| g.attribute(*attr)),
        )? {
            bits |= 1 << index;
        }
    }
    let coefficient = crate::wsn::child(node, "Coefficient");
    let level_coefficient = finite(coefficient.and_then(|n| n.attribute("level")), 1.0)?;
    if level_coefficient <= 0.0 {
        return Err("invalid level coefficient".into());
    }
    Ok(Race {
        name,
        description: crate::wsn::text(node, "Description").into(),
        physical: physical_values.map(|n| n as i32),
        mental: numbers(group("Mental"), MENTAL, 0.0)?,
        flags: bits as u8,
        weaknesses: (bits >> 8) as u8,
        enhance: enhance.map(|n| n as i32),
        coupons: coupons(node)?,
        level_coefficient,
        ep_coefficient: number(coefficient.and_then(|n| n.attribute("ep")), 10)?,
        coefficient_defined: coefficient.is_some(),
        level_coefficient_defined: coefficient.and_then(|n| n.attribute("level")).is_some(),
        ep_coefficient_defined: coefficient.and_then(|n| n.attribute("ep")).is_some(),
    })
}
fn unique<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!("duplicate skin definition: {name}"));
        }
    }
    Ok(())
}
fn rules(skin: roxmltree::Node<'_, '_>) -> Result<RegistrationRules, String> {
    let load = |tag| -> Result<Vec<Feature>, String> {
        let values = crate::wsn::elements(crate::wsn::child(skin, tag))
            .map(feature)
            .collect::<Result<Vec<_>, _>>()?;
        unique(values.iter().map(|f| f.name.as_str()))?;
        Ok(values)
    };
    let races = crate::wsn::elements(crate::wsn::child(skin, "Races"))
        .map(race)
        .collect::<Result<Vec<_>, _>>()?;
    unique(races.iter().map(|f| f.name.as_str()))?;
    Ok(RegistrationRules {
        races,
        sexes: load("Sexes")?,
        periods: load("Periods")?,
        natures: load("Natures")?,
        makings: load("Makings")?,
        sample_types: load("SampleTypes")?,
    })
}
fn keyed(skin: roxmltree::Node<'_, '_>, tag: &str) -> BTreeMap<String, String> {
    crate::wsn::elements(crate::wsn::child(skin, tag))
        .filter_map(|n| {
            Some((
                n.attribute("key")?.to_owned(),
                n.text().unwrap_or("").to_owned(),
            ))
        })
        .collect()
}
fn system_coupons(skin: roxmltree::Node<'_, '_>) -> Result<Vec<SystemCoupon>, String> {
    let entries =
        crate::wsn::elements(crate::wsn::child(skin, "SystemCoupons")).collect::<Vec<_>>();
    if entries.len() > 256 {
        return Err("too many skin system coupons".into());
    }
    entries
        .into_iter()
        .map(|n| {
            let pattern = n.text().unwrap_or("");
            let is_regex = boolean(n.attribute("regex"))?;
            let method = n.attribute("method").unwrap_or("Normal");
            if pattern.is_empty() || pattern.len() > 4096 {
                return Err("invalid skin system coupon".into());
            }
            // Py uses re.match (at the beginning of the string); Python's \Z is strict end.
            let compiled = if is_regex {
                let pattern = pattern.replace(r"\Z", r"\z");
                Some(
                    regex::RegexBuilder::new(&format!(r"\A(?:{pattern})"))
                        .size_limit(256 * 1024)
                        .dfa_size_limit(256 * 1024)
                        .build()
                        .map_err(|e| format!("unsupported skin coupon regex: {e}"))?,
                )
            } else {
                None
            };
            Ok(SystemCoupon {
                pattern: pattern.into(),
                regex: is_regex,
                method: method.into(),
                compiled,
            })
        })
        .collect()
}

impl Definition {
    // Both conditional and unconditional system names remain unavailable to a
    // user-facing coupon editor, unlike scenario checks which use the modes separately.
    pub(crate) fn protects_coupon_editor(&self, name: &str) -> bool {
        self.system_coupons.iter().any(|coupon| match &coupon.compiled {
            Some(regex) => regex.is_match(name),
            None => coupon.pattern == name,
        })
    }

    pub fn matches_system_coupon(&self, name: &str) -> bool {
        let coupons = &self.system_coupons;
        if coupons.iter().all(|c| c.pattern.starts_with('＠')) && !name.starts_with('＠') {
            return false;
        }
        coupons
            .iter()
            .filter(|c| c.method != "UnconditionalSuccess")
            .any(|c| match &c.compiled {
                Some(regex) => regex.is_match(name),
                None => c.pattern == name,
            })
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && id != "."
        && id != ".."
        && !crate::scenario_import::is_stage_name(std::ffi::OsStr::new(id))
        && !id.eq_ignore_ascii_case("SkinBase")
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

pub(crate) fn root() -> Option<PathBuf> {
    std::env::var_os("CARDWIRTH_SKIN_ROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(crate) fn material_directories(selection: &Selection) -> Result<Vec<PathBuf>,String> {
    selection.validate()?;
    let Some(root) = root() else {
        return if selection.id == "Classic" && selection.world == DEFAULT_TYPE { Ok(Vec::new()) }
            else { Err("selected skin is not installed".into()) };
    };
    let dir = root.join(&selection.id);
    if !dir.exists() {
        return if selection.id == "Classic" && selection.world == DEFAULT_TYPE {
            Ok(Vec::new())
        } else {
            Err("selected skin is not installed".into())
        };
    }
    if !dir.join("Skin.xml").exists() { return Err("selected skin is not installed".into()); }
    plain(&root,true)?;
    plain(&dir,true)?;
    plain(&dir.join("Skin.xml"),false)?;
    let canonical = dir.canonicalize().map_err(|e|e.to_string())?;
    if !canonical.starts_with(root.canonicalize().map_err(|e|e.to_string())?) {
        return Err("skin directory lies outside configured root".into());
    }
    let mut directories = vec![canonical];
    if let Some(base) = root.parent().map(|p|p.join("SkinBase")).filter(|p|p.exists()) {
        plain(&base,true)?;
        directories.push(base.canonicalize().map_err(|e|e.to_string())?);
    }
    Ok(directories)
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
        registration: RegistrationRules::default(),
        messages: BTreeMap::new(),
        sounds: BTreeMap::new(),
        system_coupons: Vec::new(),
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
    let xml = read_skin_xml(&dir.join("Skin.xml"))?;
    let mut definition = parse(id, &xml)?;
    // The Py installation layout stores SkinBase beside Skin. A standalone
    // collection may omit it; in that case the REIWA defaults remain.
    if let Some(base_dir) = root
        .parent()
        .map(|p| p.join("SkinBase"))
        .filter(|p| p.exists())
    {
        plain(&base_dir, true)?;
        let base_xml = read_skin_xml(&base_dir.join("Skin.xml"))?;
        let document =
            roxmltree::Document::parse(&base_xml).map_err(|e| format!("invalid SkinBase: {e}"))?;
        let base = document.root_element();
        if !base.has_tag_name("Skin") {
            return Err("invalid SkinBase root".into());
        }
        let mut messages = keyed(base, "Messages");
        let mut sounds = keyed(base, "Sounds");
        messages.append(&mut definition.messages);
        sounds.append(&mut definition.sounds);
        definition.messages = messages;
        definition.sounds = sounds;
    }
    Ok(definition)
}

pub(crate) fn read_skin_xml(path: &Path) -> Result<String, String> {
    plain(path, false)?;
    let mut xml = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_XML + 1).read_to_string(&mut xml))
        .map_err(|e| format!("invalid Skin.xml: {e}"))?;
    if xml.len() as u64 > MAX_XML {
        return Err("Skin.xml exceeds limit".into());
    }
    Ok(xml)
}

pub(crate) fn parse(id: &str, xml: &str) -> Result<Definition, String> {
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
        registration: rules(skin)?,
        messages: keyed(skin, "Messages"),
        sounds: keyed(skin, "Sounds"),
        system_coupons: system_coupons(skin)?,
    })
}

pub fn list() -> Result<Value, String> {
    let mut defs = Vec::new();
    let mut errors = Vec::new();
    if let Some(root) = root().filter(|p| p.exists()) {
        plain(&root, true)?;
        for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if crate::scenario_import::is_stage_name(&entry.file_name()) { continue; }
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
    Ok(json!({"skins":defs,"errors":errors,"support_level":"partial"}))
}

pub fn view(selection: &Selection) -> Value {
    match load(&selection.id) {
        Ok(def) if def.selection.world == selection.world => {
            json!({"selection":selection,"definition":def,"available":true,"support_level":"partial"})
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
