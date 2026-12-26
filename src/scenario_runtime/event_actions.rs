//! Conversion of Classic and WSN event trees into runtime actions.

use super::*;
use crate::event::Kind;

pub(super) fn event_roots(event: &event::Conversation) -> Roots {
    event
        .roots()
        .map(|(nodes, index)| convert_node(nodes, index))
        .collect()
}

fn convert_node(nodes: &[event::Node], index: usize) -> Rc<Node> {
    // A Classic event may be a long chain. Convert it in postorder without
    // rebuilding the recursion that the binary reader deliberately avoids.
    let mut stack = vec![(index, Vec::new())];
    loop {
        let (id, children) = stack.last().unwrap();
        let node = &nodes[*id];
        if let Some(&child) = node.children.get(children.len()) {
            stack.push((child, Vec::new()));
            continue;
        }
        let (_, children) = stack.pop().unwrap();
        let converted = Rc::new(Node {
            name: node.name.clone(),
            action: convert_action(node),
            children,
        });
        let Some((_, siblings)) = stack.last_mut() else {
            return converted;
        };
        siblings.push(converted);
    }
}

fn convert_action(node: &event::Node) -> Action {
    match &node.kind {
        Kind::Start => Action::Start,
        Kind::ChangeArea(id) => Action::ChangeClassicArea(*id),
        Kind::WsnChangeEnvironment(change) => Action::WsnChangeEnvironment(*change),
        Kind::End { complete } => Action::End {
            complete: *complete,
        },
        Kind::BadEnd => Action::BadEnd,
        Kind::BranchIsBattle => Action::BranchIsBattle,
        Kind::BreakEffect { consume } => Action::BreakEffect { consume: *consume },
        Kind::SkinPost(_, _) => Action::BreakEffect { consume: true },
        Kind::Message(text, portrait) => Action::Message {
            text: text.clone(),
            portrait: portrait.clone(),
            layers: node.message_layers.clone(),
            columns: node.selection_columns,
            layout: node.message_layout,
        },
        Kind::Dialogue(speaker, lines) => Action::Dialogue {
            speaker: speaker.clone(),
            lines: lines.clone(),
            columns: node.selection_columns,
            layout: node.message_layout,
            select_speaker: false,
        },
        Kind::Music(track) => Action::Music(track.clone()),
        Kind::Sound(sound) => Action::Sound(sound.clone()),
        Kind::WsnAudio(audio) => Action::WsnAudio(audio.clone()),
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
        Kind::WsnBranchBattle => Action::WsnBranchBattle,
        Kind::WsnMoveCard(movement) => Action::WsnMoveCard(movement.clone()),
        Kind::BranchLevel { average, minimum } => Action::BranchClassicLevel {
            average: *average,
            minimum: *minimum,
        },
        Kind::BranchStatus(condition, target, invert) => {
            Action::BranchClassicStatus(*condition, *target, *invert)
        },
        Kind::BranchRound(reference, comparison) => Action::BranchRound {
            reference: i64::from(*reference),
            comparison: *comparison,
        },
        Kind::BranchFlag(name) => Action::BranchFlag(name.clone()),
        Kind::WsnMultiRandom => Action::WsnMultiRandom,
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
        Kind::SelectRandomCast(selection) => Action::SelectClassicRandomCast(*selection),
        Kind::BranchAbility(check) => Action::BranchAbility(*check),
        Kind::ChangeFlag(name, value) => Action::ChangeClassicFlag(name.clone(), *value),
        Kind::SubstituteFlag(source, destination) => Action::SubstituteFlag {
            source: source.clone(),
            destination: destination.clone(),
        },
        Kind::WsnSubstituteFlag(source, destination) => {
            Action::WsnSubstituteFlag(source.clone(), destination.clone())
        }
        Kind::CompareFlags(first, second) => Action::CompareFlags(first.clone(), second.clone()),
        Kind::WsnCompareFlags(first, second) => Action::WsnCompareFlags(first.clone(), second.clone()),
        Kind::CheckFlag(name) => Action::CheckFlag(name.clone()),
        Kind::BranchPartyNumber(minimum) => Action::BranchClassicPartyNumber(*minimum),
        Kind::BranchCast(id) => Action::BranchCast(u32::try_from(*id).ok()),
        Kind::WsnJoinCast(id, timing) => Action::WsnJoinCast(*id, *timing),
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
        Kind::WsnSubstituteStep(from, to) => Action::WsnSubstituteStep(from.clone(), to.clone()),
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
        Kind::WsnMoveBackground(movement) => Action::MoveWsnBackground(movement.clone()),
        Kind::WsnReplaceBackground {
            name,
            cells,
            ignore_effect_booster,
        } => Action::ReplaceWsnBackground {
            name: name.clone(),
            cells: cells.clone(),
            ignore_effect_booster: *ignore_effect_booster,
        },
        Kind::WsnUnsupported(kind) => Action::WsnUnsupported(kind.clone()),
        Kind::SetWsnVariable(assignment) => Action::SetWsnVariable(assignment.clone()),
        Kind::BranchWsnVariable(expression) => Action::BranchWsnVariable(expression.clone()),
        Kind::CheckWsnVariable(expression) => Action::CheckWsnVariable(expression.clone()),
        Kind::ChangeBackground(cells) | Kind::InitialBackground(cells) => Action::ChangeClassicBackground(cells.clone()),
        Kind::Redisplay => Action::RedisplayClassic,
        Kind::PartyVisibility(visible) => Action::PartyVisibility(*visible),
        Kind::BranchMoney(amount) => Action::BranchMoney((*amount).max(0) as u32),
        Kind::WsnKeycodeBranch(branch) => Action::WsnKeycodeBranch(branch.clone()),
        Kind::WsnCouponBranch(branch) => Action::WsnCouponBranch(branch.clone()),
        Kind::ChangeWsnExpandedCoupon(change) => Action::ChangeWsnExpandedCoupon(change.clone()),
        Kind::BranchCoupon { name, scope } => Action::BranchClassicCoupon {
            name: name.clone(),
            scope: *scope,
        },
        Kind::ChangeCoupon { name, value, scope } => Action::ChangeClassicCoupon {
            name: name.clone(),
            value: *value,
            scope: *scope,
        },
        Kind::InnRecord(command) => Action::InnRecord(command.clone()),
        Kind::ChangeWsnCouponHolders {
            holding,
            name,
            value,
        } => Action::ChangeWsnCouponHolders {
            holding: holding.clone(),
            name: name.clone(),
            value: *value,
        },
        Kind::Effect(effect) => Action::EventEffect(effect.clone()),
        Kind::ChangeEffectTargets {
            scope,
            holding,
            add,
        } => Action::ChangeEffectTargets {
            scope: *scope,
            holding: holding.clone(),
            add: *add,
        },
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
        Kind::WsnCardBranch(branch) => Action::WsnCardBranch(*branch),
        Kind::LoseWsnSelectedCard(kind) => Action::LoseWsnSelectedCard(*kind),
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
        Kind::Battle(id) => Action::StartBattle(*id),
        Kind::Blocked(_) => Action::Unsupported("classic battle event content"),
    }
}
