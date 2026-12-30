//! WSN XML readers for runtime events, battles, casts, and cards.

use super::card_play::WsnCardScope;
use super::*;
use crate::wsn::{self, bool_value, child, display_text, elements, number, property, text, Files};
use roxmltree::Node as Xml;

fn integer(value: Option<&str>, default: i32, label: &str) -> Result<i32, String> {
    match value.filter(|value| !value.is_empty()) {
        Some(value) => number(value, label),
        None => Ok(default),
    }
}

fn load(files: &Files, kind: &str, id: i32) -> Result<(String, String), String> {
    files
        .resource(kind, id)?
        .ok_or_else(|| format!("no WSN {kind} with ID {id}"))
}

pub(super) fn read_area_events(files: &Files, id: i32) -> Result<Vec<TriggeredEvent>, String> {
    let (name, xml) = load(files, "Area", id)?;
    events(wsn::parse(&xml, &name)?.root_element())
}

pub(super) fn read_field_menu_events(files: &Files, id: i32) -> Result<Vec<FieldMenuEvents>, String> {
    let (name, xml) = load(files, "Area", id)?;
    let doc = wsn::parse(&xml, &name)?;
    elements(child(doc.root_element(), "MenuCards"))
        .filter(|card| !files.is_skin() || !card.attribute("debugOnly").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1"))
        .map(|card| {
            let props = child(card, "Property").ok_or("missing menu card properties")?;
            Ok(FieldMenuEvents { flag: text(props, "Flag").to_owned(), events: events(card)? })
        }).collect()
}

fn events(root: Xml<'_, '_>) -> Result<Vec<TriggeredEvent>, String> {
    event_list(child(root, "Events"))
}

pub(super) fn read_player_events(
    files: &Files,
    kind: &str,
    id: i32,
) -> Result<Vec<TriggeredEvent>, String> {
    let (name, xml) = load(files, kind, id)?;
    let doc = wsn::parse(&xml, &name)?;
    event_list(child(doc.root_element(), "PlayerCardEvents").and_then(|node| child(node, "Events")))
}

fn event_list(events: Option<Xml<'_, '_>>) -> Result<Vec<TriggeredEvent>, String> {
    elements(events)
        .map(|event| {
            let ignitions = child(event, "Ignitions");
            let triggers = ignitions
                .map(|node| display_text(text(node, "Number")))
                .unwrap_or_default();
            let codes = ignitions.and_then(|node| child(node, "KeyCodes"));
            let keycodes = codes
                .map(|node| display_text(node.text().unwrap_or_default()))
                .unwrap_or_default();
            Ok(TriggeredEvent {
                roots: event_actions::event_roots(&wsn::event(event)?),
                triggers: triggers
                    .split_whitespace()
                    .map(|value| number(value, "ignition"))
                    .collect::<Result<_, _>>()?,
                all: codes.and_then(|node| node.attribute("matchingtype")) == Some("All"),
                keycodes: keycodes
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

pub(super) fn read_battle(files: &Files, id: u32) -> Result<Battle, String> {
    let (file, xml) = load(files, "Battle", id as i32)?;
    let doc = wsn::parse(&xml, &file)?;
    let root = doc.root_element();
    let props = property(root, "Battle")?;
    let cards = child(root, "EnemyCards");
    let mut casts = HashMap::new();
    let mut enemies = Vec::new();
    for card in elements(cards) {
        let props = property(card, "EnemyCard")?;
        let cast_id = number(text(props, "Id"), "enemy cast ID")?;
        let (name, profile, state, image, image_layers) = match casts.entry(cast_id) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(read_cast(files, cast_id)?)
            }
        };
        let override_art = child(props, "ImagePaths")
            .and_then(|group| group.attribute("override"))
            .is_some_and(|value| value.eq_ignore_ascii_case("true"));
        let (display_image, display_layers) = if override_art {
            (wsn::image(files, &wsn::image_path(props))?.into(),
                wsn::image_layers(files, props, true, files.scaled_images()?)?)
        } else { (image.clone(), image_layers.clone()) };
        let location = child(props, "Location");
        let scale = child(props, "Size")
            .and_then(|node| node.attribute("scale"))
            .map(|scale| scale.trim_end_matches('%'));
        let mut auto_actions = [true; 9];
        auto_actions[8] = bool_value(card.attribute("escape").unwrap_or("False"), "enemy escape").unwrap_or(false);
        for action in elements(child(props, "Actions")).filter(|node| node.has_tag_name("Action")) {
            let id = integer(action.attribute("id"), i32::MAX, "enemy action ID").unwrap_or(i32::MAX);
            if (-1..=7).contains(&id) {
                auto_actions[(id + 1) as usize] = bool_value(action.text().unwrap_or("True"), "enemy action enabled").unwrap_or(true);
            }
        }
        enemies.push(Enemy {
            auto_actions,
            layer: wsn::card_layer(props)?,
            group: text(props, "CardGroup").to_owned(),
            dealing_speed: wsn::card_dealing_speed(text(props, "DealingSpeed"))?,
            cast_id: cast_id as u32,
            name: name.clone(),
            flag: text(props, "Flag").to_owned(),
            scale: integer(scale, 100, "enemy scale")?.max(0) as u32,
            x: integer(
                location.and_then(|node| node.attribute("left")),
                0,
                "enemy x",
            )?,
            y: integer(
                location.and_then(|node| node.attribute("top")),
                0,
                "enemy y",
            )?,
            portrait_slot: None,
            image: display_image,
            image_layers: display_layers,
            initial_status: state.status.clone(),
            profile: *profile,
            events: events(card)?,
            classic_state: Some(state.clone()),
        });
    }
    let music = child(props, "MusicPath");
    let continues = bool_value(
        music
            .and_then(|node| node.attribute("continue"))
            .filter(|value| !value.is_empty())
            .unwrap_or("False"),
        "battle MusicPath continue",
    )?;
    Ok(Battle {
        id,
        name: text(props, "Name").to_owned(),
        path: files.path().to_owned(),
        music: BattleMusic::Wsn {
            playback: crate::wsn_audio::Playback::read(
                music,
                text(props, "MusicPath"),
                crate::wsn_audio::Kind::Bgm,
            )?,
            continues,
        },
        can_escape: child(props, "RunAway")
            .map(|node| bool_value(node.text().unwrap_or("True"), "battle RunAway"))
            .transpose()?
            .unwrap_or(true),
        auto_arrange: cards.and_then(|node| node.attribute("spreadtype")) != Some("Custom"),
        enemies,
        events: events(root)?,
    })
}

type Cast = (String, BattleProfile, CastState, Rc<[u8]>, Vec<crate::wsn_art::Layer>);

pub(super) fn load_companion(
    files: &Files,
    id: u32,
) -> Result<Option<companions::Companion>, String> {
    let Some((file, xml)) = files.resource("CastCard", id as i32)? else {
        return Ok(None);
    };
    let (name, profile, state, _, _) = parse_cast(files, &file, &xml)?;
    Ok(Some(companions::Companion {
        id,
        name,
        profile,
        state,
    }))
}

fn read_cast(files: &Files, id: i32) -> Result<Cast, String> {
    let (file, xml) = load(files, "CastCard", id)?;
    parse_cast(files, &file, &xml)
}

fn parse_cast(files: &Files, file: &str, xml: &str) -> Result<Cast, String> {
    let doc = wsn::parse(xml, file)?;
    let root = doc.root_element();
    let props = property(root, "CastCard")?;
    let level = integer(Some(text(props, "Level")), 1, "cast level")?.clamp(1, 255) as u8;
    let hp = number(text(props, "Life"), "cast life")?.max(0) as u32;
    let life = child(props, "Life");
    let max_hp = integer(
        life.and_then(|node| node.attribute("max")),
        hp as i32,
        "maximum life",
    )?;
    let conditions = child(props, "Status");
    let state_text = |tag| conditions.map(|node| text(node, tag));
    let poison = integer(state_text("Poison"), 0, "poison")?.clamp(0, 40) as u32;
    let mut status = MemberStatus::for_cast(level, hp, max_hp.max(1) as u32, poison);
    status.change_paralysis(integer(state_text("Paralyze"), 0, "paralysis")?.clamp(0, 40));
    let duration = |node: Option<Xml<'_, '_>>| {
        integer(
            node.and_then(|node| node.attribute("duration")),
            0,
            "duration",
        )
        .map(|value| value.clamp(0, 999) as u16)
    };
    status.set_mentality(
        state_text("Mentality").and_then(mentality),
        duration(conditions.and_then(|node| child(node, "Mentality")))?,
    );
    for (name, condition) in [
        ("Bind", TimedCondition::Bind),
        ("Silence", TimedCondition::Silence),
        ("FaceUp", TimedCondition::FaceUp),
        ("AntiMagic", TimedCondition::AntiMagic),
    ] {
        status.set_condition(
            condition,
            duration(conditions.and_then(|node| child(node, name)))?,
        );
    }
    for (name, enhancement) in ["Action", "Avoid", "Resist", "Defense"]
        .into_iter()
        .zip(Enhancement::ALL)
    {
        let entry = child(props, "Enhance").and_then(|node| child(node, name));
        status.set_enhancement(
            enhancement,
            integer(entry.and_then(|node| node.text()), 0, "cast enhancement")?,
            u32::from(duration(entry)?),
        );
    }
    let read_cards = |tag| {
        elements(child(root, tag))
            .map(|node| resolve_card(files, node, level, 0))
            .collect::<Result<Vec<_>, _>>()
    };
    let item_cards = read_cards("ItemCards")?;
    let skill_cards = read_cards("SkillCards")?;
    let beasts = read_cards("BeastCards")?;
    let items = item_cards
        .iter()
        .enumerate()
        .map(|(slot, card)| BattleCard::Item {
            slot: slot as u32,
            name: card.selection.name.as_str().into(),
        })
        .collect();
    let coupon_entries = elements(child(props, "Coupons"))
        .map(|node| {
            Ok((
                node.text().unwrap_or_default().to_owned(),
                integer(node.attribute("value"), 0, "coupon value")?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let coupon_order = coupon_entries.iter().map(|(name, _)| name.clone()).collect();
    let coupons = coupon_entries.into_iter().collect();
    Ok((
        text(props, "Name").to_owned(),
        BattleProfile::from_wsn(props)?,
        CastState {
            status,
            coupons,
            coupon_order,
            items,
            item_cards,
            skill_cards,
            beasts,
            withdrawn: false,
            auto_hold_pockets: ["SkillCards", "ItemCards"].map(|group| child(root, group)
                .and_then(|pocket| pocket.attribute("hold_all")).is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "true" | "1"))),
            deck: BattleDeck::default(),
        },
        wsn::image(files, &wsn::image_path(props))?.into(),
        wsn::image_layers(files, props, false, crate::wsn_art::scaled_enabled(root))?,
    ))
}

fn resolve_card(
    files: &Files,
    node: Xml<'_, '_>,
    level: u8,
    depth: u8,
) -> Result<CombatCard, String> {
    let kind = node.tag_name().name();
    let link = integer(
        Some(text(property(node, kind)?, "LinkId")),
        0,
        "card link ID",
    )?;
    if link == 0 {
        return read_card(node, Some(files), level, depth);
    }
    let (file, xml) = load(files, kind, link)?;
    let doc = wsn::parse(&xml, &file)?;
    read_card(doc.root_element(), Some(files), level, depth)
}

// SkinBase's enemy-only escape action; also usable without installed skin XML.
// Store this small definition in the normal WSN checkpoint source so a keycode
// dialogue can be resumed even if the option is subsequently disabled.
pub(super) const DEFAULT_RUNAWAY: &str = r#"<ActionCard><Property><Id>7</Id><Name>逃走</Name>
<Ability physical="Agl" mental="Unbrave"/><Target>User</Target><EffectType>Normal</EffectType>
<ResistType>Unfail</ResistType><VisualEffect>Reverse</VisualEffect><Enhance avoid="-5" resist="-5" defense="0"/>
<KeyCodes>逃走</KeyCodes><UseLimit>5</UseLimit></Property><Motions><Motion type="VanishTarget" element="All"/></Motions></ActionCard>"#;

pub(super) fn default_runaway_selection(level: u8) -> Result<CardSelection, String> {
    let doc = wsn::parse(DEFAULT_RUNAWAY, "default runaway")?;
    Ok(read_card(doc.root_element(), None, level, 0)?.selection)
}

/// Parse a skin-owned card without inheriting the current scenario's XML links.
pub(super) fn skin_action_selection(id:i8, level:u8)->Result<Option<CardSelection>,String>{
    let Some(action)=crate::material::skin_action(id) else {return Ok(None);};
    let doc=wsn::parse(&action.xml,"skin action")?;
    let root=doc.root_element();
    // Packages/area transitions need the separate skin-system event namespace.
    // Do not resolve these through a coincidentally matching scenario ID.
    for node in root.descendants().filter(|n|n.is_element()){
        let tag=node.tag_name().name();
        let kind=node.attribute("type").unwrap_or("");
        if (matches!(tag,"Call"|"Link") && kind=="Package") ||
            (tag=="Change" && kind=="Area") || tag=="Post" {
            return Err("skin action event requires skin system area/package support".into());
        }
    }
    let mut card=read_card(root,None,level,0)?.selection;
    card.effect.check_supported()?;
    // Action sound paths belong to the skin, not the scenario. Relative names
    // resolve via the active material scope; silence remains silence.
    for sound in [&mut card.effect.sound,&mut card.effect.effect_sound]{
        if let Some(EffectSound::Path(path))=sound{*sound=Some(EffectSound::Shared(path.clone()));}
    }
    Ok(Some(card))
}

fn card_level(props: Xml<'_, '_>) -> Result<i32, String> {
    integer(Some(text(props, "Level")), 0, "card level")
}

// A plain WSN definition needs no description/effect allocation. When its XML
// contains typed effect properties, local variables, motions or events, retain
// the common decoder's validation semantics rather than accepting a definition
// which the ordinary index would reject.
pub(super) fn list_card(root: Xml<'_, '_>, files: Option<&Files>) -> Result<(String, i32), String> {
    let props = property(root, root.tag_name().name())?;
    if root.children().filter(|node|node.is_element()).all(|node|node.has_tag_name("Property")) &&
        props.children().filter(|node|node.is_element()).all(|node|matches!(node.tag_name().name(),
            "Id"|"Name"|"Description"|"Level"|"KeyCodes"|"ImagePath"|"ImagePaths"|"Author"|"Scenario"|"Premium"|"Hold"|"VisualEffect"|"SoundPath"|"SoundPath2"|"ResistType")) {
        return Ok((text(props,"Name").to_owned(),card_level(props)?));
    }
    let card=read_card(root,files,1,0)?;
    Ok((card.selection.name,card.selection.level))
}

pub(super) fn read_card(
    root: Xml<'_, '_>,
    files: Option<&Files>,
    owner_level: u8,
    depth: u8,
) -> Result<CombatCard, String> {
    if depth > 16 {
        return Err("WSN summon cards exceed supported depth".into());
    }
    let kind = root.tag_name().name();
    let props = property(root, kind)?;
    let target = child(props, "Target");
    let attribute = child(props, "EffectType");
    let ability = child(props, "Ability");
    let bonus = |tag| -> Result<[i32; 3], String> {
        let node = child(props, tag);
        let get = |attr| {
            integer(
                node.and_then(|node| node.attribute(attr)),
                0,
                "card enhancement",
            )
            .map(|value| value.clamp(-10, 10))
        };
        Ok([get("avoid")?, get("resist")?, get("defense")?])
    };
    let enhancements = bonus("Enhance")?;
    let sound = |tag| {
        let path = text(props, tag);
        (!path.is_empty()).then(|| EffectSound::Path(path.replace('\\', "/")))
    };
    let keycodes: Vec<_> = display_text(text(props, "KeyCodes"))
        .lines()
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
        .collect();
    let recyclable = keycodes.iter().any(|code| code == RECYCLE_KEYCODE);
    let level = card_level(props)?;
    let use_limit = child(props, "UseLimit");
    let uses = integer(use_limit.and_then(|node| node.text()), 0, "card uses")?.max(0) as u32;
    let mut attached = false;
    let (uses, limit, owner_enhancements) = match kind {
        "ActionCard" => (Some(uses), Some(uses), [0; 3]),
        "SkillCard" => {
            let uses = u32::from(skill_use_limit(owner_level, level));
            (Some(uses), Some(uses), [0; 3])
        }
        "ItemCard" => {
            let max = integer(
                use_limit.and_then(|node| node.attribute("max")),
                uses as i32,
                "maximum card uses",
            )?
            .max(0) as u32;
            (
                (uses != 0 || max != 0 || recyclable).then_some(uses),
                Some(max),
                bonus("EnhanceOwner")?,
            )
        }
        "BeastCard" => {
            attached = depth == 0
                && bool_value(
                    child(props, "Attachment")
                        .and_then(|node| node.text())
                        .unwrap_or(if uses == 0 { "True" } else { "False" }),
                    "attachment",
                )?;
            let uses = if depth > 0 { uses.max(1) } else { uses };
            let uses = (!attached || uses != 0 || recyclable).then_some(uses);
            (uses, uses, enhancements)
        }
        _ => return Err(format!("unsupported WSN card kind: {kind}")),
    };
    let rarity = match text(props, "Premium") {
        "" | "Normal" => Some(0),
        "Rare" => Some(1),
        "Premium" => Some(2),
        _ => None,
    };
    let physical = ability
        .and_then(|node| node.attribute("physical"))
        .unwrap_or_default();
    let mental = ability
        .and_then(|node| node.attribute("mental"))
        .unwrap_or_default();
    let mental_key = mental.strip_prefix("Un");
    let mental_name =
        mental_key.map_or_else(|| mental.to_ascii_lowercase(), str::to_ascii_lowercase);
    let local = crate::wsn_variables::Local::read(root)?;
    let scenario = card_scenario(props);
    let statuses = |node| {
        elements(node)
            .filter(|entry| entry.has_tag_name("Status"))
            .filter_map(|entry| entry.text())
    };
    let invocation = child(props, "InvocationCondition").map(|node| {
        statuses(Some(node))
            .filter_map(invocation_status)
            .collect::<Rc<[_]>>()
    });
    let remove_unconscious = child(props, "RemovalCondition").map_or(true, |node| {
        statuses(Some(node)).any(|name| name == "Unconscious")
    });
    let effect = CardEffect {
        auto_hold: text(props, "Hold").eq_ignore_ascii_case("True"),
        visual: event_effect::EffectVisual::from_wsn(text(props, "VisualEffect")),
        target: match text(props, "Target") {
            "" | "None" => 0,
            "User" => 1,
            "Party" => 2,
            "Enemy" => 3,
            "Both" => 4,
            _ => u8::MAX,
        },
        all: bool_value(
            target
                .and_then(|node| node.attribute("allrange"))
                .unwrap_or("False"),
            "card all-range",
        )?,
        spell: bool_value(
            attribute
                .and_then(|node| node.attribute("spell"))
                .unwrap_or("False"),
            "card spell",
        )?,
        attribute: effect_attribute(text(props, "EffectType")),
        check: match text(props, "ResistType") {
            "Avoid" => 0,
            "Resist" => 1,
            "Unfail" | "" => 2,
            _ => u8::MAX,
        },
        success_rate: integer(Some(text(props, "SuccessRate")), 0, "card success rate")?,
        physical: ["Dex", "Agl", "Int", "Str", "Vit", "Min"]
            .iter()
            .position(|&name| physical == name)
            .unwrap_or(0) as i32,
        mental: ["aggressive", "cheerful", "brave", "cautious", "trickish"]
            .iter()
            .position(|&name| mental_name == name)
            .map_or(0, |idx| {
                (idx as i32 + 1) * if mental_key.is_some() { -1 } else { 1 }
            }),
        enhancements,
        motions: motions(root, files, depth)?,
        sound: sound("SoundPath"),
        effect_sound: sound("SoundPath2"),
        keycodes,
        self_heal: None,
    };
    Ok(CombatCard {
        identity: Rc::new(()),
        authored_by: None,
        selection: CardSelection {
            materials: None,
            wsn: Some(WsnCardScope {
                scenario,
                origin: None,
                materials: None,
                local,
                invocation,
                remove_unconscious,
                auto_noeffect: elements(child(root, "Motions")).enumerate()
                    .filter(|(_, motion)| motion.attribute("type") == Some("NoEffect"))
                    .map(|(index, motion)| (index, motion_element(motion.attribute("element").unwrap_or("All")).unwrap_or(MotionElement::All)))
                    .collect(),
                scaled_images: crate::wsn_art::scaled_enabled(root),
            }),
            effect,
            level,
            skill: kind == "SkillCard",
            name: text(props, "Name").to_owned(),
            events: events(root)?.into_iter().map(|event| event.roots).collect(),
        },
        description: display_text(text(props, "Description")),
        uses,
        limit,
        price: i64::from(integer(
            child(props, "Price").and_then(|node| node.text()),
            0,
            "card price",
        )?),
        attached,
        rarity,
        premium: rarity == Some(2),
        owner_enhancements,
        saved_attachment: None,
        checkpoint_source: Some(CardSource::Wsn {
            xml: root.document().input_text()[root.range()].into(),
            depth,
        }),
    })
}

fn invocation_status(name: &str) -> Option<LifeStatus> {
    wsn::life_status(name).or_else(|| {
        Some(match name.to_ascii_lowercase().as_str() {
            "normal" => LifeStatus::Normal,
            "petrified" => LifeStatus::Petrified,
            "injuredall" => LifeStatus::InjuredAll,
            _ => return None,
        })
    })
}

pub(super) fn effect_attribute(value: &str) -> Option<EffectAttribute> {
    match value {
        "Physic" => Some(EffectAttribute::Physical),
        "Magic" => Some(EffectAttribute::Magic),
        "MagicalPhysic" => Some(EffectAttribute::MagicalPhysical),
        "PhysicalMagic" => Some(EffectAttribute::PhysicalMagic),
        "" | "None" | "Normal" => Some(EffectAttribute::None),
        _ => None,
    }
}

fn mentality(value: &str) -> Option<Mentality> {
    match value {
        "Sleep" => Some(Mentality::Sleep),
        "Confuse" => Some(Mentality::Confuse),
        "Overheat" => Some(Mentality::Overheat),
        "Brave" => Some(Mentality::Brave),
        "Panic" => Some(Mentality::Panic),
        _ => None,
    }
}

fn motion_element(element: &str) -> Option<MotionElement> {
    Some(match element {
        "All" => MotionElement::All,
        "Health" => MotionElement::Health,
        "Mind" => MotionElement::Mind,
        "Miracle" => MotionElement::Miracle,
        "Magic" => MotionElement::Arcane,
        "Fire" => MotionElement::Fire,
        "Ice" => MotionElement::Ice,
        _ => return None,
    })
}

pub(super) fn motions(
    root: Xml<'_, '_>,
    files: Option<&Files>,
    depth: u8,
) -> Result<Option<Vec<AttributedMotion>>, String> {
    let mut motions = Vec::new();
    for node in elements(child(root, "Motions")) {
        let kind = node.attribute("type").unwrap_or_default();
        if kind == "NoEffect" {
            continue;
        }
        let Some(element) = motion_element(node.attribute("element").unwrap_or("All")) else {
            return Ok(None);
        };
        let value = || integer(node.attribute("value"), 0, "motion value");
        let turns = || {
            integer(node.attribute("duration"), 10, "motion duration")
                .map(|turns| turns.clamp(0, 999) as u16)
        };
        let timed =
            |condition, turns| CharacterMotion::Status(StatusMotion::Timed(condition, turns));
        let mode = node.attribute("damagetype").unwrap_or("Fixed");
        let motion = match kind {
            "Heal" | "Damage" | "Absorb" => {
                let action = match kind {
                    "Heal" => 0,
                    "Damage" => 1,
                    _ => 2,
                };
                match mode {
                    "Max" if action == 0 => CharacterMotion::FullHeal,
                    "Max" => CharacterMotion::FullDamage {
                        absorb: action == 2,
                    },
                    "Fixed" => CharacterMotion::WsnResolvedLife {
                        action, amount: value()?.max(1) as u32, ignore_defense: true,
                    },
                    "Normal" | "LevelRatio" => CharacterMotion::WsnLifeRoll {
                        action,
                        amount: value()?.max(0) as u32,
                        scale_by_level: mode == "LevelRatio",
                    },
                    _ => return Ok(None),
                }
            }
            "Paralyze" | "DisParalyze" | "Poison" | "DisPoison" => {
                let action = match kind {
                    "Paralyze" => 0,
                    "DisParalyze" => 1,
                    "Poison" => 2,
                    _ => 3,
                };
                match mode {
                    "Max" => condition_motion(action, 40),
                    "Normal" | "Fixed" => condition_motion(action, value()?.clamp(0, 40)),
                    "LevelRatio" => CharacterMotion::LevelRatioCondition {
                        action,
                        amount: value()?,
                    },
                    _ => return Ok(None),
                }
            }
            "Sleep" | "Confuse" | "Overheat" | "Brave" | "Panic" => {
                CharacterMotion::Status(StatusMotion::Mentality(mentality(kind), turns()?.max(1)))
            }
            "Normal" => CharacterMotion::Status(StatusMotion::Mentality(None, 0)),
            "Bind" => timed(TimedCondition::Bind, turns()?.max(1)),
            "DisBind" => timed(TimedCondition::Bind, 0),
            "Silence" => timed(TimedCondition::Silence, turns()?.max(1)),
            "DisSilence" => timed(TimedCondition::Silence, 0),
            "FaceUp" => timed(TimedCondition::FaceUp, turns()?.max(1)),
            "FaceDown" => timed(TimedCondition::FaceUp, 0),
            "AntiMagic" => timed(TimedCondition::AntiMagic, turns()?.max(1)),
            "DisAntiMagic" => timed(TimedCondition::AntiMagic, 0),
            "GetSkillPower" if matches!(mode, "Normal" | "Max") => CharacterMotion::RestoreSkills,
            "LoseSkillPower" if matches!(mode, "Normal" | "Max") => CharacterMotion::LoseSkills,
            "GetSkillPower" | "LoseSkillPower" => return Ok(None),
            "EnhanceAction" | "EnhanceAvoid" | "EnhanceResist" | "EnhanceDefense" => {
                let enhancement = match kind {
                    "EnhanceAction" => Enhancement::Action,
                    "EnhanceAvoid" => Enhancement::Avoidance,
                    "EnhanceResist" => Enhancement::Resistance,
                    _ => Enhancement::Defense,
                };
                CharacterMotion::Enhance(enhancement, value()?, u32::from(turns()?))
            }
            "VanishTarget" => CharacterMotion::VanishTarget,
            "VanishCard" => CharacterMotion::DiscardHand,
            "VanishBeast" => CharacterMotion::DismissSummons,
            "CancelAction" => CharacterMotion::CancelAction,
            "DealSkillCard" => CharacterMotion::DealCard(NextDraw::Skill),
            "SummonBeast" => {
                let list = child(node, "Beasts");
                if files.is_none()
                    && elements(list).any(|beast| {
                        child(beast, "Property")
                            .is_some_and(|props| !matches!(text(props, "LinkId"), "" | "0"))
                    })
                {
                    return Ok(None);
                }
                let beasts = elements(list)
                    .map(|beast| {
                        if let Some(files) = files {
                            resolve_card(files, beast, 1, depth + 1)
                        } else {
                            read_card(beast, None, 1, depth + 1)
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                CharacterMotion::Summon(beasts.into())
            }
            kind => {
                let Some(id) = [
                    "DealAttackCard",
                    "DealPowerfulAttackCard",
                    "DealCriticalAttackCard",
                    "DealFeintCard",
                    "DealDefenseCard",
                    "DealDistanceCard",
                    "DealConfuseCard",
                ]
                .iter()
                .position(|&name| name == kind) else {
                    return Ok(None);
                };
                CharacterMotion::DealCard(NextDraw::Action(if id == 6 { -1 } else { id as i8 + 1 }))
            }
        };
        motions.push(AttributedMotion { element, motion });
    }
    Ok(Some(motions))
}

pub(super) fn recruited_source(files: &Files, id: u32) -> Result<(crate::event::SourceProfile, f64), String> {
    let (file, xml) = load(files, "CastCard", id as i32)?;
    let doc = wsn::parse(&xml, &file)?;
    let root = doc.root_element();
    let props = property(root, "CastCard")?;
    let image = wsn::image(files, &wsn::image_path(props))?;
    let portrait_layers = wsn::image_layers(files, props, false, crate::wsn_art::scaled_enabled(root))?;
    let original_coupons = elements(child(props, "Coupons")).map(|node| {
        Ok((node.text().unwrap_or_default().to_owned(), integer(node.attribute("value"), 0, "coupon value")?))
    }).collect::<Result<_, String>>()?;
    let coefficient = child(props, "Coefficient").and_then(|e| e.attribute("level"))
        .and_then(|s| s.parse::<f64>().ok()).filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(1.0);
    Ok((crate::event::SourceProfile { portraits: if image.is_empty() { Vec::new() } else { vec![image] },
        portrait_layers, description: display_text(text(props, "Description")), original_coupons }, coefficient))
}

pub(super) fn recruited_card(files: &Files, xml: &str, kind: &str, card: &CombatCard) -> Result<BackpackItem, String> {
    let doc = wsn::parse(xml, "recruited card")?;
    let root = doc.root_element();
    let props = property(root, kind)?;
    let id = integer(Some(text(props, "Id")), 0, "card ID")?;
    let scenario = match card_scenario(props) { Some(identity) => identity, None => wsn::scenario_identity(files)? };
    let image = wsn::image(files, &wsn::image_path(props))?;
    let image_layers = wsn::image_layers(files, props, false, crate::wsn_art::scaled_enabled(root))?;
    let (xml, materials) = event::owned_materials::capture_wsn(files, xml)?;
    let variables = card.selection.wsn.as_ref().and_then(|scope| scope.local.as_ref()).map_or_else(Default::default, |local| local.values());
    Ok(BackpackItem { id, name: card.selection.name.clone(), quantity: 1,
        origin: crate::scenario_archive::persistent_origin(&fs::canonicalize(files.path()).map_err(|error| at(files.path(), error))?),
        classic_wid: Default::default(), materials: None,
        wsn: Some(event::WsnItem { xml, image: image.into(), image_layers, materials: Some(materials), scenario: Some(scenario), variables }),
        remaining_uses: card.uses })
}

pub(crate) fn load_wsn_item(files: &Files, id: i32) -> Result<BackpackItem, String> {
    load_owned_card(files, "ItemCard", id)?.ok_or_else(|| format!("no WSN ItemCard with ID {id}"))
}

pub(super) fn load_owned_card(
    files: &Files,
    kind: &str,
    id: i32,
) -> Result<Option<BackpackItem>, String> {
    let Some((file, xml)) = files.resource(kind, id)? else {
        return Ok(None);
    };
    let doc = wsn::parse(&xml, &file)?;
    let root = doc.root_element();
    let props = property(root, kind)?;
    let scenario = match card_scenario(props) {
        Some(identity) => identity,
        None => wsn::scenario_identity(files)?,
    };
    let image = wsn::image(files, &wsn::image_path(props))?;
    let image_layers = wsn::image_layers(files, props, false, crate::wsn_art::scaled_enabled(root))?;
    let name = text(props, "Name").to_owned();
    let (xml, materials) = event::owned_materials::capture_wsn(files, &xml)?;
    Ok(Some(BackpackItem {
        materials: None,
        id,
        name,
        quantity: 1,
        origin: crate::scenario_archive::persistent_origin(&fs::canonicalize(files.path()).map_err(|error| at(files.path(), error))?),
        classic_wid: Default::default(),
        wsn: Some(event::WsnItem {
            xml,
            image: image.into(),
            materials: Some(materials),
            image_layers,
            scenario: Some(scenario),
            variables: Default::default(),
        }),
        remaining_uses: None,
    }))
}

fn card_scenario(props: Xml<'_, '_>) -> Option<[String; 2]> {
    let scenario = text(props, "Scenario");
    let author = text(props, "Author");
    (!scenario.is_empty() || !author.is_empty()).then(|| [scenario.to_owned(), author.to_owned()])
}

pub(super) fn read_owned_card(
    data: &event::WsnItem,
    origin: &Path,
    kind: &str,
    level: u8,
) -> Result<CombatCard, String> {
    let doc = wsn::parse(&data.xml, "stored WSN card")?;
    let root = doc.root_element();
    property(root, kind)?;
    let needs_linked_cards = root.descendants().any(|node| {
        node.has_tag_name("LinkId") && !matches!(node.text().unwrap_or_default(), "" | "0")
    });
    let files = needs_linked_cards
        .then(|| Files::open(origin).ok())
        .flatten();
    let mut card = read_card(root, files.as_ref(), level, 0)?;
    // A legacy card with no retained assets may still be playable, but must not
    // borrow same-named assets from the unrelated running scenario.
    let mut materials = data.materials.clone().unwrap_or_default();
    if data.materials.is_none() {
        if let Some(props) = child(root, "Property") {
            let path = wsn::image_path(props);
            if !data.image.is_empty() {
                materials.keep(&path, |_, _| Ok(Some(data.image.to_vec())))?;
            }
        }
        for layer in &data.image_layers {
            if !layer.image.is_empty() {
                materials.keep(&layer.path, |_, _| Ok(Some(layer.image.to_vec())))?;
            }
        }
    }
    materials.validate()?;
    super::card_play::bind_owned_materials(&mut card.selection, &materials);
    let scope = card.selection.wsn.as_mut().unwrap();
    if data.scenario.is_some() {
        scope.scenario.clone_from(&data.scenario);
    }
    if scope.scenario.is_none() {
        scope.scenario = Files::open(origin)
            .ok()
            .and_then(|files| wsn::scenario_identity(&files).ok());
    }
    if scope.scenario.is_none() {
        scope.origin = Some(origin.canonicalize().unwrap_or_else(|_| origin.to_owned()));
    }
    if let Some(local) = &mut scope.local {
        local.apply(&data.variables);
    }
    Ok(card)
}

pub(super) fn read_owned_beast(item: &BackpackItem, level: u8) -> Result<CombatCard, String> {
    let data = item.wsn.as_ref().ok_or("missing WSN beast data")?;
    let mut card = read_owned_card(data, &item.origin, "BeastCard", level)?;
    card.attached = true;
    if card.uses == Some(0) && !card.has_keycode(RECYCLE_KEYCODE) {
        card.uses = None;
        card.limit = None;
    }
    card.uses = item.remaining_uses.or(card.uses);
    card.saved_attachment = Some(SavedAttachment::Wsn(item.clone()));
    Ok(card)
}

pub(super) fn stored_beast(card: &CombatCard) -> Option<BackpackItem> {
    let SavedAttachment::Wsn(item) = card.saved_attachment.as_ref()? else {
        return None;
    };
    let mut item = item.clone();
    item.remaining_uses = card.uses;
    if let Some(local) = card
        .selection
        .wsn
        .as_ref()
        .and_then(|scope| scope.local.as_ref())
    {
        item.wsn.as_mut().unwrap().variables = local.values();
    }
    Some(item)
}

pub(super) fn item_identity(xml: &str) -> Result<(i32, String), String> {
    stored_card_identity(xml, "ItemCard")
}

pub(super) fn stored_card_identity(xml: &str, kind: &str) -> Result<(i32, String), String> {
    let doc = wsn::parse(xml, "stored WSN card")?;
    let props = property(doc.root_element(), kind)?;
    Ok((
        number(text(props, "Id"), "item ID")?,
        text(props, "Name").to_owned(),
    ))
}

pub(super) fn load_combat_card(
    files: &Files,
    kind: &str,
    id: u32,
    owner_level: u8,
) -> Result<Option<CombatCard>, String> {
    let Some((file, xml)) = files.resource(kind, id as i32)? else {
        return Ok(None);
    };
    let doc = wsn::parse(&xml, &file)?;
    read_card(doc.root_element(), Some(files), owner_level, 0).map(Some)
}

pub(super) fn load_granted_beast(files: &Files, id: u32) -> Result<Option<CombatCard>, String> {
    load_owned_card(files, "BeastCard", id as i32)?
        .map(|item| read_owned_beast(&item, 1))
        .transpose()
}

pub(super) fn card_identity(
    files: &Files,
    kind: &str,
    id: u32,
) -> Result<Option<(String, String)>, String> {
    let Some((file, xml)) = files.resource(kind, id as i32)? else {
        return Ok(None);
    };
    let doc = wsn::parse(&xml, &file)?;
    let props = property(doc.root_element(), kind)?;
    Ok(Some((
        text(props, "Name").to_owned(),
        display_text(text(props, "Description")),
    )))
}
