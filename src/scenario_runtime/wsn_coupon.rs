use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsnCouponScope {
    Selected,
    Random,
    Party,
    Field,
    Enemy,
    Companions,
}

#[derive(Clone)]
pub(crate) struct WsnCouponBranch {
    pub(crate) scope: WsnCouponScope,
    pub(crate) names: Vec<String>,
    pub(crate) all: bool,
    pub(crate) invert: bool,
    pub(crate) spchars: bool,
    pub(crate) multi: bool,
}

impl EventState {
    pub(super) fn wsn_coupon_branch(
        &mut self,
        node: &Node,
        branch: &WsnCouponBranch,
    ) -> Result<Option<Rc<Node>>, String> {
        use WsnCouponScope::{Companions, Enemy, Field, Party, Random};

        if !branch.multi && branch.names.is_empty() {
            return self.child(node, |name| name == "×");
        }
        let expand = |state: &Self, name: &str| {
            if branch.spchars {
                state.expand_wsn_coupon_name(name)
            } else {
                name.to_owned()
            }
        };
        // In the boolean branch, substitutions see the selection before scope resolution.
        let names: Vec<_> = branch.names.iter().map(|name| expand(self, name)).collect();
        let scope = branch.scope;
        let mut targets = match scope {
            WsnCouponScope::Selected => self.classic_selected_member().into_iter().collect(),
            Random | Party | Field => self
                .member_candidates(true)
                .into_iter()
                .map(Selected::Party)
                .filter(|&target| scope != Party || !self.fighter_reversed(target))
                .collect(),
            Enemy | Companions => Vec::new(),
        };
        if matches!(scope, Field | Enemy) {
            targets.extend(
                self.visible_card_search_enemies()?
                    .into_iter()
                    .map(Selected::Enemy),
            );
        }
        if scope == Companions {
            targets.extend(
                self.classic_companions
                    .0
                    .iter()
                    .map(|cast| Selected::Companion(cast.id))
                    .filter(|&target| !self.fighter_vanished(target)),
            );
        }

        if branch.multi {
            let mut fallback = None;
            for child in &node.children {
                if !self.check(&child.action)? {
                    continue;
                }
                let name = expand(self, &child.name);
                if name.is_empty() {
                    fallback.get_or_insert_with(|| child.clone());
                    if targets.is_empty() {
                        break;
                    }
                } else if self.match_wsn_coupons(&targets, &[name], branch)? {
                    return Ok(Some(child.clone()));
                }
            }
            return Ok(fallback);
        }
        let found = if targets.is_empty() && scope != Companions {
            self.selected = None;
            scope != WsnCouponScope::Selected
        } else if names.len() == 1 && names[0] == event::CLASSIC_MP3_COUPON {
            !branch.invert
        } else {
            self.match_wsn_coupons(&targets, &names, branch)?
        };
        self.child(node, |name| name == if found { "○" } else { "×" })
    }

    fn match_wsn_coupons(
        &mut self,
        targets: &[Selected],
        names: &[String],
        branch: &WsnCouponBranch,
    ) -> Result<bool, String> {
        let every_target = branch.scope == WsnCouponScope::Party;
        let every_name = !branch.multi && branch.all;
        let invert = !branch.multi && branch.invert;
        let mut found = false;
        let mut selected = None;
        for &target in targets {
            let mut matched = every_name;
            for name in names {
                matched =
                    name == event::CLASSIC_MP3_COUPON || self.fighter_has_coupon(target, name)?;
                if matched != every_name {
                    break;
                }
            }
            found = matched != invert;
            if found != every_target {
                selected = Some(target);
                break;
            }
        }
        if branch.scope != WsnCouponScope::Selected && (!branch.multi || found) {
            self.selected = selected;
        }
        Ok(found)
    }

    fn expand_wsn_coupon_name(&self, name: &str) -> String {
        let slot = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let selected = match self
            .selected
            .filter(|&target| !self.fighter_vanished(target))
        {
            Some(Selected::Party(slot)) => self.inn_state.party.member_name(slot),
            Some(Selected::Enemy(index)) => self
                .battle
                .as_ref()
                .and_then(|battle| battle.enemies.get(index))
                .map(|enemy| enemy.name.as_str()),
            Some(Selected::Companion(id)) => self
                .classic_companions
                .get(id)
                .map(|cast| cast.name.as_str()),
            None => None,
        };
        let card = self
            .wsn_selected_card
            .as_ref()
            .map(|card| card.name.as_str());
        let names =
            classic_background_names(name, &self.inn_state, &self.status, slot, selected, card);
        self.expand_wsn_text_with_names(name, Some(&names))
    }
}
