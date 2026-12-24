use std::{fs, path::Path};

use crate::event::{decode, read_field, read_i32, read_triggered, take, Conversation};

#[derive(Clone, Copy)]
pub struct CardPlacement {
    pub x: i32,
    pub y: i32,
    pub scale: i32,
}

#[derive(Clone)]
pub struct Card {
    pub name: String,
    pub large_menu: bool,
    pub expand_variables: bool,
    pub description: String,
    pub flag: String,
    pub image_path: String,
    pub image: Vec<u8>,
    pub image_layers: Vec<crate::wsn_art::Layer>,
    pub layer: Option<u32>,
    pub placement: Option<CardPlacement>,
    pub group: String,
    pub dealing_speed: Option<u8>,
    pub click: Option<Conversation>,
}

pub(crate) fn find_item(directory: &Path, id: i32) -> Result<(String, Vec<u8>), String> {
    find_item_optional(directory, id)?
        .ok_or_else(|| format!("no readable classic item with ID {id}"))
}

pub(crate) fn find_item_optional(
    directory: &Path,
    id: i32,
) -> Result<Option<(String, Vec<u8>)>, String> {
    find_classic_card(directory, id, 3)
}

pub(crate) fn find_classic_card(
    directory: &Path,
    id: i32,
    kind: u8,
) -> Result<Option<(String, Vec<u8>)>, String> {
    let mut found = None;
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wid"))
            || !path.is_file()
        {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let item = read_classic_card_header(&mut bytes.as_slice(), kind)
            .map(|header| header.map(|(id, name, _)| (id, name)))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if let Some((item_id, name)) = item {
            if item_id == id && found.replace((name, bytes)).is_some() {
                return Err(format!("duplicate classic card ID {id} for kind {kind}"));
            }
        }
    }
    Ok(found)
}

// Classic ItemCard header, as documented by CardWirthPy Reboot cw/binary/item.py.
pub(crate) fn read_item_identity(input: &[u8]) -> Result<Option<(i32, String)>, String> {
    let mut input = input;
    read_item_header(&mut input).map(|header| header.map(|(id, name, _)| (id, name)))
}

fn read_item_header(input: &mut &[u8]) -> Result<Option<(i32, String, bool)>, String> {
    read_classic_card_header(input, 3)
}

pub(crate) fn read_classic_card_header(
    input: &mut &[u8],
    kind: u8,
) -> Result<Option<(i32, String, bool)>, String> {
    let Some(body) = input.strip_prefix(&[kind]) else {
        return Ok(None);
    };
    *input = body;
    read_field(input, "item image")?;
    let name = read_field(input, "item name")?;
    let stored_id = read_i32(input, "item ID")?;
    let id = match stored_id {
        n @ 0..=19_999 => n,
        n @ 20_000..=39_999 => n - 20_000,
        n @ 40_000..=49_999 => n - 40_000,
        n @ 50_000..=59_999 => n - 50_000,
        _ => return Ok(None),
    };
    Ok(Some((id, decode(name)?, stored_id >= 40_000)))
}

pub(crate) fn classic_item_matches(
    mut input: &[u8],
    expected_name: &str,
    expected_description: &str,
) -> Result<bool, String> {
    let (_, name, _) = read_item_header(&mut input)?.ok_or("unsupported classic item header")?;
    // Header-only items in early saves have no description to compare.
    if name != expected_name || input.is_empty() {
        return Ok(false);
    }
    let description = decode(read_field(&mut input, "item description")?)?;
    Ok(description.replace("\r\n", "\n") == expected_description)
}

pub(crate) fn classic_item_description(mut input: &[u8]) -> Result<String, String> {
    read_item_header(&mut input)?.ok_or("unsupported classic item header")?;
    decode(read_field(&mut input, "item description")?).map(|text| text.replace("\r\n", "\n"))
}

pub(crate) fn classic_item_has_keycode(mut input: &[u8], keycode: &str) -> Result<bool, String> {
    let (_, name, modern_motion) =
        read_item_header(&mut input)?.ok_or("unsupported classic item header")?;
    if name == keycode {
        return Ok(true);
    }
    // Early prototype saves accepted a WID containing only the item header.
    if input.is_empty() {
        return Ok(false);
    }
    read_field(&mut input, "item description")?;
    take(&mut input, 18, "item aptitude and effect options")?;
    let count = u32::try_from(read_i32(&mut input, "item motion count")?)
        .map_err(|_| "invalid classic item motion count")?;
    for _ in 0..count {
        let kind = take(&mut input, 1, "item motion kind")?[0];
        take(
            &mut input,
            if modern_motion { 7 } else { 2 },
            "item motion options",
        )?;
        let size = match kind {
            0 | 1 => 5,
            2 | 6 | 7 => 0,
            3 | 4 => {
                if modern_motion {
                    4
                } else {
                    0
                }
            }
            5 => {
                if modern_motion {
                    8
                } else {
                    4
                }
            }
            _ => return Err(format!("unsupported classic item motion kind {kind}")),
        };
        take(&mut input, size, "item motion properties")?;
    }
    take(&mut input, 12, "item enhancements")?;
    read_field(&mut input, "item sound")?;
    read_field(&mut input, "item sound")?;
    let mut found = false;
    for _ in 0..5 {
        found |= decode(read_field(&mut input, "item keycode")?)? == keycode;
    }
    Ok(found)
}

pub fn read_cards(input: &mut &[u8]) -> Result<Vec<Card>, String> {
    // Classic v4 Area stores menu cards between its events and backgrounds.
    // CardWirthPy Reboot, cw/binary/area.py (Area and MenuCard).
    let spread = take(input, 1, "menu card spread")?[0];
    if !matches!(spread, 0 | 1) {
        return Err(format!("unsupported menu card spread {spread}"));
    }
    let count = read_i32(input, "menu card count")?;
    if count < 0 {
        return Err("invalid menu card count".into());
    }
    let mut cards = Vec::new();
    for index in 0..count {
        cards.push(read_card(input, spread == 1).map_err(|error| format!("menu card {index}: {error}"))?);
    }
    Ok(cards)
}

fn read_card(input: &mut &[u8], custom_position: bool) -> Result<Card, String> {
    take(input, 1, "menu card header")?;
    let image_size = usize::try_from(read_i32(input, "menu card embedded image")?)
        .map_err(|_| "invalid menu card embedded image length")?;
    let image = take(input, image_size, "menu card embedded image")?.to_vec();
    let name = decode(read_field(input, "menu card name")?)?;
    read_i32(input, "menu card reserved field")?;
    let description = decode(read_field(input, "menu card description")?)?.replace("\r\n", "\n");

    // MenuCard.lclick_event in cw/sprite/card.py starts ignition 1.
    let click = read_triggered(input, 1)?;

    let flag = decode(read_field(input, "menu card flag")?)?;
    let scale = read_i32(input, "menu card scale")?;
    let x = read_i32(input, "menu card left")?;
    let y = read_i32(input, "menu card top")?;
    let path = read_field(input, "menu card image path")?;
    let image_path = if image_size == 0 {
        decode(path)?
    } else {
        String::new()
    };
    Ok(Card {
            large_menu: false,
        name,
        expand_variables: false,
        description,
        flag,
        image_path,
        image,
        image_layers: Vec::new(),
        layer: None,
        placement: custom_position.then_some(CardPlacement { x, y, scale }),
        group: String::new(),
        dealing_speed: None,
        click,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(bytes: &mut Vec<u8>, value: i32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn field(bytes: &mut Vec<u8>, value: &[u8]) {
        number(bytes, value.len() as i32);
        bytes.extend_from_slice(value);
    }

    fn fixture(image: &[u8], click: bool) -> Vec<u8> {
        let mut bytes = vec![1];
        number(&mut bytes, 1);
        bytes.push(0);
        field(&mut bytes, image);
        field(&mut bytes, b"\x93\x58\x8e\xe5\0");
        number(&mut bytes, 0);
        field(&mut bytes, b"description\0");
        number(&mut bytes, i32::from(click));
        if click {
            number(&mut bytes, 1);
            bytes.push(0);
            field(&mut bytes, b"Start\0");
            number(&mut bytes, 40_001);
            bytes.push(6);
            field(&mut bytes, b"Message\0");
            number(&mut bytes, 40_000);
            field(&mut bytes, b"");
            field(&mut bytes, b"Hello\0");
            number(&mut bytes, 1);
            number(&mut bytes, 1);
            field(&mut bytes, b"");
        }
        field(&mut bytes, b"Visible\0");
        number(&mut bytes, 100);
        number(&mut bytes, -5);
        number(&mut bytes, 10);
        field(&mut bytes, b"portrait.bmp\0");
        bytes
    }

    #[test]
    fn reads_menu_card_with_embedded_image_and_flag() {
        let cards = read_cards(&mut fixture(b"BM\0", false).as_slice()).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "店主");
        assert_eq!(cards[0].description, "description");
        assert_eq!(cards[0].flag, "Visible");
        assert!(cards[0].image_path.is_empty());
        assert_eq!(cards[0].image, b"BM\0");
        assert!(cards[0].click.is_none());
        let position = cards[0].placement.unwrap();
        assert_eq!((position.x, position.y, position.scale), (-5, 10, 100));
        let mut automatic = fixture(b"BM\0", false);
        automatic[0] = 0;
        assert!(read_cards(&mut automatic.as_slice()).unwrap()[0].placement.is_none());
    }

    #[test]
    fn reads_click_event_before_card_flag_and_image_path() {
        let cards = read_cards(&mut fixture(&[], true).as_slice()).unwrap();
        let card = &cards[0];
        assert_eq!(card.flag, "Visible");
        assert_eq!(card.image_path, "portrait.bmp");
        assert!(card.image.is_empty());
        let mut event = card.click.clone().unwrap();
        let mut inn_state = crate::inn::InnState::new(0);
        event
            .start(
                &mut inn_state,
                &mut [],
                Path::new("."),
                &mut crate::event::Scene::new(Ok(Default::default())),
            )
            .unwrap();
        assert_eq!(event.message().unwrap().0, "Hello");
    }

    #[test]
    fn rejects_truncated_menu_card() {
        let bytes = fixture(b"BM\0", true);
        for length in 0..bytes.len() {
            assert!(
                read_cards(&mut &bytes[..length]).is_err(),
                "length {length}"
            );
        }
    }
}
