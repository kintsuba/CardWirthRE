use super::*;
use crate::event::{EquippedItem, InnateTraits, MemberAptitudes, SourceProfile, WsnItem};
use crate::wsn;
use std::sync::Arc;

type Xml<'a> = Node<'a, 'a>;

fn required<'a>(node: Xml<'a>, tag: &str) -> Result<Xml<'a>, String> {
    child(node, tag).ok_or_else(|| format!("{tag} がありません。"))
}
fn name(node: Xml<'_>) -> Result<String, String> {
    let value = text(node, "Name");
    if value.trim().is_empty() {
        return Err("名前が空です。".into());
    }
    Ok(value.into())
}
fn number<T: std::str::FromStr>(s: &str, field: &str) -> Result<T, String> {
    s.trim()
        .parse()
        .map_err(|_| format!("{field} の値が不正です。"))
}
fn flag(s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(format!("真偽値が不正です。{s}")),
    }
}
fn xml<'a>(files: &'a Files, key: &str) -> Result<roxmltree::Document<'a>, String> {
    let data = files
        .get(key)
        .ok_or_else(|| format!("{key} がありません。"))?;
    wsn::parse(
        std::str::from_utf8(data).map_err(|_| format!("{key} はUTF-8ではありません。"))?,
        key,
    )
}
fn raw<'a>(node: Xml<'a>) -> &'a str {
    &node.document().input_text()[node.range()]
}

fn album_aptitudes(p: Xml<'_>) -> Result<Option<AlbumAptitudes>, String> {
    let Some(ability) = child(p, "Ability") else {
        // Historical RE exports and third-party albums can omit the group.
        return Ok(None);
    };
    fn group<const N: usize>(
        ability: Xml<'_>,
        tag: &str,
        keys: [&str; N],
    ) -> Result<[i32; N], String> {
        let element = required(ability, tag)?;
        let mut values = [0; N];
        for (v, key) in values.iter_mut().zip(keys) {
            *v = number(
                element
                    .attribute(key)
                    .ok_or_else(|| format!("{tag}/{key} がありません。"))?,
                key,
            )?;
        }
        Ok(values)
    }
    Ok(Some(AlbumAptitudes {
        physical: group(
            ability,
            "Physical",
            ["dex", "agl", "int", "str", "vit", "min"],
        )?,
        mental: {
            let element = required(ability, "Mental")?;
            let mut values = std::array::from_fn(|_| serde_json::Number::from(0));
            for (v, key) in
                values
                    .iter_mut()
                    .zip(["aggressive", "cheerful", "brave", "cautious", "trickish"])
            {
                let raw = element
                    .attribute(key)
                    .ok_or_else(|| format!("Mental/{key} がありません。"))?
                    .trim();
                if let Ok(n) = raw.parse::<i32>() {
                    *v = n.into();
                    continue;
                }
                let number = raw
                    .parse::<serde_json::Number>()
                    .ok()
                    .filter(|n| n.as_f64().is_some_and(f64::is_finite))
                    .ok_or_else(|| format!("Mental/{key} の数値が不正です。"))?;
                *v = exact_album_integer(&number).map_or(number, Into::into);
            }
            values
        },
        enhance: group(ability, "Enhance", ["avoid", "resist", "defense"])?,
    }))
}

fn abilities(p: Xml<'_>, level: u8) -> Result<MemberAptitudes, String> {
    let a = required(p, "Ability")?;
    let stat = |group: &str, key: &str, default: &str| {
        number(
            child(a, group)
                .and_then(|n| n.attribute(key))
                .unwrap_or(default),
            key,
        )
    };
    let mut physical = [0; 6];
    let mut mental = [0; 5];
    for (slot, key) in physical
        .iter_mut()
        .zip(["dex", "agl", "int", "str", "vit", "min"])
    {
        *slot = number(
            required(a, "Physical")?
                .attribute(key)
                .ok_or("身体能力値がありません。")?,
            key,
        )?;
    }
    for (slot, key) in
        mental
            .iter_mut()
            .zip(["aggressive", "cheerful", "brave", "cautious", "trickish"])
    {
        *slot = stat("Mental", key, "0")?;
    }
    let mut bits = 0u16;
    for (i, (group, key)) in [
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
        if let Some(v) = child(p, "Feature")
            .and_then(|f| child(f, group))
            .and_then(|g| g.attribute(*key))
        {
            if flag(v)? {
                bits |= 1 << i;
            }
        }
    }
    let mut stats = MemberAptitudes {
        growth: Default::default(),
        physical,
        mental,
        life: None,
        innate: InnateTraits {
            flags: bits as u8,
            weaknesses: (bits >> 8) as u8,
            avoidance: stat("Enhance", "avoid", "0")?,
            resistance: stat("Enhance", "resist", "0")?,
            defense: stat("Enhance", "defense", "0")?,
        },
    };
    if let Some(life) = child(p, "Life") {
        let max = number::<u32>(
            life.attribute("max").ok_or("最大生命力がありません。")?,
            "Life",
        )?;
        if max == 0 {
            return Err("最大生命力が0です。".into());
        }
        stats.import_life(
            level,
            max,
            life.attribute("coefficient")
                .map(|v| number(v, "coefficient"))
                .transpose()?,
        );
    }
    if let Some(c) = child(p, "Coefficient") {
        stats.growth = crate::event::GrowthCoefficients {
            level: number(c.attribute("level").unwrap_or("1"), "growth level coefficient")?,
            ep: number(c.attribute("ep").unwrap_or("10"), "growth EP coefficient")?,
        };
        stats.growth.validate()?;
    }
    Ok(stats)
}

fn image<'a>(files: &'a Files, path: &str) -> Result<&'a [u8], String> {
    let key = path.replace('\\', "/");
    if key.is_empty() {
        return Ok(&[]);
    }
    files
        .get(&key)
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= crate::scenario::MAX_IMAGE_BYTES)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("画像が見つからないか、サイズ上限を超えています。{key}"))
}

fn profile(
    p: Xml<'_>,
    files: &Files,
    report: &mut Report,
    key: &str,
) -> Result<Arc<SourceProfile>, String> {
    let mut portraits = Vec::new();
    for n in child(p, "ImagePath").into_iter().chain(elements(child(p, "ImagePaths"))) {
        match image(files, n.text().unwrap_or_default()) {
            Ok(bytes) if !bytes.is_empty() => portraits.push(bytes.to_owned()),
            Ok(_) => (),
            Err(e) => report.warn(key, &e, raw(p)),
        }
    }
    let scaled = p.parent_element().is_some_and(crate::wsn_art::scaled_enabled);
    let portrait_layers = match crate::wsn_art::read_layers_scaled(p, false, scaled,
        |path| Ok(image(files, path).unwrap_or_default().to_vec()),
        |path, density| Ok(crate::wsn_art::scaled_path_for(path, density)
            .and_then(|name| files.get(&name).cloned()))) {
        Ok(layers) => layers,
        Err(error) => { report.warn(key, &error, raw(p)); Vec::new() }
    };
    let mut original_coupons = Vec::new();
    for c in elements(child(p, "Coupons")) {
        if let Some(t) = c.text().filter(|s| !s.is_empty()) {
            original_coupons.push((
                t.to_owned(),
                number(c.attribute("value").unwrap_or("0"), "称号点数")?,
            ));
        }
    }
    Ok(Arc::new(SourceProfile {
        portraits,
        portrait_layers,
        description: text(p, "Description").into(),
        original_coupons,
    }))
}

fn card(n: Xml<'_>, files: &Files, origin: &Path) -> Result<BackpackCard, String> {
    let p = required(n, "Property")?;
    let id: i32 = number(text(p, "Id"), "カードID")?;
    let name = name(p)?;
    if n.descendants()
        .any(|node| node.has_tag_name("LinkId") && !matches!(node.text(), None | Some("0")))
    {
        return Err("リンク先のカードを復元できません。".into());
    }
    let materials = crate::event::owned_materials::capture_xml_assets(raw(n), |path, limit| {
        let Some(bytes) = files.get(path) else { return Ok(None) };
        if bytes.len() > limit { return Err("card material exceeds retention limit".into()) }
        Ok(Some(bytes.clone()))
    })?;
    let data = WsnItem {
        xml: Arc::from(raw(n)),
        materials: Some(materials),
        image_layers: crate::wsn_art::read_layers_scaled(p, false, crate::wsn_art::scaled_enabled(n),
            |path| image(files, path).map(|b| b.to_vec()),
            |path, density| Ok(crate::wsn_art::scaled_path_for(path, density).and_then(|high| files.get(&high).cloned())))?,
        image: Arc::from(image(files, &wsn::image_path(p))?),
        scenario: Some([text(p, "Scenario").into(), text(p, "Author").into()]),
        variables: Default::default(),
    };
    let origin = origin.to_owned();
    let card = match n.tag_name().name() {
        "SkillCard" => BackpackCard::NextSkill(BackpackSkill {
            materials: None,
            id: u32::try_from(id).map_err(|_| "技能IDが不正です。")?,
            name,
            origin,
            wid: Default::default(),
            wsn: Some(data),
            learned: false,
            remaining_uses: None,
            return_uses: None,
        }),
        "ItemCard" | "BeastCard" => {
            let item = BackpackItem {
                materials: None,
                id,
                name,
                quantity: 1,
                origin,
                classic_wid: Default::default(),
                wsn: Some(data),
                remaining_uses: None,
            };
            if n.has_tag_name("ItemCard") {
                crate::scenario_runtime::validate_import_item(&item)?;
                BackpackCard::ClassicItem(item)
            } else {
                BackpackCard::ClassicBeast(item)
            }
        }
        _ => return Err("未対応のカード種別です。".into()),
    };
    validate_inventory(std::slice::from_ref(&card))?;
    Ok(card)
}

fn import_card(
    n: Xml<'_>,
    files: &Files,
    origin: &Path,
    report: &mut Report,
    key: &str,
) -> Option<BackpackCard> {
    match card(n, files, origin) {
        Ok(c) => {
            report.cards += 1;
            Some(c)
        }
        Err(e) => {
            let label = child(n, "Property").map(|p| text(p, "Name")).unwrap_or("");
            report.skipped += 1;
            report.warn(
                &format!("{key} {label}"),
                &format!("カードを除外します。{e}"),
                raw(n),
            );
            None
        }
    }
}

fn person(
    n: Xml<'_>,
    key: &str,
    files: &Files,
    origin: &Path,
    report: &mut Report,
    id: u64,
) -> Result<Member, String> {
    let p = required(n, "Property")?;
    let level = number(text(p, "Level"), "Level")?;
    if level == 0 {
        return Err("レベルが0です。".into());
    }
    let source = profile(p, files, report, key)?;
    let coupons = source
        .original_coupons
        .iter()
        .filter(|(name, _)| {
            !name.starts_with(['：', '；'])
                && !matches!(
                    name.as_str(),
                    "＠効果対象"
                        | "イベント対象"
                        | "使用者"
                        | "＿１"
                        | "＿２"
                        | "＿３"
                        | "＿４"
                        | "＿５"
                        | "＿６"
                )
        })
        .cloned()
        .collect();
    let mut m = Member {
        name: Some(name(p)?),
        level,
        coupons,
        registration: Some(Registration { id, profile: None }),
        source_profile: Some(source),
        aptitudes: Some(abilities(p, level)?),
        coupon_order: Vec::new(),
        classic_slot_coupons: Default::default(),
        auto_hold_pockets: ["SkillCards", "ItemCards"].map(|group| child(n, group)
            .and_then(|pocket| pocket.attribute("hold_all")).is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "true" | "1"))),
        first_slot_coupon: None,
        binary_attachment_materials: Default::default(),
        classic_attachments: vec![],
        next_attachments: vec![],
        wsn_attachments: vec![],
        items: vec![],
        skills: vec![],
    };
    for group in ["SkillCards", "ItemCards", "BeastCards"] {
        for (i, c) in elements(child(n, group)).enumerate() {
            if c.tag_name().name() != group.trim_end_matches('s') {
                return Err(format!("{key} のカード種別が不正です。"));
            }
            let target = format!("{key} {group}[{}]", i + 1);
            if let Some(card) = import_card(c, files, origin, report, &target) {
                match card {
                    BackpackCard::NextSkill(s) => m.skills.push(s),
                    BackpackCard::ClassicItem(item) => m.items.push(EquippedItem::Classic(item)),
                    BackpackCard::ClassicBeast(b) => m.wsn_attachments.push(b),
                    _ => unreachable!(),
                }
            }
        }
    }
    Ok(m)
}

fn variables(n: Xml<'_>) -> Result<crate::wsn_variables::SavedValues, String> {
    let mut values = crate::wsn_variables::SavedValues::default();
    for group in elements(Some(n)) {
        for v in elements(Some(group)) {
            let key = v
                .attribute("name")
                .ok_or("変数名がありません。")?
                .to_owned();
            let val = v.attribute("value").unwrap_or_default();
            match group.tag_name().name() {
                "Flags" => {
                    values.flags.insert(key, flag(val)?);
                }
                "Steps" => {
                    values.steps.insert(key, number(val, "ステップ")?);
                }
                "Variants" => {
                    let value = crate::wsn_expression::Value::from_default(
                        v.attribute("type").unwrap_or(""),
                        val,
                    )
                    .ok_or("未対応の変数型です。")?;
                    values.variants.insert(key, value);
                }
                _ => return Err("未対応の保存変数です。".into()),
            }
        }
    }
    Ok(values)
}

pub(super) fn read(files: &Files, report: &mut Report, root: &Path) -> Result<InnState, String> {
    let env = xml(files, "Environment.xml")?;
    let n = env.root_element();
    if !n.has_tag_name("Environment") || n.attribute("dataVersion") != Some("1") {
        return Err("未対応の宿データ形式です。".into());
    }
    let props = required(n, "Property")?;
    let mut state = InnState::new(0);
    state.name = Some(name(props)?);
    let id = text(props, "Skin");
    let world = text(props, "Type");
    let implicit_reiwa = child(props, "Skin")
        .and_then(|node| node.attribute("reiwaImplicit")) == Some("True")
        && id == "Classic"
        && world == crate::skin::DEFAULT_TYPE;
    if (!id.is_empty() || !world.is_empty()) && !implicit_reiwa {
        let skin = crate::skin::Selection {
            id: if id.is_empty() {
                "Classic".into()
            } else {
                id.into()
            },
            world: if world.is_empty() {
                crate::skin::DEFAULT_TYPE.into()
            } else {
                world.into()
            },
        };
        skin.validate()?;
        state.skin = Some(skin);
    }
    if let Some(bytes) = files.get("SkinVariables.xml") {
        let xml = std::str::from_utf8(bytes).map_err(|_| "invalid SkinVariables.xml encoding")?;
        crate::skin::validate_variables_xml(xml)?;
        state.skin_variables_xml = Some(xml.to_owned());
    }
    state.shared_money = number(text(props, "Cashbox"), "共有資金")?;
    let selected = text(props, "NowSelectingParty").replace('\\', "/");
    let strings = |tag| {
        elements(child(n, tag))
            .filter_map(|x| x.text().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    state.gossips = strings("Gossips");
    state.completion_stamps = strings("CompleteStamps").into_iter().collect();
    for (i, v) in elements(child(n, "SavedVariables")).enumerate() {
        let title = v.attribute("scenario").unwrap_or("");
        let author = v.attribute("author").unwrap_or("");
        match variables(v) {
            Ok(data) if !title.is_empty() || !author.is_empty() => {
                state
                    .wsn_scenario_variables
                    .entry(title.into())
                    .or_default()
                    .insert(author.into(), data);
            }
            _ => report.warn(
                &format!("Environment.xml 変数{} {title}", i + 1),
                "保存変数を復元できません。",
                raw(v),
            ),
        }
    }
    for record in elements(Some(n)) {
        if !matches!(
            record.tag_name().name(),
            "Property" | "Gossips" | "CompleteStamps" | "SavedVariables"
        ) {
            report.warn(
                &format!("Environment.xml {}", record.tag_name().name()),
                "未対応の宿の記録です。",
                raw(record),
            );
        }
    }
    let mut people = BTreeMap::new();
    let mut parties = BTreeMap::new();
    let mut bags: BTreeMap<String, Vec<BackpackCard>> = BTreeMap::new();
    for key in files.keys().filter(|k| {
        k.ends_with(".xml")
            && *k != "Environment.xml"
            && *k != "SkinVariables.xml"
            && !k.starts_with("Material/")
    }) {
        let parts: Vec<_> = key.split('/').collect();
        let doc = xml(files, key)?;
        let n = doc.root_element();
        match parts.as_slice() {
            ["Adventurer", file] if n.has_tag_name("Adventurer") => {
                state.last_adventurer_id += 1;
                let m = person(n, key, files, root, report, state.last_adventurer_id)
                    .map_err(|e| format!("{key}: {e}"))?;
                people.insert(file.strip_suffix(".xml").unwrap(), m);
            }
            ["Album", _] if n.has_tag_name("Album") => {
                let p = required(n, "Property")?;
                let source = profile(p, files, report, key)?;
                state.album.push(AlbumEntry {
                    aptitudes: album_aptitudes(p).map_err(|e| format!("{key}: {e}"))?,
                    name: name(p)?,
                    level: number(text(p, "Level"), "アルバムのレベル")?,
                    coupons: source.original_coupons.iter().cloned().collect(),
                    source_profile: Some(source),
                    profile: None,
                });
            }
            ["Party", folder, "Party.xml"] if n.has_tag_name("Party") => {
                let p = required(n, "Property")?;
                if flag(
                    child(p, "SuspendLevelUp")
                        .and_then(|v| v.text())
                        .unwrap_or("False"),
                )? {
                    report.warn(key, "レベルアップの停止設定は移行できません。", raw(p));
                }
                let mut party = Party::new(number(text(p, "Money"), "所持金")?);
                party.name = Some(name(p)?);
                let mut members = Vec::new();
                for member in elements(child(p, "Members")) {
                    let reference = member.text().unwrap_or_default();
                    members.push(people.remove(reference).ok_or_else(|| {
                        format!("冒険者が見つからないか重複しています。{reference}")
                    })?);
                }
                party.members = Some(members);
                if elements(child(n, "Backpack")).next().is_some() {
                    return Err("旧形式の荷物袋には対応していません。".into());
                }
                parties.insert(*folder, (key, party));
            }
            ["ItemCard" | "SkillCard" | "BeastCard", _]
            | ["Party", _, "ItemCard" | "SkillCard" | "BeastCard", _] => {
                if !n.has_tag_name(parts[parts.len() - 2]) {
                    return Err(format!("カード種別が一致しません。{key}"));
                }
                if let Some(card) = import_card(n, files, root, report, key) {
                    if parts.len() == 2 {
                        state.storage.push(card);
                    } else {
                        bags.entry(parts[1].into()).or_default().push(card);
                    }
                }
            }
            ["Party", _, "Debug", _] => (),
            ["Adventurer", ..] | ["Party", _, "Party.xml"] | ["Album", ..] => {
                return Err(format!("形式が不正です。{key}"))
            }
            _ => report.warn(key, "この記録は移行先のゲームで使用できません。", raw(n)),
        }
    }
    for (folder, (key, mut party)) in parties {
        party.backpack = bags.remove(folder).unwrap_or_default();
        if key == &selected {
            state.party = party;
        } else {
            state.waiting_parties.push(party);
        }
    }
    if !bags.is_empty() || (!selected.is_empty() && !state.has_party()) {
        return Err("パーティの参照先が見つかりません。".into());
    }
    state.adventurers = people.into_values().collect();
    Ok(state)
}

#[cfg(test)]
mod auto_hold_tests {
    use super::*;

    #[test]
    fn imports_py_pocket_hold_flags_without_altering_cards() {
        let xml = r#"<Adventurer><Property><Name>Test</Name><Level>2</Level><Ability>
          <Physical dex="6" agl="6" int="6" str="6" vit="6" min="6"/><Mental/>
          <Enhance/></Ability></Property><SkillCards hold_all="True"/><ItemCards hold_all="1"/>
          <BeastCards hold_all="True"/></Adventurer>"#;
        let doc = wsn::parse(xml, "test adventurer").unwrap();
        let member = person(doc.root_element(), "test", &Files::new(), Path::new("."), &mut Report::default(), 1).unwrap();
        assert_eq!(member.auto_hold_pockets, [true, true]);
        assert!(member.skills.is_empty() && member.items.is_empty());
        let saved = serde_json::to_value(&member).unwrap();
        assert_eq!(saved["auto_hold_pockets"], json!([true, true]));
        let mut old = saved; old.as_object_mut().unwrap().remove("auto_hold_pockets");
        assert_eq!(serde_json::from_value::<Member>(old).unwrap().auto_hold_pockets, [false, false]);
    }
}
