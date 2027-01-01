//! NEXT binary resources, event trees, and card records.

use super::*;
use crate::event_commands::InnRecord;
use flate2::{Decompress, FlushDecompress, Status};

pub(super) fn read_cast_image(mut input: &[u8]) -> Result<Rc<[u8]>, String> {
    const LABEL: &str = "cast image";
    let size = usize::try_from(read_i32(&mut input, LABEL)?)
        .map_err(|_| format!("invalid length for {LABEL}"))?;
    let bytes = take(&mut input, size, LABEL)?;
    if bytes.len() > crate::scenario::MAX_IMAGE_BYTES {
        return Ok(Rc::from([]));
    }
    Ok(Rc::from(embedded_image_parts(bytes).0))
}

// NEXT v7 MateCard layout (CWXEditor loadCast).
pub(super) fn read_cast_status(input: &mut &[u8]) -> Result<(MemberStatus, BattleProfile), String> {
    let traits = take(input, 2, "NEXT cast traits")?.try_into().unwrap();
    let level = number(input, "NEXT cast level")?.min(255) as u8;
    text(input, "NEXT cast description")?;
    let hp = number(input, "NEXT cast life")?;
    let max_hp = number(input, "NEXT cast maximum life")?;
    let paralysis = number(input, "NEXT cast paralysis")?;
    let poison = number(input, "NEXT cast poison")?;
    let profile = BattleProfile::read(input, traits)?;
    let mentality = byte(input, "NEXT cast mentality")?;
    let mentality_turns = number(input, "NEXT cast mentality duration")?;
    let mut status = MemberStatus::for_cast(level, hp, max_hp, poison);
    status.change_paralysis(paralysis.min(40) as i32);
    status.set_mentality(
        mentality.checked_sub(1).and_then(read_mentality),
        mentality_turns.min(999) as u16,
    );
    for condition in [
        TimedCondition::Bind,
        TimedCondition::Silence,
        TimedCondition::FaceUp,
        TimedCondition::AntiMagic,
    ] {
        status.set_condition(
            condition,
            number(input, "NEXT cast condition duration")?.min(999) as u16,
        );
    }
    for kind in Enhancement::ALL {
        let value = signed_number(input, "NEXT cast temporary enhancement")?;
        let turns = number(input, "NEXT cast enhancement duration")?;
        status.set_enhancement(kind, value, turns);
    }
    Ok((status, profile))
}

pub(super) fn read_next_cast_state(mut input: &[u8]) -> Result<(BattleProfile, CastState), String> {
    let (status, profile) = read_cast_status(&mut input)?;
    let mut items = Vec::new();
    let mut item_cards = Vec::new();
    let mut skill_cards = Vec::new();
    let mut beasts = Vec::new();
    for kind in [3, 5, 6] {
        for slot in 0..number(&mut input, "NEXT cast card count")? {
            let card = read_next_cast_card(&mut input, kind, status.level)?;
            match kind {
                3 => {
                    items.push(BattleCard::Item {
                        slot,
                        name: card.selection.name.as_str().into(),
                    });
                    item_cards.push(card);
                }
                5 => skill_cards.push(card),
                _ => beasts.push(card),
            }
        }
    }
    byte(&mut input, "NEXT cast coupon prefix")?;
    let mut coupons = BTreeMap::new();
    let mut coupon_order = Vec::new();
    for _ in 0..number(&mut input, "NEXT cast coupon count")? {
        let name = decode(read_field(&mut input, "NEXT cast coupon name")?)?;
        let value = read_i32(&mut input, "NEXT cast coupon value")?;
        coupon_order.push(name.clone());
        coupons.insert(name, value);
    }
    Ok((
        profile,
        CastState {
            coupons,
            coupon_order,
            status,
            withdrawn: false,
            auto_hold_pockets: Default::default(),
            deck: BattleDeck::default(),
            items,
            item_cards,
            skill_cards,
            beasts,
        },
    ))
}

pub(super) fn read_next_cast_card(
    input: &mut &[u8],
    kind: u8,
    owner_level: u8,
) -> Result<CombatCard, String> {
    let start = *input;
    if take(input, 3, "NEXT cast card header")? != [0x80, 7, kind] {
        return Err("unsupported NEXT cast card header".into());
    }
    read_field(input, "NEXT cast card image")?;
    let name = text(input, "NEXT cast card name")?;
    number(input, "NEXT cast card ID")?;
    let description = text(input, "NEXT cast card description")?.replace("\r\n", "\n");
    let effect = read_card_effect(input, 0)?;
    let rarity = take(input, 2, "NEXT cast card rarity and options")?[0];
    let scenario = text(input, "NEXT cast card scenario")?;
    let author = text(input, "NEXT cast card author")?;
    let authored_by = (!scenario.is_empty() || !author.is_empty()).then_some([scenario, author]);
    let events = read_card_events(input)?;
    byte(input, "NEXT cast card hold flag")?;
    let first = number(input, "NEXT cast card parameter")?;
    let mut owner_enhancements = [0; 3];
    let mut price = 0;
    let (level, uses, limit) = match kind {
        3 => {
            let second = number(input, "NEXT cast card parameter")?;
            price = i64::from(number(input, "NEXT cast item price")?);
            for bonus in &mut owner_enhancements {
                *bonus = signed_number(input, "NEXT cast item owner enhancement")?.clamp(-10, 10);
            }
            let uses = (first != 0
                || second != 0
                || effect.keycodes.iter().any(|key| key == RECYCLE_KEYCODE))
            .then_some(first);
            (0, uses, uses)
        }
        5 => {
            number(input, "NEXT cast card parameter")?;
            byte(input, "NEXT cast card end flag")?;
            let level = ((first >> 1) as i32) ^ -((first & 1) as i32);
            let uses = Some(u32::from(skill_use_limit(owner_level, level)));
            (level, uses, uses)
        }
        6 => {
            byte(input, "NEXT cast card end flag")?;
            owner_enhancements = effect.enhancements;
            (0, (first != 0).then_some(first), None)
        }
        _ => return Err("unsupported NEXT cast card kind".into()),
    };
    Ok(CombatCard {
        identity: Rc::new(()),
        authored_by,
        description,
        selection: CardSelection {
            materials: None,
            wsn: None,
            effect,
            events,
            level,
            skill: kind == 5,
            name,
        },
        uses,
        limit,
        price,
        attached: false,
        saved_attachment: None,
        checkpoint_source: Some(CardSource::Cast {
            kind,
            data: Rc::from(&start[..start.len() - input.len()]),
        }),
        premium: false,
        rarity: Some(rarity),
        owner_enhancements,
    })
}

#[derive(Clone, Copy)]
pub(super) enum Header {
    Area,
    Battle,
    Package,
    Cast,
    Skill,
    Item,
    Beast,
    Info,
}

impl Header {
    fn marker(self) -> &'static [u8] {
        match self {
            Self::Area | Self::Battle => &[0xff, 7],
            Self::Package => &[7, 0, 0, 0],
            Self::Cast => &[0x80, 7, 2],
            Self::Skill => &[0x80, 7, 5],
            Self::Item => &[0x80, 7, 3],
            Self::Beast => &[0x80, 7, 6],
            Self::Info => &[0x80, 7, 4],
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Battle => "battle",
            Self::Package => "package",
            Self::Cast => "cast",
            Self::Skill => "skill",
            Self::Item => "item",
            Self::Beast => "beast",
            Self::Info => "info card",
        }
    }

    pub(super) fn identity(self, input: &mut &[u8]) -> Result<(String, u32), String> {
        if matches!(
            self,
            Self::Cast | Self::Skill | Self::Item | Self::Beast | Self::Info
        ) {
            read_field(input, "NEXT card image")?;
        }
        let name = text(input, "WID name")?;
        let id = number(input, "WID ID")?;
        Ok((name, id))
    }
}

pub(super) struct Wid {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
    pub(super) offset: usize,
}

pub(crate) fn unpack_wid(mut bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(b"WDP\0") {
        return Ok(bytes);
    }
    if bytes.len() < 12 {
        return Err("truncated NEXT WDP header".into());
    }

    // CWXEditor core/cwx/cwl.d: decodeWDP and decodeRC4OfWDP.
    let (header, payload) = bytes.split_at_mut(8);
    let key = &header[4..];
    let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0_u8;
    for i in 0..state.len() {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let mut i = 1_u8;
    j = 0;
    let mut keystream = std::iter::repeat_with(|| {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(usize::from(i), usize::from(j));
        let index = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        state[usize::from(index)]
    })
    .skip(256);
    for byte in payload.iter_mut() {
        *byte ^= keystream.next().unwrap();
    }

    const MAX_WID_SIZE: usize = 64 * 1024 * 1024;
    let size = u32::from_le_bytes(payload[..4].try_into().unwrap()) as usize;
    if size > MAX_WID_SIZE {
        return Err(format!(
            "NEXT WDP expanded size exceeds {MAX_WID_SIZE} bytes"
        ));
    }

    let mut plain = Vec::new();
    let mut compressed = &payload[4..];
    let mut inflater = Decompress::new(false);
    let mut chunk = [0; 8192];
    loop {
        let (before_in, before_out) = (inflater.total_in(), inflater.total_out());
        let status = inflater
            .decompress(compressed, &mut chunk, FlushDecompress::None)
            .map_err(|error| format!("invalid NEXT WDP DEFLATE stream: {error}"))?;
        let consumed = (inflater.total_in() - before_in) as usize;
        let produced = (inflater.total_out() - before_out) as usize;
        if plain.len() + produced > size {
            return Err("NEXT WDP expanded size does not match header".into());
        }
        plain.extend_from_slice(&chunk[..produced]);
        if status == Status::StreamEnd {
            return if plain.len() == size {
                Ok(plain)
            } else {
                Err("NEXT WDP expanded size does not match header".into())
            };
        }
        if consumed == 0 && produced == 0 {
            return Err("truncated NEXT WDP DEFLATE stream".into());
        }
        compressed = &compressed[consumed..];
    }
}

pub(super) fn find_wid(directory: &Path, id: u32, header: Header) -> Result<Wid, String> {
    find_wid_optional(directory, id, header)?
        .ok_or_else(|| format!("no readable NEXT v7 {} with ID {id}", header.label()))
}

pub(super) fn find_wid_optional(
    directory: &Path,
    id: u32,
    header: Header,
) -> Result<Option<Wid>, String> {
    let mut found = None;
    let mut invalid_candidate = None;
    for entry in fs::read_dir(directory).map_err(|error| at(directory, error))? {
        let path = entry.map_err(|error| at(directory, error))?.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            || !path.is_file()
        {
            continue;
        }
        // NEXT uses the same header for areas and battles. CWXEditor
        // distinguishes the two by their numbered filenames.
        let numbered = |prefix: &str| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.split_at_checked(prefix.len()))
                .is_some_and(|(kind, suffix)| {
                    kind.eq_ignore_ascii_case(prefix)
                        && !suffix.is_empty()
                        && suffix.bytes().all(|byte| byte.is_ascii_digit())
                })
        };
        if match header {
            Header::Area => numbered("Battle"),
            Header::Battle => !numbered("Battle"),
            Header::Cast => !numbered("Mate"),
            _ => false,
        } {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| at(&path, error))?;
        let source_digest = crate::debug_trace::source_tracking().then(|| {use sha2::Digest; let hash:[u8;32]=sha2::Sha256::digest(&bytes).into(); hash});
        let bytes = match unpack_wid(bytes) {
            Ok(bytes) => bytes,
            Err(error) => {
                invalid_candidate.get_or_insert_with(|| at(&path, error));
                continue;
            }
        };
        let Some(mut input) = bytes.strip_prefix(header.marker()) else {
            continue;
        };
        let (name, file_id) = match header.identity(&mut input) {
            Ok(identity) => identity,
            Err(error) => {
                invalid_candidate.get_or_insert_with(|| at(&path, error));
                continue;
            }
        };
        if file_id == id {
            if let Some(hash)=source_digest {crate::debug_trace::source_digest(&path,&format!("{}:id:{id}",header.label()),hash);}
            if found.is_some() {
                return Err(format!("duplicate NEXT {} ID {id}", header.label()));
            }
            found = Some(Wid {
                name,
                offset: bytes.len() - input.len(),
                path,
                bytes,
            });
        }
    }
    if let (None, Some(error)) = (&found, invalid_candidate) {
        return Err(format!(
            "no readable NEXT v7 {} with ID {id}; {error}",
            header.label()
        ));
    }
    Ok(found)
}

// CWXEditor core/cwx/cwl.d readEventTree and readCEventTree.
pub(super) fn read_area_events(input: &mut &[u8]) -> Result<Vec<TriggeredEvent>, String> {
    (0..number(input, "area event count")?)
        .map(|_| read_event(input))
        .collect()
}

#[cfg(test)]
fn entry(mut input: &[u8]) -> Result<(Roots, &[u8]), String> {
    let events = read_area_events(&mut input)?;
    let nodes = numeric_event(&events, 1).unwrap_or_default();
    Ok((nodes, input))
}

fn read_triggered(input: &mut &[u8], count: u32, ignition: u32) -> Result<Option<Roots>, String> {
    let mut triggered = None;
    for _ in 0..count {
        let event = read_event(input)?;
        if event.triggers.contains(&(ignition as i32)) && triggered.is_none() {
            triggered = Some(event.roots);
        }
    }
    Ok(triggered)
}

fn read_event(input: &mut &[u8]) -> Result<TriggeredEvent, String> {
    let roots = tree(input)?;
    let mut triggers = Vec::new();
    for _ in 0..number(input, "ignition count")? {
        triggers.push(number(input, "ignition")? as i32);
    }
    let all = byte(input, "keycode matching mode")? != 0;
    let keycodes = text(input, "keycodes")?
        .lines()
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(TriggeredEvent {
        roots,
        triggers,
        all,
        keycodes,
    })
}

pub(super) fn package(wid: &Wid) -> Result<Roots, String> {
    let mut input = &wid.bytes[wid.offset..];
    if number(&mut input, "package event count")? != 1 {
        return Err("unsupported NEXT package event count (expected one)".into());
    }
    tree(&mut input)
}

pub(super) fn tree(input: &mut &[u8]) -> Result<Roots, String> {
    tree_at_depth(input, 0)
}

fn tree_at_depth(input: &mut &[u8], embedded_depth: u8) -> Result<Roots, String> {
    let count = u32::from_le_bytes(take(input, 4, "NEXT event root count")?.try_into().unwrap());
    let count = count
        .checked_sub(0x0700_0000)
        .ok_or("unsupported NEXT event root version")?;
    read_roots(input, embedded_depth, count, MAX_EVENT_TREE_NODES)
}

// WID encodes an ordinary sequential event as nested single-child nodes.
// Bound total structural work instead of rejecting a long sequence as recursion.
const MAX_EVENT_TREE_NODES: usize = crate::scenario::MAX_EVENT_PARSE_WORK;
const EVENT_TREE_BUDGET_ERROR: &str = "NEXT event tree exceeds supported node count";

fn read_roots(
    input: &mut &[u8],
    embedded_depth: u8,
    count: u32,
    mut remaining_nodes: usize,
) -> Result<Roots, String> {
    if count as usize > remaining_nodes {
        return Err(EVENT_TREE_BUDGET_ERROR.into());
    }
    (0..count)
        .map(|_| node(input, embedded_depth, &mut remaining_nodes))
        .collect()
}

pub(crate) fn read_skill(bytes: &[u8]) -> Result<SkillDefinition, String> {
    if bytes.first() == Some(&5) {
        let mut input = bytes;
        let (id, _, _) = crate::cards::read_classic_card_header(&mut input, 5)?
            .ok_or("invalid classic skill header")?;
        let mut input = bytes;
        let card = classic_binary::read_card(&mut input, 5, 1)?;
        if !input.is_empty() || card.selection.name.is_empty() {
            return Err("invalid classic skill record".into());
        }
        let CardSelection {
            effect,
            events,
            level,
            name,
            ..
        } = card.selection;
        return Ok(SkillDefinition {
            id: id as u32,
            name,
            description: card.description,
            keycodes: effect.keycodes.clone(),
            // Classic WIDs can be stored or equipped regardless of whether
            // they were acquired by a scenario or imported from an inn.
            backpack_compatible: true,
            premium: card.premium,
            rarity: card.rarity,
            level,
            self_heal: effect.self_heal,
            effect,
            events,
        });
    }
    // NEXT v7 SkillCard, CWXEditor readEffCard/loadSkill.
    let mut input = bytes
        .strip_prefix(Header::Skill.marker())
        .ok_or("unsupported NEXT skill header")?;
    let (name, id) = Header::Skill.identity(&mut input)?;
    if name.is_empty() {
        return Err("NEXT skill name is empty".into());
    }
    let description = text(&mut input, "NEXT skill description")?.replace("\r\n", "\n");
    let effect = read_card_effect(&mut input, 0)?;
    let keycodes = effect.keycodes.clone();
    let mut self_heal = effect.self_heal;
    if !keycodes.is_empty() {
        self_heal = None;
    }
    let rarity = take(&mut input, 2, "NEXT skill rarity and options")?[0];
    text(&mut input, "NEXT skill scenario")?;
    text(&mut input, "NEXT skill author")?;
    let events = read_card_events(&mut input)?;
    if !events.is_empty() {
        self_heal = None;
    }
    byte(&mut input, "NEXT skill hold flag")?;
    let level = signed_number(&mut input, "NEXT skill level")?;
    number(&mut input, "NEXT skill use limit")?;
    let backpack_compatible = byte(&mut input, "NEXT skill backpack compatibility")? != 0;
    if !input.is_empty() {
        return Err("unexpected data after NEXT skill".into());
    }
    Ok(SkillDefinition {
        id,
        name,
        description,
        keycodes,
        backpack_compatible,
        premium: false,
        rarity: Some(rarity),
        level,
        self_heal,
        effect,
        events,
    })
}

pub(super) fn read_item_header(input: &mut &[u8]) -> Result<(String, u32, String), String> {
    *input = input
        .strip_prefix(Header::Item.marker())
        .ok_or("unsupported NEXT item header")?;
    let (name, id) = Header::Item.identity(input)?;
    // NEXT allows unnamed items used by events through their ID and keycodes.
    let description = text(input, "NEXT item description")?.replace("\r\n", "\n");
    Ok((name, id, description))
}

pub(crate) fn read_item(mut input: &[u8]) -> Result<(String, u32, Vec<String>), String> {
    let (name, id, _) = read_item_header(&mut input)?;
    let effect = read_card_effect(&mut input, 0)?;
    Ok((name, id, effect.keycodes))
}

pub(super) fn read_beast_header(input: &mut &[u8]) -> Result<(String, u32, String), String> {
    *input = input
        .strip_prefix(Header::Beast.marker())
        .ok_or("unsupported NEXT beast header")?;
    let (name, id) = Header::Beast.identity(input)?;
    if name.is_empty() {
        return Err("NEXT beast name is empty".into());
    }
    let description = text(input, "NEXT beast description")?.replace("\r\n", "\n");
    Ok((name, id, description))
}

pub(crate) fn read_beast(input: &[u8]) -> Result<(String, u32), String> {
    let (name, id, _) = read_beast_with_keycodes(input)?;
    Ok((name, id))
}

pub(super) fn read_beast_with_keycodes(
    mut input: &[u8],
) -> Result<(String, u32, Vec<String>), String> {
    let (id, card) = read_beast_record(&mut input, 0)?;
    if !input.is_empty() {
        return Err("unexpected data after NEXT beast".into());
    }
    Ok((card.selection.name, id, card.selection.effect.keycodes))
}

pub(super) fn read_beast_record(
    input: &mut &[u8],
    embedded_depth: u8,
) -> Result<(u32, CombatCard), String> {
    let start = *input;
    let (name, id, description) = read_beast_header(input)?;
    let effect = read_card_effect(input, embedded_depth)?;
    let rarity = take(input, 2, "NEXT beast rarity and options")?[0];
    text(input, "NEXT beast scenario")?;
    text(input, "NEXT beast author")?;
    let events = (0..number(input, "NEXT beast event count")?)
        .map(|_| tree_at_depth(input, embedded_depth))
        .collect::<Result<Vec<_>, _>>()?;
    byte(input, "NEXT beast hold flag")?;
    let uses = number(input, "NEXT beast use limit")?;
    byte(input, "NEXT beast end flag")?;
    let attached = embedded_depth == 0 && uses == 0;
    let uses = (!attached).then_some(uses.max(1));
    let owner_enhancements = effect.enhancements;
    Ok((
        id,
        CombatCard {
            identity: Rc::new(()),
            authored_by: None,
            description,
            selection: CardSelection {
                materials: None,
                wsn: None,
                effect,
                events,
                level: 0,
                skill: false,
                name,
            },
            uses,
            limit: uses,
            price: 0,
            attached,
            saved_attachment: attached
                .then(|| SavedAttachment::Next(Rc::from(&start[..start.len() - input.len()]))),
            checkpoint_source: Some(CardSource::Beast {
                data: Rc::from(&start[..start.len() - input.len()]),
                depth: embedded_depth,
            }),
            premium: false,
            rarity: Some(rarity),
            owner_enhancements,
        },
    ))
}

// NEXT v7 effect-card fields shared by skills, items and beasts through their keycodes.
fn read_card_events(input: &mut &[u8]) -> Result<Vec<Roots>, String> {
    (0..number(input, "NEXT card event count")?)
        .map(|_| tree(input))
        .collect()
}

pub(super) fn read_card_effect(
    input: &mut &[u8],
    embedded_depth: u8,
) -> Result<CardEffect, String> {
    let physical = signed_number(input, "NEXT card physical aptitude")?;
    let mental = signed_number(input, "NEXT card mental aptitude")?;
    let options: [u8; 5] = take(input, 5, "NEXT card target and effect options")?
        .try_into()
        .unwrap();
    let success_rate = signed_number(input, "NEXT card success rate")?;
    let visual = event_effect::EffectVisual::from_binary(byte(input, "NEXT card visual")?);
    let motions = read_motions(input, embedded_depth)?;
    let mut self_heal = match (options, motions.as_slice()) {
        // Non-spell, single target (user), untyped effect, guaranteed success.
        (
            [0, 0, 1, 4, 2],
            [
                Some(AttributedMotion {
                    element: MotionElement::All,
                    motion: CharacterMotion::Heal(amount),
                }),
            ],
        ) => Some(*amount),
        _ => None,
    };
    let mut enhancements = [0; 3];
    for bonus in &mut enhancements {
        *bonus = signed_number(input, "NEXT card enhancement")?.clamp(-10, 10);
        if *bonus != 0 {
            self_heal = None;
        }
    }
    let sound = read_effect_sound(input)?;
    let effect_sound = read_effect_sound(input)?;
    let mut keycodes = Vec::new();
    for _ in 0..number(input, "NEXT card keycode count")? {
        let keycode = text(input, "NEXT card keycode")?;
        if !keycode.is_empty() {
            keycodes.push(keycode);
        }
    }
    Ok(CardEffect {
        auto_hold: false,
        target: options[2],
        all: options[1] != 0,
        spell: options[0] != 0,
        attribute: EffectAttribute::ALL.get(options[3] as usize).copied(),
        check: options[4],
        success_rate,
        physical,
        mental,
        enhancements,
        motions: motions.into_iter().collect(),
        sound,
        effect_sound,
        keycodes,
        self_heal,
        visual,
    })
}

// CWXEditor core/cwx/cwl.d readContent: node properties follow the children.
fn node(
    input: &mut &[u8],
    embedded_depth: u8,
    remaining_nodes: &mut usize,
) -> Result<Rc<Node>, String> {
    struct PendingNode {
        opcode: u8,
        name: String,
        remaining: u32,
        children: Vec<Rc<Node>>,
    }

    let mut pending = Vec::<PendingNode>::new();
    loop {
        if let Some(parent) = pending.last_mut().filter(|parent| parent.remaining == 0) {
            let action = read_action(input, parent.opcode, &parent.name, embedded_depth)?;
            let finished = pending.pop().unwrap();
            let node = Rc::new(Node {
                name: finished.name,
                children: finished.children,
                action,
            });
            if let Some(parent) = pending.last_mut() {
                parent.children.push(node);
            } else {
                return Ok(node);
            }
            continue;
        }

        *remaining_nodes = remaining_nodes
            .checked_sub(1)
            .ok_or(EVENT_TREE_BUDGET_ERROR)?;
        let opcode = byte(input, "NEXT content opcode")?;
        let name = decode(read_field(input, "NEXT content name")?)?;
        let count = u32::from_le_bytes(take(input, 4, "NEXT child count")?.try_into().unwrap());
        let remaining = count
            .checked_sub(70_000)
            .ok_or("unsupported NEXT content version")?;
        if let Some(parent) = pending.last_mut() {
            parent.remaining -= 1;
        }
        pending.push(PendingNode {
            opcode,
            name,
            remaining,
            children: Vec::new(),
        });
    }
}

fn read_action(
    input: &mut &[u8],
    opcode: u8,
    name: &str,
    embedded_depth: u8,
) -> Result<Action, String> {
    let action = match opcode {
        0 => Action::Start,
        1 | 52 => Action::Local {
            target: text(input, "start name")?,
            call: opcode == 52,
            classic: false,
        },
        2 => Action::StartBattle(number(input, "battle ID")?),
        3 => Action::End {
            complete: byte(input, "scenario completion flag")? != 0,
        },
        4 => Action::BadEnd,
        6 => {
            let options = byte(input, "message options")?;
            if options & !0x81 != 0 {
                return Err(format!("unsupported NEXT message options 0x{options:02x}"));
            }
            let portrait = if options & 1 != 0 {
                text(input, "message portrait")?
            } else {
                String::new()
            };
            let message = text(input, "message text")?.replace("\r\n", "\n");
            let columns = if options & 0x80 != 0 {
                number(input, "selection columns")?
            } else {
                1
            };
            Action::Message {
                text: message,
                portrait,
                layers: Vec::new(),
                columns,
                layout: event::MessageLayout::default(),
            }
        }
        7 => Action::Music(text(input, "BGM path")?),
        8 => Action::ChangeBackground(read_backgrounds(input)?),
        9 => Action::Sound(text(input, "sound path")?),
        10 => Action::Wait(signed_number(input, "wait duration")?),
        11 => read_effect(input, embedded_depth)?,
        12 => Action::SelectMember {
            all: byte(input, "member selection includes inactive members")? != 0,
            random: byte(input, "random member selection")? != 0,
            classic: false,
        },
        13 => {
            let level = signed_number(input, "ability check level")?;
            let target = byte(input, "ability check target")?;
            let physical = signed_number(input, "ability check physical trait")?;
            let mental = signed_number(input, "ability check mental trait")?;
            if target <= 6
                && (0..=5).contains(&physical)
                && (1..=5).contains(&mental.unsigned_abs())
            {
                Action::BranchAbility(event::AbilityCheck::new(level, target, physical, mental))
            } else {
                Action::Unsupported("ability check options")
            }
        }
        5 => Action::ChangeArea(number(input, "area ID")?),
        14 => Action::BranchRandom(number(input, "random branch percentage")?),
        15 => Action::BranchFlag(text(input, "flag name")?),
        16 => Action::SetFlag(text(input, "flag name")?, byte(input, "flag value")? != 0),
        17 => Action::BranchStep(text(input, "step name")?),
        18 => Action::SetStep(
            text(input, "step name")?,
            signed_number(input, "step value")?,
        ),
        19 => Action::BranchCast(Some(number(input, "NEXT companion ID")?)),
        20 => Action::BranchItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item branch scope")?,
        },
        22 => Action::BranchInfo(number(input, "NEXT info card ID")?),
        29 => Action::GiveInfo(number(input, "NEXT info card ID")?),
        36 => Action::RemoveInfo(number(input, "NEXT info card ID")?),
        21 => Action::BranchSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill branch scope")?,
        },
        23 | 30 | 37 => Action::BeastCard {
            operation: match opcode {
                23 => CardOperation::Branch,
                30 => CardOperation::Grant,
                _ => CardOperation::Remove,
            },
            id: number(input, "NEXT beast ID")?,
            quantity: number(input, "NEXT beast quantity")?,
            scope: byte(input, "NEXT beast scope")?,
        },
        24 => Action::BranchMoney(number(input, "money threshold")?),
        25 => {
            let name = text(input, "coupon name")?;
            signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            let invert = byte(input, "coupon inversion")? != 0;
            Action::Coupon {
                name,
                scope,
                invert,
            }
        }
        26 | 33 => Action::ChangeCast {
            id: Some(number(input, "NEXT companion ID")?),
            join: opcode == 26,
        },
        27 => Action::GiveItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item grant scope")?,
        },
        28 => Action::GiveSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill grant scope")?,
        },
        31 => Action::ChangeMoney(i64::from(number(input, "money grant")?)),
        32 => {
            let name = text(input, "coupon name")?;
            let value = signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            let invert = byte(input, "coupon condition")? != 0;
            Action::GiveCoupon {
                name,
                value,
                scope,
                invert,
            }
        }
        34 => Action::RemoveItem {
            id: number(input, "NEXT item ID")?,
            quantity: number(input, "NEXT item quantity")?,
            scope: byte(input, "NEXT item removal scope")?,
        },
        35 => Action::RemoveSkill {
            id: number(input, "NEXT skill ID")?,
            quantity: number(input, "NEXT skill quantity")?,
            scope: byte(input, "NEXT skill removal scope")?,
        },
        38 => Action::ChangeMoney(-i64::from(number(input, "money deduction")?)),
        39 => {
            let name = text(input, "coupon name")?;
            signed_number(input, "coupon value")?;
            let scope = byte(input, "coupon scope")?;
            byte(input, "coupon condition")?;
            Action::RemoveCoupon { name, scope }
        }
        40 => read_dialogue(input)?,
        41 => Action::StepUp(text(input, "step name")?),
        42 => Action::StepDown(text(input, "step name")?),
        43 => Action::ToggleFlag(text(input, "flag name")?),
        44 => Action::BranchStepThreshold(
            text(input, "step name")?,
            signed_number(input, "step threshold")?,
        ),
        45 => Action::ElapseTime,
        46 => Action::BranchLevel {
            average: byte(input, "party average level")? != 0,
            minimum: number(input, "level threshold")?,
        },
        47 => Action::BranchStatus {
            status: byte(input, "NEXT branch status")?,
            scope: byte(input, "NEXT status scope")?,
        },
        48 => Action::PartySize(number(input, "party-size threshold")?),
        49 | 50 => Action::PartyVisibility(opcode == 49),
        51 => Action::BreakEffect { consume: true },
        53 | 54 => Action::Package {
            id: number(input, "package ID")?,
            call: opcode == 54,
        },
        55 => Action::BranchArea,
        56 => Action::BranchBattle,
        57 => Action::InnRecord(InnRecordCommand::Branch(InnRecord::CompletionStamp(text(
            input,
            "completion stamp title",
        )?))),
        58 | 59 => Action::InnRecord(InnRecordCommand::Change {
            record: InnRecord::CompletionStamp(text(input, "completion stamp title")?),
            add: opcode == 58,
        }),
        60 => Action::InnRecord(InnRecordCommand::Branch(InnRecord::Gossip(text(
            input,
            "gossip name",
        )?))),
        61 | 62 => Action::InnRecord(InnRecordCommand::Change {
            record: InnRecord::Gossip(text(input, "gossip name")?),
            add: opcode == 61,
        }),
        63 => Action::BranchIsBattle,
        64 => Action::Redisplay,
        65 => Action::CheckFlag(text(input, "flag name")?),
        66 => Action::SubstituteStep {
            source: text(input, "source step name")?,
            destination: text(input, "destination step name")?,
        },
        67 => Action::SubstituteFlag {
            source: text(input, "source flag name")?,
            destination: text(input, "destination flag name")?,
        },
        68 => Action::CompareSteps(
            text(input, "first step name")?,
            text(input, "second step name")?,
        ),
        69 => Action::CompareFlags(
            text(input, "first flag name")?,
            text(input, "second flag name")?,
        ),
        70 => {
            let ranges = byte(input, "NEXT random cast ranges")?;
            let style = byte(input, "NEXT random cast conditions")?;
            let levels = if style & 1 != 0 {
                Some((
                    number(input, "NEXT random cast minimum level")?,
                    number(input, "NEXT random cast maximum level")?,
                ))
            } else {
                None
            };
            let status = (style & 2 != 0)
                .then(|| byte(input, "NEXT random cast status"))
                .transpose()?;
            Action::SelectRandomCast {
                ranges,
                levels,
                status,
            }
        }
        71 => {
            let scope = byte(input, "NEXT keycode scope")?;
            let category = byte(input, "NEXT keycode card category")?;
            let keycode = text(input, "NEXT keycode")?;
            match category {
                0..=3 => Action::BranchKeycode {
                    keycode,
                    scope,
                    category: [
                        KeycodeCategory::All,
                        KeycodeCategory::Skill,
                        KeycodeCategory::Item,
                        KeycodeCategory::Beast,
                    ][usize::from(category)],
                },
                _ => Action::Unsupported("NEXT keycode card category"),
            }
        }
        72 => {
            let name = text(input, "step name")?;
            let value = signed_number(input, "step value")?;
            let comparison = event::StepComparison::read(byte(input, "step comparison")?)?;
            Action::CheckStep {
                name,
                value,
                comparison,
            }
        }
        73 => {
            let comparison = event::read_round_comparison(byte(input, "round comparison")?)?;
            Action::BranchRound {
                reference: i64::from(number(input, "reference round")?),
                comparison,
            }
        }
        74 => {
            let name = text(input, "background cell name")?;
            let options = byte(input, "NEXT background movement options")?;
            let position = (options & 1 != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            let size = (options & 2 != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            Action::MoveBackground {
                name,
                position,
                size,
            }
        }
        75 => Action::RemoveBackground(text(input, "background cell name")?),
        76 => Action::ReplaceBackground(
            text(input, "background cell name")?,
            read_backgrounds(input)?,
        ),
        77 => {
            let group = text(input, "NEXT menu movement group")?;
            let flip = byte(input, "NEXT menu movement animation")? != 0;
            let position = (byte(input, "NEXT menu movement position flag")? != 0)
                .then(|| CoordinateTransform::read(input))
                .transpose()?;
            Action::MoveMenuCards {
                group,
                position,
                flip,
            }
        }
        78 => Action::RestrictOperations(Restrictions(byte(input, "NEXT restrictions")?)),
        _ => return Err(format!("unsupported NEXT content opcode {opcode} ({name})")),
    };
    Ok(action)
}

pub(super) fn menu_cards(input: &mut &[u8]) -> Result<Vec<MenuCard>, String> {
    byte(input, "NEXT card arrangement")?;
    let count = number(input, "NEXT menu card count")?;
    (0..count).map(|_| menu_card(input)).collect()
}

// CWXEditor loadArea and CardWirthPy-Reboot MenuCard.lclick_event (ignition 1).
fn menu_card(input: &mut &[u8]) -> Result<MenuCard, String> {
    if take(input, 3, "NEXT menu card header")? != [0x80, 7, 0] {
        return Err("unsupported NEXT menu card header".into());
    }
    // Binary image fields may end in zero bytes; read the declared size verbatim.
    const IMAGE: &str = "NEXT embedded menu card image";
    let size = usize::try_from(read_i32(input, IMAGE)?)
        .map_err(|_| format!("invalid length for {IMAGE}"))?;
    let embedded = take(input, size, IMAGE)?;
    let name = text(input, "NEXT menu card name")?;
    byte(input, "NEXT menu card options")?;
    let description = text(input, "NEXT menu card description")?.replace("\r\n", "\n");
    let count = number(input, "NEXT menu card event count")?;
    let click = read_triggered(input, count, 1)?.unwrap_or_default();
    let flag = text(input, "NEXT menu card flag")?;
    let scale = number(input, "NEXT menu card scale")?;
    let x = signed_number(input, "NEXT menu card x")?;
    let y = signed_number(input, "NEXT menu card y")?;
    let options = byte(input, "NEXT menu card image options")?;
    let image_path = match options & 0x0f {
        0 => String::new(),
        1 => text(input, "NEXT menu card image path")?,
        2 => {
            byte(input, "NEXT menu card portrait slot")?;
            String::new()
        }
        kind => return Err(format!("unsupported NEXT menu card image type {kind}")),
    };
    // CWXEditor loadArea: explicit file/portrait options take precedence over stored bytes.
    let image = if options & 0x0f == 0 && embedded.len() <= crate::scenario::MAX_IMAGE_BYTES {
        Rc::from(embedded_image_parts(embedded).0)
    } else {
        Rc::from([])
    };
    let group = text(input, "NEXT menu card group")?;
    Ok(MenuCard {
        name,
        description,
        flag,
        image_path,
        image,
        position: MenuPosition { x, y, scale },
        group,
        expand_variables: options & 0x20 != 0,
        click,
    })
}

fn read_effect(input: &mut &[u8], embedded_depth: u8) -> Result<Action, String> {
    let level = signed_number(input, "NEXT effect level")?;
    let options = take(input, 3, "NEXT effect options")?;
    let success_rate = signed_number(input, "NEXT effect success rate")?;
    let sound = read_effect_sound(input)?;
    let visual = event_effect::EffectVisual::from_binary(byte(input, "NEXT effect visual")?);
    let motions = read_motions(input, embedded_depth)?;
    // An empty motion list is legal: an authored effect can be presentation-only.
    // Keep the original target, check, sound and visual; reject unknown motions as before.
    if matches!(options, [0..=3, 0..=4, 0..=2]) {
        if let Some(motions) = motions.into_iter().collect() {
            let check = (options[2] != 2).then_some(EffectCheck {
                resistance: options[2] == 1,
                level,
                success_rate,
                aptitude: 6,
            });
            return Ok(Action::CharacterEffect {
                target: EffectTarget::ALL[options[0] as usize],
                motions,
                sound,
                check,
                attribute: EffectAttribute::ALL[options[1] as usize],
                visual,
            });
        }
    }
    Ok(Action::Unsupported("character effect"))
}

fn read_effect_sound(input: &mut &[u8]) -> Result<Option<EffectSound>, String> {
    match byte(input, "NEXT effect sound type")? {
        0 => {}
        1 => {
            let path = text(input, "NEXT effect sound path")?;
            if !matches!(path.as_str(), "" | "（なし）" | "（なし）.wav") {
                return Ok(Some(EffectSound::Path(path)));
            }
        }
        2 => {
            let length = number(input, "NEXT embedded sound size")? as usize;
            let data = take(input, length, "NEXT embedded sound")?;
            if !data.is_empty() {
                return Ok(Some(EffectSound::Embedded(Rc::from(data))));
            }
        }
        kind => return Err(format!("unsupported NEXT effect sound type {kind}")),
    }
    Ok(None)
}

fn read_motions(
    input: &mut &[u8],
    embedded_depth: u8,
) -> Result<Vec<Option<AttributedMotion>>, String> {
    let count = number(input, "NEXT effect motion count")?;
    read_motion_records(input, count, embedded_depth, None, false)
}

pub(super) fn read_motion_records(
    input: &mut &[u8],
    count: u32,
    embedded_depth: u8,
    mut classic_budget: Option<&mut event::ClassicBudget>,
    legacy_classic: bool,
) -> Result<Vec<Option<AttributedMotion>>, String> {
    let mut motions = Vec::new();
    for _ in 0..count {
        let kind = byte(input, "NEXT motion kind")?;
        if kind == 8 {
            let size = if legacy_classic { 1 } else { 6 };
            let options = take(input, size, "summon motion options")?;
            let element = MotionElement::ALL.get(options[size - 1] as usize).copied();
            let count = u32::from_le_bytes(
                take(input, 4, "NEXT embedded beast count")?
                    .try_into()
                    .unwrap(),
            );
            let mut cards = Vec::new();
            for _ in 0..count {
                if embedded_depth >= 16 {
                    return Err("NEXT embedded beast cards exceed supported depth".into());
                }
                let card = if let Some(budget) = classic_budget.as_deref_mut() {
                    classic_binary::read_card_with_budget(input, 6, 1, embedded_depth + 1, budget)?
                } else {
                    read_beast_record(input, embedded_depth + 1)?.1
                };
                cards.push(card);
            }
            motions.push(element.map(|element| AttributedMotion {
                element,
                motion: CharacterMotion::Summon(cards.into()),
            }));
            continue;
        }
        let size = if legacy_classic { 2 } else { 7 };
        let options = take(input, size, "motion options")?;
        let [element_index, subtype] = options[size - 2..] else {
            unreachable!()
        };
        let size = match kind {
            0 | 1 => 5,
            2 | 6 | 7 => 0,
            3 | 4 => 4,
            5 => 8,
            _ => return Err(format!("unsupported NEXT motion kind {kind}")),
        };
        let mut legacy_properties = [0; 8];
        let properties = if legacy_classic && matches!(kind, 3..=5) {
            let stored = take(input, size - 4, "classic motion properties")?;
            legacy_properties[..size - 4].copy_from_slice(stored);
            legacy_properties[size - 4..size].copy_from_slice(&10_u32.to_le_bytes());
            &legacy_properties[..size]
        } else {
            take(input, size, "motion properties")?
        };
        let motion = match (kind, subtype, properties) {
            (0, action @ 0..=2, [mode @ (0 | 1), amount @ ..]) => {
                let amount = u32::from_le_bytes(amount.try_into().unwrap());
                Some(if *mode == 0 {
                    CharacterMotion::LevelRatio { action, amount }
                } else {
                    life_motion(action, amount)
                })
            }
            (0, 0, [2, ..]) => Some(CharacterMotion::FullHeal),
            (0, action @ 1..=2, [2, ..]) => Some(CharacterMotion::FullDamage {
                absorb: action == 2,
            }),
            (1, action @ 0..=3, [0, amount @ ..]) => Some(CharacterMotion::LevelRatioCondition {
                action,
                amount: i32::from_le_bytes(amount.try_into().unwrap()),
            }),
            (1, action @ 0..=3, [mode @ (1 | 2), amount @ ..]) => {
                let amount = if *mode == 2 {
                    40
                } else {
                    i32::from_le_bytes(amount.try_into().unwrap()).clamp(0, 40)
                };
                Some(condition_motion(action, amount))
            }
            (2, 0, _) => Some(CharacterMotion::RestoreSkills),
            (2, 1, _) => Some(CharacterMotion::LoseSkills),
            (3, kind @ 0..=4, turns) => Some(CharacterMotion::Status(StatusMotion::Mentality(
                read_mentality(kind),
                i32::from_le_bytes(turns.try_into().unwrap()).clamp(1, 999) as u16,
            ))),
            (3, 5, _) => Some(CharacterMotion::Status(StatusMotion::Mentality(None, 0))),
            (4, action @ 0..=7, turns) => {
                let condition = match action / 2 {
                    0 => TimedCondition::Bind,
                    1 => TimedCondition::Silence,
                    2 => TimedCondition::FaceUp,
                    _ => TimedCondition::AntiMagic,
                };
                let turns = if action % 2 == 0 {
                    i32::from_le_bytes(turns.try_into().unwrap()).clamp(1, 999) as u16
                } else {
                    0
                };
                Some(CharacterMotion::Status(StatusMotion::Timed(
                    condition, turns,
                )))
            }
            (5, kind @ 0..=3, bytes) => Some(CharacterMotion::Enhance(
                Enhancement::ALL[kind as usize],
                i32::from_le_bytes(bytes[..4].try_into().unwrap()),
                u32::from_le_bytes(bytes[4..].try_into().unwrap()),
            )),
            (6, 0, _) => Some(CharacterMotion::VanishTarget),
            (6, 1, _) => Some(CharacterMotion::DiscardHand),
            (7, card @ 0..=6, _) => {
                Some(CharacterMotion::DealCard(NextDraw::Action(if card == 6 {
                    -1
                } else {
                    card as i8 + 1
                })))
            }
            (7, 7, _) => Some(CharacterMotion::DealCard(NextDraw::Skill)),
            (7, 8, _) => Some(CharacterMotion::CancelAction),
            (6, 2, _) => Some(CharacterMotion::DismissSummons),
            _ => None,
        };
        let element = MotionElement::ALL.get(element_index as usize).copied();
        motions.push(
            element
                .zip(motion)
                .map(|(element, motion)| AttributedMotion { element, motion }),
        );
    }
    Ok(motions)
}

// CWXEditor readContent (40): candidate lines are stored in priority order.
fn read_dialogue(input: &mut &[u8]) -> Result<Action, String> {
    let speaker = byte(input, "NEXT dialogue speaker")?;
    let speaker = match speaker {
        0 | 255 => Some(DialogueSpeaker::Selected),
        1 => Some(DialogueSpeaker::Random),
        2 => Some(DialogueSpeaker::Unselected),
        3 => {
            let mut initial = 0;
            let mut weights = Vec::new();
            for index in 0..number(input, "NEXT dialogue speaker coupon count")? {
                let name = text(input, "NEXT dialogue speaker coupon")?;
                let value = signed_number(input, "NEXT dialogue speaker coupon value")?;
                if index == 0 && name.is_empty() {
                    initial = value;
                } else {
                    weights.push((name, value));
                }
            }
            Some(DialogueSpeaker::Rated { initial, weights })
        }
        _ => None,
    };
    let mut lines = Vec::new();
    for _ in 0..number(input, "NEXT dialogue count")? {
        let coupons = text(input, "NEXT dialogue required coupons")?;
        let text = text(input, "NEXT dialogue text")?;
        lines.push(DialogueLine::new(&coupons, text));
    }
    let options = byte(input, "NEXT dialogue options")?;
    let columns = if options & 2 != 0 {
        u32::from(byte(input, "NEXT dialogue choice columns")?)
    } else {
        1
    };
    Ok(match speaker {
        Some(speaker) if options & !3 == 0 => Action::Dialogue {
            speaker,
            lines,
            columns,
            select_speaker: options & 1 != 0,
            layout: event::MessageLayout::default(),
        },
        Some(_) => Action::Unsupported("character dialogue options"),
        None => Action::Unsupported("character dialogue speaker"),
    })
}

pub(super) fn byte(input: &mut &[u8], label: &str) -> Result<u8, String> {
    Ok(take(input, 1, label)?[0])
}

fn fixed_number(input: &mut &[u8], label: &str) -> Result<u32, String> {
    Ok(u32::from_le_bytes(
        take(input, 4, label)?.try_into().unwrap(),
    ))
}

// NEXT compact integer (CWXEditor core/cwx/binary.d readExInt).
pub(crate) fn number(input: &mut &[u8], label: &str) -> Result<u32, String> {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let b = byte(input, label)?;
        if shift == 28 && b > 0x0f {
            return Err(format!("invalid NEXT compact integer for {label}"));
        }
        value |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(format!("invalid NEXT compact integer for {label}"))
}

pub(crate) fn signed_number(input: &mut &[u8], label: &str) -> Result<i32, String> {
    let bits = number(input, label)?;
    Ok(((bits >> 1) as i32) ^ -((bits & 1) as i32))
}

pub(crate) fn text(input: &mut &[u8], label: &str) -> Result<String, String> {
    let len = number(input, label)? as usize;
    let bytes = take(input, len, label)?;
    decode(bytes.strip_suffix(&[0]).unwrap_or(bytes))
}

impl Area {
    pub(super) fn load(directory: &Path, id: u32) -> Result<(Rc<Self>, Roots), String> {
        Self::read(id, find_wid(directory, id, Header::Area)?)
    }

    pub(super) fn load_optional(
        directory: &Path,
        id: u32,
    ) -> Result<Option<(Rc<Self>, Roots)>, String> {
        find_wid_optional(directory, id, Header::Area)?
            .map(|wid| Self::read(id, wid))
            .transpose()
    }

    pub(super) fn read(id: u32, wid: Wid) -> Result<(Rc<Self>, Roots), String> {
        let mut layout = &wid.bytes[wid.offset..];
        let events = read_area_events(&mut layout).map_err(|error| at(&wid.path, error))?;
        let entry = numeric_event(&events, 1).unwrap_or_default();
        let auto_arrange = layout.first() == Some(&0);
        let cards = menu_cards(&mut layout);
        let backgrounds = if cards.is_ok() {
            read_backgrounds(&mut layout).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok((
            Rc::new(Self {
                id,
                path: wid.path,
                cards,
                field_menu_events: Default::default(),
                auto_arrange,
                backgrounds,
                events,
            }),
            entry,
        ))
    }

    pub(super) fn cards(&self) -> Result<&[MenuCard], String> {
        self.cards.as_deref().map_err(|error| at(&self.path, error))
    }
}

impl Battle {
    pub(super) fn load(directory: &Path, id: u32) -> Result<(Rc<Self>, Roots), String> {
        let wid = find_wid(directory, id, Header::Battle)?;
        Self::read(directory, id, &wid).map_err(|error| at(&wid.path, error))
    }

    // CWXEditor loadBattle, v7. Enemy events use a fixed-width event count.
    pub(super) fn read(directory: &Path, id: u32, wid: &Wid) -> Result<(Rc<Self>, Roots), String> {
        let mut input = &wid.bytes[wid.offset..];
        let count = number(&mut input, "battle event count")?;
        let mut events = Vec::new();
        for _ in 0..count {
            events.push(read_event(&mut input)?);
        }
        let opening = numeric_event(&events, 5).unwrap_or_default();
        let auto_arrange = byte(&mut input, "battle card arrangement")? == 0;
        let count = number(&mut input, "enemy count")?;
        let mut enemies = Vec::new();
        let mut cast_names = std::collections::HashMap::new();
        for _ in 0..count {
            let cast_id = number(&mut input, "enemy cast ID")?;
            let event_count = fixed_number(&mut input, "enemy event count")?;
            let mut card_events = Vec::new();
            for _ in 0..event_count {
                card_events.push(read_event(&mut input)?);
            }
            let flag = decode(read_field(&mut input, "enemy flag")?)?;
            let scale = fixed_number(&mut input, "enemy scale")?;
            let x = read_i32(&mut input, "enemy x")?;
            let y = read_i32(&mut input, "enemy y")?;
            let options = byte(&mut input, "enemy options")?;
            let portrait_slot = if options & 2 != 0 {
                byte(&mut input, "enemy portrait slot")?.checked_sub(1)
            } else {
                None
            };
            let (cast_name, initial_status, profile, image) = match cast_names.entry(cast_id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let cast = find_wid(directory, cast_id, Header::Cast)?;
                    let (status, profile) = read_cast_status(&mut &cast.bytes[cast.offset..])
                        .map_err(|error| at(&cast.path, error))?;
                    let image = read_cast_image(&cast.bytes[Header::Cast.marker().len()..])?;
                    entry.insert((cast.name, status, profile, image))
                }
            };
            let name = if options & 4 != 0 {
                text(&mut input, "enemy display name")?
            } else {
                cast_name.clone()
            };
            enemies.push(Enemy {
                auto_actions: [true; 9],
                layer: None,
                group: String::new(),
                dealing_speed: None,
                cast_id,
                name,
                flag,
                scale,
                x,
                y,
                portrait_slot,
                image: Rc::clone(image),
                image_layers: Vec::new(),
                initial_status: initial_status.clone(),
                profile: *profile,
                events: card_events,
                classic_state: None,
            });
        }
        let music = text(&mut input, "battle music")?;
        Ok((
            Rc::new(Self {
                id,
                name: wid.name.clone(),
                path: wid.path.clone(),
                music: BattleMusic::Legacy(music),
                can_escape: true,
                auto_arrange,
                enemies,
                events,
            }),
            opening,
        ))
    }
}

impl ItemUse {
    pub(super) fn read(mut input: &[u8]) -> Result<Self, String> {
        read_item_header(&mut input)?;
        let effect = read_card_effect(&mut input, 0)?;
        let rarity = take(&mut input, 2, "NEXT item rarity and options")?[0];
        text(&mut input, "NEXT item scenario")?;
        text(&mut input, "NEXT item author")?;
        let events = read_card_events(&mut input)?;
        byte(&mut input, "NEXT item hold flag")?;
        let uses = number(&mut input, "NEXT item uses")?;
        let max_uses = number(&mut input, "NEXT item maximum uses")?;
        let price = i64::from(number(&mut input, "NEXT item price")?);
        let mut owner_enhancements = [0; 3];
        for bonus in &mut owner_enhancements {
            *bonus = signed_number(&mut input, "NEXT item owner enhancement")?.clamp(-10, 10);
        }
        if !input.is_empty() {
            return Err("unexpected data after NEXT item".into());
        }
        let recycle = effect.keycodes.iter().any(|code| code == RECYCLE_KEYCODE);
        Ok(Self {
            initial_uses: (uses != 0 || max_uses != 0 || recycle).then_some(uses),
            max_uses,
            price,
            recycle,
            premium: rarity == 2,
            rarity: Some(rarity),
            effect,
            events,
            owner_enhancements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_wdp_and_rejects_incomplete_streams_or_wrong_sizes() {
        // Raw DEFLATE of the synthetic payload below, wrapped in WDP with key Test.
        let packed = [
            0x57, 0x44, 0x50, 0x00, 0x54, 0x65, 0x73, 0x74, 0x51, 0x4d, 0xa3, 0xc5, 0x4e, 0x91,
            0xf7, 0xa8, 0x6b, 0xe7, 0x2c, 0x29, 0xfa, 0xf7, 0xa9, 0xb5, 0xc2, 0xc4, 0x76, 0xd8,
            0xdd, 0x68, 0xeb, 0x96, 0x79, 0x78,
        ];
        let plain = b"\x07\x00\x00\x00\x0dSyntheticCase\x01\x00";
        assert_eq!(unpack_wid(packed.to_vec()).unwrap(), plain);
        assert_eq!(unpack_wid(plain.to_vec()).unwrap(), plain);
        for length in 4..packed.len() {
            assert!(unpack_wid(packed[..length].to_vec()).is_err(), "{length}");
        }
        for changed_bit in [0, 7, 31] {
            let mut altered = packed;
            altered[8 + changed_bit / 8] ^= 1 << (changed_bit % 8);
            assert!(unpack_wid(altered.to_vec()).is_err());
        }
    }

    #[test]
    fn parses_long_next_event_chain_and_bounds_all_roots() {
        let header = |children: u32| {
            let mut bytes = vec![0];
            bytes.extend(0_u32.to_le_bytes());
            bytes.extend((70_000 + children).to_le_bytes());
            bytes
        };
        // A long opening sequence and its short sibling root share one input budget.
        let mut bytes = header(1).repeat(MAX_EVENT_TREE_NODES - 2);
        bytes.extend(header(0));
        bytes.extend(header(0));
        let mut input = bytes.as_slice();
        let roots = read_roots(&mut input, 0, 2, MAX_EVENT_TREE_NODES).unwrap();
        assert!(input.is_empty());
        let mut count = 1;
        let mut node = &roots[0];
        while let [child] = node.children.as_slice() {
            count += 1;
            node = child;
        }
        assert_eq!(count, MAX_EVENT_TREE_NODES - 1);
        assert!(roots[1].children.is_empty());
        drop(roots);
        assert_eq!(
            read_roots(&mut bytes.as_slice(), 0, 2, MAX_EVENT_TREE_NODES - 1)
                .err()
                .as_deref(),
            Some(EVENT_TREE_BUDGET_ERROR)
        );
    }

    #[test]
    fn reads_next_entry_message_and_matching_ignition() {
        let mut bytes = vec![1, 1, 0, 0, 7, 6, 0, 0, 0, 0];
        bytes.extend(70_000_u32.to_le_bytes());
        bytes.extend([0, 4, b'a', b'\r', b'\n', b'b', 1, 1, 0, 0]);
        let (nodes, _) = entry(&bytes).unwrap();
        let mut preview = EventState {
            wsn_files: None,
            wsn_identity: None,
            party_environment: Default::default(),
            scenario_ignition: false,
            wsn_variables: HashMap::new(),
            summary: PathBuf::from("Summary.wsm"),
            title: String::new(),
            directory: PathBuf::from("."),
            party_size: 2,
            member_names: None,
            selected: None,
            battle: None,
            enemy_states: HashMap::new(),
            battle_decks: Vec::new(),
            battle_round: BattleRound::default(),
            card_activation: None,
            wsn_selected_card: None,
            wsn_card_layout: Default::default(),
            effect_targets: None,
            party_beasts: HashMap::new(),
            field_card_report: None,
            music: String::new(),
            wsn_music: Default::default(),
            audio: Vec::new(),
            variables: None,
            classic: false,
            classic_steps: Ok(HashMap::new()),
            classic_compatibility: event::ClassicCompatibility::default(),
            classic_packages: Default::default(),
            classic_companions: Companions::default(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            yield_waits: false,
            capture_stage: false,
            captures: Default::default(),
            waits_ms: Vec::new(),
            backgrounds: Vec::new(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: true,
            info_cards: Vec::new(),
            inn_state: InnState::new(0),
            status: Vec::new(),
        };
        let area = Area {
            id: 1,
            path: PathBuf::from("Area1.wid"),
            cards: Ok(Vec::new()),
            field_menu_events: Default::default(),
            auto_arrange: true,
            backgrounds: Vec::new(),
            events: Vec::new(),
        };
        let Outcome::Message(_, message) = preview
            .walk(
                &mut vec![Frame::entry(nodes)],
                &area,
                &mut Default::default(),
            )
            .unwrap()
        else {
            panic!("expected an opening message");
        };
        assert_eq!(message["message"], "a\nb");
        assert_eq!(message["choices"][0]["label"], "OK");
        // Ordinary generated scenario event: many local links, but no caller frames.
        let roots: Roots = (0..=80)
            .map(|i| {
                Rc::new(Node {
                    name: i.to_string(),
                    children: vec![],
                    action: if i == 80 {
                        Action::Start
                    } else {
                        Action::Local {
                            target: (i + 1).to_string(),
                            call: false,
                            classic: false,
                        }
                    },
                })
            })
            .collect();
        for yield_waits in [false, true] {
            preview.yield_waits = yield_waits;
            let mut frame = Frame::entry(Rc::clone(&roots));
            frame.depth = 63; // saved by an older engine after many tail transfers
            let mut work = crate::script_wait::Work::default();
            assert!(preview.walk(&mut vec![frame], &area, &mut work).is_ok());
            assert_eq!(work.actions, 81);

            // The same ordinary event must respect the current action budget in either mode.
            work.actions = crate::script_wait::EVENT_ACTION_LIMIT;
            let Err(error) =
                preview.walk(&mut vec![Frame::entry(Rc::clone(&roots))], &area, &mut work)
            else {
                panic!("expected the action budget to be enforced");
            };
            assert_eq!(error, "NEXT event exceeds supported action count");
        }

        for length in 0..bytes.len() {
            assert!(entry(&bytes[..length]).is_err());
        }
    }

    #[test]
    fn next_item_can_have_an_empty_name() {
        let mut input = &b"\x80\x07\x03\0\0\0\0\x01\0\x4c\x01\0"[..];
        let (name, id, description) = read_item_header(&mut input).unwrap();
        assert_eq!((name, id, description), (String::new(), 76, String::new()));
    }

    #[test]
    fn next_local_targets_match_start_names_with_optional_nul() {
        for opcode in [1, 52] {
            for bytes in [&b"\x03abc"[..], &b"\x04abc\0"[..]] {
                let mut input = bytes;
                let Action::Local { target, call, .. } =
                    read_action(&mut input, opcode, "", 0).unwrap()
                else {
                    panic!("expected local action");
                };
                assert_eq!(target, "abc");
                assert_eq!(call, opcode == 52);
                assert!(input.is_empty());
            }
        }
    }

    #[test]
    fn reads_bounded_compact_unsigned_integers() {
        assert_eq!(number(&mut [0xe6, 0x01].as_slice(), "test").unwrap(), 230);
        assert_eq!(
            number(&mut [0xff, 0xff, 0xff, 0xff, 0x0f].as_slice(), "test").unwrap(),
            u32::MAX
        );
        assert!(number(&mut [0xff, 0xff, 0xff, 0xff, 0x10].as_slice(), "test").is_err());
    }
}
