//! Companion state and loading from Classic and NEXT cast records.

use super::classic_binary::{find_wid_optional, read_cast};
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum CompanionStart {
    Now,
    CurrentRound,
    NextRound,
}

#[derive(Clone, Default)]
pub(crate) struct Companions(pub(super) Vec<Companion>);

impl serde::Serialize for Companions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .iter()
                .filter(|companion| !companion.state.status.vanished),
        )
    }
}

#[derive(Clone, serde::Serialize)]
pub(super) struct Companion {
    pub(super) id: u32,
    pub(super) name: String,
    #[serde(skip)]
    pub(super) profile: BattleProfile,
    #[serde(skip)]
    pub(super) state: CastState,
}

impl Companions {
    /// Only run at a successful scenario end (not a defeat or interruption).
    /// Convert every companion first; preserve the existing inn on any error.
    pub(crate) fn register_at_inn(
        &mut self,
        inn: &mut InnState,
        directory: &Path,
        files: Option<&crate::wsn::Files>,
        classic: bool,
    ) -> Result<(), String> {
        if self.0.is_empty() {
            return Ok(());
        }
        let mut candidates = Vec::new();
        for companion in self.0.iter().filter(|c| !c.state.status.vanished) {
            candidates.push(companion.to_member(directory, files, classic)?);
        }
        let mut temporary = Party::new(0);
        temporary.members = Some(candidates);
        crate::wsn_variables::reset_party_cards(&mut temporary)?;
        let mut updated = inn.clone();
        updated.return_adventurers_to_inn(temporary.members.take().unwrap())?;
        updated.validate_adventurers()?;
        *inn = updated;
        self.0.clear();
        Ok(())
    }

    pub(super) fn get(&self, id: u32) -> Option<&Companion> {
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

    pub(crate) fn name(&self, id: u32) -> Option<&str> {
        self.get(id).map(|cast| cast.name.as_str())
    }

    pub(crate) fn check_ability(&self, id: u32, check: event::AbilityCheck) -> Option<bool> {
        let cast = self.get(id)?;
        let aptitude = cast.profile.aptitude(check.physical, check.mental);
        Some(
            !cast.state.coupons.contains_key("：Ｒ")
                && check.roll(&cast.state.status, aptitude).unwrap_or(false),
        )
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
        state.change_coupon(name, value);
        true
    }

    pub(crate) fn change(&mut self, directory: &Path, id: i32, join: bool) -> Result<(), String> {
        let Ok(cast_id) = u32::try_from(id) else {
            return Ok(());
        };
        self.change_in_format(directory, cast_id, join, true)
    }

    pub(crate) fn join_wsn(&mut self, files: &crate::wsn::Files, id: u32) -> Result<bool, String> {
        if !self.can_join(id) {
            return Ok(false);
        }
        let Some(companion) = wsn_content::load_companion(files, id)? else {
            return Ok(false);
        };
        self.0.retain(|cast| cast.id != id);
        self.0.push(companion);
        Ok(true)
    }

    fn can_join(&self, id: u32) -> bool {
        self.get(id).is_none()
            && self
                .0
                .iter()
                .filter(|cast| !cast.state.status.vanished)
                .count()
                < 6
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
        } else if self.can_join(cast_id) {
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
                self.0.push(Companion {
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

impl Companion {
    fn to_member(
        &self,
        directory: &Path,
        files: Option<&crate::wsn::Files>,
        classic: bool,
    ) -> Result<Member, String> {
        let (mut source, coefficient) = if let Some(files) = files {
            wsn_content::recruited_source(files, self.id)?
        } else {
            // The source record distinguishes the original formats, even when
            // the companion has no cards remaining.
            let wid = if classic {
                find_wid_optional(directory, self.id, 2)?.ok_or("missing Classic companion")?
            } else {
                super::find_wid(directory, self.id, Header::Cast)?
            };
            let mut record = &wid.bytes[wid.offset..];
            let portrait = read_cast_image(&wid.bytes[if classic { 1 } else { 3 }..])?;
            let description = if classic {
                take(&mut record, 10 + 4 + 4, "cast description prefix")?;
                classic_binary::classic_text(&mut record, "cast description")?
            } else {
                take(&mut record, 2, "cast traits")?;
                number(&mut record, "cast level")?;
                text(&mut record, "cast description")?
            };
            (
                event::SourceProfile {
                    portrait_layers: Vec::new(),
                    portraits: if portrait.is_empty() {
                        Vec::new()
                    } else {
                        vec![portrait.to_vec()]
                    },
                    description: description
                        .replace("\r\n", "\n")
                        .trim_start_matches("TEXT\n")
                        .to_owned(),
                    original_coupons: Vec::new(),
                },
                1.0,
            )
        };
        let mut coupons = self.state.coupons.clone();
        coupons.retain(|name, _| {
            !name.is_empty()
                && !name.starts_with(['：', '；'])
                && !SLOT_COUPONS.contains(&name.as_str())
        });
        let level = self.state.status.level.max(1);
        let exp = (f64::from(level) * f64::from(level.saturating_sub(1)) * coefficient) as i32;
        coupons.insert(format!("＿{}", self.name), exp);
        coupons.insert("＠レベル原点".into(), i32::from(level));
        coupons.entry("＠ＥＰ".into()).or_insert(0);
        // The standard Py skin's nature patterns also determine the natural
        // level cap. The explicit source cap, if present, stays authoritative.
        let natures = [
            ("＿標準型", 10, "1000000000"),
            ("＿万能型", 10, "0100000000"),
            ("＿勇将型", 10, "0010000000"),
            ("＿豪傑型", 10, "0001000000"),
            ("＿知将型", 10, "0000100000"),
            ("＿策士型", 10, "0000010000"),
            ("＿凡庸型", 12, "0000001111"),
            ("＿英明型", 10, "0000000100"),
            ("＿無双型", 10, "0000000010"),
            ("＿天才型", 10, "0000000001"),
            ("＿英雄型", 12, "0000000000"),
            ("＿神仙型", 15, "0000000000"),
        ];
        let (_, natural_limit, genes) = natures
            .iter()
            .find(|(name, _, _)| coupons.contains_key(*name))
            .copied()
            .unwrap_or(natures[0]);
        let limit = natural_limit.max(i32::from(level));
        coupons.insert("＠本来の上限".into(), limit);
        coupons.entry("＠レベル上限".into()).or_insert(limit);
        if !coupons.keys().any(|name| {
            name.strip_prefix("＠Ｇ")
                .is_some_and(|bits| bits.len() == 10 && bits.bytes().all(|b| b.is_ascii_digit()))
        }) {
            coupons.insert(format!("＠Ｇ{genes}"), 0);
        }
        // A recruited record reflects live event-acquired coupons, not just
        // the initial cast XML. Retain source ordering where still applicable.
        source
            .original_coupons
            .retain(|(name, _)| coupons.contains_key(name));
        for (name, value) in &mut source.original_coupons {
            *value = coupons[name];
        }
        for (name, value) in &coupons {
            if !source.original_coupons.iter().any(|(n, _)| n == name) {
                source.original_coupons.push((name.clone(), *value));
            }
        }
        let coupon_order = event::ordered_coupon_names(&coupons, self.state.ordered_coupon_names())
            .into_iter().map(str::to_owned).collect();
        let mut member = Member {
            name: Some(self.name.clone()),
            coupons,
            level,
            source_profile: Some(std::sync::Arc::new(source)),
            registration: None,
            coupon_order,
            classic_slot_coupons: Default::default(),
            auto_hold_pockets: self.state.auto_hold_pockets,
            level_card_memories: Vec::new(),
            first_slot_coupon: None,
            aptitudes: Some(
                self.profile
                    .recruited_aptitudes(level, self.state.status.max_hp()),
            ),
            classic_attachments: Vec::new(),
            next_attachments: Vec::new(),
            wsn_attachments: Vec::new(),
            binary_attachment_materials: Default::default(),
            skills: Vec::new(),
            items: Vec::new(),
        };
        for (kind, cards) in [
            (3, &self.state.item_cards),
            (5, &self.state.skill_cards),
            (6, &self.state.beasts),
        ] {
            for card in cards {
                // Full recovery removes temporary summons; NEXT's original
                // cast-card records encode a permanent beast as zero uses.
                if kind == 6
                    && !card.attached
                    && !(matches!(
                        &card.checkpoint_source,
                        Some(CardSource::Cast { kind: 6, .. })
                    ) && card.uses.is_none())
                {
                    continue;
                }
                if kind == 3 && card.uses == Some(0) && !card.has_keycode(RECYCLE_KEYCODE) {
                    continue;
                }
                retain_card(&mut member, card, kind, directory, files)?;
            }
        }
        Ok(member)
    }
}

fn retain_card(
    member: &mut Member,
    card: &CombatCard,
    kind: u8,
    directory: &Path,
    files: Option<&crate::wsn::Files>,
) -> Result<(), String> {
    if let Some(SavedAttachment::Wsn(_)) = &card.saved_attachment {
        if kind == 6 {
            let mut item =
                wsn_content::stored_beast(card).ok_or("missing owned companion beast")?;
            item.remaining_uses = card.limit.or(card.uses);
            member.wsn_attachments.push(item);
            return Ok(());
        }
    }
    let (raw, classic) = match (&card.checkpoint_source, &card.saved_attachment) {
        (_, Some(SavedAttachment::Classic(data))) => (data.as_ref(), true),
        (_, Some(SavedAttachment::Next(data))) => (data.as_ref(), false),
        (Some(CardSource::ClassicCard { data, .. }), _)
        | (Some(CardSource::ClassicAttachment(data)), _) => (data.as_ref(), true),
        (Some(CardSource::Cast { data, .. }), _) | (Some(CardSource::Beast { data, .. }), _) => {
            (data.as_ref(), false)
        }
        (Some(CardSource::Skill(data)), _) => (data.as_ref(), false),
        (Some(CardSource::Wsn { xml, .. }), _) => {
            let files = files.ok_or("missing WSN companion materials")?;
            let tag = match kind {
                3 => "ItemCard",
                5 => "SkillCard",
                _ => "BeastCard",
            };
            let mut item = wsn_content::recruited_card(files, xml, tag, card)?;
            match kind {
                3 => member.items.push(EquippedItem::Classic(item)),
                5 => member.skills.push(BackpackSkill {
                    materials: None,
                    id: item.id as u32,
                    name: item.name,
                    origin: item.origin,
                    wid: Default::default(),
                    wsn: item.wsn,
                    learned: false,
                    remaining_uses: None,
                    return_uses: None,
                }),
                _ => {
                    item.remaining_uses = card.limit.or(card.uses);
                    member.wsn_attachments.push(item);
                }
            }
            return Ok(());
        }
        _ => {
            return Err(format!(
                "recruited companion card has no source: {}",
                card.selection.name
            ))
        }
    };
    let mut data = raw.to_vec();
    if classic && data.first() == Some(&0) {
        data[0] = kind;
    }
    let origin = fs::canonicalize(directory).map_err(|error| at(directory, error))?;
    let materials = if let Some(materials) = &card.selection.materials {
        materials.clone()
    } else {
        super::card_play::capture_binary_materials(&origin, &data, kind)?
    };
    let origin = crate::scenario_archive::persistent_origin(&origin);
    if kind == 6 {
        if classic {
            member.binary_attachment_materials.push(
                true,
                member.classic_attachments.len(),
                Some(materials),
            );
            member.classic_attachments.push(data.into());
        } else {
            member.binary_attachment_materials.push(
                false,
                member.next_attachments.len(),
                Some(materials),
            );
            member.next_attachments.push(data.into());
        }
        return Ok(());
    }
    if classic {
        match crate::inn::migration::classic::owned(&data, kind, &origin)? {
            BackpackCard::ClassicItem(mut item) => {
                item.materials = Some(materials);
                item.remaining_uses = card.uses;
                member.items.push(EquippedItem::Classic(item));
            }
            BackpackCard::NextSkill(mut skill) => {
                skill.materials = Some(materials);
                member.skills.push(skill);
            }
            _ => return Err("invalid recruited companion card".into()),
        }
    } else {
        let mut header = &data[3..];
        read_field(&mut header, "card image")?;
        let name = text(&mut header, "card name")?;
        let id = number(&mut header, "card ID")?;
        if kind == 5 {
            let learned = !read_skill(&data)?.backpack_compatible;
            member.skills.push(BackpackSkill {
                materials: Some(materials),
                id,
                name,
                origin,
                wid: data.into(),
                wsn: None,
                learned,
                remaining_uses: None,
                return_uses: None,
            });
        } else {
            let remaining_uses = inventory::next_inn_item_uses(&data, card.uses)?;
            member.items.push(EquippedItem::Next(NextCardStack {
                materials: Some(materials),
                id,
                name,
                origin,
                quantity: 1,
                next_wid: data.into(),
                remaining_uses,
            }));
        }
    }
    Ok(())
}
