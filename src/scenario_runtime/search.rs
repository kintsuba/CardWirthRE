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
        index.codes("coupon", wsn::inspect_files(&files)?.required_coupons);
        index.xml_files(&files);
    } else {
        if !path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Summary.wsm"))
        {
            return Err("expected a scenario summary".into());
        }
        let summary = scenario::inspect(path)?;
        index.codes("coupon", summary.required_coupons);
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
    Ok(json!({"fields":index.fields,"partial":index.partial}))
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
                "KeyCodes" => self.add("keycode", &text()),
                "Coupon" | "RequiredCoupons" => self.add("coupon", &text()),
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
            if let Some(c) = node.attribute("coupon") {
                self.add("coupon", c)
            }
            if let Some(k) = node.attribute("keyCode") {
                self.add("keycode", k)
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
                3 => self.codes("keycode", next_binary::read_item(bytes)?.2),
                5 => {
                    let skill = next_binary::read_skill(bytes)?;
                    self.codes("keycode", skill.keycodes);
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
        self.codes("keycode", card.effect.keycodes);
        for roots in card.events {
            self.nodes(roots)
        }
    }

    fn events(&mut self, events: Vec<TriggeredEvent>) {
        for event in events {
            self.codes("keycode", event.keycodes);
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
                            self.add("coupon", c)
                        }
                    }
                }
                Action::Coupon { name, .. }
                | Action::GiveCoupon { name, .. }
                | Action::RemoveCoupon { name, .. }
                | Action::BranchClassicCoupon { name, .. }
                | Action::ChangeClassicCoupon { name, .. } => self.add("coupon", name),
                Action::BranchKeycode { keycode, .. } => self.add("keycode", keycode),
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
