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
pub(crate) struct WsnCouponChange {
    pub(crate) scope: EffectTargetScope,
    pub(crate) name: String,
    pub(crate) holding: String,
    pub(crate) value: Option<i32>,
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

pub(super) trait CouponSearch {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected>;
    fn coupon_targets(&mut self, scope: WsnCouponScope) -> Result<Vec<Selected>, String>;
    fn has_coupon(&mut self, target: Selected, name: &str) -> Result<bool, String>;
    fn expand_name(&self, name: &str, selected: Option<Selected>) -> String;
}

pub(super) fn coupon_branch<'a, C: CouponSearch, T: Copy>(
    search: &mut C,
    branch: &WsnCouponBranch,
    initial_selection: Option<Selected>,
    children: impl IntoIterator<Item = (T, &'a str)>,
    mut check: impl FnMut(&mut C, T, Option<Selected>) -> Result<bool, String>,
) -> Result<(Option<T>, SelectionUpdate<Selected>), String> {
    use WsnCouponScope::{Companions, Selected as SelectedScope};

    let mut selected = initial_selection;
    let children = children.into_iter();
    let expand = |search: &C, name: &str, selected| {
        if branch.spchars {
            search.expand_name(name, selected)
        } else {
            name.to_owned()
        }
    };
    let label = if !branch.multi && branch.names.is_empty() {
        "×"
    } else {
        // Boolean substitutions see the selection before scope resolution.
        let names: Vec<_> = branch
            .names
            .iter()
            .map(|name| expand(search, name, selected))
            .collect();
        let targets = if branch.scope == SelectedScope {
            selected = search.selected_target(selected);
            selected.into_iter().collect()
        } else {
            search.coupon_targets(branch.scope)?
        };
        if branch.multi {
            let mut fallback = None;
            for (child, name) in children {
                if !check(search, child, selected)? {
                    continue;
                }
                let name = expand(search, name, selected);
                if name.is_empty() {
                    fallback.get_or_insert(child);
                    if targets.is_empty() {
                        break;
                    }
                } else if match_coupons(search, &targets, &[name], branch, &mut selected)? {
                    return Ok((
                        Some(child),
                        SelectionUpdate::between(initial_selection, selected),
                    ));
                }
            }
            return Ok((
                fallback,
                SelectionUpdate::between(initial_selection, selected),
            ));
        }
        let found = if targets.is_empty() && branch.scope != Companions {
            selected = None;
            branch.scope != SelectedScope
        } else if names.len() == 1 && names[0] == event::CLASSIC_MP3_COUPON {
            !branch.invert
        } else {
            match_coupons(search, &targets, &names, branch, &mut selected)?
        };
        if found {
            "○"
        } else {
            "×"
        }
    };
    for (child, name) in children {
        if name == label && check(search, child, selected)? {
            return Ok((
                Some(child),
                SelectionUpdate::between(initial_selection, selected),
            ));
        }
    }
    Ok((None, SelectionUpdate::between(initial_selection, selected)))
}

fn match_coupons(
    search: &mut impl CouponSearch,
    targets: &[Selected],
    names: &[String],
    branch: &WsnCouponBranch,
    selection: &mut Option<Selected>,
) -> Result<bool, String> {
    let every_target = branch.scope == WsnCouponScope::Party;
    let every_name = !branch.multi && branch.all;
    let invert = !branch.multi && branch.invert;
    let mut found = false;
    let mut selected = None;
    for &target in targets {
        let mut matched = every_name;
        for name in names {
            matched = name == event::CLASSIC_MP3_COUPON || search.has_coupon(target, name)?;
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
        *selection = selected;
    }
    Ok(found)
}

pub(super) fn party_coupon_targets(
    party: &Party,
    status: &[MemberStatus],
    scope: WsnCouponScope,
) -> Vec<Selected> {
    use WsnCouponScope::{Field, Party, Random};
    if !matches!(scope, Random | Party | Field) {
        return Vec::new();
    }
    event::member_candidates(status, true)
        .into_iter()
        .filter(|&slot| scope != Party || !party.member_reversed(slot))
        .map(Selected::Party)
        .collect()
}

pub(super) fn companion_coupon_targets(
    companions: &Companions,
) -> impl Iterator<Item = Selected> + '_ {
    companions
        .0
        .iter()
        .filter(|cast| !cast.state.status.vanished)
        .map(|cast| Selected::Companion(cast.id))
}

impl EventState {
    pub(super) fn change_wsn_expanded_coupon(&mut self, change: &WsnCouponChange) -> Result<(), String> {
        let name = CouponSearch::expand_name(self, &change.name, self.selected);
        self.apply_wsn_expanded_coupon(change, &name)
    }

    pub(super) fn apply_wsn_expanded_coupon(&mut self, change: &WsnCouponChange, name: &str) -> Result<(), String> {
        use EffectTargetScope::*;
        // Apply the same special-coupon restrictions after expansion as Py does.
        if name == EFFECT_TARGET {
            return self.change_wsn_effect_targets(change.scope, &change.holding, change.value.is_some());
        }
        if name.is_empty() || name.starts_with('＠') { return Ok(()); }
        if matches!(change.scope, CouponHolder) && change.holding.is_empty() { return Ok(()); }
        let mut targets: Vec<super::Selected> = match change.scope {
            Selected => {
                self.selected = self.resolve_classic_member(self.selected);
                self.selected.into_iter().collect()
            }
            Random => event::classic_random_member(&self.status, self.inn_state.party.members.as_deref())
                .map(super::Selected::Party).into_iter().collect(),
            Party | Field | CouponHolder => self.member_candidates(true).into_iter().map(super::Selected::Party).collect(),
            Enemy | Npc => Vec::new(),
        };
        if matches!(change.scope, Field | Enemy | CouponHolder) {
            targets.extend(self.visible_card_search_enemies()?.into_iter().map(super::Selected::Enemy));
        }
        if matches!(change.scope, Npc) {
            targets.extend(companion_coupon_targets(&self.classic_companions));
        }
        for target in targets {
            if matches!(change.scope, CouponHolder)
                && (self.fighter_reversed(target) || !self.fighter_has_coupon(target, &change.holding)?) {
                continue;
            }
            match target {
                super::Selected::Party(slot) => self.register_members()[usize::from(slot)].change_coupon(name, change.value),
                cast => self.cast_state(cast)?.change_coupon(name, change.value),
            }
        }
        Ok(())
    }

    pub(super) fn wsn_coupon_branch(
        &mut self,
        node: &Node,
        branch: &WsnCouponBranch,
    ) -> Result<Option<Rc<Node>>, String> {
        let initial_selection = self.selected;
        let result = coupon_branch(
            self,
            branch,
            initial_selection,
            node.children
                .iter()
                .map(|child| (child, child.name.as_str())),
            |state, child, selected| {
                state.selected = selected;
                state.check(&child.action)
            },
        );
        self.selected = initial_selection;
        let (child, selection) = result?;
        selection.apply_to(&mut self.selected);
        Ok(child.cloned())
    }
}

impl CouponSearch for EventState {
    fn selected_target(&self, selected: Option<Selected>) -> Option<Selected> {
        self.resolve_classic_member(selected)
    }

    fn coupon_targets(&mut self, scope: WsnCouponScope) -> Result<Vec<Selected>, String> {
        use WsnCouponScope::{Companions, Enemy, Field};
        let mut targets = party_coupon_targets(&self.inn_state.party, &self.status, scope);
        if matches!(scope, Field | Enemy) {
            targets.extend(
                self.visible_card_search_enemies()?
                    .into_iter()
                    .map(Selected::Enemy),
            );
        }
        if scope == Companions {
            targets.extend(companion_coupon_targets(&self.classic_companions));
        }
        Ok(targets)
    }

    fn has_coupon(&mut self, target: Selected, name: &str) -> Result<bool, String> {
        if self.inn_state.skin_coupon(name)? { return Ok(true); }
        self.fighter_has_coupon(target, name)
    }

    fn expand_name(&self, name: &str, selection: Option<Selected>) -> String {
        let slot = match selection {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let selected = match selection.filter(|&target| !self.fighter_vanished(target)) {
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
