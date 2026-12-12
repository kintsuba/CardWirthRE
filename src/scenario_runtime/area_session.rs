//! Classic and WSN area sessions and their shared battle and card entry points.

use super::*;

impl Session {
    pub(crate) fn area_event_effect(
        &mut self,
        effect: &EventEffect,
        selected: Option<Selected>,
    ) -> Result<Value, String> {
        let mut state = self.state.clone();
        state.selected = selected;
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
        let battle = Rc::new(if let Some(path) = &scene.wsn_path {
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
        state.battle_decks = vec![BattleDeck::default(); state.status.len()];
        for companion in &mut state.classic_companions.0 {
            companion.state.deck = BattleDeck::default();
        }
        state.begin_battle_music(&battle, None);
        state.battle = Some(battle.clone());
        state.initialize_death_events(&battle);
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
        let events = if let Some(path) = &scene.wsn_path {
            super::wsn_content::read_area_events(path, scene.area_id)?
        } else {
            classic_binary::read_area_events(path)?
        };
        let area = Rc::new(Area {
            id: scene.area_id as u32,
            path: path.to_owned(),
            cards: Ok(Vec::new()),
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
        })
    }

    pub(crate) fn battle_party(&self) -> (InnState, Vec<MemberStatus>) {
        let mut inn_state = self.state.inn_state.clone();
        if self.finished {
            save_party_beasts(&mut inn_state.party, &self.state.party_beasts);
            inn_state.party.remove_vanished_members(&self.state.status);
        }
        (inn_state, self.state.status.clone())
    }

    pub(crate) fn area_selection(&self) -> Option<Selected> {
        self.state.selected
    }

    pub(crate) fn area_scene(&self) -> event::Scene {
        let flags = self.state.variables.as_ref().unwrap().flags.clone();
        event::Scene {
            area_id: self.area.id as i32,
            wsn_path: self.state.wsn_path.clone(),
            wsn_identity: self.state.wsn_identity.clone(),
            party_environment: self.state.party_environment,
            wsn_music: self.state.wsn_music.clone(),
            wsn_selected_card: self.state.wsn_selected_card.clone(),
            wsn_variables: self.state.wsn_variables.clone(),
            flags: Ok(flags),
            steps: self.state.classic_steps.clone(),
            backgrounds: self.state.backgrounds.clone(),
            party_visible: self.state.party_visible,
            companions: self.state.classic_companions.clone(),
            party_beasts: self.state.party_beasts.clone(),
            info_cards: self.state.info_cards.clone(),
            compatibility: self.state.classic_compatibility,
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

pub(crate) fn area_wsn_coupon_branch(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    nodes: &[event::Node],
    id: usize,
    branch: &WsnCouponBranch,
) -> Result<(Option<usize>, Option<Selected>), String> {
    let node = event_actions::convert_node(nodes, id);
    let flags = scene.flags.as_ref().ok().cloned();
    let steps = scene.steps.clone();
    let variants = scene.wsn_variables.clone();
    let inn_name = inn_state.name.clone();
    let selected_card = scene.wsn_selected_card.clone();
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        CardOperation::Branch,
        |state| {
            state.variables = flags.map(|flags| NextVariables {
                flags,
                ..NextVariables::default()
            });
            state.classic_steps = steps;
            state.wsn_variables = variants;
            state.inn_state.name = inn_name;
            state.wsn_selected_card = selected_card;
            let child = state.wsn_coupon_branch(&node, branch)?;
            Ok(child.and_then(|child| {
                node.children
                    .iter()
                    .position(|candidate| Rc::ptr_eq(candidate, &child))
                    .map(|index| nodes[id].children[index])
            }))
        },
    )
}

pub(crate) fn area_wsn_keycode_branch(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    branch: &WsnKeycodeBranch,
) -> Result<(bool, Option<Selected>), String> {
    let selected_card = scene.wsn_selected_card.clone();
    let ((found, card), selected) = with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        CardOperation::Branch,
        |state| {
            state.wsn_selected_card = selected_card;
            let found = state.wsn_keycode_branch(branch)?;
            Ok((found, state.wsn_selected_card.take()))
        },
    )?;
    scene.wsn_selected_card = card;
    Ok((found, selected))
}

pub(crate) fn area_wsn_item_branch(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    branch: WsnItemBranch,
) -> Result<(bool, Option<Selected>), String> {
    with_area_cards(
        directory,
        scene,
        inn_state,
        status,
        selected,
        CardOperation::Branch,
        |state| state.wsn_item_branch(branch),
    )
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
        wsn_path: scene.wsn_path.clone(),
        wsn_identity: scene.wsn_identity.clone(),
        party_environment: scene.party_environment,
        wsn_music: Default::default(),
        wsn_selected_card: None,
        wsn_variables: HashMap::new(),
        flags: Err(String::new()),
        steps: Err(String::new()),
        backgrounds: Vec::new(),
        party_visible: scene.party_visible,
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
        Self {
            wsn_path: scene.wsn_path,
            wsn_identity: scene.wsn_identity,
            party_environment: scene.party_environment,
            scenario_ignition: false,
            wsn_selected_card: scene.wsn_selected_card,
            wsn_variables: scene.wsn_variables,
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
            party_beasts: scene.party_beasts,
            field_card_report: None,
            music: previous_music.to_owned(),
            wsn_music: scene.wsn_music,
            audio: Vec::new(),
            variables: scene.flags.ok().map(|flags| NextVariables {
                flags,
                ..NextVariables::default()
            }),
            classic: true,
            classic_steps: scene.steps,
            classic_compatibility: scene.compatibility,
            classic_companions: scene.companions,
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            waits_ms: Vec::new(),
            backgrounds: scene.backgrounds,
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: scene.party_visible,
            info_cards: scene.info_cards,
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
                let mut item =
                    BackpackItem::load(self.wsn_path.as_deref().unwrap_or(&self.directory), id)?;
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
            self.wsn_path.as_deref().unwrap_or(&self.directory),
            id,
            quantity,
            scope,
            selected,
            &self.status,
        )
    }
}
