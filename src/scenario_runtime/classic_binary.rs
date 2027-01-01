//! Readers for Classic binary areas, battles, cards, and party data.

use super::event_actions::event_roots;
use super::*;

pub(super) fn read_area_events(path: &Path) -> Result<Vec<TriggeredEvent>, String> {
    let bytes = fs::read(path).map_err(|error| at(path, error))?;
    if crate::debug_trace::source_tracking(){crate::debug_trace::source_loaded(path,"classic_area_reread",&bytes);}
    let mut input = bytes.as_slice();
    take(&mut input, 5, "classic area header")?;
    read_field(&mut input, "classic area name")?;
    unsigned(&mut input, "classic area ID")?;
    read_events(&mut input)
}

pub(super) fn read_field_menu_events(path: &Path) -> Result<Vec<FieldMenuEvents>, String> {
    let bytes = fs::read(path).map_err(|error| at(path, error))?;
    if crate::debug_trace::source_tracking(){crate::debug_trace::source_loaded(path,"classic_area_reread",&bytes);}
    let mut input = bytes.as_slice();
    take(&mut input, 5, "classic area header")?;
    read_field(&mut input, "classic area name")?;
    unsigned(&mut input, "classic area ID")?;
    read_events(&mut input)?;
    field_menu_events(input)
}

pub(super) fn field_menu_events(mut input: &[u8]) -> Result<Vec<FieldMenuEvents>, String> {
    byte(&mut input, "menu card spread")?;
    let count = unsigned(&mut input, "menu card count")?;
    let mut cards = Vec::new();
    for _ in 0..count {
        byte(&mut input, "menu card header")?;
        let size = unsigned(&mut input, "menu card image length")?;
        take(&mut input, size as usize, "menu card image")?;
        read_field(&mut input, "menu card name")?;
        take(&mut input, 4, "menu card reserved field")?;
        read_field(&mut input, "menu card description")?;
        let events = read_events(&mut input)?;
        let flag = classic_text(&mut input, "menu card flag")?;
        take(&mut input, 12, "menu card placement")?;
        read_field(&mut input, "menu card image path")?;
        cards.push(FieldMenuEvents { flag, events });
    }
    Ok(cards)
}

pub(super) fn read_battle(directory: &Path, id: u32) -> Result<Battle, String> {
    let wid = find_wid(directory, id, 1)?;
    read_battle_record(directory, id, &wid).map_err(|error| at(&wid.path, error))
}

fn read_battle_record(directory: &Path, id: u32, wid: &Wid) -> Result<Battle, String> {
    let input = &mut &wid.bytes[wid.offset..];
    let events = read_events(input)?;
    let auto_arrange = byte(input, "classic enemy arrangement")? == 0;
    let mut enemies = Vec::new();
    let mut casts = HashMap::new();
    for _ in 0..unsigned(input, "classic enemy count")? {
        let cast_id = unsigned(input, "classic cast ID")?;
        let events = read_events(input)?;
        let flag = classic_text(input, "classic enemy flag")?;
        let scale = unsigned(input, "classic enemy scale")?;
        let x = read_i32(input, "classic enemy x")?;
        let y = read_i32(input, "classic enemy y")?;
        byte(input, "classic enemy escape flag")?;
        let (name, profile, state, image) = match casts.entry(cast_id) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let cast = find_wid(directory, cast_id, 2)?;
                let (profile, state) = read_cast(&mut &cast.bytes[cast.offset..])
                    .map_err(|error| at(&cast.path, error))?;
                let image = read_cast_image(&cast.bytes[1..])?;
                entry.insert((cast.name, profile, state, image))
            }
        };
        enemies.push(Enemy {
            auto_actions: [true; 9],
            layer: None,
            group: String::new(),
            dealing_speed: None,
            cast_id,
            name: name.clone(),
            flag,
            scale,
            x,
            y,
            portrait_slot: None,
            image: Rc::clone(image),
            image_layers: Vec::new(),
            initial_status: state.status.clone(),
            profile: *profile,
            events,
            classic_state: Some(state.clone()),
        });
    }
    let music = classic_text(input, "classic battle music")?;
    Ok(Battle {
        id,
        name: wid.name.clone(),
        path: wid.path.clone(),
        music: BattleMusic::Legacy(music),
        can_escape: true,
        auto_arrange,
        enemies,
        events,
    })
}

fn find_wid(directory: &Path, id: u32, kind: u8) -> Result<Wid, String> {
    find_wid_optional(directory, id, kind)?
        .ok_or_else(|| format!("no readable classic v4 WID kind {kind} with ID {id}"))
}

pub(super) fn find_wid_optional(
    directory: &Path,
    id: u32,
    kind: u8,
) -> Result<Option<Wid>, String> {
    let mut found = None;
    for entry in fs::read_dir(directory).map_err(|error| at(directory, error))? {
        let path = entry.map_err(|error| at(directory, error))?.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            || !path.is_file()
        {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| at(&path, error))?;
        let matches_kind = if kind == 4 {
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            // Classic type 4 also covers packages and cast cards in some scenarios.
            match bytes.first() {
                Some(4) => !name.starts_with("package") && !name.starts_with("mate"),
                Some(6) => name.starts_with("info"),
                _ => false,
            }
        } else {
            bytes.first() == Some(&kind)
        };
        if !matches_kind {
            continue;
        }
        let mut input = &bytes[1..];
        if kind == 1 {
            if input.first() == Some(&b'B') {
                continue;
            }
            take(&mut input, 4, "classic battle header")?;
        } else {
            read_field(&mut input, "classic card image")?;
        }
        let name = classic_text(&mut input, "classic card name")?;
        let stored_id = unsigned(&mut input, "classic WID ID")?;
        let card_id = match stored_id {
            0..=19999 if kind == 4 => Some(stored_id),
            20000..=39999 if kind == 4 => Some(stored_id - 20000),
            _ => stored_id.checked_sub(40000),
        };
        if card_id != Some(id) {
            continue;
        }
        if found.is_some() {
            return Err(format!("duplicate classic WID kind {kind} ID {id}"));
        }
        found = Some(Wid {
            name,
            path,
            offset: bytes.len() - input.len(),
            bytes,
        });
    }
    Ok(found)
}

fn read_traits(input: &mut &[u8]) -> Result<[u8; 2], String> {
    let bits = take(input, 10, "classic traits")?;
    let flags = |bits: &[u8]| {
        bits.iter()
            .enumerate()
            .fold(0, |value, (bit, &set)| value | (u8::from(set != 0) << bit))
    };
    Ok([flags(&bits[..8]), flags(&bits[8..])])
}

pub(super) fn read_cast(input: &mut &[u8]) -> Result<(BattleProfile, CastState), String> {
    let traits = read_traits(input)?;
    let level = unsigned(input, "classic cast level")?.clamp(1, 255) as u8;
    unsigned(input, "classic cast money")?;
    read_field(input, "classic cast description")?;
    let hp = unsigned(input, "classic cast life")?;
    let max_hp = unsigned(input, "classic cast maximum life")?;
    let paralysis = unsigned(input, "classic cast paralysis")?;
    let poison = unsigned(input, "classic cast poison")?;
    let profile = BattleProfile::read_numbers(input, traits, read_i32, |input, label| {
        Ok(read_i32(input, label)?.clamp(0, 65_536) as u32)
    })?;
    let mut status = MemberStatus::for_cast(level, hp, max_hp, poison);
    status.change_paralysis(paralysis.min(40) as i32);
    let mentality = byte(input, "classic cast mentality")?
        .checked_sub(1)
        .and_then(read_mentality);
    status.set_mentality(
        mentality,
        unsigned(input, "classic mentality duration")?.min(999) as u16,
    );
    for condition in [
        TimedCondition::Bind,
        TimedCondition::Silence,
        TimedCondition::FaceUp,
        TimedCondition::AntiMagic,
    ] {
        status.set_condition(
            condition,
            unsigned(input, "classic condition duration")?.min(999) as u16,
        );
    }
    for enhancement in Enhancement::ALL {
        status.set_enhancement(
            enhancement,
            read_i32(input, "classic enhancement")?,
            unsigned(input, "classic enhancement duration")?,
        );
    }
    let item_cards = read_cards(input, 3, level)?;
    let skill_cards = read_cards(input, 5, level)?;
    let beasts = read_cards(input, 6, level)?;
    let mut coupons = BTreeMap::new();
    let mut coupon_order = Vec::new();
    for _ in 0..unsigned(input, "classic coupon count")? {
        let name = classic_text(input, "classic coupon name")?;
        let value = read_i32(input, "classic coupon value")?;
        coupon_order.push(name.clone());
        coupons.insert(name, value);
    }
    let items = item_cards
        .iter()
        .enumerate()
        .map(|(slot, card)| BattleCard::Item {
            slot: slot as u32,
            name: card.selection.name.as_str().into(),
        })
        .collect();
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

#[cfg(test)]
mod classic_cast_compatibility {
    use super::*;

    #[test]
    fn negative_classic_agility_is_clamped_without_rejecting_the_cast() {
        let mut bytes = vec![0; 10];
        let put = |buf: &mut Vec<u8>, values: &[i32]| {
            buf.extend(values.iter().flat_map(|n| n.to_le_bytes()));
        };
        put(&mut bytes, &[1, 0, 0, 10, 10, 0, 0]); // level, money, description, HP, ailments
        put(&mut bytes, &[0, 0, 0, 4, -256, 3, 2, 5, 6, 0, 0, 0, 0, 0]);
        bytes.push(0); // mentality
        put(&mut bytes, &[0; 5]); // duration and conditions
        for _ in Enhancement::ALL {
            put(&mut bytes, &[0, 0]);
        }
        put(&mut bytes, &[0; 4]); // items, skills, beasts and coupons
        let mut input = bytes.as_slice();
        let (profile, _) = read_cast(&mut input).unwrap();
        assert!(input.is_empty());
        assert_eq!(profile.aptitude(0, 0), 4);
        assert_eq!(profile.aptitude(1, 0), 0);
        assert_eq!(profile.aptitude(2, 0), 3);
    }
}

pub(crate) fn import_classic_party_profiles(path: &Path, party: &mut Party) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|error| at(path, error))?;
    let saved = read_inn_party(&bytes, None).map_err(|error| at(path, error))?;
    let name = saved.name;
    let imported = saved.members;
    if let Some(members) = &mut party.members {
        if !members
            .iter()
            .map(|member| (&member.name, member.level))
            .eq(imported.iter().map(|member| (&member.name, member.level)))
        {
            return Err(at(
                path,
                "classic profiles do not match the registered party in order, name and level",
            ));
        }
        for (member, imported) in members.iter_mut().zip(imported) {
            member.source_profile = imported.source_profile;
            member.aptitudes = imported.aptitudes;
            member.classic_attachments = imported.classic_attachments;
        }
    } else {
        party.members = Some(imported);
    }
    party.name = Some(name).filter(|name| !name.is_empty());
    Ok(())
}

pub(crate) struct InnParty {
    pub name: String,
    pub members: Vec<Member>,
    pub money: u32,
    pub bag: Vec<(String, u32)>,
}

pub(crate) fn read_inn_party(mut input: &[u8], origin: Option<&Path>) -> Result<InnParty, String> {
    let input = &mut input;
    let header = byte(input, "classic party size")?;
    if !(31..=36).contains(&header) {
        return Err("expected a classic 1.28–1.50 party member file (.wpt)".into());
    }
    take(input, 4, "classic party header")?;
    let mut members = Vec::new();
    let count = header - 30;
    for index in 0..count {
        let size = unsigned(input, "classic adventurer portrait length")? as usize;
        let portrait = take(input, size, "classic adventurer portrait")?;
        members.push(read_inn_member(input, portrait, origin)?);
        let absent = byte(input, "classic adventurer trailer")?;
        if index + 1 == count && absent != 0 {
            return Err("classic profile import requires an intact party at the inn".into());
        }
    }
    take(input, 3, "classic party trailer")?;
    let name = classic_text(input, "classic party name")?;
    let mut bag = Vec::new();
    for _ in 0..unsigned(input, "classic party backpack size")? {
        let file = classic_text(input, "classic party backpack card name")?;
        let uses = unsigned(input, "classic party backpack card uses")?;
        let mine = byte(input, "classic party backpack ownership")?;
        if origin.is_some() && mine == 0 {
            return Err("冒険中のカードを含む宿は移行できません。".into());
        }
        bag.push((file, uses));
    }
    let money = unsigned(input, "classic party money")?;
    take(input, 4, "classic party money before adventure")?;
    if byte(input, "classic party adventuring flag")? != 0 {
        return Err("冒険を終えてから宿を移行してください。".into());
    }
    Ok(InnParty {
        name,
        members,
        money,
        bag,
    })
}

pub(crate) fn read_inn_member(
    input: &mut &[u8],
    portrait: &[u8],
    origin: Option<&Path>,
) -> Result<Member, String> {
    let name = classic_text(input, "classic adventurer name")?;
    let id = unsigned(input, "classic adventurer ID")?;
    if !(40000..60000).contains(&id) || name.trim().is_empty() {
        return Err("expected a named classic v4 or v5 adventurer".into());
    }
    let [flags, weaknesses] = read_traits(input)?;
    let level = u8::try_from(unsigned(input, "classic adventurer level")?)
        .ok()
        .filter(|&level| level > 0)
        .ok_or("invalid classic adventurer level")?;
    if id < 50000 {
        take(input, 4, "classic adventurer money")?;
    }
    let description = classic_text(input, "classic adventurer description")?.replace("\r\n", "\n");
    read_i32(input, "classic adventurer health")?;
    let maximum = unsigned(input, "classic adventurer maximum health")?;
    take(input, 2 * 4, "classic adventurer paralysis and poison")?;
    let innate = event::InnateTraits {
        flags,
        weaknesses,
        avoidance: read_i32(input, "classic adventurer avoidance")?,
        resistance: read_i32(input, "classic adventurer resistance")?,
        defense: read_i32(input, "classic adventurer defense")?,
    };
    let mut physical = [0; 6];
    let mut mental = [0; 5];
    for value in physical.iter_mut().chain(&mut mental) {
        *value = read_i32(input, "classic adventurer aptitude")?;
    }
    let mut aptitudes = event::MemberAptitudes {
        growth: Default::default(),
        physical,
        mental,
        life: None,
        innate,
    };
    if maximum > 0 {
        aptitudes.import_life(level, maximum, None);
    }
    take(input, 1 + 13 * 4, "classic adventurer status")?;
    let mut items = Vec::new();
    let mut skills = Vec::new();
    for kind in [3, 5] {
        for _ in 0..unsigned(input, "classic adventurer pocket size")? {
            let before = *input;
            read_card(input, kind, level)?;
            if let Some(path) = origin {
                let data = &before[..before.len() - input.len()];
                match crate::inn::migration::classic::owned(data, kind, path)? {
                    event::BackpackCard::ClassicItem(item) => {
                        items.push(event::EquippedItem::Classic(item))
                    }
                    event::BackpackCard::NextSkill(skill) => skills.push(skill),
                    _ => unreachable!(),
                }
            }
        }
    }
    let mut classic_attachments = Vec::new();
    for _ in 0..unsigned(input, "classic adventurer beast count")? {
        let start = *input;
        if read_card(input, 6, level)?.attached {
            classic_attachments.push(Rc::from(&start[..start.len() - input.len()]));
        }
    }
    let mut coupons = BTreeMap::new();
    if id < 50000 && origin.is_some() {
        coupons.insert("＠レベル原点".into(), i32::from(level));
        coupons.insert("＠ＥＰ".into(), (i32::from(level) - 1) * 10);
    }
    let mut original_coupons = Vec::new();
    for _ in 0..unsigned(input, "classic adventurer coupon count")? {
        let name = classic_text(input, "classic adventurer coupon")?;
        let value = read_i32(input, "classic adventurer coupon value")?;
        original_coupons.push((name.clone(), value));
        if !name.is_empty()
            && !name.starts_with(['：', '；'])
            && !SLOT_COUPONS.contains(&name.as_str())
        {
            coupons.insert(name, value);
        }
    }
    Ok(Member {
        source_profile: Some(std::sync::Arc::new(event::SourceProfile {
            portrait_layers: Vec::new(),
            portraits: if portrait.is_empty() {
                Vec::new()
            } else {
                vec![portrait.to_vec()]
            },
            description: description
                .strip_prefix("TEXT\\n")
                .or_else(|| description.strip_prefix("TEXT\n"))
                .unwrap_or(&description)
                .to_owned(),
            original_coupons,
        })),
        name: Some(name),
        coupons,
        level,
        registration: None,
        aptitudes: Some(aptitudes),
        binary_attachment_materials: Default::default(),
        classic_attachments,
        wsn_attachments: Vec::new(),
        next_attachments: Vec::new(),
        coupon_order: Vec::new(),
        classic_slot_coupons: Default::default(),
        auto_hold_pockets: Default::default(),
        level_card_memories: Vec::new(),
        first_slot_coupon: None,
        skills,
        items,
    })
}

pub(crate) fn read_classic_beast(data: &[u8]) -> Result<CombatCard, String> {
    let mut input = data;
    let card = read_card(&mut input, 6, 1)?;
    if !input.is_empty() {
        return Err("unexpected data after classic beast".into());
    }
    Ok(card)
}

pub(super) fn classic_attachment_use_offset(data: &[u8]) -> Result<(usize, bool), String> {
    let mut header = data;
    let kind = if data.first() == Some(&0) { 0 } else { 6 };
    let (id, _, _) = crate::cards::read_classic_card_header(&mut header, kind)?
        .ok_or("invalid classic beast header")?;
    let id_end = data.len() - header.len();
    let from_inn = data[id_end - 4..id_end] == (id + 50000).to_le_bytes();
    let offset = data
        .len()
        .checked_sub(if from_inn { 5 } else { 4 })
        .filter(|&offset| offset >= id_end)
        .ok_or("missing classic beast uses")?;
    Ok((offset, from_inn))
}

pub(super) fn classic_granted_beast(data: &[u8]) -> Result<CombatCard, String> {
    let (_, from_inn) = classic_attachment_use_offset(data)?;
    let mut attached = data.to_vec();
    if from_inn {
        *attached.last_mut().unwrap() = 0;
    }
    read_classic_attachment(&attached.into(), 1)
}

pub(super) fn read_classic_attachment(data: &Rc<[u8]>, level: u8) -> Result<CombatCard, String> {
    let mut input = data.as_ref();
    let mut card = read_card(&mut input, 6, level)?;
    if !input.is_empty() {
        return Err("invalid classic attachment".into());
    }
    let (_, from_inn) = classic_attachment_use_offset(data)?;
    if from_inn && !card.attached {
        return Err("invalid classic inn attachment".into());
    }
    // Scenario cards received by an event are attached even with finite uses.
    card.attached = true;
    card.saved_attachment = Some(SavedAttachment::Classic(data.clone()));
    Ok(card)
}

fn read_cards(input: &mut &[u8], kind: u8, level: u8) -> Result<Vec<CombatCard>, String> {
    (0..unsigned(input, "classic cast card count")?)
        .map(|_| read_card(input, kind, level))
        .collect()
}

pub(super) fn read_card(
    input: &mut &[u8],
    kind: u8,
    owner_level: u8,
) -> Result<CombatCard, String> {
    read_card_with_budget(
        input,
        kind,
        owner_level,
        0,
        &mut event::ClassicBudget::new(input),
    )
}

pub(super) fn read_card_with_budget(
    input: &mut &[u8],
    kind: u8,
    owner_level: u8,
    embedded_depth: u8,
    budget: &mut event::ClassicBudget,
) -> Result<CombatCard, String> {
    budget.charge(input)?;
    let source = *input;
    let resource_kind = byte(input, "classic card kind")?;
    read_field(input, "classic card image")?;
    let name = classic_text(input, "classic card name")?;
    let id = unsigned(input, "classic card ID")?;
    let version = match id {
        0..=19999 => 0,
        20000..=39999 => 2,
        40000..=49999 => 4,
        50000..=59999 => 5,
        _ => return Err("invalid classic combat card ID".into()),
    };
    let from_inn = version == 5;
    if resource_kind != kind && !(from_inn && resource_kind == 0) {
        return Err("unexpected classic card kind".into());
    }
    let description = classic_text(input, "classic card description")?.replace("\r\n", "\n");
    let physical = read_i32(input, "classic physical aptitude")?;
    let mental = read_i32(input, "classic mental aptitude")?;
    let [spell, all, target, attribute, check] = take(input, 5, "classic card options")? else {
        unreachable!()
    };
    let success_rate = read_i32(input, "classic card success rate")?;
    let visual = event_effect::EffectVisual::from_binary(byte(input, "classic card visual")?);
    let count = unsigned(input, "classic motion count")?;
    let motions = read_motion_records(input, count, embedded_depth, Some(budget), version < 4)?
        .into_iter()
        .collect();
    let mut enhancements = [0; 3];
    for bonus in &mut enhancements {
        *bonus = read_i32(input, "classic card enhancement")?.clamp(-10, 10);
    }
    let sound = classic_sound(input)?;
    let effect_sound = classic_sound(input)?;
    let keycodes: Vec<_> = (0..5)
        .map(|_| classic_text(input, "classic card keycode"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|code| !code.is_empty())
        .collect();
    let rarity = if version >= 2 {
        byte(input, "classic card rarity")?
    } else {
        0
    };
    let mut authored_by = None;
    let mut auto_hold = false;
    let events = if version >= 4 {
        let scenario = read_field(input, "classic card scenario")?;
        let author = read_field(input, "classic card author")?;
        authored_by = Some([
            decode(scenario).unwrap_or_default(),
            decode(author).unwrap_or_default(),
        ]);
        let events = (0..unsigned(input, "classic card event count")?)
            .map(|_| {
                event::read_card_event(input, budget, embedded_depth)
                    .map(|event| event_roots(&event))
            })
            .collect::<Result<_, _>>()?;
        auto_hold = byte(input, "classic card hold flag")? != 0;
        events
    } else {
        Vec::new()
    };
    if from_inn {
        take(input, 4, "classic inn card suffix")?;
    }
    let mut level = 0;
    let mut owner_enhancements = [0; 3];
    let mut attached = false;
    let mut price = 0;
    let (uses, limit) = match kind {
        3 => {
            let uses = unsigned(input, "classic item uses")?;
            let max_uses = unsigned(input, "classic item maximum uses")?;
            price = i64::from(unsigned(input, "classic item price")?);
            for bonus in &mut owner_enhancements {
                *bonus = read_i32(input, "classic item owner enhancement")?.clamp(-10, 10);
            }
            let uses =
                (uses != 0 || keycodes.iter().any(|code| code == RECYCLE_KEYCODE)).then_some(uses);
            (uses, (uses.is_some() || max_uses != 0).then_some(max_uses))
        }
        5 => {
            level = read_i32(input, "classic skill level")?;
            unsigned(input, "classic skill uses")?;
            let uses = Some(u32::from(skill_use_limit(owner_level, level)));
            (uses, uses)
        }
        6 => {
            owner_enhancements = enhancements;
            let uses = unsigned(input, "classic beast uses")?;
            let inn_attachment = from_inn && byte(input, "classic inn beast attachment flag")? == 0;
            attached = embedded_depth == 0 && if from_inn { inn_attachment } else { uses == 0 };
            let uses = if embedded_depth > 0 {
                uses.max(1)
            } else {
                uses
            };
            let recyclable = keycodes.iter().any(|keycode| keycode == RECYCLE_KEYCODE);
            let uses = (!attached || uses != 0 || recyclable).then_some(uses);
            (uses, uses)
        }
        _ => unreachable!(),
    };
    let effect = CardEffect {
        auto_hold,
        target: *target,
        all: *all != 0,
        spell: *spell != 0,
        attribute: EffectAttribute::ALL.get(*attribute as usize).copied(),
        check: *check,
        success_rate,
        physical,
        mental,
        enhancements,
        motions,
        sound: sound.map(EffectSound::Path),
        effect_sound: effect_sound.map(EffectSound::Path),
        keycodes,
        self_heal: None,
        visual,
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
        attached,
        saved_attachment: None,
        checkpoint_source: Some(super::next_checkpoint::CardSource::ClassicCard {
            kind,
            data: Rc::from(&source[..source.len() - input.len()]),
        }),
        premium: matches!(rarity, 2 | 5),
        rarity: match rarity {
            0..=2 => Some(rarity),
            3..=5 => Some(rarity - 3),
            _ => None,
        },
        owner_enhancements,
    })
}

pub(super) fn read_events(input: &mut &[u8]) -> Result<Vec<TriggeredEvent>, String> {
    Ok(event::read_battle_events(input)?
        .into_iter()
        .map(|(event, triggers, keycodes)| {
            let mut codes = keycodes.lines().filter(|code| !code.is_empty()).peekable();
            let all = codes.peek() == Some(&"MatchingType=All");
            if all {
                codes.next();
            }
            TriggeredEvent {
                roots: event_roots(&event),
                triggers,
                all,
                keycodes: codes.map(str::to_owned).collect(),
            }
        })
        .collect())
}

pub(super) fn classic_text(input: &mut &[u8], label: &str) -> Result<String, String> {
    decode(read_field(input, label)?)
}

pub(super) fn classic_sound(input: &mut &[u8]) -> Result<Option<String>, String> {
    let sound = classic_text(input, "classic card sound")?;
    Ok((!matches!(sound.as_str(), "" | "（なし）" | "（なし）.wav")).then_some(sound))
}

pub(super) fn unsigned(input: &mut &[u8], label: &str) -> Result<u32, String> {
    u32::try_from(read_i32(input, label)?).map_err(|_| format!("invalid {label}"))
}
