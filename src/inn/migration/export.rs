//! Write a new Py-Reboot inn from a saved, inactive adventure state.
mod binary;
mod managed_portraits;
pub(crate) mod next_transfer;
use super::*;
use crate::event::{EquippedItem, SourceProfile, WsnItem};
use crate::wsn_expression::Value as Variant;
use std::fmt::Write as _;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}
fn boolean(v: bool) -> &'static str {
    if v {
        "True"
    } else {
        "False"
    }
}

fn write_entries<'a>(xml: &mut String, tag: &str, values: impl IntoIterator<Item = &'a String>) {
    write!(xml, "<{tag}s>").unwrap();
    for value in values {
        write!(xml, "<{tag}>{}</{tag}>", esc(value)).unwrap();
    }
    write!(xml, "</{tag}s>").unwrap();
}

fn environment(s: &InnState) -> Result<String, String> {
    let name = esc(s.name.as_deref().ok_or("宿名がありません。")?);
    let active = if s.has_party() {
        "Party/P000000/Party.xml"
    } else {
        ""
    };
    // Py accepts the Classic identity regardless of whether RE selected an
    // installed skin. Preserve RE's implicit legacy mode with an optional
    // private attribute; ordinary Py Classic inns remain explicit.
    let implicit = if s.skin.is_none() { r#" reiwaImplicit="True""# } else { "" };
    let mut xml = format!(
        r#"<Environment dataVersion="1"><Property><Name>{name}</Name><Skin{implicit}>{}</Skin><Type>{}</Type><ImagePaths/><Cashbox>{}</Cashbox><NowSelectingParty autoload="True">{active}</NowSelectingParty></Property>"#,
        esc(s.skin_id()),
        esc(s.skin_type()),
        s.shared_money
    );
    write_entries(&mut xml, "CompleteStamp", &s.completion_stamps);
    write_entries(&mut xml, "Gossip", &s.gossips);
    xml.push_str("<SavedVariables>");
    for (title, authors) in &s.wsn_scenario_variables {
        for (author, v) in authors {
            write!(
                xml,
                r#"<Variables scenario="{}" author="{}"><Flags>"#,
                esc(title),
                esc(author)
            )
            .unwrap();
            for (k, b) in &v.flags {
                write!(xml, r#"<Flag name="{}" value="{}"/>"#, esc(k), boolean(*b)).unwrap();
            }
            xml.push_str("</Flags><Steps>");
            for (k, n) in &v.steps {
                write!(xml, r#"<Step name="{}" value="{n}"/>"#, esc(k)).unwrap();
            }
            xml.push_str("</Steps><Variants>");
            for (k, x) in &v.variants {
                let kind = match x {
                    Variant::Text(_) => "String",
                    Variant::Number(_) => "Number",
                    Variant::Boolean(_) => "Boolean",
                    _ => return Err("未対応の保存変数です。".into()),
                };
                write!(
                    xml,
                    r#"<Variant name="{}" type="{kind}" value="{}"/>"#,
                    esc(k),
                    esc(&x.display())
                )
                .unwrap();
            }
            xml.push_str("</Variants></Variables>");
        }
    }
    xml.push_str("</SavedVariables></Environment>");
    Ok(xml)
}

#[derive(Default)]
struct Output {
    files: Files,
    bytes: usize,
    people: usize,
    cards: usize,
    portrait_root: Option<PathBuf>,
}
impl Output {
    fn put(&mut self, key: String, data: Vec<u8>) -> Result<(), String> {
        self.bytes += data.len();
        if self.bytes > LIMIT as usize || self.files.len() >= 50000 {
            return Err("宿の出力上限を超えています。".into());
        }
        if self.files.insert(key, data).is_some() {
            return Err("出力ファイルが重複しています。".into());
        }
        Ok(())
    }
    fn image(&mut self, data: &[u8]) -> Result<String, String> {
        let ext = if data.starts_with(b"BM") {
            "bmp"
        } else if data.starts_with(b"\x89PNG") {
            "png"
        } else if data.starts_with(b"GIF8") {
            "gif"
        } else if data.starts_with(&[255, 216]) {
            "jpg"
        } else {
            return Err("未対応の画像形式です。".into());
        };
        let key = format!("Material/I{:06}.{ext}", self.files.len());
        self.put(key.clone(), data.to_vec())?;
        Ok(key)
    }
    fn profile(
        &mut self,
        name: &str,
        level: u8,
        source: Option<&SourceProfile>,
        coupons: &BTreeMap<String, i32>,
        coupon_order: Vec<&str>,
        profile: Option<&Profile>,
    ) -> Result<String, String> {
        let managed = profile
            .and_then(|p| p.portrait.as_deref())
            .map(|key| managed_portraits::read(self.portrait_root.as_deref(), key, name))
            .transpose()?;
        let mut xml = format!(
            "<Id>0</Id><Name>{}</Name><Level>{level}</Level><ImagePaths>",
            esc(name)
        );
        if let Some(image) = &managed {
            if source.is_some_and(|s| {
                !s.portraits.is_empty() && s.portraits.as_slice() != std::slice::from_ref(image)
            }) {
                return Err(format!(
                    "「{name}」の顔画像に異なる元画像が残っています。: external portrait in Py export"
                ));
            }
            write!(xml, "<ImagePath>{}</ImagePath>", self.image(image)?).unwrap();
        } else if let Some(source) = source {
            if !source.portrait_layers.is_empty() {
                for layer in &source.portrait_layers {
                    if layer.image.is_empty() { return Err(format!("Missing portrait base for {name}")); }
                    let path = self.image(&layer.image)?;
                    for variant in &layer.variants {
                        if let Some(sidecar) = crate::wsn_art::scaled_path_for(&path, variant.density) {
                            self.put(sidecar, variant.image.to_vec())?;
                        }
                    }
                    let position = match layer.position {
                        crate::wsn_art::Position::Default => "Default",
                        crate::wsn_art::Position::Center => "Center",
                        crate::wsn_art::Position::TopLeft => "TopLeft",
                    };
                    write!(xml, r#"<ImagePath positiontype="{position}">{}</ImagePath>"#, esc(&path)).unwrap();
                }
            } else {
                for image in &source.portraits {
                    write!(xml, "<ImagePath>{}</ImagePath>", self.image(image)?).unwrap();
                }
            }
        }
        write!(
            xml,
            "</ImagePaths><Description>{}</Description><Coupons>",
            esc(source.map_or("", |s| &s.description))
        )
        .unwrap();
        for k in coupon_order {
            if let Some(v) = coupons.get(k) {
                write!(xml, r#"<Coupon value="{v}">{}</Coupon>"#, esc(k)).unwrap();
            }
        }
        xml.push_str("</Coupons>");
        Ok(xml)
    }
    fn card(
        &mut self,
        data: Option<&WsnItem>,
        raw: &[u8],
        uses: Option<u32>,
        tag: &str,
        materials: Option<&crate::event::owned_materials::MaterialSet>,
    ) -> Result<String, String> {
        let Some(data) = data else {
            let xml = binary::convert(self, raw, tag, uses, materials)?;
            self.cards += 1;
            return Ok(xml);
        };
        if !data.variables.is_empty() {
            return Err("カード固有の保存変数には未対応です。".into());
        }
        let doc = crate::wsn::parse(&data.xml, "card")?;
        let root = doc.root_element();
        if !root.has_tag_name(tag) {
            return Err("カード種別が一致しません。".into());
        }
        let p = child(root, "Property").ok_or("カードの情報がありません。")?;
        let mut changes = Vec::new();
        if let Some(n) = uses {
            let node = child(p, "UseLimit")
                .and_then(|x| x.first_child())
                .filter(|x| x.is_text())
                .ok_or("使用回数を更新できません。")?;
            changes.push((node.range(), n.to_string()));
        }
        for node in root.descendants().filter(|n| n.is_element()) {
            let tag = node.tag_name().name();
            if matches!(tag, "ImagePath" | "SoundPath" | "SoundPath2" | "MusicPath") {
                if let Some(path) = node.text().filter(|s| !s.is_empty()) {
                    let replacement = self.owned_material(data, p, tag, path)?;
                    if let Some(replacement) = replacement {
                        changes.push((node.first_child().ok_or("素材参照がありません。")?.range(), esc(&replacement)));
                    }
                }
            }
            if matches!(tag, "Play" | "Talk" | "Effect") {
                if let Some(attribute) = node.attribute_node("path").filter(|a| !a.value().is_empty()) {
                    let kind = if tag == "Play" && node.attribute("type") == Some("Bgm") {
                        "MusicPath"
                    } else if tag == "Play" || tag == "Effect" { "SoundPath" } else { "ImagePath" };
                    if let Some(replacement) = self.owned_material(data, p, kind, attribute.value())? {
                        changes.push((attribute.range_value(), esc(&replacement)));
                    }
                }
            }
        }
        let mut xml = data.xml.to_string();
        changes.sort_by_key(|(r, _)| r.start);
        for (range, value) in changes.into_iter().rev() {
            xml.replace_range(range, &value);
        }
        self.cards += 1;
        Ok(xml)
    }
    fn owned_material(&mut self, data: &WsnItem, properties: Node<'_, '_>, tag: &str, path: &str) -> Result<Option<String>, String> {
        let is_image = tag == "ImagePath";
        let ext = path.rsplit_once('.').map(|(_,ext)| ext.to_ascii_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "jpy1" | "jptx" | "jpdc") {
            return Err(format!("カード内のEffectBooster素材は未対応です: {path}"));
        }
        if let Some(bytes) = data.materials.as_ref().and_then(|m| m.get(path)) {
            if is_image {
                let key = self.image(bytes)?;
                for density in crate::wsn_art::DENSITIES {
                    if let Some(high) = crate::wsn_art::scaled_path_for(path, density)
                        .and_then(|name| data.materials.as_ref()?.get(&name)) {
                        if let Some(high_key) = crate::wsn_art::scaled_path_for(&key, density) {
                            // Py looks for the sidecar beside the newly rewritten base path.
                            self.put(high_key, high.to_vec())?;
                        }
                    }
                }
                return Ok(Some(key));
            }
            if !matches!(ext.as_str(),"wav"|"wave"|"ogg"|"mp3"|"mid"|"midi"|"rmi") {
                return Err(format!("カードの音声素材形式が未対応です: {path}"));
            }
            let key = format!("Material/A{:06}.{ext}", self.files.len());
            self.put(key.clone(), bytes.to_vec())?;
            return Ok(Some(key));
        }
        if is_image && path == crate::wsn::image_path(properties) && !data.image.is_empty() {
            return self.image(&data.image).map(Some);
        }
        let kind = if is_image { crate::material::MaterialKind::Image }
            else if tag == "MusicPath" { crate::material::MaterialKind::Music }
            else { crate::material::MaterialKind::Sound };
        if crate::material::read_shared(path, kind, 8 * 1024 * 1024)?.is_some() {
            return Ok(None)
        }
        Err(format!("カードの素材を復元できません: {path}"))
    }

    fn bag(&mut self, path: &str, cards: &[BackpackCard]) -> Result<(), String> {
        for c in cards {
            let (tag, data, raw, uses, count, materials) = match c {
                BackpackCard::NextSkill(s) => {
                    ("SkillCard", s.wsn.as_ref(), s.wid.as_ref(), None, 1, s.materials.as_ref())
                }
                BackpackCard::ClassicItem(i) => (
                    "ItemCard",
                    i.wsn.as_ref(),
                    i.classic_wid.as_ref(),
                    i.remaining_uses,
                    i.quantity,
                    i.materials.as_ref(),
                ),
                BackpackCard::ClassicBeast(i) => (
                    "BeastCard",
                    i.wsn.as_ref(),
                    i.classic_wid.as_ref(),
                    i.remaining_uses,
                    i.quantity,
                    i.materials.as_ref(),
                ),
                BackpackCard::NextItem(i) => (
                    "ItemCard",
                    None,
                    i.next_wid.as_ref(),
                    i.remaining_uses,
                    i.quantity,
                    i.materials.as_ref(),
                ),
                BackpackCard::NextBeast(i) => {
                    ("BeastCard", None, i.next_wid.as_ref(), None, i.quantity, i.materials.as_ref())
                }
            };
            for _ in 0..count {
                let xml = self.card(data, raw, uses, tag, materials)?;
                self.put(
                    format!("{path}{tag}/C{:06}.xml", self.cards),
                    xml.into_bytes(),
                )?;
            }
        }
        Ok(())
    }
    fn person(&mut self, m: &Member) -> Result<String, String> {
        let p = self.profile(
            m.name.as_deref().ok_or("冒険者名がありません。")?,
            m.level,
            m.source_profile.as_deref(),
            &m.coupons,
            m.ordered_coupon_names(),
            m.registration.as_ref().and_then(|r| r.profile.as_ref()),
        )?;
        let a = m.aptitudes.as_ref().ok_or("能力値のない冒険者です。")?;
        let hp = a.max_life(m.level)?;
        let coeff = a.life.as_ref().map_or(1.0, |l| l.coefficient);
        let growth_level = a.growth.level;
        let growth_ep = a.growth.ep;
        let [dex, agl, int, str, vit, min] = a.physical;
        let [ag, ch, br, ca, tr] = a.mental;
        let f = &a.innate;
        let bit = |i: u8| boolean(f.flags & (1 << i) != 0);
        let scaled = if m.source_profile.as_ref().is_some_and(|p| p.portrait_layers.iter().any(|l| !l.variants.is_empty())) { r#" scaledimage="True""# } else { "" };
        let skill_hold = if m.auto_hold_pockets[0] { r#" hold_all="True""# } else { "" };
        let mut xml = format!(
            r#"<Adventurer{scaled}><Property>{p}<Life max="{hp}" coefficient="{coeff}">{hp}</Life>
<Feature><NoEffect weapon="{}" magic="{}"/><Type undead="{}" automaton="{}" unholy="{}" constructure="{}"/><Resist fire="{}" ice="{}"/><Weakness fire="{}" ice="{}"/></Feature>
<Ability><Physical dex="{dex}" agl="{agl}" int="{int}" str="{str}" vit="{vit}" min="{min}"/><Mental aggressive="{ag}" cheerful="{ch}" brave="{br}" cautious="{ca}" trickish="{tr}"/><Enhance avoid="{}" resist="{}" defense="{}"/></Ability>
<Status><Mentality duration="0">Normal</Mentality><Paralyze>0</Paralyze><Poison>0</Poison><Bind duration="0"/><Silence duration="0"/><FaceUp duration="0"/><AntiMagic duration="0"/></Status>
<Enhance><Action duration="0">0</Action><Avoid duration="0">0</Avoid><Resist duration="0">0</Resist><Defense duration="0">0</Defense></Enhance><Coefficient level="{growth_level}" ep="{growth_ep}"/></Property><SkillCards{skill_hold}>"#,
            bit(0),
            bit(1),
            bit(2),
            bit(3),
            bit(4),
            bit(5),
            bit(6),
            bit(7),
            boolean(f.weaknesses & 1 != 0),
            boolean(f.weaknesses & 2 != 0),
            f.avoidance,
            f.resistance,
            f.defense
        );
        for s in &m.skills {
            xml.push_str(&self.card(s.wsn.as_ref(), &s.wid, None, "SkillCard", s.materials.as_ref())?);
        }
        xml.push_str(if m.auto_hold_pockets[1] { "</SkillCards><ItemCards hold_all=\"True\">" } else { "</SkillCards><ItemCards>" });
        for item in &m.items {
            let (data, raw, uses, quantity, materials) = match item {
                EquippedItem::Classic(i) => (
                    i.wsn.as_ref(),
                    i.classic_wid.as_ref(),
                    i.remaining_uses,
                    i.quantity,
                    i.materials.as_ref(),
                ),
                EquippedItem::Next(i) => (None, i.next_wid.as_ref(), i.remaining_uses, i.quantity, i.materials.as_ref()),
            };
            if quantity != 1 {
                return Err("複数枚の所有カードには未対応です。".into());
            }
            xml.push_str(&self.card(data, raw, uses, "ItemCard", materials)?);
        }
        xml.push_str("</ItemCards><BeastCards>");
        for (index,raw) in m.classic_attachments.iter().enumerate() {
            xml.push_str(&self.card(None, raw, None, "BeastCard", m.binary_attachment_materials.classic.get(index).and_then(Option::as_ref))?);
        }
        for (index,raw) in m.next_attachments.iter().enumerate() {
            xml.push_str(&self.card(None, raw, None, "BeastCard", m.binary_attachment_materials.next.get(index).and_then(Option::as_ref))?);
        }
        for b in &m.wsn_attachments {
            xml.push_str(&self.card(b.wsn.as_ref(), &b.classic_wid, None, "BeastCard", b.materials.as_ref())?);
        }
        xml.push_str("</BeastCards></Adventurer>");
        self.people += 1;
        let id = format!("A{:06}", self.people);
        self.put(format!("Adventurer/{id}.xml"), xml.into_bytes())?;
        Ok(id)
    }
    fn build(s: &InnState, portrait_root: Option<PathBuf>) -> Result<Self, String> {
        if !s.import_archive.is_empty() {
            return Err("取り込み時に保留したデータがあります。".into());
        }
        if !s.has_party() && (s.party.money != 0 || !s.party.backpack.is_empty()) {
            return Err("パーティ未編成の所持金か荷物袋があります。".into());
        }
        let mut out = Self {
            portrait_root,
            ..Self::default()
        };
        out.put("Environment.xml".into(), environment(s)?.into_bytes())?;
        if let Some(xml) = &s.skin_variables_xml {
            out.put("SkinVariables.xml".into(), xml.as_bytes().to_vec())?;
        }
        out.bag("", &s.storage)?;
        for m in &s.adventurers {
            out.person(m)?;
        }
        for (i, a) in s.album.iter().enumerate() {
            let mut p = out.profile(
                &a.name,
                a.level,
                a.source_profile.as_deref(),
                &a.coupons,
                crate::event::ordered_coupon_names(&a.coupons,
                    a.source_profile.iter().flat_map(|source| source.original_coupons.iter().map(|(name, _)| name.as_str()))),
                a.profile.as_ref(),
            )?;
            if let Some(stats) = &a.aptitudes {
                let [dex, agl, int, str, vit, min] = stats.physical;
                let [ag, ch, br, ca, tr] = &stats.mental;
                let [avoid, resist, defense] = stats.enhance;
                write!(
                    p,
                    r#"<Ability><Physical dex="{dex}" agl="{agl}" int="{int}" str="{str}" vit="{vit}" min="{min}"/><Mental aggressive="{ag}" cheerful="{ch}" brave="{br}" cautious="{ca}" trickish="{tr}"/><Enhance avoid="{avoid}" resist="{resist}" defense="{defense}"/></Ability>"#
                )
                .unwrap();
            }
            let scaled = if a.source_profile.as_ref().is_some_and(|p| p.portrait_layers.iter().any(|l| !l.variants.is_empty())) { r#" scaledimage="True""# } else { "" };
            out.put(
                format!("Album/R{i:06}.xml"),
                format!("<Album{scaled}><Property>{p}</Property></Album>").into_bytes(),
            )?;
        }
        for (i, p) in std::iter::once(&s.party)
            .chain(&s.waiting_parties)
            .enumerate()
        {
            if i == 0 && !s.has_party() {
                continue;
            }
            let path = format!("Party/P{i:06}/");
            let mut xml=format!("<Party><Property><Name>{}</Name><Money>{}</Money><SuspendLevelUp>{}</SuspendLevelUp><Members>",esc(p.name.as_deref().unwrap_or("パーティ")),p.money,if p.levelup_suspended {"True"} else {"False"});
            for m in p.members.as_ref().ok_or("メンバーがいません。")? {
                write!(xml, "<Member>{}</Member>", out.person(m)?).unwrap();
            }
            xml.push_str("</Members></Property><Backpack/></Party>");
            out.put(format!("{path}Party.xml"), xml.into_bytes())?;
            out.bag(&path, &p.backpack)?;
        }
        Ok(out)
    }
}

pub(crate) fn handle(req: &Value) -> Result<Value, String> {
    let src = Path::new(req["inn_path"].as_str().ok_or("missing inn_path")?);
    let dst = Path::new(
        req["destination_path"]
            .as_str()
            .ok_or("missing destination_path")?,
    );
    let (inn, state) = Inn::open(src, None)?;
    let bytes = inn.original.as_ref().ok_or("宿がありません。")?;
    if req["revision"].as_str() != Some(&revision(bytes)) {
        return Err("inn was changed by another session".into());
    }
    if inn.checkpoint.is_some() {
        return Err("冒険中の宿は書き出せません。".into());
    }
    let portrait_root = match req.get("include_managed_portraits") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => std::env::var_os("CARDWIRTH_MANAGED_PORTRAITS")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                inn.path
                    .parent()
                    .and_then(Path::parent)
                    .map(|parent| parent.join("Portraits"))
            }),
        Some(_) => return Err("include_managed_portraits must be a boolean".into()),
    };
    // Preserve the selected identity even if the external skin is missing.
    let _scope = crate::material::SkinMaterialScope::enter(state.skin.as_ref()).ok();
    let out = Output::build(&state, portrait_root)?;
    let mut report = Report::default();
    let restored = py::read(&out.files, &mut report, dst)?;
    Inn::encode(&restored, None)?;
    if !report.warnings.is_empty()
        || report.cards != out.cards
        || restored.skin != state.skin
        || restored.skin_variables_xml != state.skin_variables_xml
        || restored.wsn_scenario_variables != state.wsn_scenario_variables
        || restored.gossips != state.gossips
        || restored.completion_stamps != state.completion_stamps
        || !restored
            .album
            .iter()
            .map(|a| &a.aptitudes)
            .eq(state.album.iter().map(|a| &a.aptitudes))
    {
        return Err("書き出した宿の再読み込みで差異が見つかりました。".into());
    }
    publish(dst, &out.files, "Environment.xml")?;
    Ok(
        json!({"format":"CardWirthPy","adventurers":out.people,"cards":out.cards,"files":out.files.len()}),
    )
}

fn publish(dst: &Path, files: &Files, environment: &str) -> Result<(), String> {
    fs::create_dir(dst).map_err(|e| format!("{e}: cannot create export directory"))?;
    // Publish the environment record last so incomplete output cannot be opened as an inn.
    let mut created = Vec::new();
    let mut dirs = BTreeSet::new();
    let mut save = || -> io::Result<()> {
        for key in files
            .keys()
            .filter(|k| *k != environment)
            .map(String::as_str)
            .chain([environment])
        {
            let mut dir = dst.to_owned();
            for part in key
                .rsplit_once('/')
                .into_iter()
                .flat_map(|(parent, _)| parent.split('/'))
            {
                dir.push(part);
                if !dirs.contains(&dir) {
                    fs::create_dir(&dir)?;
                    dirs.insert(dir.clone());
                }
            }
            let path = dst.join(key);
            let mut file = File::create_new(&path)?;
            created.push(path);
            file.write_all(&files[key])?;
        }
        Ok(())
    };
    if let Err(e) = save() {
        for path in created.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for dir in dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        let _ = fs::remove_dir(dst);
        return Err(at(dst, e));
    }
    Ok(())
}

#[cfg(test)]
mod auto_hold_tests {
    use super::*;

    #[test]
    fn exports_py_pocket_hold_flags() {
        let member: Member = serde_json::from_value(json!({"name":"Test","level":2,"coupons":{},
            "aptitudes":{"physical":[6,6,6,6,6,6],"mental":[0,0,0,0,0]},"auto_hold_pockets":[true,true]})).unwrap();
        let mut output = Output::default();
        let id = output.person(&member).unwrap();
        let xml = std::str::from_utf8(&output.files[&format!("Adventurer/{id}.xml")]).unwrap();
        let doc = crate::wsn::parse(xml, "exported adventurer").unwrap();
        for tag in ["SkillCards", "ItemCards"] {
            assert_eq!(crate::wsn::child(doc.root_element(), tag).unwrap().attribute("hold_all"), Some("True"));
        }
    }
}
