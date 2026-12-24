//! Plain Classic transfer folder for NEXT's built-in legacy-inn conversion.
//! Never produces native NEXT records. All content is checked by re-importing in memory.
use super::*;
use crate::event::SourceProfile;
use encoding_rs::SHIFT_JIS;

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn b(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn i(&mut self, n: i32) {
        self.b(&n.to_le_bytes());
    }

    fn blob(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.i(i32::try_from(bytes.len()).map_err(|_| "記録が大きすぎます。")?);
        self.b(bytes);
        Ok(())
    }

    fn text(&mut self, s: &str) -> Result<(), String> {
        let (encoded, _, bad) = SHIFT_JIS.encode(s);
        let (decoded, decode_bad) = SHIFT_JIS.decode_without_bom_handling(&encoded);
        if bad || decode_bad || decoded != s || s.contains('\0') {
            return Err("Classic形式でそのまま保存できない文字が含まれています。".into());
        }
        if s.is_empty() {
            self.i(0);
        } else {
            self.i(i32::try_from(encoded.len() + 1).map_err(|_| "文字列が長すぎます。")?);
            self.b(&encoded);
            self.b(&[0]);
        }
        Ok(())
    }

    fn lines<'a>(&mut self, values: impl IntoIterator<Item = &'a String>) -> Result<(), String> {
        let mut joined = String::new();
        for s in values {
            if s.is_empty() || s.contains(['\r', '\n']) {
                return Err(
                    "済印・ゴシップ・宿帳の一覧に、改行を含む項目または空の項目があります。".into(),
                );
            }
            joined.push_str(s);
            joined.push_str("\r\n");
        }
        self.text(&joined)
    }

    fn money(&mut self, n: u32) -> Result<(), String> {
        if n > 999_999 {
            return Err("所持金を999,999 SP以下にしてから書き出してください。".into());
        }
        self.i(n as i32);
        Ok(())
    }

    fn description(&mut self, description: &str) -> Result<(), String> {
        self.text(&format!("TEXT\r\n{}", description.replace('\n', "\r\n")))
    }

    fn coupons(&mut self, source: &SourceProfile) -> Result<(), String> {
        self.i(i32::try_from(source.original_coupons.len()).map_err(|_| "称号が多すぎます。")?);
        for (name, value) in &source.original_coupons {
            self.text(name)?;
            self.i(*value);
        }
        Ok(())
    }
}

fn plain_bitmap(bmp: &[u8]) -> bool {
    if !(54..=crate::scenario::MAX_IMAGE_BYTES).contains(&bmp.len()) || !bmp.starts_with(b"BM") {
        return false;
    }
    let u32_at = |at| u32::from_le_bytes(bmp[at..at + 4].try_into().unwrap());
    let u16_at = |at| u16::from_le_bytes(bmp[at..at + 2].try_into().unwrap());
    let width = u32_at(18);
    let height = u32_at(22);
    if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
        return false;
    }
    let stride = (width * 3 + 3) & !3;
    let size = stride * height;
    u32_at(2) as usize == bmp.len()
        && u32_at(10) == 54
        && u32_at(14) == 40
        && u16_at(26) == 1
        && u16_at(28) == 24
        && u32_at(30) == 0
        && (u32_at(34) == 0 || u32_at(34) == size)
        && (54 + size) as usize == bmp.len()
}

fn portrait(profile: &SourceProfile) -> Result<&[u8], String> {
    match profile.portraits.as_slice() {
        [] => Ok(&[]),
        [bmp] if plain_bitmap(bmp) => Ok(bmp),
        _ => Err(
            "書き出せる顔画像は、冒険者1人につき埋め込みの非圧縮24ビットBMP画像1枚までです。"
                .into(),
        ),
    }
}

fn member(w: &mut Writer, m: &Member, profile: &SourceProfile) -> Result<(), String> {
    if !m.skills.is_empty()
        || !m.items.is_empty()
        || !m.classic_attachments.is_empty()
        || !m.wsn_attachments.is_empty()
        || !m.next_attachments.is_empty()
    {
        return Err("所有カードの書き出しにはまだ対応していません。".into());
    }
    let a = m.aptitudes.as_ref().ok_or("冒険者の能力値がありません。")?;
    if !a.growth.is_default() { return Err("独自のレベルアップ・EP係数をNEXTへ書き出すことはできません。".into()); }
    w.text(m.name.as_deref().ok_or("冒険者の名前がありません。")?)?;
    w.i(50_001);
    for i in 0..8 {
        w.b(&[u8::from(a.innate.flags & (1 << i) != 0)]);
    }
    for i in 0..2 {
        w.b(&[u8::from(a.innate.weaknesses & (1 << i) != 0)]);
    }
    w.i(i32::from(m.level));
    w.description(&profile.description)?;
    let hp = i32::try_from(a.max_life(m.level)?)
        .map_err(|_| "最大生命力が書き出し上限を超えています。")?;
    w.i(hp);
    w.i(hp);
    for value in [
        0,
        0,
        a.innate.avoidance,
        a.innate.resistance,
        a.innate.defense,
    ]
    .into_iter()
    .chain(a.physical)
    .chain(a.mental)
    {
        w.i(value);
    }
    w.b(&[0; 53]); // At-inn status.
    w.b(&[0; 12]); // Three empty pockets.
    w.coupons(profile)
}

fn profile(m: &Member) -> Result<&SourceProfile, String> {
    m.source_profile.as_deref().ok_or_else(|| {
        format!(
            "{}: 移行元の冒険者情報がありません。",
            m.name.as_deref().unwrap_or("?")
        )
    })
}

fn normalized(s: &InnState) -> Result<Value, String> {
    let mut data = serde_json::to_value(s).map_err(|e| e.to_string())?;
    // RE-local numeric IDs are regenerated on import; their metadata must still match.
    data.as_object_mut().unwrap().remove("last_adventurer_id");
    fn clear_ids(members: Option<&mut Value>) {
        for m in members.and_then(Value::as_array_mut).into_iter().flatten() {
            // The supplemental order field is absent in legacy transfers. Compare
            // equivalent effective order rather than presence of the metadata.
            if let Ok(member) = serde_json::from_value::<Member>(m.clone()) {
                let order = member.ordered_coupon_names();
                m.as_object_mut().unwrap().insert("coupon_order".into(), serde_json::json!(order));
            }
            if let Some(reg) = m["registration"].as_object_mut() {
                reg.remove("id");
            }
        }
    }
    clear_ids(data.get_mut("adventurers"));
    clear_ids(data["party"].get_mut("members"));
    if let Some(parties) = data["waiting_parties"].as_array_mut() {
        for party in parties {
            clear_ids(party.get_mut("members"));
        }
    }
    Ok(data)
}

// Classify only records with a proven Py archive key and a known XML structure.
fn plain_elements(node: roxmltree::Node<'_, '_>, allowed: &[&str]) -> bool {
    node.children().all(|child| {
        if child.is_element() {
            child.tag_name().namespace().is_none() && allowed.contains(&child.tag_name().name())
        } else {
            child.is_comment() || child.text().is_some_and(|s| s.trim().is_empty())
        }
    })
}

fn attributes(node: roxmltree::Node<'_, '_>, allowed: &[&str]) -> bool {
    node.attributes()
        .all(|attr| attr.namespace().is_none() && allowed.contains(&attr.name()))
}

fn text_only(node: roxmltree::Node<'_, '_>, attrs: &[&str]) -> bool {
    attributes(node, attrs)
        && node
            .children()
            .all(|child| child.is_text() || child.is_comment())
}

fn archive_category(key: &str, value: &str) -> Option<usize> {
    let doc = roxmltree::Document::parse(value).ok()?;
    let root = doc.root_element();
    if root.tag_name().namespace().is_some() {
        return None;
    }
    let first = key.split('/').next()?;
    let filename = key.strip_prefix("PartyRecord/");
    if first == "PartyRecord"
        && filename.is_some_and(|name| !name.contains('/') && name.ends_with(".xml"))
        && root.has_tag_name("PartyRecord")
        && attributes(root, &[])
        && plain_elements(root, &["Property", "BackpackRecord"])
    {
        let mut properties = 0;
        let mut backpacks = 0;
        for group in root.children().filter(roxmltree::Node::is_element) {
            if !attributes(group, &[]) {
                return None;
            }
            if group.has_tag_name("Property") {
                properties += 1;
                if !plain_elements(group, &["Name", "Money", "SuspendLevelUp", "Members"]) {
                    return None;
                }
                for field in group.children().filter(roxmltree::Node::is_element) {
                    if field.has_tag_name("Members") {
                        if !attributes(field, &[])
                            || !plain_elements(field, &["Member"])
                            || !field
                                .children()
                                .filter(roxmltree::Node::is_element)
                                .all(|m| text_only(m, &["name"]))
                        {
                            return None;
                        }
                    } else if !text_only(field, &[]) {
                        return None;
                    }
                }
            } else {
                backpacks += 1;
                if !plain_elements(group, &["CardRecord"])
                    || !group
                        .children()
                        .filter(roxmltree::Node::is_element)
                        .all(|r| {
                            attributes(r, &["name", "desc", "author", "scenario", "uselimit"])
                                && plain_elements(r, &[])
                        })
                {
                    return None;
                }
            }
        }
        return (properties == 1 && backpacks <= 1).then_some(2);
    }
    let variable_key = key
        .strip_prefix("Environment.xml 変数")
        .and_then(|s| s.split_once(' '))
        .is_some_and(|(i, _)| i.parse::<usize>().is_ok_and(|i| i > 0));
    if variable_key
        && root.has_tag_name("Variables")
        && attributes(root, &["scenario", "author"])
        && plain_elements(root, &["Flags", "Steps", "Variants"])
        && root
            .children()
            .filter(roxmltree::Node::is_element)
            .all(|group| {
                let field = match group.tag_name().name() {
                    "Flags" => "Flag",
                    "Steps" => "Step",
                    _ => "Variant",
                };
                attributes(group, &[])
                    && plain_elements(group, &[field])
                    && group
                        .children()
                        .filter(roxmltree::Node::is_element)
                        .all(|node| {
                            attributes(node, &["name", "value", "type"])
                                && plain_elements(node, &[])
                        })
            })
    {
        return Some(1);
    }
    None
}

fn omit_py_data(state: &mut InnState) -> Result<Vec<Value>, String> {
    const LABELS: [(&str, &str); 3] = [
        ("py_saved_variables", "Pyのシナリオ保存変数"),
        (
            "py_archived_variables",
            "取り込み時に保留したPyのシナリオ保存変数",
        ),
        ("py_party_records", "Pyのパーティ編成記録"),
    ];
    let mut counts = [0; 3];
    counts[0] = state
        .wsn_scenario_variables
        .values()
        .map(|authors| authors.len().max(1))
        .sum();
    for (key, value) in &state.import_archive {
        let category = archive_category(key, value).ok_or_else(|| {
            format!("取り込み時に保留した記録のうち、移行対象外と確認できないものがあります: {key}")
        })?;
        counts[category] += 1;
    }
    state.wsn_scenario_variables.clear();
    state.import_archive.clear();
    Ok(LABELS
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|((kind, detail), count)| json!({"kind":kind,"detail":detail,"count":count}))
        .collect())
}

fn build(s: &InnState, dst: &Path) -> Result<Files, String> {
    if s.skin_id() != "Classic"
        || s.skin_type() != crate::skin::DEFAULT_TYPE
        || s.skin_variables_xml.is_some()
    {
        return Err("Pyのスキンまたはスキン変数をNEXTへ書き出すことはできません。".into());
    }
    if !s.storage.is_empty()
        || !s.party.backpack.is_empty()
        || s.waiting_parties
            .iter()
            .any(|party| !party.backpack.is_empty())
    {
        return Err("カード置き場や荷物袋にあるカードの書き出しにはまだ対応していません。".into());
    }
    let inn_name = s.name.as_deref().ok_or("宿名がありません。")?;
    if dst.file_name().and_then(|n| n.to_str()) != Some(inn_name) {
        return Err("書き出し先には、宿と同じ名前の新規フォルダーを指定してください。".into());
    }
    let mut out = Files::new();
    let mut e = Writer::default();
    e.text("DATAVERSION_10")?;
    e.b(&[1]); // Classic default settings.
    for _ in 0..3 {
        e.i(4);
    }
    e.b(&[1; 10]);
    e.i(3);
    e.b(&[0, 1]);
    e.lines(&s.completion_stamps)?;
    e.text("")?;
    e.lines(&s.gossips)?;
    e.b(&[0; 8]); // Shared storage and card register are empty.
    e.money(s.shared_money)?;
    e.text(if s.has_party() { "P000000" } else { "" })?;
    out.insert("Environment.wyd".into(), e.0);

    for (i, m) in s.adventurers.iter().enumerate() {
        let p = profile(m)?;
        let mut h = Writer::default();
        h.b(&[0, 0]);
        h.text(m.name.as_deref().ok_or("冒険者の名前がありません。")?)?;
        h.blob(portrait(p)?)?;
        h.b(&u16::from(m.level).to_le_bytes());
        let coupons: Vec<_> = p
            .original_coupons
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        h.lines(&coupons)?;
        h.b(&[0, 0]);
        let aptitudes = m.aptitudes.as_ref().ok_or("冒険者の能力値がありません。")?;
        for value in
            std::iter::once(m.coupons.get("＠ＥＰ").copied().unwrap_or(0)).chain(aptitudes.physical)
        {
            h.b(&i16::try_from(value)
                .map_err(|_| "待機中の冒険者の能力値かEPが書き出し範囲を超えています。")?
                .to_le_bytes());
        }
        out.insert(format!("A{i:06}.wch"), h.0);
        let mut data = Writer::default();
        data.b(&[0; 5]);
        member(&mut data, m, p)
            .map_err(|e| format!("{}: {e}", m.name.as_deref().unwrap_or("?")))?;
        out.insert(format!("A{i:06}.wcp"), data.0);
    }

    for (i, p) in std::iter::once(&s.party)
        .chain(&s.waiting_parties)
        .enumerate()
    {
        if i == 0 && !s.has_party() {
            continue;
        }
        let members = p
            .members
            .as_ref()
            .filter(|ms| (1..=6).contains(&ms.len()))
            .ok_or("パーティの人数が1〜6人の範囲外です。")?;
        let name = p.name.as_deref().ok_or("パーティ名がありません。")?;
        let mut h = Writer::default();
        h.b(&[0, 0]);
        h.text(inn_name)?;
        h.blob(portrait(profile(&members[0])?)?)?;
        let names: Vec<_> = members
            .iter()
            .map(|m| m.name.clone().ok_or("冒険者の名前がありません。"))
            .collect::<Result<_, _>>()?;
        h.lines(&names)?;
        h.text(name)?;
        h.money(p.money)?;
        h.b(&[0]);
        out.insert(format!("P{i:06}.wpl"), h.0);
        let mut data = Writer::default();
        data.b(&[30 + members.len() as u8, 0, 0, 0, 5]);
        for m in members {
            let profile = profile(m)?;
            data.blob(portrait(profile)?)?;
            member(&mut data, m, profile)
                .map_err(|e| format!("{}: {e}", m.name.as_deref().unwrap_or("?")))?;
            data.b(&[0]);
        }
        data.b(&[0; 3]);
        data.text(name)?;
        data.i(0);
        data.money(p.money)?;
        data.b(&[0; 5]);
        out.insert(format!("P{i:06}.wpt"), data.0);
    }

    for (i, a) in s.album.iter().enumerate() {
        let p = a
            .source_profile
            .as_deref()
            .ok_or("移行元のアルバム情報がありません。")?;
        let stats = a
            .aptitudes
            .as_ref()
            .ok_or("アルバムの能力値がありません。")?;
        let mut data = Writer::default();
        data.b(&[0, 0]);
        data.text(&a.name)?;
        data.blob(portrait(p)?)?;
        data.b(&u16::from(a.level).to_le_bytes());
        data.b(&[0; 6]);
        let mut mental = [0; 5];
        for (value, number) in mental.iter_mut().zip(&stats.mental) {
            *value = exact_album_integer(number).ok_or_else(|| {
                format!(
                    "アルバム「{}」の精神能力に、Classic形式で正確に保存できない数値があります。",
                    a.name
                )
            })?;
        }
        for n in stats
            .physical
            .into_iter()
            .chain(mental)
            .chain(stats.enhance)
        {
            data.b(&i16::try_from(n)
                .map_err(|_| "アルバムの能力値が書き出し範囲を超えています。")?
                .to_le_bytes());
        }
        data.b(&[0; 4]);
        data.description(&p.description)?;
        data.coupons(p)?;
        out.insert(format!("R{i:06}.wrm"), data.0);
    }
    if out.len() > 50_000 || out.values().map(Vec::len).sum::<usize>() > LIMIT as usize {
        return Err("書き出し上限を超えています。".into());
    }
    Ok(out)
}

pub(crate) fn handle(req: &Value, inspect_only: bool) -> Result<Value, String> {
    let src = Path::new(req["inn_path"].as_str().ok_or("missing inn_path")?);
    let dst = Path::new(
        req["destination_path"]
            .as_str()
            .ok_or("missing destination_path")?,
    );
    let boolean_option = |name: &str| match req.get(name) {
        None | Some(Value::Bool(false)) => Ok(false),
        Some(Value::Bool(true)) => Ok(true),
        Some(_) => Err(format!("{name} must be a boolean")),
    };
    // Keep the legacy flag for existing clients. New clients use a distinct read-only command
    // so an older engine cannot interpret a preview as an export.
    let legacy_preview = boolean_option("preview_only")?;
    let preview_only = inspect_only || legacy_preview;
    let allow_py_omissions = boolean_option("allow_py_omissions")?;
    let (inn, mut state) = Inn::open(src, None)?;
    let source = inn
        .original
        .as_ref()
        .ok_or("宿を保存してから書き出してください。")?;
    if req["revision"].as_str() != Some(&revision(source)) {
        return Err("inn was changed by another session".into());
    }
    if inn.checkpoint.is_some() {
        return Err("冒険を終えてから書き出してください。".into());
    }
    let omissions =
        omit_py_data(&mut state).map_err(|error| format!("NEXT transfer blocked: {error}"))?;
    if !preview_only && !allow_py_omissions && !omissions.is_empty() {
        return Err("NEXT transfer blocked: NEXTに引き継げないPy固有データがあります。書き出し前に除外される項目を確認してください。".into());
    }
    let out = build(&state, dst).map_err(|error| format!("NEXT transfer blocked: {error}"))?;
    let mut report = Report::default();
    let (version, restored) = classic::read(&out, &mut report, dst)?;
    Inn::encode(&restored, None)?;
    if version != 10 || !report.warnings.is_empty() || normalized(&restored)? != normalized(&state)?
    {
        return Err("NEXT transfer blocked: Classic形式への変換で宿データに差異が出るため、書き出しを中止しました。称号、登録情報、最大生命力の補正などが引き継げない可能性があります。".into());
    }
    if !preview_only {
        publish(dst, &out, "Environment.wyd")?;
    }
    Ok(json!({
        "format": "ClassicTransfer",
        "target": "CardWirthNext",
        "version": version,
        "files": out.len(),
        "omissions": omissions
    }))
}
