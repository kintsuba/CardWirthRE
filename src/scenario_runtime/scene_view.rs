//! Scenario menu layout and visual updates.

use super::*;
use crate::card_layout::{AutoLayout, VisibleCards};

pub(super) enum CoordinateTransform {
    Absolute(i32, i32),
    Relative(i32, i32),
    Percentage(i32, i32),
}

impl CoordinateTransform {
    pub(super) fn read(input: &mut &[u8]) -> Result<Self, String> {
        let mode = byte(input, "NEXT coordinate mode")?;
        let x = signed_number(input, "NEXT horizontal coordinate")?;
        let y = signed_number(input, "NEXT vertical coordinate")?;
        match mode {
            0 => Ok(Self::Absolute(x, y)),
            1 => Ok(Self::Relative(x, y)),
            2 => Ok(Self::Percentage(x, y)),
            _ => Err(format!("unsupported NEXT coordinate mode {mode}")),
        }
    }

    pub(super) fn apply(&self, x: i64, y: i64) -> (i64, i64) {
        match *self {
            Self::Absolute(a, b) => (i64::from(a), i64::from(b)),
            Self::Relative(a, b) => (x + i64::from(a), y + i64::from(b)),
            Self::Percentage(a, b) => {
                let scale =
                    |value: i64, percent: i32| (value * i64::from(percent) + 50).div_euclid(100);
                (scale(x, a), scale(y, b))
            }
        }
    }
}

impl MenuPosition {
    // Reboot set_autospread for normal 80×110 menu cards.
    fn auto(index: usize, count: usize) -> Self {
        let (x, y) = AutoLayout::Menu.coordinates(index, count);
        Self { x, y, scale: 100 }
    }
}

impl EventState {
    // WSN Move/Card applies to exactly the current table or enemy group,
    // includes flag-hidden sprites and never targets companions.
    pub(super) fn move_wsn_cards(
        &mut self, command: &crate::wsn_card_move::CardMove,
    ) -> Result<(), String> {
        if command.is_noop() { return Ok(()); }
        if let Some(battle) = self.battle.clone() {
            let moves = self.move_wsn_enemies(command, &battle)?;
            if self.visual_playback.is_some() && !moves.is_empty() {
                let scene = json!({"battle": self.battle_view(&battle)?});
                self.record_wsn_move(json!({"kind": "wsn_enemy_cards"}), moves, scene);
            }
            return Ok(());
        }
        let flags = self.variables()?.flags.clone();
        let default_layer = self.classic_compatibility.card_layer(None);
        let visible = |flag: &str| flags.get(flag).is_none_or(|f| f.value);
        let moves = self.wsn_card_layout.move_menu(command,
            visible, default_layer);
        if self.visual_playback.is_some() && !moves.is_empty() {
            let cards = self.wsn_card_layout.menu_view(
                visible,
                default_layer, &self.inn_state.party,
                |name| super::variable_scope::expand_wsn_text(
                    name, None, Default::default(), self.scenario_wsn_tables()));
            self.record_wsn_move(
                json!({"kind": "menu_cards", "wsn": true}),
                moves,
                json!({"cards": cards}),
            );
        }
        Ok(())
    }

    fn move_wsn_enemies(
        &mut self,
        command: &crate::wsn_card_move::CardMove,
        battle: &Battle,
    ) -> Result<Vec<Value>, String> {
        let visible = self.wsn_visible_enemies(battle)?;
        let positions = self.wsn_enemy_positions(battle, &visible);
        let mut moves = Vec::new();
        for (id, enemy) in battle.enemies.iter().enumerate() {
            if enemy.group != command.group || self.fighter_vanished(Selected::Enemy(id)) {
                continue;
            }
            let old = positions[id];
            let new = command.apply(old);
            self.wsn_card_layout.saved.enemies.insert(id, new);
            if visible.contains(id) {
                moves.push(command.move_signal(id, old, new, enemy.dealing_speed));
            }
        }
        Ok(moves)
    }

    fn record_wsn_move(&mut self, mut frame: Value, moves: Vec<Value>, mut scene: Value) {
        scene["scene_frame_required"] = Value::Bool(true);
        self.write_background_view(&mut scene);
        frame["animation"] = json!("flip");
        frame["cards"] = Value::Array(moves);
        frame["scene"] = scene;
        if let Some(playback) = &mut self.visual_playback {
            playback.push(frame);
        }
    }

    pub(super) fn wsn_visible_enemies(&mut self, battle: &Battle) -> Result<VisibleCards, String> {
        let mut visible = VisibleCards::new(battle.enemies.len());
        for (id, enemy) in battle.enemies.iter().enumerate() {
            if self.enemy_visible(id, enemy)? { visible.show(id); }
        }
        Ok(visible)
    }

    // Reboot redraws immediately on a visibility-changing flag command;
    // non-flag removal (VanishTarget) is handled at round preparation instead.
    pub(super) fn wsn_auto_enemy_count(&mut self) -> Result<Option<usize>, String> {
        let Some(battle) = self.battle.clone().filter(|b| b.auto_arrange && self.wsn_files.is_some()) else {
            return Ok(None);
        };
        Ok(Some(self.wsn_visible_enemies(&battle)?.count()))
    }

    pub(super) fn wsn_redraw_changed_enemies(&mut self, before: Option<usize>) -> Result<(), String> {
        if let Some(before) = before {
            if let Some(after) = self.wsn_auto_enemy_count()? {
                if before != after {
                    self.wsn_card_layout.saved.reset_enemy_spread();
                    self.battle_round.wsn_spread_count = Some(after);
                }
            }
        }
        Ok(())
    }

    pub(super) fn wsn_enemy_positions(&self, battle: &Battle, visible: &VisibleCards) -> Vec<crate::wsn_card_move::Position> {
        use crate::wsn_card_move::Position;
        battle.enemies.iter().enumerate().map(|(id, enemy)| {
            let layer = self.wsn_card_layout.saved.enemy_layers.get(&id).copied()
                .unwrap_or_else(|| self.classic_compatibility.card_layer(enemy.layer));
            self.wsn_card_layout.saved.enemies.get(&id).copied().unwrap_or_else(|| {
                if battle.auto_arrange {
                    let (x, y) = visible.coordinates(id, AutoLayout::Enemy);
                    Position::new(x, y, 100, layer)
                } else {
                    Position::new(enemy.x, enemy.y, enemy.scale as i32, layer)
                }
            })
        }).collect()
    }

    pub(super) fn scene_frame_required(&self, area: &Area) -> bool {
        // NEXT offers original coordinates for auto-layout cards too.
        let positioned = self.battle.is_none()
            && !self.classic
            && area.cards().is_ok_and(|cards| !cards.is_empty());
        positioned || background::background_requires_stage_frame(&self.backgrounds)
    }

    pub(super) fn card_visible(&mut self, card: &MenuCard) -> Result<bool, String> {
        if card.flag.is_empty() {
            return Ok(true);
        }
        let next_menu = !self.classic && self.wsn_files.is_none();
        self.variables()?
            .flags
            .get(&card.flag)
            .map(|flag| flag.value)
            // NEXT retains a menu card with an unresolved visibility reference.
            // This is not a default value for flag reads in the event interpreter.
            .or_else(|| next_menu.then_some(true))
            .ok_or_else(|| format!("undefined NEXT menu card flag {:?}", card.flag))
    }

    fn visible_menu<'a>(&mut self, area: &'a Area) -> Result<Vec<(usize, &'a MenuCard)>, String> {
        let mut visible = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            if self.card_visible(card)? {
                visible.push((id, card));
            }
        }
        Ok(visible)
    }

    pub(super) fn move_menu_cards(
        &mut self,
        area: &Area,
        group: &str,
        transform: &CoordinateTransform,
        flip: bool,
    ) -> Result<(), String> {
        let layout = self.menu_layout(area)?;
        let mut cards = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            if card.group != group {
                continue;
            }
            let position = layout.get(&id).copied().unwrap_or_else(|| {
                self.moved_menu_cards
                    .get(&id)
                    .copied()
                    .unwrap_or(card.position)
            });
            let x = i64::from(position.x);
            let y = i64::from(position.y);
            let (x, y) = match *transform {
                CoordinateTransform::Percentage(a, b) => (
                    (x * i64::from(a)).div_euclid(100),
                    (y * i64::from(b)).div_euclid(100),
                ),
                _ => transform.apply(x, y),
            };
            let clamp = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            let next = MenuPosition {
                x: clamp(x),
                y: clamp(y),
                scale: position.scale,
            };
            self.moved_menu_cards.insert(id, next);
            if layout.contains_key(&id) && (position.x, position.y) != (next.x, next.y) {
                cards.push(json!({
                    "id": id,
                    "from": { "x": position.x, "y": position.y },
                    "to": { "x": next.x, "y": next.y },
                }));
            }
        }
        if !cards.is_empty() {
            self.record_movement(
                area,
                json!({
                    "kind": "menu_cards",
                    "animation": if flip { "flip" } else { "slide" },
                    "cards": cards,
                }),
            )?;
        }
        Ok(())
    }

    pub(super) fn record_movement(&mut self, area: &Area, movement: Value) -> Result<(), String> {
        if self.visual_playback.is_some() {
            self.record_visual_event(area, movement.clone())?;
        }
        self.movements.push(movement);
        Ok(())
    }

    pub(super) fn record_visual_event(
        &mut self,
        area: &Area,
        mut event: Value,
    ) -> Result<(), String> {
        let mut scene = json!({"scene_frame_required": self.scene_frame_required(area)});
        if self.battle.is_none() {
            scene["cards"] = json!(self.area_cards_view(area)?);
        }
        self.write_background_view(&mut scene);
        event["scene"] = scene;
        self.visual_playback.as_mut().unwrap().push(event);
        Ok(())
    }

    fn menu_layout(&mut self, area: &Area) -> Result<HashMap<usize, MenuPosition>, String> {
        let visible = self.visible_menu(area)?;
        let mut layout = HashMap::new();
        for (index, &(id, card)) in visible.iter().enumerate() {
            let position = self.moved_menu_cards.get(&id).copied().unwrap_or_else(|| {
                if area.auto_arrange {
                    MenuPosition::auto(index, visible.len())
                } else {
                    card.position
                }
            });
            layout.insert(id, position);
        }
        Ok(layout)
    }

    pub(super) fn area_cards_view(&mut self, area: &Area) -> Result<Vec<Value>, String> {
        let layout = self.menu_layout(area)?;
        let mut cards = Vec::new();
        for (id, card) in area.cards()?.iter().enumerate() {
            let Some(position) = layout.get(&id) else {
                continue;
            };
            let label = if card.expand_variables {
                self.variables()?.expand_text(&card.name, true)
            } else {
                card.name.clone()
            };
            let mut view = json!({
                "id": id, "label": label, "description": card.description,
                "image_path": card.image_path, "layer": 100,
                "x": position.x, "y": position.y, "scale": position.scale,
            });
            if !card.image.is_empty() {
                view["image"] = json!(card.image);
            }
            cards.push(view);
        }
        Ok(cards)
    }

    pub(super) fn area_view(&mut self, area: &Area) -> Result<Value, String> {
        Ok(json!({
            "phase": "area", "finished": false, "cards": self.area_cards_view(area)?,
            "bgm": self.bgm, "sounds": self.sounds,
        }))
    }
}
