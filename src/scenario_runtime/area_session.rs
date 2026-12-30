//! Classic and WSN area sessions and their shared battle and card entry points.

use super::*;

/// State returned to the Classic/WSN area runner once the runtime has no pending input.
pub(crate) struct AreaState {
    pub(crate) scene: event::Scene,
    pub(crate) inn_state: InnState,
    pub(crate) status: Vec<MemberStatus>,
    pub(crate) selected: Option<Selected>,
}

impl Area {
    // The regular area runner already reads the visible cards. Parse their
    // keycode event trees only when a field card actually targets one.
    pub(super) fn field_menu_events(&self, state: &EventState) -> Result<&[FieldMenuEvents], String> {
        self.field_menu_events.get_or_init(|| {
            if let Some(files) = &state.wsn_files {
                wsn_content::read_field_menu_events(files, self.id as i32)
            } else if state.classic {
                classic_binary::read_field_menu_events(&self.path)
            } else { Ok(Vec::new()) }
        }).as_deref().map_err(Clone::clone)
    }
}

impl Session {
    pub(crate) fn area_event_effect(
        &mut self,
        effect: &EventEffect,
        selected: Option<Selected>,
    ) -> Result<Value, String> {
        let mut state = self.state.clone();
        state.selected = selected;
        if !effect.ignites() {
            state.apply_event_effect(effect)?;
            return self.advance(state, Vec::new());
        }
        let ignition = state.start_effect_ignition(effect, &self.area)?;
        let frame = Frame {
            next: Some(Continuation::Effect(Box::new(ignition))),
            ..Frame::entry(Roots::default())
        };
        self.advance(state, vec![frame])
    }

    pub(crate) fn area_battle(
        area_path: &Path,
        title: &str,
        id: u32,
        scene: &event::Scene,
        previous_music: &str,
        inn_state: InnState,
        status: Vec<MemberStatus>,
        selected: Option<Selected>,
    ) -> Result<(Self, Value), String> {
        let directory = area_path.parent().unwrap_or_else(|| Path::new("."));
        let battle = Rc::new(if let Some(path) = &scene.wsn_files {
            super::wsn_content::read_battle(path, id)?
        } else {
            classic_binary::read_battle(directory, id)?
        });
        let opening = numeric_event(&battle.events, 5).unwrap_or_default();
        let mut session =
            Self::area_card_session(area_path, title, scene, previous_music, inn_state, status)?;
        let mut state = session.state.clone();
        state.selected = selected;
        if state.status.is_empty() {
            state.status.push(MemberStatus::new(default_member_level()));
            state.party_size = 1;
        }
        for companion in &mut state.classic_companions.0 {
            companion.state.deck = BattleDeck::default();
        }
        state.enter_battle(battle)?;
        let view = session.advance(state, vec![Frame::entry(opening)])?;
        Ok((session, view))
    }

    pub(crate) fn area_card_session(
        path: &Path,
        title: &str,
        scene: &event::Scene,
        previous_music: &str,
        inn_state: InnState,
        status: Vec<MemberStatus>,
    ) -> Result<Self, String> {
        scene.flags.as_ref().map_err(Clone::clone)?;
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        let state = EventState::from_area_scene(
            directory,
            path,
            title,
            scene.clone(),
            previous_music,
            inn_state,
            status,
        );
        let events = if let Some(path) = &scene.wsn_files {
            super::wsn_content::read_area_events(path, scene.area_id)?
        } else {
            classic_binary::read_area_events(path)?
        };
        let area = Rc::new(Area {
            id: scene.area_id as u32,
            path: path.to_owned(),
            cards: Ok(Vec::new()),
            field_menu_events: Default::default(),
            auto_arrange: true,
            backgrounds: Vec::new(),
            events,
        });
        Ok(Self {
            state,
            area,
            pending: None,
            inn: None,
            finished: false,
            camp_open: false,
            party_wiped: false,
            archive: None,
            next_source: None,
        })
    }

    pub(crate) fn into_finished_area_party(
        mut self,
        committed: bool,
    ) -> Result<(InnState, Vec<MemberStatus>, Vec<Value>), String> {
        debug_assert!(self.finished);
        let rows = if committed {
            self.state.inn_state.finish_party_return(&mut self.state.status, &self.state.party_beasts)?
        } else {
            save_party_beasts(&mut self.state.inn_state.party, &self.state.party_beasts);
            self.state.inn_state.party.remove_vanished_members(&self.state.status);
            Vec::new()
        };
        Ok((self.state.inn_state, self.state.status, rows))
    }

    pub(crate) fn into_area_state(self) -> AreaState {
        debug_assert!(self.state.classic && !self.finished && self.pending.is_none());
        self.area_snapshot()
    }

    pub(crate) fn area_snapshot(&self) -> AreaState {
        // A paused battle can be snapshotted without advancing it.
        let state = self.state.clone();
        AreaState {
            scene: event::Scene {
                area_id: self.area.id as i32,
                classic_packages: state.classic_packages,
                wsn_files: state.wsn_files,
                wsn_identity: state.wsn_identity,
                party_environment: state.party_environment,
                wsn_music: state.wsn_music,
                wsn_selected_card: state.wsn_selected_card,
                wsn_card_layout: state.wsn_card_layout,
                wsn_variables: state.wsn_variables,
                flags: Ok(state.variables.expect("area runtime has flags").flags),
                steps: state.classic_steps,
                backgrounds: state.backgrounds,
                party_visible: state.party_visible,
                visual_playback: state.visual_playback.is_some(),
                yield_waits: state.yield_waits,
                capture_stage: state.capture_stage,
                captures: state.captures,
                visual_events: Vec::new(),
                companions: state.classic_companions,
                party_beasts: state.party_beasts,
                info_cards: state.info_cards,
                compatibility: state.classic_compatibility,
            },
            inn_state: state.inn_state,
            status: state.status,
            selected: state.selected,
        }
    }
}

pub(crate) fn area_has_keycode(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    scope: u8,
    category: KeycodeCategory,
    keycode: &str,
) -> Result<(bool, Option<Selected>), String> {
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        CardOperation::Branch,
        |state| state.has_keycode(scope, category, keycode),
    )
}

pub(crate) fn area_change_wsn_expanded_coupon(
    directory: &Path, scene: &mut event::Scene, inn: &mut InnState,
    status: &[MemberStatus], selected: Option<Selected>, change: &WsnCouponChange, name: &str,
) -> Result<Option<Selected>, String> {
    with_area_cards(directory, scene, inn, status, selected, CardOperation::Grant,
        |state| state.apply_wsn_expanded_coupon(change, name)).map(|(_, selected)| selected)
}

pub(crate) fn area_lose_wsn_selected_card(
    directory: &Path, scene: &mut event::Scene, inn: &mut InnState,
    status: &[MemberStatus], selected: Option<Selected>, kind: WsnCardKind,
) -> Result<(), String> {
    with_area_cards(directory, scene, inn, status, selected, CardOperation::Remove,
        |state| state.lose_wsn_selected_card(kind)).map(|_| ())
}

pub(crate) fn area_items(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    remove: bool,
    id: u32,
    quantity: u32,
    scope: u8,
) -> Result<(bool, Option<Selected>), String> {
    let operation = if remove {
        CardOperation::Remove
    } else {
        CardOperation::Branch
    };
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        operation,
        |state| {
            if remove {
                state.remove_item(id, quantity, scope)?;
                Ok(false)
            } else {
                state.has_item(id, quantity, scope)
            }
        },
    )
}

pub(crate) fn area_beasts(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    operation: CardOperation,
    id: u32,
    quantity: u32,
    scope: u8,
) -> Result<(Option<bool>, Option<Selected>), String> {
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        operation,
        |state| match operation {
            CardOperation::Branch => state.has_beast(id, quantity, scope).map(Some),
            CardOperation::Grant => {
                state.give_beast(id, quantity, scope)?;
                Ok(None)
            }
            CardOperation::Remove => {
                state.remove_beast(id, quantity, scope)?;
                Ok(None)
            }
        },
    )
}

pub(crate) enum AreaSkillResult {
    Branch(bool),
    Learn(SkillLearning),
    Continue,
}

pub(crate) fn area_skills(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    operation: CardOperation,
    id: u32,
    quantity: u32,
    scope: u8,
) -> Result<(AreaSkillResult, Option<Selected>), String> {
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        operation,
        |state| match operation {
            CardOperation::Branch => state
                .branch_skill(id, quantity, scope)
                .map(AreaSkillResult::Branch),
            CardOperation::Grant => state
                .give_skill(id, quantity, scope)
                .map(|learning| learning.map_or(AreaSkillResult::Continue, AreaSkillResult::Learn)),
            CardOperation::Remove => state
                .remove_skill(id, quantity, scope)
                .map(|()| AreaSkillResult::Continue),
        },
    )
}

fn with_area_cards<T>(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    operation: CardOperation,
    run: impl FnOnce(&mut EventState) -> Result<T, String>,
) -> Result<(T, Option<Selected>), String> {
    // Queries return the original collections even on error. Mutations commit only on success.
    let move_state = matches!(operation, CardOperation::Branch);
    let party = if move_state {
        std::mem::replace(&mut inn_state.party, Party::new(0))
    } else {
        inn_state.party.clone()
    };
    let companions = if move_state {
        std::mem::take(&mut scene.companions)
    } else {
        scene.companions.clone()
    };
    let party_beasts = if move_state {
        std::mem::take(&mut scene.party_beasts)
    } else {
        scene.party_beasts.clone()
    };
    let mut temporary_inn = InnState::new(0);
    temporary_inn.party = party;
    let temporary_scene = event::Scene {
        area_id: scene.area_id,
        classic_packages: scene.classic_packages.clone(),
        wsn_files: scene.wsn_files.clone(),
        wsn_identity: scene.wsn_identity.clone(),
        party_environment: scene.party_environment,
        wsn_music: Default::default(),
        wsn_selected_card: scene.wsn_selected_card.clone(),
        wsn_card_layout: scene.wsn_card_layout.clone(),
        wsn_variables: HashMap::new(),
        flags: Err(String::new()),
        steps: Err(String::new()),
        backgrounds: Vec::new(),
        party_visible: scene.party_visible,
        visual_playback: false,
        yield_waits: false,
        capture_stage: false,
        captures: Default::default(),
        visual_events: Vec::new(),
        companions,
        party_beasts,
        info_cards: Vec::new(),
        compatibility: scene.compatibility,
    };
    let mut state = EventState::from_area_scene(
        directory,
        Path::new(""),
        "",
        temporary_scene,
        "",
        temporary_inn,
        status.to_vec(),
    );
    state.selected = selected;
    let result = run(&mut state);
    if move_state || result.is_ok() {
        inn_state.party = state.inn_state.party;
        scene.companions = state.classic_companions;
        scene.party_beasts = state.party_beasts;
        scene.wsn_selected_card = state.wsn_selected_card;
    }
    result.map(|value| (value, state.selected))
}

pub(crate) fn select_area_cast(
    party: &Party,
    status: &[MemberStatus],
    scene: &event::Scene,
    selection: event::ClassicRandomCast,
) -> Option<Selected> {
    choose_classic_cast(&classic_area_cast_candidates(
        party,
        status,
        &scene.companions,
        selection,
    ))
}

fn classic_area_cast_candidates(
    party: &Party,
    status: &[MemberStatus],
    companions: &Companions,
    selection: event::ClassicRandomCast,
) -> Vec<Selected> {
    let mut candidates = Vec::new();
    if selection.ranges & 1 != 0 {
        candidates.extend(
            event::classic_member_candidates(status, party.members.as_deref(), true)
                .into_iter()
                .filter(|&slot| selection.matches(&status[usize::from(slot)]))
                .map(Selected::Party),
        );
    }
    if selection.ranges & 4 != 0 {
        candidates.extend(
            companions
                .0
                .iter()
                .filter(|cast| {
                    !cast.state.coupons.contains_key("：Ｒ")
                        && selection.matches(&cast.state.status)
                })
                .map(|cast| Selected::Companion(cast.id)),
        );
    }
    candidates
}

fn choose_classic_cast(candidates: &[Selected]) -> Option<Selected> {
    (!candidates.is_empty()).then(|| candidates[random_below(candidates.len() as u32) as usize])
}

impl EventState {
    fn from_area_scene(
        directory: &Path,
        path: &Path,
        title: &str,
        scene: event::Scene,
        previous_music: &str,
        inn_state: InnState,
        status: Vec<MemberStatus>,
    ) -> Self {
        let event::Scene {
            area_id: _,
            classic_packages,
            wsn_files,
            wsn_identity,
            party_environment,
            wsn_music,
            wsn_selected_card,
            wsn_card_layout,
            wsn_variables,
            flags,
            steps: classic_steps,
            backgrounds,
            party_visible,
            visual_playback,
            yield_waits,
            capture_stage,
            captures,
            visual_events: _,
            companions: classic_companions,
            party_beasts,
            info_cards,
            compatibility: classic_compatibility,
        } = scene;
        Self {
            wsn_files,
            wsn_identity,
            party_environment,
            scenario_ignition: false,
            wsn_selected_card,
            wsn_card_layout,
            wsn_variables,
            summary: path.to_owned(),
            title: title.to_owned(),
            directory: directory.to_owned(),
            party_size: status.len() as u8,
            member_names: None,
            selected: None,
            battle: None,
            enemy_states: HashMap::new(),
            battle_decks: Vec::new(),
            battle_round: BattleRound::default(),
            card_activation: None,
            effect_targets: None,
            party_beasts,
            field_card_report: None,
            music: previous_music.to_owned(),
            wsn_music,
            audio: Vec::new(),
            variables: flags.ok().map(|flags| NextVariables {
                flags,
                ..NextVariables::default()
            }),
            classic: true,
            classic_steps,
            classic_compatibility,
            classic_packages,
            classic_companions,
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: visual_playback.then(Vec::new),
            yield_waits,
            capture_stage,
            captures,
            waits_ms: Vec::new(),
            backgrounds,
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible,
            info_cards,
            inn_state,
            status,
        }
    }

    pub(super) fn select_classic_random_cast(
        &mut self,
        selection: event::ClassicRandomCast,
    ) -> Result<bool, String> {
        let mut candidates = classic_area_cast_candidates(
            &self.inn_state.party,
            &self.status,
            &self.classic_companions,
            selection,
        );
        if selection.ranges & 2 != 0 {
            for index in self.visible_card_search_enemies()? {
                let target = Selected::Enemy(index);
                if !self.fighter_reversed(target)
                    && selection.matches(&self.enemy_state(index)?.status)
                {
                    candidates.push(target);
                }
            }
        }
        let selected = choose_classic_cast(&candidates);
        self.selected = selected.or(self.selected);
        Ok(selected.is_some())
    }

    pub(super) fn give_classic_item(
        &mut self,
        id: i32,
        quantity: i32,
        scope: u8,
    ) -> Result<(), String> {
        if scope == 0 && quantity > 0 {
            self.selected = self.selected.or_else(|| {
                event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                    .map(Selected::Party)
            });
            if let Some(cast @ (Selected::Enemy(_) | Selected::Companion(_))) = self.selected {
                let state = self.cast_state(cast)?;
                let level = state.status.level;
                let count = (quantity as usize)
                    .min(event::item_pocket_capacity(level).saturating_sub(state.item_cards.len()));
                let mut item = BackpackItem::load(&self.directory, self.wsn_files.as_deref(), id)?;
                let card = if count > 0 {
                    Some(super::read_stored_item(&item)?)
                } else {
                    None
                };
                if count < quantity as usize {
                    item.quantity = quantity as u32 - count as u32;
                    self.inn_state.party.store_classic_item(item)?;
                }
                let Some(card) = card else {
                    return Ok(());
                };
                let state = self.cast_state(cast)?;
                for _ in 0..count {
                    let slot = state.item_cards.len() as u32;
                    state.items.push(BattleCard::Item {
                        slot,
                        name: card.selection.name.as_str().into(),
                    });
                    state.item_cards.push(card.new_instance());
                }
                state.deck.discard_hand = true;
                return Ok(());
            }
        }
        let selected = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        self.inn_state.party.grant_classic_item(
            &self.directory,
            self.wsn_files.as_deref(),
            id,
            quantity,
            scope,
            selected,
            &self.status,
        )
    }
}
