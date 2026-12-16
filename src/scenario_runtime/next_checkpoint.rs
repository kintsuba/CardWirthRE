//! Saving and resuming an adventure in the NEXT format.

use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const VERSION: u32 = 1;

// Keep scenario card records, so resuming uses the same bounded binary
// parsers as normal play and does not deserialize an executable event tree.
#[derive(Clone, Deserialize, Serialize)]
pub(super) enum CardSource {
    Cast { kind: u8, data: Rc<[u8]> },
    Beast { data: Rc<[u8]>, depth: u8 },
    Skill(Arc<[u8]>),
    ClassicAttachment(Rc<[u8]>),
    ClassicCard { kind: u8, data: Rc<[u8]> },
    Wsn { xml: Rc<str>, depth: u8 },
}

#[derive(Deserialize, Serialize)]
struct SavedCard {
    source: CardSource,
    uses: Option<u32>,
    limit: Option<u32>,
    attached: bool,
    #[serde(
        default,
        skip_serializing_if = "crate::wsn_variables::SavedValues::is_empty"
    )]
    variables: crate::wsn_variables::SavedValues,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_attachment: Option<BackpackItem>,
}

impl SavedCard {
    fn capture(card: &CombatCard) -> Result<Self, String> {
        let source = match (&card.checkpoint_source, &card.saved_attachment) {
            (_, Some(SavedAttachment::Classic(data))) => {
                CardSource::ClassicAttachment(data.clone())
            }
            (Some(source), _) => source.clone(),
            _ => return Err("cannot save a card without its source record".into()),
        };
        Ok(Self {
            source,
            uses: card.uses,
            limit: card.limit,
            attached: card.attached,
            variables: card
                .selection
                .wsn
                .as_ref()
                .and_then(|scope| scope.local.as_ref())
                .map_or_else(Default::default, |local| local.values()),
            wsn_attachment: wsn_content::stored_beast(card),
        })
    }

    fn restore(
        self,
        level: u8,
        wsn_files: Option<&crate::wsn::Files>,
    ) -> Result<CombatCard, String> {
        let mut card = match &self.source {
            CardSource::Cast { kind, data } => {
                let mut input = data.as_ref();
                let card = read_next_cast_card(&mut input, *kind, level)?;
                if !input.is_empty() {
                    return Err("unexpected data after saved cast card".into());
                }
                card
            }
            CardSource::Beast { data, depth } if *depth <= 16 => {
                let mut input = data.as_ref();
                let (_, card) = read_beast_record(&mut input, *depth)?;
                if !input.is_empty() {
                    return Err("unexpected data after saved beast".into());
                }
                card
            }
            CardSource::Beast { .. } => return Err("invalid saved beast depth".into()),
            CardSource::Skill(data) => {
                let skill = read_skill(data)?;
                skill.cast_card(data.clone(), level)
            }
            CardSource::ClassicCard {
                kind: kind @ 3 | kind @ 5 | kind @ 6,
                data,
            } => {
                let mut input = data.as_ref();
                let card = classic_binary::read_card(&mut input, *kind, level)?;
                if !input.is_empty() {
                    return Err("unexpected data after saved Classic card".into());
                }
                card
            }
            CardSource::ClassicCard { .. } => return Err("invalid saved Classic card kind".into()),
            CardSource::ClassicAttachment(data) => {
                classic_binary::read_classic_attachment(data, level)?
            }
            CardSource::Wsn { xml, depth } => {
                let doc = crate::wsn::parse(xml, "checkpoint WSN card")?;
                wsn_content::read_card(doc.root_element(), wsn_files, level, *depth)?
            }
        };
        if let Some(attachment) = self.wsn_attachment {
            card = wsn_content::read_owned_beast(&attachment, level)?;
        }
        if let Some(local) = card
            .selection
            .wsn
            .as_mut()
            .and_then(|scope| scope.local.as_mut())
        {
            local.apply(&self.variables);
        }
        card.uses = self.uses;
        card.limit = self.limit;
        card.attached = self.attached;
        Ok(card)
    }
}

fn capture_cards(cards: &[CombatCard]) -> Result<Vec<SavedCard>, String> {
    cards.iter().map(SavedCard::capture).collect()
}

fn restore_cards(
    cards: Vec<SavedCard>,
    level: u8,
    wsn_files: Option<&crate::wsn::Files>,
) -> Result<Vec<CombatCard>, String> {
    cards
        .into_iter()
        .map(|card| card.restore(level, wsn_files))
        .collect()
}

#[derive(Deserialize, Serialize)]
struct SavedCompanion {
    id: u32,
    status: MemberStatus,
    coupons: BTreeMap<String, i32>,
    withdrawn: bool,
    items: Vec<SavedCard>,
    skills: Vec<SavedCard>,
    beasts: Vec<SavedCard>,
}

impl SavedCompanion {
    fn capture(companion: &companions::Companion) -> Result<Self, String> {
        let state = &companion.state;
        Ok(Self {
            id: companion.id,
            status: state.status.clone(),
            coupons: state.coupons.clone(),
            withdrawn: state.withdrawn,
            items: capture_cards(&state.item_cards)?,
            skills: capture_cards(&state.skill_cards)?,
            beasts: capture_cards(&state.beasts)?,
        })
    }

    fn restore(
        self,
        directory: &Path,
        wsn_files: Option<&crate::wsn::Files>,
        classic: bool,
    ) -> Result<companions::Companion, String> {
        let (name, profile) = if let Some(path) = wsn_files {
            let companion = wsn_content::load_companion(path, self.id)?
                .ok_or("missing WSN companion in checkpoint")?;
            (companion.name, companion.profile)
        } else if classic {
            let wid = classic_binary::find_wid_optional(directory, self.id, 2)?
                .ok_or("missing Classic companion in checkpoint")?;
            let (profile, _) = classic_binary::read_cast(&mut &wid.bytes[wid.offset..])?;
            (wid.name, profile)
        } else {
            let wid = find_wid(directory, self.id, Header::Cast)?;
            let (_, profile) = read_cast_status(&mut &wid.bytes[wid.offset..])?;
            (wid.name, profile)
        };
        let level = self.status.level;
        let item_cards = restore_cards(self.items, level, wsn_files)?;
        let items = item_cards
            .iter()
            .enumerate()
            .map(|(slot, card)| BattleCard::Item {
                slot: slot as u32,
                name: card.selection.name.as_str().into(),
            })
            .collect();
        Ok(companions::Companion {
            id: self.id,
            name,
            profile,
            state: CastState {
                coupons: self.coupons,
                status: self.status,
                withdrawn: self.withdrawn,
                deck: BattleDeck::default(),
                items,
                item_cards,
                skill_cards: restore_cards(self.skills, level, wsn_files)?,
                beasts: restore_cards(self.beasts, level, wsn_files)?,
            },
        })
    }
}

#[derive(Deserialize, Serialize)]
struct MemberProgress {
    slot_coupons: [Option<bool>; 6],
    skill_uses: Vec<Option<u8>>,
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    version: u32,
    summary: PathBuf,
    area: u32,
    inn_state: InnState,
    status: Vec<MemberStatus>,
    member_names: Option<Vec<String>>,
    member_progress: Vec<MemberProgress>,
    backpack_skill_uses: Vec<Option<u8>>,
    companions: Vec<SavedCompanion>,
    party_beasts: HashMap<u8, Vec<SavedCard>>,
    selected: Option<Selected>,
    variables: Option<NextVariables>,
    backgrounds: Vec<Rc<BackgroundCell>>,
    moved_menu_cards: HashMap<usize, MenuPosition>,
    info_cards: Vec<InfoCard>,
    restrictions: Restrictions,
    party_visible: bool,
    music: String,
    camp_open: bool,
}

impl Session {
    pub(crate) fn save_adventure(&mut self) -> Result<(), String> {
        let state = &self.state;
        if self.finished
            || self.pending.is_some()
            || state.classic
            || state.battle.is_some()
            || state.card_activation.is_some()
        {
            return Err("NEXT adventures can only be saved in an idle area".into());
        }
        if state.restrictions.save() {
            return Err("the scenario has disabled saving and suspending".into());
        }
        let inn = self
            .inn
            .as_mut()
            .ok_or("saving an adventure requires inn_path")?;
        let checkpoint = Checkpoint {
            version: VERSION,
            summary: state
                .summary
                .canonicalize()
                .map_err(|error| at(&state.summary, error))?,
            area: self.area.id,
            inn_state: state.inn_state.clone(),
            status: state.status.clone(),
            member_names: state.member_names.clone(),
            member_progress: state
                .inn_state
                .party
                .members
                .iter()
                .flatten()
                .map(|member| MemberProgress {
                    slot_coupons: member.classic_slot_coupons,
                    skill_uses: member
                        .skills
                        .iter()
                        .map(|skill| skill.remaining_uses)
                        .collect(),
                })
                .collect(),
            backpack_skill_uses: state
                .inn_state
                .party
                .backpack
                .iter()
                .filter_map(|card| match card {
                    BackpackCard::NextSkill(skill) => Some(skill.remaining_uses),
                    _ => None,
                })
                .collect(),
            companions: state
                .classic_companions
                .0
                .iter()
                .map(SavedCompanion::capture)
                .collect::<Result<_, _>>()?,
            party_beasts: state
                .party_beasts
                .iter()
                .map(|(&slot, cards)| Ok::<_, String>((slot, capture_cards(cards)?)))
                .collect::<Result<_, _>>()?,
            selected: state.selected,
            variables: state.variables.clone(),
            backgrounds: state.backgrounds.clone(),
            moved_menu_cards: state.moved_menu_cards.clone(),
            info_cards: state.info_cards.clone(),
            restrictions: state.restrictions,
            party_visible: state.party_visible,
            music: state.music.clone(),
            camp_open: self.camp_open,
        };
        inn.save_checkpoint(serde_json::to_value(checkpoint).map_err(|error| error.to_string())?)
    }
}

pub(crate) fn resume_next(inn: Inn) -> Result<(Session, String, Value), String> {
    // Check the checkpoint version before decoding fields of this version.
    let value = inn
        .checkpoint()
        .ok_or("this inn has no saved NEXT adventure")?;
    if value["version"].as_u64() != Some(u64::from(VERSION)) {
        return Err("unsupported NEXT checkpoint version".into());
    }
    let mut checkpoint: Checkpoint = serde_json::from_value(value.clone())
        .map_err(|error| format!("invalid NEXT checkpoint: {error}"))?;
    if !checkpoint.summary.is_absolute() {
        return Err("expected an absolute scenario path in the NEXT checkpoint".into());
    }
    let summary = scenario::inspect(&checkpoint.summary)?;
    if summary.format != crate::scenario::Format::Next {
        return Err("the saved scenario is not in NEXT format".into());
    }
    crate::inn::validate_party(&checkpoint.inn_state.party)?;
    checkpoint.inn_state.validate_adventurers()?;
    let party_size = checkpoint.status.len();
    if !(1..=6).contains(&party_size)
        || checkpoint
            .status
            .iter()
            .any(|status| status.level == 0 || status.hp() > status.max_hp())
        || checkpoint
            .member_names
            .as_ref()
            .is_some_and(|names| names.len() != party_size)
        || checkpoint
            .party_beasts
            .keys()
            .any(|&slot| usize::from(slot) >= party_size)
    {
        return Err("invalid party in NEXT checkpoint".into());
    }
    let members = checkpoint
        .inn_state
        .party
        .members
        .as_deref_mut()
        .unwrap_or_default();
    if members.len() != checkpoint.member_progress.len()
        || (!members.is_empty() && members.len() != party_size)
    {
        return Err("invalid member count in NEXT checkpoint".into());
    }
    for (member, progress) in members.iter_mut().zip(checkpoint.member_progress) {
        if member.skills.len() != progress.skill_uses.len() {
            return Err("invalid skill count in NEXT checkpoint".into());
        }
        member.classic_slot_coupons = progress.slot_coupons;
        for (skill, uses) in member.skills.iter_mut().zip(progress.skill_uses) {
            skill.remaining_uses = uses;
        }
    }
    let mut backpack_uses = checkpoint.backpack_skill_uses.into_iter();
    for card in &mut checkpoint.inn_state.party.backpack {
        if let BackpackCard::NextSkill(skill) = card {
            skill.remaining_uses = backpack_uses
                .next()
                .ok_or("invalid backpack skill count in NEXT checkpoint")?;
        }
    }
    if backpack_uses.next().is_some() {
        return Err("invalid backpack skill count in NEXT checkpoint".into());
    }
    let directory = checkpoint
        .summary
        .parent()
        .ok_or("missing NEXT scenario directory")?;
    let (area, _) = Area::load(directory, checkpoint.area)?;
    let mut state = EventState::next_area(
        &checkpoint.summary,
        &summary.title,
        &area,
        checkpoint.inn_state,
        checkpoint.status,
        checkpoint.member_names,
    );
    for (slot, cards) in checkpoint.party_beasts {
        let level = state.status[usize::from(slot)].level;
        state
            .party_beasts
            .insert(slot, restore_cards(cards, level, None)?);
    }
    for companion in checkpoint.companions {
        if companion.status.hp() > companion.status.max_hp() {
            return Err("invalid companion in NEXT checkpoint".into());
        }
        state
            .classic_companions
            .0
            .push(companion.restore(directory, None, false)?);
    }
    state.selected = match checkpoint.selected {
        Some(Selected::Party(slot)) if usize::from(slot) < party_size => checkpoint.selected,
        Some(Selected::Companion(id))
            if state.classic_companions.0.iter().any(|cast| cast.id == id) =>
        {
            checkpoint.selected
        }
        None => None,
        _ => return Err("invalid selection in NEXT checkpoint".into()),
    };
    state.variables = checkpoint.variables;
    state.backgrounds = checkpoint.backgrounds;
    state.moved_menu_cards = checkpoint.moved_menu_cards;
    state.info_cards = checkpoint.info_cards;
    state.restrictions = checkpoint.restrictions;
    state.party_visible = checkpoint.party_visible;
    state.play_music(&checkpoint.music);
    let mut session = Session {
        state,
        area,
        pending: None,
        inn: Some(inn),
        finished: false,
        camp_open: checkpoint.camp_open,
        party_wiped: false,
    };
    let result = session.advance(session.state.clone(), Vec::new())?;
    Ok((session, summary.title, result))
}

#[derive(Deserialize, Serialize)]
pub(crate) struct WsnFighters {
    companions: Vec<SavedCompanion>,
    party_beasts: HashMap<u8, Vec<SavedCard>>,
}

impl WsnFighters {
    pub(crate) fn capture(scene: &event::Scene) -> Result<Self, String> {
        Ok(Self {
            companions: scene
                .companions
                .0
                .iter()
                .map(SavedCompanion::capture)
                .collect::<Result<_, _>>()?,
            party_beasts: scene
                .party_beasts
                .iter()
                .map(|(&slot, beasts)| Ok::<_, String>((slot, capture_cards(beasts)?)))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(crate) fn restore(
        self,
        scene: &mut event::Scene,
        status: &[MemberStatus],
        directory: &Path,
    ) -> Result<(), String> {
        let path = scene.wsn_files.as_deref();
        scene.party_beasts = self
            .party_beasts
            .into_iter()
            .map(|(slot, beasts)| {
                let level = status
                    .get(usize::from(slot))
                    .ok_or("invalid WSN beast owner")?
                    .level;
                Ok::<_, String>((slot, restore_cards(beasts, level, path)?))
            })
            .collect::<Result<_, _>>()?;
        scene.companions.0 = self
            .companions
            .into_iter()
            .map(|companion| companion.restore(directory, path, true))
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}
