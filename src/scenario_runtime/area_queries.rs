//! Read-only inputs and selection results for WSN branches in area events.

use super::*;

pub(crate) fn area_expand_wsn_coupon_name(
    scene: &event::Scene, party: AreaParty<'_>, selected: Option<Selected>, name: &str,
) -> String {
    wsn_coupon::CouponSearch::expand_name(&AreaCardReferences { scene, inn: party.0, status: party.1 }, name, selected)
}

pub(crate) fn area_wsn_coupon_branch<'a>(
    scene: &event::Scene,
    party: AreaParty<'_>,
    selected: Option<Selected>,
    branch: &WsnCouponBranch,
    children: impl IntoIterator<Item = (usize, &'a str)>,
    mut check: impl FnMut(usize, Option<Selected>) -> Result<bool, String>,
) -> Result<(Option<usize>, SelectionUpdate<Selected>), String> {
    wsn_coupon::coupon_branch(
        &mut AreaCardReferences {
            scene,
            inn: party.0,
            status: party.1,
        },
        branch,
        selected,
        children,
        |_, child, selection| check(child, selection),
    )
}

struct AreaCardReferences<'a> {
    scene: &'a event::Scene,
    inn: &'a InnState,
    status: &'a [MemberStatus],
}

impl AreaCardReferences<'_> {
    fn cast(&self, target: Selected) -> Result<&CastState, String> {
        match target {
            Selected::Companion(id) => self
                .scene
                .companions
                .0
                .iter()
                .find(|cast| cast.id == id)
                .map(|cast| &cast.state)
                .ok_or_else(|| format!("classic companion {id} has left")),
            Selected::Enemy(_) => Err("unknown NEXT enemy".into()),
            Selected::Party(_) => unreachable!("adventurers have separate storage"),
        }
    }

    fn party_candidates(&self) -> Vec<u8> {
        event::classic_member_candidates(self.status, self.inn.party.members.as_deref(), true)
    }

    fn vanished(&self, target: Selected) -> bool {
        match target {
            Selected::Party(slot) => self.status.get(usize::from(slot)),
            _ => self.cast(target).ok().map(|cast| &cast.status),
        }
        .is_some_and(|status| status.vanished)
    }

    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        selected
            .filter(|&target| !self.vanished(target))
            .or_else(|| {
                event::classic_random_member(self.status, self.inn.party.members.as_deref())
                    .map(Selected::Party)
            })
    }
}

impl wsn_coupon::CouponSearch for AreaCardReferences<'_> {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.selected_target(selected)
    }

    fn coupon_targets(&mut self, scope: WsnCouponScope) -> Result<Vec<Selected>, String> {
        if scope == WsnCouponScope::Companions {
            Ok(wsn_coupon::companion_coupon_targets(&self.scene.companions).collect())
        } else {
            Ok(wsn_coupon::party_coupon_targets(
                &self.inn.party,
                self.status,
                scope,
            ))
        }
    }

    fn has_coupon(&mut self, target: Selected, name: &str) -> Result<bool, String> {
        if self.scene.wsn_files.is_some() && self.inn.skin_coupon(name)? { return Ok(true); }
        if self.scene.wsn_files.is_some() && event_effect::is_effect_coupon(name) {
            return Ok(false);
        }
        Ok(match target {
            Selected::Party(slot) => event::has_party_coupon(
                self.inn.party.members.as_deref().unwrap_or(&[]),
                slot,
                name,
            ),
            _ => self.cast(target)?.coupons.contains_key(name),
        })
    }

    fn expand_name(&self, name: &str, selected: Option<Selected>) -> String {
        let slot = match selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let member_name = match selected.filter(|&target| !self.vanished(target)) {
            Some(Selected::Party(slot)) => self.inn.party.member_name(slot),
            Some(Selected::Companion(id)) => {
                self.scene.companions.get(id).map(|cast| cast.name.as_str())
            }
            _ => None,
        };
        let card_name = self
            .scene
            .wsn_selected_card
            .as_ref()
            .map(|card| card.name.as_str());
        let names =
            classic_background_names(name, self.inn, self.status, slot, member_name, card_name);
        variable_scope::expand_wsn_text(
            name,
            Some(&names),
            Default::default(),
            crate::wsn_expression::Tables {
                variants: Some(&self.scene.wsn_variables),
                flags: self.scene.flags.as_ref().ok(),
                steps: self.scene.steps.as_ref().ok(),
            },
        )
    }
}

impl wsn_keycode::KeycodeSearch for AreaCardReferences<'_> {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.selected_target(selected)
    }

    fn party_candidates(&self) -> Vec<u8> {
        self.party_candidates()
    }

    fn member_keycode(
        &mut self,
        owner: Selected,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        match owner {
            Selected::Party(_) => wsn_keycode::find_party_keycode(
                &self.inn.party,
                &self.scene.party_beasts,
                owner,
                branch,
            ),
            cast => wsn_keycode::find_cast_keycode(self.cast(cast)?, owner, branch),
        }
    }

    fn backpack_keycode(
        &self,
        branch: &WsnKeycodeBranch,
    ) -> Result<Option<WsnSelectedCard>, String> {
        wsn_keycode::find_backpack_keycode(&self.inn.party, branch)
    }

    fn card_is_in_hand(&mut self, _: &WsnSelectedCard) -> Result<bool, String> {
        Ok(false)
    }
}

pub(crate) fn area_wsn_keycode_branch(
    scene: &mut event::Scene,
    party: AreaParty<'_>,
    selected: Option<Selected>,
    branch: &WsnKeycodeBranch,
) -> Result<(bool, SelectionUpdate<Selected>), String> {
    let result = wsn_keycode::keycode_branch(
        &mut AreaCardReferences {
            scene,
            inn: party.0,
            status: party.1,
        },
        branch,
        selected,
        scene.wsn_selected_card.as_ref(),
    )?;
    if let Some(mut card) = result.card {
        if card.portrait.is_none() && card.portrait_layers.is_empty() {
            let art = card.area_portrait(scene, &party.0.party);
            card.remember_portrait(art);
        }
        scene.wsn_selected_card = Some(card);
    }
    Ok((result.found, result.member))
}

struct AreaCardSearch<'a> {
    cards: AreaCardReferences<'a>,
}

impl event_cards::WsnCardSearch for AreaCardSearch<'_> {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.cards.selected_target(selected)
    }

    fn party_candidates(&self) -> Vec<u8> {
        self.cards.party_candidates()
    }

    fn random_party_member(&self) -> Option<Selected> {
        event::classic_random_member(self.cards.status, self.cards.inn.party.members.as_deref())
            .map(Selected::Party)
    }

    fn companions(&self) -> &Companions {
        &self.cards.scene.companions
    }

    fn item_enemies(&mut self) -> Result<Vec<Selected>, String> {
        Ok(Vec::new())
    }

    fn card_identity(&self, kind: WsnCardKind, id: u32) -> Result<Option<(String, String)>, String> {
        wsn_content::card_identity(self.cards.scene.wsn_files.as_deref().ok_or("missing WSN scenario")?, kind.resource(), id)
    }

    fn party(&self) -> &Party {
        &self.cards.inn.party
    }

    fn party_beasts(&self, slot: u8) -> &[CombatCard] {
        self.cards.scene.party_beasts.get(&slot).map_or(&[], Vec::as_slice)
    }

    fn cast(&mut self, target: Selected) -> Result<&CastState, String> {
        self.cards.cast(target)
    }
}

pub(crate) fn area_wsn_card_branch(
    _directory: &Path,
    scene: &event::Scene,
    party: AreaParty<'_>,
    selected: Option<Selected>,
    branch: WsnCardBranch,
) -> Result<(bool, SelectionUpdate<Selected>), String> {
    event_cards::wsn_card_branch(
        &mut AreaCardSearch {
            cards: AreaCardReferences {
                scene,
                inn: party.0,
                status: party.1,
            },
        },
        branch,
        selected,
    )
}
