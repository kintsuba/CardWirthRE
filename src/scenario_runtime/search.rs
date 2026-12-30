//! Read authored text without executing events or resolving references to other cards.
use super::*;
use crate::wsn;
use std::io::Read;

#[derive(Default)]
struct Index {
    fields: BTreeMap<&'static str, String>,
    partial: bool,
    size: usize,
    bytes: usize,
    count: usize,
}

pub(crate) fn terms(path: &Path) -> Result<Value, String> {
    let mut index = Index::default();
    if wsn::is_path(path) {
        let files = wsn::Files::open(path)?;
        let required = wsn::inspect_files(&files)?.required_coupons;
        index.codes("coupon", required.clone());
        index.codes("required_coupon", required);
        index.xml_files(&files);
    } else {
        if !path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Summary.wsm"))
        {
            return Err("expected a scenario summary".into());
        }
        let summary = scenario::inspect(path)?;
        index.codes("coupon", summary.required_coupons.clone());
        index.codes("required_coupon", summary.required_coupons);
        let dir = path.parent().ok_or("missing scenario directory")?;
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let Ok(entry) = entry else {
                index.partial = true;
                continue;
            };
            let file = entry.path();
            if !file
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("wid"))
            {
                continue;
            }
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                index.partial = true;
                continue;
            }
            if !index.available() {
                break;
            }
            if index.binary_file(&file, summary.format).is_err() {
                index.partial = true;
            }
        }
    }
    let mut relations = BTreeMap::new();
    for key in ["required_coupon", "acquired_coupon", "judged_coupon", "possessed_coupon", "react_keycode", "card_keycode", "join_cast_id"] {
        if let Some(value) = index.fields.remove(key) { relations.insert(key, value); }
    }
    Ok(json!({"fields":index.fields,"relations":relations,"partial":index.partial}))
}

impl Index {
    fn available(&mut self) -> bool {
        self.count += 1;
        if self.count > 10_000 || self.bytes >= 128 * 1024 * 1024 || self.size >= 2 * 1024 * 1024 {
            self.partial = true;
            return false;
        }
        true
    }

    fn add(&mut self, field: &'static str, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        if self.size + value.len() + 1 > 2 * 1024 * 1024 {
            self.partial = true;
            return;
        }
        self.size += value.len() + 1;
        let out = self.fields.entry(field).or_default();
        if !out.is_empty() {
            out.push('\n')
        }
        out.push_str(value);
    }

    fn codes(&mut self, field: &'static str, values: Vec<String>) {
        for value in values {
            self.add(field, &value)
        }
    }

    fn xml_files(&mut self, files: &wsn::Files) {
        for kind in [
            "SkillCard",
            "ItemCard",
            "BeastCard",
            "Area",
            "Package",
            "Battle",
            "CastCard",
        ] {
            let Ok(names) = files.resources(kind) else {
                self.partial = true;
                continue;
            };
            for name in names {
                if !self.available() {
                    return;
                }
                let Ok(xml) = files.xml(&name) else {
                    self.partial = true;
                    continue;
                };
                self.bytes += xml.len();
                if self.bytes > 128 * 1024 * 1024 {
                    self.partial = true;
                    return;
                }
                if self.xml(&xml, &name).is_err() {
                    self.partial = true
                }
            }
        }
    }

    fn xml(&mut self, xml: &str, name: &str) -> Result<(), String> {
        let doc = wsn::parse(xml, name)?;
        let root = doc.root_element();
        let field = match root.tag_name().name() {
            "SkillCard" => "skill",
            "BeastCard" => "beast",
            "ItemCard" => "item",
            _ => "",
        };
        if !field.is_empty() {
            self.add(
                field,
                wsn::text(
                    wsn::child(root, "Property").ok_or("missing property")?,
                    "Name",
                ),
            );
        }
        for node in root.descendants().filter(|n| n.is_element()) {
            let text = || wsn::display_text(node.text().unwrap_or_default());
            match node.tag_name().name() {
                "KeyCodes" => {
                    self.add("keycode", &text());
                    if node.parent().is_some_and(|p| p.has_tag_name("Ignitions")) { self.add("react_keycode", &text()); }
                    else if node.parent().is_some_and(|p| p.has_tag_name("Property")) && !field.is_empty() { self.add("card_keycode", &text()); }
                },
                "Coupon" | "RequiredCoupons" => {
                    self.add("coupon", &text());
                    if root.has_tag_name("CastCard") && node.parent().is_some_and(|p| p.has_tag_name("Coupons")) {
                        self.add("possessed_coupon", &text());
                    }
                },
                "Text"
                    if node
                        .parent()
                        .is_some_and(|p| p.has_tag_name("Talk") || p.has_tag_name("Dialog")) =>
                {
                    self.add("dialogue", &text())
                }
                "Talk" => {
                    if let Some(children) = wsn::child(node, "Contents") {
                        for choice in children.children().filter(|n| n.is_element()) {
                            self.add("dialogue", choice.attribute("name").unwrap_or_default());
                        }
                    }
                }
                _ => (),
            }
            if node.has_tag_name("Get") && node.attribute("type") == Some("Cast") {
                if let Some(id) = node.attribute("id").and_then(|id| id.parse::<u32>().ok()) { self.add("join_cast_id", &id.to_string()); }
            }
            if let Some(c) = node.attribute("coupon") {
                self.add("coupon", c);
                if node.attribute("type") == Some("Coupon") {
                    if node.has_tag_name("Get") { self.add("acquired_coupon", c); }
                    if node.has_tag_name("Branch") || node.has_tag_name("Check") { self.add("judged_coupon", c); }
                }
            }
            if let Some(k) = node.attribute("keyCode") {
                self.add("keycode", k);
                if node.attribute("type").is_some_and(|t| t.eq_ignore_ascii_case("KeyCode")) && (node.has_tag_name("Branch") || node.has_tag_name("Check")) {
                    self.add("react_keycode", k);
                }
            }
        }
        Ok(())
    }

    fn binary_file(&mut self, path: &Path, format: scenario::Format) -> Result<(), String> {
        let mut bytes = Vec::new();
        let limit = (128 * 1024 * 1024 - self.bytes).min(16 * 1024 * 1024);
        fs::File::open(path)
            .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        self.bytes += bytes.len();
        if bytes.len() > limit {
            return Err("resource too large".into());
        }
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if format == scenario::Format::Next {
            let bytes = next_binary::unpack_wid(bytes)?;
            self.next(&bytes, &stem)
        } else {
            self.classic(&bytes, &stem)
        }
    }

    fn classic(&mut self, bytes: &[u8], stem: &str) -> Result<(), String> {
        let mut input = bytes;
        if stem.starts_with("package") {
            take(&mut input, 4, "package")?;
            read_field(&mut input, "name")?;
            take(&mut input, 4, "id")?;
            for _ in 0..read_i32(&mut input, "count")? {
                self.nodes(event_actions::event_roots(&event::read_simple_event(
                    &mut input,
                )?));
            }
        } else if stem.starts_with("area") || stem.starts_with("battle") {
            take(&mut input, 5, "area/battle")?;
            read_field(&mut input, "name")?;
            take(&mut input, 4, "id")?;
            self.events(classic_binary::read_events(&mut input)?);
            if stem.starts_with("area") {
                for menu in classic_binary::field_menu_events(input)? {
                    self.events(menu.events)
                }
            } else {
                byte(&mut input, "spread")?;
                for _ in 0..read_i32(&mut input, "enemies")? {
                    take(&mut input, 4, "cast")?;
                    self.events(classic_binary::read_events(&mut input)?);
                    read_field(&mut input, "flag")?;
                    take(&mut input, 13, "enemy layout")?;
                }
            }
        } else if let Some(&kind @ (3 | 5 | 6)) =
            bytes.first().filter(|_| !stem.starts_with("info"))
        {
            let (_, name, _) =
                crate::cards::read_classic_card_header(&mut input, kind)?.ok_or("bad card")?;
            self.add(card_field(kind), &name);
            let card = classic_binary::read_card(&mut &bytes[..], kind, 1)?;
            self.selection(card.selection);
        }
        Ok(())
    }

    fn next(&mut self, bytes: &[u8], stem: &str) -> Result<(), String> {
        if let Some(&[0x80, 7, kind @ (3 | 5 | 6)]) = bytes.get(..3) {
            let header = match kind {
                3 => Header::Item,
                5 => Header::Skill,
                _ => Header::Beast,
            };
            let (name, _) = header.identity(&mut &bytes[3..])?;
            self.add(card_field(kind), &name);
            match kind {
                3 => {
                    let codes = next_binary::read_item(bytes)?.2;
                    self.codes("keycode", codes.clone());
                    self.codes("card_keycode", codes);
                },
                5 => {
                    let skill = next_binary::read_skill(bytes)?;
                    self.codes("keycode", skill.keycodes.clone());
                    self.codes("card_keycode", skill.keycodes);
                    for roots in skill.events {
                        self.nodes(roots)
                    }
                }
                _ => self.selection(read_beast_record(&mut &bytes[..], 0)?.1.selection),
            }
        } else if let Some(mut input) = bytes.strip_prefix(&[0xff, 7]) {
            Header::Area.identity(&mut input)?;
            self.events(next_binary::read_area_events(&mut input)?);
            if !stem.starts_with("battle") {
                for menu in next_binary::menu_cards(&mut input)? {
                    self.nodes(menu.click)
                }
            }
        } else if let Some(mut input) = bytes.strip_prefix(&[7, 0, 0, 0]) {
            Header::Package.identity(&mut input)?;
            for _ in 0..next_binary::number(&mut input, "event count")? {
                self.nodes(next_binary::tree(&mut input)?);
            }
        }
        Ok(())
    }

    fn selection(&mut self, card: CardSelection) {
        self.codes("keycode", card.effect.keycodes.clone());
        self.codes("card_keycode", card.effect.keycodes);
        for roots in card.events {
            self.nodes(roots)
        }
    }

    fn events(&mut self, events: Vec<TriggeredEvent>) {
        for event in events {
            self.codes("keycode", event.keycodes.clone());
            self.codes("react_keycode", event.keycodes);
            self.nodes(event.roots);
        }
    }

    fn nodes(&mut self, roots: Roots) {
        let mut stack: Vec<_> = roots.iter().collect();
        while let Some(node) = stack.pop() {
            match &node.action {
                Action::Message { text, .. } => self.add("dialogue", text),
                Action::Dialogue { lines, .. } => {
                    for line in lines {
                        self.add("dialogue", &line.text);
                        for c in &line.coupons {
                            self.add("coupon", c); self.add("judged_coupon", c)
                        }
                    }
                }
                Action::Coupon { name, .. } | Action::BranchClassicCoupon { name, .. } => {
                    self.add("coupon", name); self.add("judged_coupon", name);
                }
                Action::GiveCoupon { name, .. } | Action::ChangeClassicCoupon { name, value: Some(_), .. } => {
                    self.add("coupon", name); self.add("acquired_coupon", name);
                }
                Action::RemoveCoupon { name, .. } | Action::ChangeClassicCoupon { name, .. } => self.add("coupon", name),
                Action::BranchKeycode { keycode, .. } => { self.add("keycode", keycode); self.add("react_keycode", keycode); }
                Action::WsnJoinCast(id, _) | Action::ChangeCast { id: Some(id), join: true } => self.add("join_cast_id",&id.to_string()),

                _ => (),
            }
            if matches!(
                node.action,
                Action::Message { .. } | Action::Dialogue { .. }
            ) {
                for child in &node.children {
                    self.add("dialogue", &child.name)
                }
            }
            stack.extend(node.children.iter());
        }
    }
}
fn card_field(kind: u8) -> &'static str {
    match kind {
        3 => "item",
        5 => "skill",
        6 => "beast",
        _ => unreachable!(),
    }
}


// Definition-level index. Each record is identified by its authored resource
// path and digest; never combine fields from distinct cards.
pub(crate) fn definitions(path: &Path, detail: Option<&str>) -> Result<Value, String> {
    read_definitions(path, detail, false)
}

// Reuse the authoritative resource enumerator, definition IDs and decoder. A
// lightweight row is projected before the response-size budget is applied, so
// descriptions, image bytes, numeric effects and search text are not retained.
pub(crate) fn list_rows(path: &Path) -> Result<Value, String> {
    read_definitions(path, None, true)
}

fn light_row(row: &Value) -> Value {
    let mut out = json!({"id":row["id"],"kind":row["kind"],"name":row["name"],"level":row["level"]});
    if row["kind"] == "person" { out["cast_id"] = row["cast_id"].clone(); }
    out
}

// A complete old index is sufficient to migrate without touching the source.
pub(crate) fn project_list_rows(definitions: &Value) -> Value {
    json!({"cards":definitions["cards"].as_array().into_iter().flatten().map(light_row).collect::<Vec<_>>(),
        "people":definitions["people"].as_array().into_iter().flatten().map(light_row).collect::<Vec<_>>(),
        "partial":definitions["partial"]})
}

fn read_definitions(path: &Path, detail: Option<&str>, light: bool) -> Result<Value, String> {
    use sha2::{Digest, Sha256};
    let selected_resource = detail.map(|id| id.rsplit_once(':').ok_or("invalid definition ID"))
        .transpose()?.map(|(name, _)| name);
    let mut rows = Vec::new();
    let mut partial = false;
    let mut total = 0usize;
    let mut count = 0usize;
    let mut response_size = 0usize;
    let mut emit = |name: &str, kind: &str, bytes: &[u8], decode: &mut dyn FnMut(bool) -> Result<Value, String>| {
        count += 1;
        total = total.saturating_add(bytes.len());
        if count > 10_000 || total > 128 * 1024 * 1024 { return false; }
        let id = format!("{}:{:x}", name, Sha256::digest(bytes));
        if detail.is_some_and(|wanted| wanted != id) { return true; }
        match decode(detail.is_some()) {
            Ok(mut row) => {
                row["id"] = json!(id);
                row["kind"] = json!(kind);
                if light { row = light_row(&row); }
                if detail.is_none() {
                    response_size += row.to_string().len();
                    if response_size > 8 * 1024 * 1024 { return false; }
                }
                rows.push(row);
            }
            Err(_) => partial = true,
        }
        true
    };
    let mut resource_error = false;
    if wsn::is_path(path) {
        let files = wsn::Files::open(path)?;
        wsn::inspect_files(&files)?;
        'kinds: for (folder, kind) in [("SkillCard", "skill"), ("ItemCard", "item"), ("BeastCard", "beast"), ("CastCard", "person")] {
            let mut names = files.resources(folder)?;
            names.sort();
            for name in names {
                if selected_resource.is_some_and(|wanted| wanted != name) { continue; }
                let Ok(xml) = files.xml(&name) else { resource_error = true; continue };
                let mut decode = |image: bool| {
                    let doc = wsn::parse(&xml, &name)?;
                    let root = doc.root_element();
                    if root.tag_name().name() != folder { return Err("unexpected definition kind".into()); }
                    let props = wsn::child(root, "Property").ok_or("missing property")?;
                    if kind == "person" {
                        if light {
                            return Ok(json!({"name":wsn::text(props,"Name"),"level":wsn::text(props,"Level").parse::<i32>().unwrap_or(1),"cast_id":wsn::text(props,"Id").parse::<i32>().ok()}));
                        }
                        let coupons = wsn::child(props, "Coupons").into_iter().flat_map(|n| n.children())
                            .filter(|n| n.has_tag_name("Coupon")).filter_map(|n| n.text()).collect::<Vec<_>>();
                        let level = wsn::text(props, "Level").parse::<i32>().unwrap_or(1);
                        let mut row = person_row(wsn::text(props, "Name"), &wsn::display_text(wsn::text(props, "Description")), level, coupons, wsn::text(props,"Id").parse::<i32>().ok());
                        if image { row["image"] = json!(wsn::image(&files, &wsn::image_path(props)).unwrap_or_default()); }
                        return Ok(row);
                    }
                    if light {
                        let (name,level)=wsn_content::list_card(root,Some(&files))?;
                        return Ok(json!({"name":name,"level":level}));
                    }
                    let card = wsn_content::read_card(root, Some(&files), 1, 0)?;
                    let mut row = definition_row(&card.selection.name, &card.description, card.selection.level,
                        &card.selection.effect, if kind == "skill" { None } else { card.limit });
                    if image {
                        row["image"] = json!(wsn::image(&files, &wsn::image_path(props)).unwrap_or_default());
                    }
                    Ok(row)
                };
                if !emit(&name, kind, xml.as_bytes(), &mut decode) { resource_error = true; break 'kinds; }
            }
        }
    } else {
        if !path.file_name().is_some_and(|s| s.eq_ignore_ascii_case("Summary.wsm")) {
            return Err("expected a scenario summary".into());
        }
        let summary = scenario::inspect(path)?;
        let dir = path.parent().ok_or("missing scenario directory")?;
        let mut entries = fs::read_dir(dir).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let file = entry.path();
            if selected_resource.is_some_and(|wanted| entry.file_name().to_string_lossy() != wanted) { continue; }
            if !file.extension().is_some_and(|s| s.eq_ignore_ascii_case("wid")) { continue; }
            if !entry.file_type().is_ok_and(|t| t.is_file()) { resource_error = true; continue; }
            let mut bytes = Vec::new();
            if fs::File::open(&file).and_then(|f| f.take(16 * 1024 * 1024 + 1).read_to_end(&mut bytes)).is_err() || bytes.len() > 16 * 1024 * 1024 {
                resource_error = true;
                continue;
            }
            let next = summary.format == scenario::Format::Next;
            if next {
                match next_binary::unpack_wid(bytes) { Ok(data) => bytes = data, Err(_) => { resource_error = true; continue; } }
            }
            let kind = if next { bytes.get(..3).and_then(|m| (m[0..2] == [0x80, 7]).then_some(m[2])) } else { bytes.first().copied() };
            let Some(kind @ (2 | 3 | 5 | 6)) = kind else { continue };
            if file.file_stem().is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().starts_with("info")) { continue; }
            let name = entry.file_name().to_string_lossy().into_owned();
            let mut decode = |image: bool| {
                let mut head = &bytes[if next { 3 } else { 1 }..];
                let art = read_field(&mut head, "definition image")?;
                if kind == 2 {
                    let (name, level, description, coupons, cast_id) = if next {
                        let name = next_binary::text(&mut head, "cast name")?;
                        let cast_id = i32::try_from(next_binary::number(&mut head, "cast ID")?).ok();
                        let mut description_head = head;
                        take(&mut description_head, 2, "cast traits")?;
                        let level = next_binary::number(&mut description_head, "cast level")? as i32;
                        let description = next_binary::text(&mut description_head, "cast description")?;
                        let (_, cast) = next_binary::read_next_cast_state(head)?;
                        (name, level, description, cast.coupons.keys().cloned().collect::<Vec<_>>(), cast_id)
                    } else {
                        let name = decode(read_field(&mut head, "cast name")?)?;
                        let cast_id = read_i32(&mut head, "cast ID")?.checked_sub(40000);
                        let mut description_head = head;
                        take(&mut description_head, 10, "cast traits")?;
                        let level = read_i32(&mut description_head, "cast level")?;
                        read_i32(&mut description_head, "cast money")?;
                        let description = decode(read_field(&mut description_head, "cast description")?)?;
                        let (_, cast) = classic_binary::read_cast(&mut head)?;
                        (name, level, description, cast.coupons.keys().cloned().collect::<Vec<_>>(), cast_id)
                    };
                    if light { return Ok(json!({"name":name,"level":level,"cast_id":cast_id})); }
                    let mut row = person_row(&name, &description, level, coupons.iter().map(String::as_str).collect(), cast_id);
                    if image {
                        let image = background::embedded_image_parts(art).0;
                        if image.len() > scenario::MAX_IMAGE_BYTES { return Err("cast image too large".into()); }
                        row["image"] = json!(image);
                    }
                    return Ok(row);
                }
                let mut row = if next && kind == 5 {
                    let card = next_binary::read_skill(&bytes)?;
                    if light { return Ok(json!({"name":card.name,"level":card.level})); }
                    definition_row(&card.name, &card.description, card.level, &card.effect, None)
                } else if next && kind == 3 {
                    let card = next_binary::read_next_cast_card(&mut bytes.as_slice(), kind, 1)?;
                    if light { return Ok(json!({"name":card.selection.name,"level":0})); }
                    definition_row(&card.selection.name, &card.description, 0, &card.selection.effect, card.limit)
                } else {
                    let card = if next { read_beast_record(&mut bytes.as_slice(), 0)?.1 }
                        else { classic_binary::read_card(&mut bytes.as_slice(), kind, 1)? };
                    if light { return Ok(json!({"name":card.selection.name,"level":card.selection.level})); }
                    definition_row(&card.selection.name, &card.description, card.selection.level, &card.selection.effect,
                        if kind == 5 { None } else { card.limit })
                };
                if image {
                    if art.len() > scenario::MAX_IMAGE_BYTES { return Err("card image too large".into()); }
                    row["image"] = json!(background::embedded_image_parts(art).0);
                }
                Ok(row)
            };
            if !emit(&name, if kind == 2 { "person" } else { card_field(kind) }, &bytes, &mut decode) { resource_error = true; break; }
        }
    }
    if detail.is_some() && rows.is_empty() { return Err("card definition changed or unavailable".into()); }
    let (people, cards): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| row["kind"] == "person");
    Ok(json!({"cards":cards,"people":people,"partial":partial || resource_error}))
}

fn definition_row(name: &str, description: &str, level: i32, effect: &CardEffect, max_uses: Option<u32>) -> Value {
    json!({"name":name,"description":description,"level":level,"keycodes":effect.keycodes,
        "effect":effect.numeric_view(),"max_uses":max_uses})
}

fn person_row(name: &str, description: &str, level: i32, coupons: Vec<&str>, cast_id: Option<i32>) -> Value {
    json!({"name":name,"description":description.replace("\r\n","\n"),"level":level,"coupons":coupons,"cast_id":cast_id})
}

type MemberComparison = (Option<BattleProfile>, u8);

fn comparison_members(members: Option<&[Member]>) -> Option<Vec<MemberComparison>> {
    members.map(|members| members.iter().map(|m| (m.aptitudes.is_some().then(|| BattleProfile::for_member(Some(m))),m.level)).collect())
}

pub(crate) fn compare_members(value: &mut Value, members: Option<&[Member]>) {
    apply_members(value, comparison_members(members).as_deref());
}

fn apply_members(value: &mut Value, members: Option<&[MemberComparison]>) {
    let Some(members) = members else { return; };
    if let Some(rows) = value["cards"].as_array_mut() {
        for row in rows {
            let physical = row["effect"]["physical"].as_i64().unwrap_or(-1) as i32;
            let mental = row["effect"]["mental"].as_i64().unwrap_or(0) as i32;
            let level = row["level"].as_i64().unwrap_or(0) as i32;
            let skill = row["kind"] == "skill";
            row["members"] = json!(members.iter().map(|(profile,member_level)| {
                let aptitude = profile.filter(|_| (0..=5).contains(&physical) && (-5..=5).contains(&mental))
                    .map(|p| p.aptitude(physical,mental));
                json!({"aptitude":aptitude,"max_uses":skill.then(|| skill_use_limit(*member_level,level))})
            }).collect::<Vec<_>>());
        }
    }
}

// Positive ownership evidence only: source and definition bytes must both
// agree. Imported cards, rewritten XML, and anonymous binary attachments are
// deliberately unknown rather than guessed from the display name.
type OwnedIndex = std::collections::HashMap<PathBuf, (bool,std::collections::HashSet<(String,String)>)>;

fn owned_index(state: &InnState) -> OwnedIndex {
    use sha2::{Digest,Sha256};
    let mut known = OwnedIndex::new();
    let mut origins = std::collections::HashMap::new();
    let mut add = |kind: &str, origin: &Path, bytes: &[u8]| {
        if bytes.is_empty() { return; }
        let origin = origins.entry(origin.to_owned()).or_insert_with(|| origin.canonicalize().ok());
        let Some(origin) = origin else { return; };
        let evidence = known.entry(origin.clone()).or_insert_with(|| (origin.is_dir(),std::collections::HashSet::new()));
        evidence.1.insert((kind.to_owned(),format!("{:x}",Sha256::digest(bytes))));
    };
    for card in state.informant_backpacks() {
        match card {
            event::BackpackCard::ClassicItem(c) | event::BackpackCard::ClassicBeast(c) => {
                let kind = if matches!(card,event::BackpackCard::ClassicItem(_)) {"item"} else {"beast"};
                add(kind,&c.origin,c.wsn.as_ref().map(|w| w.xml.as_bytes()).unwrap_or(&c.classic_wid));
            }
            event::BackpackCard::NextSkill(c) => add("skill",&c.origin,c.wsn.as_ref().map(|w| w.xml.as_bytes()).unwrap_or(&c.wid)),
            event::BackpackCard::NextItem(c) | event::BackpackCard::NextBeast(c) =>
                add(if matches!(card,event::BackpackCard::NextItem(_)) {"item"} else {"beast"},&c.origin,&c.next_wid),
        }
    }
    for member in state.party.members.iter().flatten() {
        for c in &member.skills { add("skill",&c.origin,c.wsn.as_ref().map(|w| w.xml.as_bytes()).unwrap_or(&c.wid)); }
        for card in &member.items {
            match card {
                EquippedItem::Next(c) => add("item",&c.origin,&c.next_wid),
                EquippedItem::Classic(c) => add("item",&c.origin,c.wsn.as_ref().map(|w| w.xml.as_bytes()).unwrap_or(&c.classic_wid)),
            }
        }
        for c in &member.wsn_attachments { add("beast",&c.origin,c.wsn.as_ref().map(|w| w.xml.as_bytes()).unwrap_or(&c.classic_wid)); }
    }
    known
}

fn apply_owned(value: &mut Value, path: &Path, known: &OwnedIndex) {
    if crate::scenario_archive::is_path(path) { return; }
    // No source filesystem access is needed when the inn has no ownership evidence.
    let source = if known.is_empty() { None } else { path.canonicalize().ok() };
    let exact = source.as_ref().and_then(|p|known.get(p));
    let directory = source.as_ref().and_then(|p|p.parent()).and_then(|p|known.get(p)).filter(|v|v.0);
    if let Some(rows) = value["cards"].as_array_mut() {
        for row in rows {
            let digest = row["id"].as_str().and_then(|id| id.rsplit_once(':')).map(|(_,hash)| hash).unwrap_or_default();
            let kind = row["kind"].as_str().unwrap_or_default();
            let key = (kind.to_owned(),digest.to_owned());
            row["owned"] = if exact.is_some_and(|v| v.1.contains(&key)) || directory.is_some_and(|v|v.1.contains(&key)) { json!(true) } else { Value::Null };
        }
    }
}

pub(crate) fn mark_owned(value: &mut Value, path: &Path, state: &InnState) {
    apply_owned(value,path,&owned_index(state));
}

/// Session-specific comparison data contains no Rc-backed game state or images.
/// Ownership hashes and member profiles are computed once on the engine thread.
pub(crate) struct SearchParty {
    members: Option<Vec<MemberComparison>>,
    owned: OwnedIndex,
}
impl SearchParty {
    pub(crate) fn new(state: &InnState) -> Self {
        Self { members: comparison_members(state.party.members.as_deref()), owned: owned_index(state) }
    }
    pub(crate) fn decorate(&self, value: &mut Value, path: &Path) {
        apply_members(value,self.members.as_deref());
        apply_owned(value,path,&self.owned);
    }
}
