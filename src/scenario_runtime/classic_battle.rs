use super::*;
use crate::event::{self, Kind, Party};

#[derive(Clone, Default)]
pub(crate) struct ClassicCompanions(pub(super) Vec<ClassicCompanion>);

impl serde::Serialize for ClassicCompanions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .iter()
                .filter(|companion| !companion.state.status.vanished),
        )
    }
}

#[derive(Clone, serde::Serialize)]
pub(super) struct ClassicCompanion {
    pub(super) id: u32,
    pub(super) name: String,
    #[serde(skip)]
    pub(super) profile: BattleProfile,
    #[serde(skip)]
    pub(super) state: CastState,
}

impl ClassicCompanions {
    pub(super) fn get(&self, id: u32) -> Option<&ClassicCompanion> {
        self.0
            .iter()
            .find(|companion| companion.id == id && !companion.state.status.vanished)
    }

    pub(super) fn state_mut(&mut self, id: u32) -> Result<&mut CastState, String> {
        self.0
            .iter_mut()
            .find(|companion| companion.id == id)
            .map(|companion| &mut companion.state)
            .ok_or_else(|| format!("classic companion {id} has left"))
    }

    pub(crate) fn contains(&self, id: i32) -> bool {
        u32::try_from(id).is_ok_and(|id| self.get(id).is_some())
    }

    pub(crate) fn selected_status(&self, id: u32) -> Option<(&MemberStatus, bool)> {
        let state = &self.get(id)?.state;
        Some((&state.status, state.coupons.contains_key("：Ｒ")))
    }

    pub(crate) fn has_coupon(&self, id: u32, name: &str) -> Option<bool> {
        Some(self.get(id)?.state.coupons.contains_key(name))
    }

    pub(crate) fn change_selected_coupon(
        &mut self,
        id: u32,
        name: &str,
        value: Option<i32>,
    ) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        let state = self.state_mut(id).expect("companion exists");
        event::change_classic_coupon(&mut state.coupons, name, value);
        true
    }

    pub(crate) fn change(&mut self, directory: &Path, id: i32, join: bool) -> Result<(), String> {
        let Ok(cast_id) = u32::try_from(id) else {
            return Ok(());
        };
        self.change_in_format(directory, cast_id, join, true)
    }

    pub(super) fn change_in_format(
        &mut self,
        directory: &Path,
        cast_id: u32,
        join: bool,
        classic: bool,
    ) -> Result<(), String> {
        if !join {
            self.0.retain(|companion| companion.id != cast_id);
        } else if self
            .0
            .iter()
            .filter(|companion| !companion.state.status.vanished)
            .count()
            < 6
            && self.get(cast_id).is_none()
        {
            self.0.retain(|companion| companion.id != cast_id);
            let cast = if classic {
                find_wid_optional(directory, cast_id, 2)?
                    .map(|wid| {
                        let (profile, state) = read_cast(&mut &wid.bytes[wid.offset..])
                            .map_err(|error| at(&wid.path, error))?;
                        Ok::<_, String>((wid.name, profile, state))
                    })
                    .transpose()?
            } else {
                super::find_wid_optional(directory, cast_id, Header::Cast)?
                    .map(|wid| {
                        let (profile, state) = read_next_cast_state(&wid.bytes[wid.offset..])
                            .map_err(|error| at(&wid.path, error))?;
                        Ok::<_, String>((wid.name, profile, state))
                    })
                    .transpose()?
            };
            if let Some((name, profile, state)) = cast {
                self.0.push(ClassicCompanion {
                    id: cast_id,
                    name,
                    profile,
                    state,
                });
            }
        }
        Ok(())
    }
}

impl Session {
    pub(crate) fn classic_battle(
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
            super::wsn_battle::read_battle(path, id)?
        } else {
            let wid = find_wid(directory, id, 1)?;
            read_battle(directory, id, &wid).map_err(|error| at(&wid.path, error))?
        });
        let opening = numeric_event(&battle.events, 5).unwrap_or_default();
        let mut session =
            Self::classic_zone(area_path, title, scene, previous_music, inn_state, status)?;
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
        state.battle = Some(battle.clone());
        state.battle_round.previous_music = Some(previous_music.to_owned());
        state.initialize_death_events(&battle);
        state.play_music(&battle.music);
        let view = session.advance(state, vec![Frame::entry(opening)])?;
        Ok((session, view))
    }

    pub(crate) fn classic_zone(
        path: &Path,
        title: &str,
        scene: &event::Scene,
        previous_music: &str,
        inn_state: InnState,
        status: Vec<MemberStatus>,
    ) -> Result<Self, String> {
        scene.flags.as_ref().map_err(Clone::clone)?;
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        let state = EventState::from_classic_scene(
            directory,
            path,
            title,
            scene,
            previous_music,
            inn_state,
            status,
        );
        let events = if let Some(path) = &scene.wsn_path {
            super::wsn_battle::read_area_events(path, scene.area_id)?
        } else {
            let bytes = fs::read(path).map_err(|error| at(path, error))?;
            let mut input = bytes.as_slice();
            take(&mut input, 5, "classic area header")?;
            read_field(&mut input, "classic area name")?;
            unsigned(&mut input, "classic area ID")?;
            read_events(&mut input)?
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

    pub(crate) fn classic_selection(&self) -> Option<Selected> {
        self.state.selected
    }

    pub(crate) fn classic_scene(&self) -> event::Scene {
        let flags = self.state.variables.as_ref().unwrap().flags.clone();
        event::Scene {
            area_id: self.area.id as i32,
            wsn_path: self.state.wsn_path.clone(),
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

pub(crate) fn classic_area_keycode(
    directory: &Path,
    scene: &event::Scene,
    inn_state: &InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    scope: u8,
    category: KeycodeCategory,
    keycode: &str,
) -> Result<(bool, Option<Selected>), String> {
    let mut state = EventState::from_classic_scene(
        directory,
        Path::new(""),
        "",
        scene,
        "",
        inn_state.clone(),
        status.to_vec(),
    );
    state.selected = selected;
    let found = state.has_keycode(scope, category, keycode)?;
    Ok((found, state.selected))
}

pub(crate) fn classic_area_items(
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
    let mut state = EventState::from_classic_scene(
        directory,
        Path::new(""),
        "",
        scene,
        "",
        inn_state.clone(),
        status.to_vec(),
    );
    state.selected = selected;
    let found = if remove {
        state.remove_item(id, quantity, scope)?;
        inn_state.party = state.inn_state.party;
        scene.companions = state.classic_companions;
        false
    } else {
        state.has_item(id, quantity, scope)?
    };
    Ok((found, state.selected))
}

pub(crate) fn classic_area_beasts(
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
    let mut state = EventState::from_classic_scene(
        directory,
        Path::new(""),
        "",
        scene,
        "",
        inn_state.clone(),
        status.to_vec(),
    );
    state.selected = selected;
    let found = match operation {
        CardOperation::Branch => Some(state.has_beast(id, quantity, scope)?),
        CardOperation::Grant => {
            state.give_beast(id, quantity, scope)?;
            None
        }
        CardOperation::Remove => {
            state.remove_beast(id, quantity, scope)?;
            None
        }
    };
    if found.is_none() {
        inn_state.party = state.inn_state.party;
        scene.companions = state.classic_companions;
        scene.party_beasts = state.party_beasts;
    }
    Ok((found, state.selected))
}

pub(crate) enum ClassicSkillResult {
    Branch(bool),
    Learn(SkillLearning),
    Continue,
}

pub(crate) fn classic_area_skills(
    directory: &Path,
    scene: &mut event::Scene,
    inn_state: &mut InnState,
    status: &[MemberStatus],
    selected: Option<Selected>,
    operation: CardOperation,
    id: u32,
    quantity: u32,
    scope: u8,
) -> Result<(ClassicSkillResult, Option<Selected>), String> {
    let mut state = EventState::from_classic_scene(
        directory,
        Path::new(""),
        "",
        scene,
        "",
        inn_state.clone(),
        status.to_vec(),
    );
    state.selected = selected;
    let result = match operation {
        CardOperation::Branch => {
            ClassicSkillResult::Branch(state.branch_skill(id, quantity, scope)?)
        }
        CardOperation::Grant => state
            .give_skill(id, quantity, scope)?
            .map_or(ClassicSkillResult::Continue, ClassicSkillResult::Learn),
        CardOperation::Remove => {
            state.remove_skill(id, quantity, scope)?;
            ClassicSkillResult::Continue
        }
    };
    if !matches!(result, ClassicSkillResult::Branch(_)) {
        inn_state.party = state.inn_state.party;
        scene.companions = state.classic_companions;
    }
    Ok((result, state.selected))
}

pub(crate) fn select_classic_area_cast(
    party: &Party,
    status: &[MemberStatus],
    scene: &event::Scene,
    ranges: u8,
    levels: Option<(i32, i32)>,
    condition: Option<LifeStatus>,
) -> Option<Selected> {
    choose_classic_cast(&classic_area_cast_candidates(
        party,
        status,
        &scene.companions,
        ranges,
        levels,
        condition,
    ))
}

fn classic_area_cast_candidates(
    party: &Party,
    status: &[MemberStatus],
    companions: &ClassicCompanions,
    ranges: u8,
    levels: Option<(i32, i32)>,
    condition: Option<LifeStatus>,
) -> Vec<Selected> {
    let mut candidates = Vec::new();
    if ranges & 1 != 0 {
        candidates.extend(
            event::classic_member_candidates(status, party.members.as_deref(), true)
                .into_iter()
                .filter(|&slot| {
                    classic_random_cast_matches(&status[usize::from(slot)], levels, condition)
                })
                .map(Selected::Party),
        );
    }
    if ranges & 4 != 0 {
        candidates.extend(
            companions
                .0
                .iter()
                .filter(|cast| {
                    !cast.state.status.vanished
                        && !cast.state.coupons.contains_key("：Ｒ")
                        && classic_random_cast_matches(&cast.state.status, levels, condition)
                })
                .map(|cast| Selected::Companion(cast.id)),
        );
    }
    candidates
}

fn classic_random_cast_matches(
    member: &MemberStatus,
    levels: Option<(i32, i32)>,
    condition: Option<LifeStatus>,
) -> bool {
    let level = i32::from(member.level);
    levels.is_none_or(|(min, max)| (min <= 0 || min <= level) && (max <= 0 || level <= max))
        && condition.is_none_or(|test| member.matches_classic_life_status(test, false))
}

fn choose_classic_cast(candidates: &[Selected]) -> Option<Selected> {
    (!candidates.is_empty()).then(|| candidates[random_below(candidates.len() as u32) as usize])
}

fn read_battle(directory: &Path, id: u32, wid: &Wid) -> Result<Battle, String> {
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
            cast_id,
            name: name.clone(),
            flag,
            scale,
            x,
            y,
            portrait_slot: None,
            image: Rc::clone(image),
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
        music,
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

fn read_cast(input: &mut &[u8]) -> Result<(BattleProfile, CastState), String> {
    let bits = take(input, 10, "classic cast traits")?;
    let flags = |bits: &[u8]| {
        bits.iter()
            .enumerate()
            .fold(0, |value, (bit, &set)| value | (u8::from(set != 0) << bit))
    };
    let traits = [flags(&bits[..8]), flags(&bits[8..])];
    let level = unsigned(input, "classic cast level")?.clamp(1, 255) as u8;
    unsigned(input, "classic cast money")?;
    read_field(input, "classic cast description")?;
    let hp = unsigned(input, "classic cast life")?;
    let max_hp = unsigned(input, "classic cast maximum life")?;
    let paralysis = unsigned(input, "classic cast paralysis")?;
    let poison = unsigned(input, "classic cast poison")?;
    let profile = BattleProfile::read_numbers(input, traits, read_i32, unsigned)?;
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
    for _ in 0..unsigned(input, "classic coupon count")? {
        let name = classic_text(input, "classic coupon name")?;
        let value = read_i32(input, "classic coupon value")?;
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
            status,
            withdrawn: false,
            deck: BattleDeck::default(),
            items,
            item_cards,
            skill_cards,
            beasts,
        },
    ))
}

impl EventState {
    fn from_classic_scene(
        directory: &Path,
        path: &Path,
        title: &str,
        scene: &event::Scene,
        previous_music: &str,
        inn_state: InnState,
        status: Vec<MemberStatus>,
    ) -> Self {
        Self {
            wsn_path: scene.wsn_path.clone(),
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
            party_beasts: scene.party_beasts.clone(),
            field_card_report: None,
            music: previous_music.to_owned(),
            variables: scene.flags.as_ref().ok().map(|flags| NextVariables {
                flags: flags.clone(),
                ..NextVariables::default()
            }),
            classic: true,
            classic_steps: scene.steps.clone(),
            classic_compatibility: scene.compatibility,
            classic_companions: scene.companions.clone(),
            bgm: Vec::new(),
            sounds: Vec::new(),
            embedded_sounds: Vec::new(),
            movements: Vec::new(),
            visual_playback: None,
            waits_ms: Vec::new(),
            backgrounds: scene.backgrounds.clone(),
            moved_menu_cards: HashMap::new(),
            restrictions: Restrictions::default(),
            party_visible: scene.party_visible,
            info_cards: scene.info_cards.clone(),
            inn_state,
            status,
        }
    }

    pub(super) fn select_classic_random_cast(
        &mut self,
        ranges: u8,
        levels: Option<(i32, i32)>,
        status: Option<LifeStatus>,
    ) -> Result<bool, String> {
        let mut candidates = classic_area_cast_candidates(
            &self.inn_state.party,
            &self.status,
            &self.classic_companions,
            ranges,
            levels,
            status,
        );
        if ranges & 2 != 0 {
            for index in self.visible_card_search_enemies()? {
                let target = Selected::Enemy(index);
                if !self.fighter_reversed(target)
                    && classic_random_cast_matches(&self.enemy_state(index)?.status, levels, status)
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
                    state.item_cards.push(card.clone());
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

pub(crate) fn import_classic_party_profiles(path: &Path, party: &mut Party) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|error| at(path, error))?;
    let (name, imported) = read_classic_party_profiles(&bytes).map_err(|error| at(path, error))?;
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
            member.aptitudes = imported.aptitudes;
            member.classic_attachments = imported.classic_attachments;
        }
    } else {
        party.members = Some(imported);
    }
    party.name = Some(name).filter(|name| !name.is_empty());
    Ok(())
}

fn read_classic_party_profiles(mut input: &[u8]) -> Result<(String, Vec<Member>), String> {
    let input = &mut input;
    let header = byte(input, "classic party size")?;
    if !(31..=36).contains(&header) {
        return Err("expected a classic 1.28–1.50 party member file (.wpt)".into());
    }
    take(input, 4, "classic party header")?;
    let mut members = Vec::new();
    let count = header - 30;
    for index in 0..count {
        read_field(input, "classic adventurer portrait")?;
        let name = classic_text(input, "classic adventurer name")?;
        let id = unsigned(input, "classic adventurer ID")?;
        if !(40000..60000).contains(&id) || name.trim().is_empty() {
            return Err("expected a named classic v4 or v5 adventurer".into());
        }
        take(input, 10, "classic adventurer traits")?;
        let level = u8::try_from(unsigned(input, "classic adventurer level")?)
            .ok()
            .filter(|&level| level > 0)
            .ok_or("invalid classic adventurer level")?;
        if id < 50000 {
            take(input, 4, "classic adventurer money")?;
        }
        read_field(input, "classic adventurer description")?;
        take(
            input,
            7 * 4,
            "classic adventurer health and initial enhancements",
        )?;
        let mut physical = [0; 6];
        let mut mental = [0; 5];
        for value in physical.iter_mut().chain(&mut mental) {
            *value = read_i32(input, "classic adventurer aptitude")?;
        }
        take(input, 1 + 13 * 4, "classic adventurer status")?;
        for kind in [3, 5] {
            for _ in 0..unsigned(input, "classic adventurer pocket size")? {
                read_card(input, kind, level, 0, 0)?;
            }
        }
        let mut classic_attachments = Vec::new();
        for _ in 0..unsigned(input, "classic adventurer beast count")? {
            let start = *input;
            if read_card(input, 6, level, 0, 0)?.attached {
                classic_attachments.push(Rc::from(&start[..start.len() - input.len()]));
            }
        }
        let mut coupons = BTreeMap::new();
        for _ in 0..unsigned(input, "classic adventurer coupon count")? {
            let name = classic_text(input, "classic adventurer coupon")?;
            let value = read_i32(input, "classic adventurer coupon value")?;
            if !name.is_empty()
                && !name.starts_with(['：', '；'])
                && !SLOT_COUPONS.contains(&name.as_str())
            {
                coupons.insert(name, value);
            }
        }
        let absent = byte(input, "classic adventurer trailer")?;
        if index + 1 == count && absent != 0 {
            return Err("classic profile import requires an intact party at the inn".into());
        }
        members.push(Member {
            name: Some(name),
            coupons,
            level,
            registration: None,
            aptitudes: Some(event::MemberAptitudes { physical, mental }),
            classic_attachments,
            next_attachments: Vec::new(),
            classic_slot_coupons: Default::default(),
            skills: Vec::new(),
            items: Vec::new(),
        });
    }
    take(input, 3, "classic party trailer")?;
    let name = classic_text(input, "classic party name")?;
    for _ in 0..unsigned(input, "classic party backpack size")? {
        read_field(input, "classic party backpack card name")?;
        take(input, 5, "classic party backpack card data")?;
    }
    take(input, 8, "classic party money")?;
    if byte(input, "classic party adventuring flag")? != 0 {
        return Err("classic profile import requires a party at the inn".into());
    }
    Ok((name, members))
}

pub(crate) fn read_classic_beast(data: &[u8]) -> Result<CombatCard, String> {
    let mut input = data;
    let card = read_card(&mut input, 6, 1, 0, 0)?;
    if !input.is_empty() {
        return Err("unexpected data after classic beast".into());
    }
    Ok(card)
}

fn classic_attachment_use_offset(data: &[u8]) -> Result<(usize, bool), String> {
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
    let mut card = read_card(&mut input, 6, level, 0, 0)?;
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

pub(crate) fn save_party_beasts(party: &mut Party, beasts: &PartyBeasts) {
    for (slot, member) in party.members.iter_mut().flatten().enumerate() {
        member.classic_attachments = beasts
            .get(&(slot as u8))
            .into_iter()
            .flatten()
            .filter(|card| !card.exhausted_beast())
            .filter_map(|card| {
                let SavedAttachment::Classic(raw) = card.saved_attachment.as_ref()? else {
                    return None;
                };
                Some(match card.uses {
                    Some(uses) if card.uses != card.limit => {
                        let mut updated = raw.to_vec();
                        let (offset, _) = classic_attachment_use_offset(raw)
                            .expect("a saved attachment was already validated");
                        updated[offset..offset + 4].copy_from_slice(&uses.to_le_bytes());
                        updated.into()
                    }
                    _ => raw.clone(),
                })
            })
            .collect();
        member.next_attachments = beasts
            .get(&(slot as u8))
            .into_iter()
            .flatten()
            .filter_map(|card| match &card.saved_attachment {
                Some(SavedAttachment::Next(raw)) => Some(raw.clone()),
                _ => None,
            })
            .collect();
    }
}

pub(crate) fn load_party_beasts(party: &Party) -> Result<PartyBeasts, String> {
    let mut beasts = PartyBeasts::new();
    for (slot, member) in party.members.iter().flatten().enumerate() {
        let cards = member
            .classic_attachments
            .iter()
            .map(|data| read_classic_attachment(data, member.level))
            .chain(member.next_attachments.iter().map(|raw| {
                let mut input = raw.as_ref();
                let (_, card) = read_beast_record(&mut input, 0)?;
                if !input.is_empty() || !card.attached {
                    return Err("invalid NEXT attachment".into());
                }
                Ok(card)
            }))
            .collect::<Result<Vec<_>, _>>()?;
        if !cards.is_empty() {
            beasts.insert(slot as u8, cards);
        }
    }
    Ok(beasts)
}

fn read_cards(input: &mut &[u8], kind: u8, level: u8) -> Result<Vec<CombatCard>, String> {
    (0..unsigned(input, "classic cast card count")?)
        .map(|_| read_card(input, kind, level, 0, 0))
        .collect()
}

pub(super) fn read_card(
    input: &mut &[u8],
    kind: u8,
    owner_level: u8,
    embedded_depth: u8,
    tree_depth: usize,
) -> Result<CombatCard, String> {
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
    byte(input, "classic card visual")?;
    let count = unsigned(input, "classic motion count")?;
    let motions = read_motion_records(input, count, embedded_depth, Some(tree_depth), version < 4)?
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
    let events = if version >= 4 {
        read_field(input, "classic card scenario")?;
        read_field(input, "classic card author")?;
        let events = (0..unsigned(input, "classic card event count")?)
            .map(|_| {
                event::read_card_event(input, tree_depth, embedded_depth).map(|event| roots(&event))
            })
            .collect::<Result<_, _>>()?;
        byte(input, "classic card hold flag")?;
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
    let (uses, limit) = match kind {
        3 => {
            let uses = unsigned(input, "classic item uses")?;
            let max_uses = unsigned(input, "classic item maximum uses")?;
            unsigned(input, "classic item price")?;
            for bonus in &mut owner_enhancements {
                *bonus = read_i32(input, "classic item owner enhancement")?.clamp(-10, 10);
            }
            let uses =
                (uses != 0 || keycodes.iter().any(|code| code == RECYCLE_KEYCODE)).then_some(uses);
            (uses, uses.map(|_| max_uses))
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
    };
    Ok(CombatCard {
        description,
        selection: CardSelection {
            effect,
            events,
            level,
            skill: kind == 5,
            name,
        },
        uses,
        limit,
        attached,
        saved_attachment: None,
        checkpoint_source: None,
        premium: matches!(rarity, 2 | 5),
        rarity: match rarity {
            0..=2 => Some(rarity),
            3..=5 => Some(rarity - 3),
            _ => None,
        },
        owner_enhancements,
    })
}

fn read_events(input: &mut &[u8]) -> Result<Vec<TriggeredEvent>, String> {
    Ok(event::read_battle_events(input)?
        .into_iter()
        .map(|(event, triggers, keycodes)| {
            let mut codes = keycodes.lines().filter(|code| !code.is_empty()).peekable();
            let all = codes.peek() == Some(&"MatchingType=All");
            if all {
                codes.next();
            }
            TriggeredEvent {
                roots: roots(&event),
                triggers,
                all,
                keycodes: codes.map(str::to_owned).collect(),
            }
        })
        .collect())
}

pub(super) fn roots(event: &event::Conversation) -> Roots {
    event
        .roots()
        .map(|(nodes, index)| convert_node(nodes, index))
        .collect()
}

fn convert_node(nodes: &[event::Node], index: usize) -> Rc<Node> {
    let node = &nodes[index];
    let action = match &node.kind {
        Kind::Start => Action::Start,
        Kind::ChangeArea(id) => Action::ChangeClassicArea(*id),
        Kind::End { complete } => Action::End {
            complete: *complete,
        },
        Kind::BadEnd => Action::BadEnd,
        Kind::BranchIsBattle => Action::BranchIsBattle,
        Kind::BreakEffect => Action::BreakEffect,
        Kind::Message(text, portrait) => Action::Message {
            text: text.clone(),
            portrait: portrait.clone(),
            columns: 1,
        },
        Kind::Dialogue(speaker, lines) => Action::Dialogue {
            speaker: speaker.clone(),
            lines: lines.clone(),
            columns: 1,
            select_speaker: false,
        },
        Kind::Music(track) => Action::Music(track.clone()),
        Kind::Sound(sound) => Action::Sound(sound.clone()),
        Kind::Wait(value) => Action::ClassicWait(*value),
        Kind::ElapseTime => Action::ElapseTime,
        Kind::SelectMember { all, random } => Action::SelectMember {
            all: *all,
            random: *random,
            classic: true,
        },
        Kind::SelectRatedMember(selection) => Action::SelectRatedMember(selection.clone()),
        Kind::BranchArea => Action::BranchArea,
        Kind::BranchBattle => Action::BranchBattle,
        Kind::BranchLevel { average, minimum } => Action::BranchClassicLevel {
            average: *average,
            minimum: *minimum,
        },
        Kind::BranchStatus(condition, target) => Action::BranchClassicStatus(*condition, *target),
        Kind::BranchRound(reference, comparison) => Action::BranchRound {
            reference: i64::from(*reference),
            comparison: *comparison,
        },
        Kind::BranchFlag(name) => Action::BranchFlag(name.clone()),
        Kind::BranchRandom(percent) => Action::BranchRandom(*percent),
        Kind::BranchKeycode {
            scope,
            category,
            keycode,
        } => Action::BranchKeycode {
            scope: *scope,
            category: *category,
            keycode: keycode.clone(),
        },
        Kind::SelectRandomCast {
            ranges,
            levels,
            status,
        } => Action::SelectClassicRandomCast {
            ranges: *ranges,
            levels: *levels,
            status: *status,
        },
        Kind::BranchAbility(check) => Action::BranchAbility(*check),
        Kind::ChangeFlag(name, value) => Action::ChangeClassicFlag(name.clone(), *value),
        Kind::SubstituteFlag(source, destination) => Action::SubstituteFlag {
            source: source.clone(),
            destination: destination.clone(),
        },
        Kind::CompareFlags(first, second) => Action::CompareFlags(first.clone(), second.clone()),
        Kind::CheckFlag(name) => Action::CheckFlag(name.clone()),
        Kind::BranchPartyNumber(minimum) => Action::BranchClassicPartyNumber(*minimum),
        Kind::BranchCast(id) => Action::BranchCast(u32::try_from(*id).ok()),
        Kind::BranchInfo(id) => Action::BranchInfo(*id),
        Kind::GiveInfo(id) => Action::GiveInfo(*id),
        Kind::RemoveInfo(id) => Action::RemoveInfo(*id),
        Kind::ChangeCast { id, join } => Action::ChangeCast {
            id: u32::try_from(*id).ok(),
            join: *join,
        },
        Kind::BranchStep(name) => Action::BranchClassicStep(name.clone()),
        Kind::BranchStepThreshold(name, minimum) => {
            Action::BranchClassicStepThreshold(name.clone(), *minimum)
        }
        Kind::SubstituteStep(source, destination) => {
            Action::SubstituteClassicStep(source.clone(), destination.clone())
        }
        Kind::CompareSteps(first, second) => {
            Action::CompareClassicSteps(first.clone(), second.clone())
        }
        Kind::CheckStep(name, value, comparison) => {
            Action::CheckClassicStep(name.clone(), *value, *comparison)
        }
        Kind::ChangeStep(name, change) => Action::ChangeClassicStep(name.clone(), *change),
        Kind::Local { target, call } => Action::Local {
            target: target.clone(),
            call: *call,
            classic: true,
        },
        Kind::Package { id, call } => Action::ClassicPackage {
            id: *id,
            call: *call,
        },
        Kind::WsnBackground(cells) => Action::ChangeWsnBackground(cells.clone()),
        Kind::WsnUnsupported(kind) => Action::WsnUnsupported(kind.clone()),
        Kind::ChangeBackground(cells) => Action::ChangeClassicBackground(cells.clone()),
        Kind::Redisplay => Action::RedisplayClassic,
        Kind::PartyVisibility(visible) => Action::PartyVisibility(*visible),
        Kind::BranchMoney(amount) => Action::BranchMoney((*amount).max(0) as u32),
        Kind::BranchCoupon { name, scope } => Action::BranchClassicCoupon {
            name: name.clone(),
            scope: *scope,
        },
        Kind::ChangeCoupon { name, value, scope } => Action::ChangeClassicCoupon {
            name: name.clone(),
            value: *value,
            scope: *scope,
        },
        Kind::BranchGossip(name) => Action::BranchGossip(name.clone()),
        Kind::ChangeGossip { name, add } => Action::ChangeGossip {
            name: name.clone(),
            add: *add,
        },
        Kind::BranchCompletionStamp(title) => Action::BranchCompletionStamp(title.clone()),
        Kind::ChangeCompletionStamp { title, add } => Action::ChangeCompletionStamp {
            title: title.clone(),
            add: *add,
        },
        Kind::Effect(effect) => Action::ClassicEffect(effect.clone()),
        Kind::ChangeMoney(amount) => Action::ChangeMoney(*amount),
        Kind::GetItem {
            id,
            quantity,
            scope,
        } => Action::GiveClassicItem {
            id: *id,
            quantity: *quantity,
            scope: *scope,
        },
        Kind::SkillCard {
            operation,
            id,
            quantity,
            scope,
        } => match operation {
            CardOperation::Branch => Action::BranchSkill {
                id: *id,
                quantity: *quantity,
                scope: *scope,
            },
            CardOperation::Grant => Action::GiveSkill {
                id: *id,
                quantity: *quantity,
                scope: *scope,
            },
            CardOperation::Remove => Action::RemoveSkill {
                id: *id,
                quantity: *quantity,
                scope: *scope,
            },
        },
        Kind::BeastCard {
            operation,
            id,
            quantity,
            scope,
        } => Action::BeastCard {
            operation: *operation,
            id: *id,
            quantity: *quantity,
            scope: *scope,
        },
        Kind::SearchItem {
            remove,
            id,
            quantity,
            scope,
        } => {
            if *remove {
                Action::RemoveItem {
                    id: *id,
                    quantity: *quantity,
                    scope: *scope,
                }
            } else {
                Action::BranchItem {
                    id: *id,
                    quantity: *quantity,
                    scope: *scope,
                }
            }
        }
        _ => Action::Unsupported("classic battle event content"),
    };
    Rc::new(Node {
        name: node.name.clone(),
        children: node
            .children
            .iter()
            .map(|&child| convert_node(nodes, child))
            .collect(),
        action,
    })
}

pub(super) fn classic_text(input: &mut &[u8], label: &str) -> Result<String, String> {
    decode(read_field(input, label)?)
}

pub(super) fn classic_sound(input: &mut &[u8]) -> Result<Option<String>, String> {
    let sound = classic_text(input, "classic card sound")?;
    Ok((!matches!(sound.as_str(), "" | "（なし）" | "（なし）.wav")).then_some(sound))
}

fn unsigned(input: &mut &[u8], label: &str) -> Result<u32, String> {
    u32::try_from(read_i32(input, label)?).map_err(|_| format!("invalid {label}"))
}
