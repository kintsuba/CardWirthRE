use crate::{cards::Card, event::Party};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Position {
    pub x: i32,
    pub y: i32,
    pub scale: u32,
    pub layer: u32,
}

impl Position {
    pub(crate) fn new(x: i32, y: i32, scale: i32, layer: u32) -> Self {
        Self { x, y, scale: if scale > 0 { scale.clamp(1, 1000) as u32 } else { 100 }, layer }
    }

    pub(crate) fn auto_enemy(index: usize, count: usize, layer: u32) -> Self {
        let (index, count, y) = if count <= 6 {
            (index, count, 75)
        } else {
            let first = count.div_ceil(2);
            if index < first { (index, first, 7) } else { (index-first, count-first, 142) }
        };
        Self::new((637 - 100 * count as i32).div_euclid(2) + 100 * index as i32, y, 100, layer)
    }

    // Reboot uses normal 80x110 cards in its auto-layout area. Hidden cards
    // have their original (0,0) position until displayed.
    pub(crate) fn auto(index: usize, count: usize, layer: u32) -> Self {
        let (index, count, y) = if count <= 6 {
            (index, count, 85)
        } else {
            let first = count.div_ceil(2);
            if index < first { (index, first, 27) } else { (index - first, count - first, 142) }
        };
        Self::new((637 - 85 * count as i32).div_euclid(2) + 85 * index as i32, y, 100, layer)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CoordinateMode { Keep, Absolute, Relative, Percentage }

#[derive(Clone)]
pub(crate) struct CardMove {
    pub group: String,
    pub mode: CoordinateMode,
    pub x: i32,
    pub y: i32,
    pub scale: Option<u32>,
    pub layer: Option<u32>,
    pub speed: Option<u8>,
    pub force_speed: bool,
}

impl CardMove {
    pub(crate) fn is_noop(&self) -> bool {
        self.group.is_empty() || (matches!(self.mode, CoordinateMode::Keep)
            && self.scale.is_none() && self.layer.is_none())
    }

    pub(crate) fn apply(&self, old: Position) -> Position {
        let x = i128::from(old.x);
        let y = i128::from(old.y);
        let a = i128::from(self.x);
        let b = i128::from(self.y);
        let (x, y) = match self.mode {
            CoordinateMode::Keep => (x, y),
            CoordinateMode::Absolute => (a, b),
            CoordinateMode::Relative => (x + a, y + b),
            CoordinateMode::Percentage => {
                // Both original Py and Reboot compute y from the UPDATED x
                // (not old y), and use floor division. Preserve that WSN quirk.
                let next_x = (x * a).div_euclid(100);
                (next_x, (next_x * b).div_euclid(100))
            }
        };
        let bound = |v: i128| v.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32;
        Position { x: bound(x), y: bound(y), scale: self.scale.unwrap_or(old.scale),
                   layer: self.layer.unwrap_or(old.layer) }
    }

    pub(crate) fn move_signal(&self, id: usize, old: Position, new: Position, card_speed: Option<u8>) -> Value {
        let speed = if self.force_speed { self.speed.or(card_speed) } else { card_speed.or(self.speed) };
        json!({"id": id, "from": old, "to": new, "speed": speed})
    }
}

// Menu positions survive area transitions only for the matching group/index
// pairs present in the new area. Enemy repositioning is local to a live battle.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct SavedPositions {
    menus: HashMap<String, HashMap<usize, Position>>,
    pub enemies: HashMap<usize, Position>,
}

impl SavedPositions {
    pub(crate) fn retain_groups<'a>(&mut self, groups: impl IntoIterator<Item = &'a str>) {
        let mut counts = HashMap::<&str, usize>::new();
        for group in groups {
            if !group.is_empty() { *counts.entry(group).or_default() += 1; }
        }
        self.menus.retain(|group, entries| {
            let Some(count) = counts.get(group.as_str()) else { return false; };
            entries.retain(|&index, _| index < *count);
            !entries.is_empty()
        });
    }

    pub(crate) fn group_position(&self, group: &str, index: usize) -> Option<Position> {
        self.menus.get(group)?.get(&index).copied()
    }
}

#[derive(Clone, Default)]
pub(crate) struct Layout {
    cards: Rc<[Card]>,
    pub saved: SavedPositions,
}

impl Layout {
    pub(crate) fn install_area(&mut self, cards: &[Card]) {
        self.cards = Rc::from(cards);
        self.restore_area_groups();
    }

    pub(crate) fn restore_area_groups(&mut self) {
        self.saved.enemies.clear();
        self.saved.retain_groups(self.cards.iter().map(|card| card.group.as_str()));
    }

    pub(crate) fn has_menu_moves(&self) -> bool { !self.saved.menus.is_empty() }

    fn menu_positions(&self, visible: &[usize], default_layer: u32) -> Vec<(usize, Position, bool)> {
        let mut indices = HashMap::<&str, usize>::new();
        self.cards.iter().enumerate().map(|(id, card)| {
            let index = indices.entry(&card.group).or_default();
            let key = *index;
            *index += 1;
            let authored = card.layer.unwrap_or(default_layer);
            let moved = self.saved.group_position(&card.group, key);
            let position = moved.or_else(|| card.placement.map(|p| Position::new(p.x,p.y,p.scale,authored)))
                .unwrap_or_else(|| visible.iter().position(|&v| v==id)
                    .map_or(Position::new(0,0,100,authored), |i| Position::auto(i,visible.len(),authored)));
            (key, position, moved.is_some() || card.placement.is_some())
        }).collect()
    }

    pub(crate) fn move_menu(&mut self, command: &CardMove, visible: impl Fn(&str) -> bool,
                              default_layer: u32) -> Vec<Value> {
        if command.is_noop() { return Vec::new(); }
        let visible = self.visible_ids(&visible);
        let positions = self.menu_positions(&visible, default_layer);
        let mut moves = Vec::new();
        for (id, card) in self.cards.iter().enumerate() {
            if card.group != command.group { continue; }
            let (index, old, _) = positions[id];
            let new = command.apply(old);
            self.saved.menus.entry(card.group.clone()).or_default().insert(index, new);
            if visible.contains(&id) {
                moves.push(command.move_signal(id, old, new, card.dealing_speed));
            }
        }
        moves
    }

    fn visible_ids(&self, visible: impl Fn(&str) -> bool) -> Vec<usize> {
        self.cards.iter().enumerate().filter(|(_, c)| c.flag.is_empty() || visible(&c.flag))
            .map(|(id, _)| id).collect()
    }

    pub(crate) fn menu_view(&self, visible: impl Fn(&str) -> bool, default_layer: u32,
                           party: &Party, expand: impl Fn(&str) -> String) -> Vec<Value> {
        let visible = self.visible_ids(visible);
        let positions = self.menu_positions(&visible, default_layer);
        let fixed = self.has_menu_moves();
        visible.into_iter().map(|id| {
            let card = &self.cards[id];
            let label = if card.expand_variables { expand(&card.name) } else { card.name.clone() };
            let (_, pos, positioned) = positions[id];
            let mut view = json!({"id":id,"label":label,"description":card.description,
                "image_path":card.image_path,"layer":pos.layer});
            if !card.image.is_empty() { view["image"] = json!(card.image); }
            if !card.image_layers.is_empty() {
                view["image_layers"] = json!(crate::event::talk_portraits::expand_pc_layers(&card.image_layers, party));
            }
            if fixed || positioned {
                view["x"] = json!(pos.x); view["y"] = json!(pos.y); view["scale"] = json!(pos.scale);
            }
            view
        }).collect()
    }
}
