//! Commands and rules shared by the area and combat event runners.

use crate::event::DialogueLine;
use crate::inn::InnState;
use crate::scenario_runtime::random_slot;
use crate::skill::{LifeStatus, MemberStatus, TimedCondition};

#[derive(Clone)]
pub(crate) enum InnRecordCommand {
    Branch(InnRecord),
    Change { record: InnRecord, add: bool },
}

#[derive(Clone)]
pub(crate) enum InnRecord {
    Gossip(String),
    CompletionStamp(String),
}

impl InnRecord {
    pub(crate) fn is_present(&self, inn: &InnState) -> bool {
        match self {
            Self::Gossip(name) => inn.gossips.iter().any(|gossip| gossip == name),
            Self::CompletionStamp(title) => inn.completion_stamps.contains(title),
        }
    }

    pub(crate) fn change(&self, inn: &mut InnState, add: bool) {
        match self {
            Self::Gossip(name) => inn.change_gossip(name, add),
            Self::CompletionStamp(title) => inn.change_completion_stamp(title, add),
        }
    }
}

pub(crate) fn first_child<'a, T: Copy>(
    children: impl IntoIterator<Item = (T, &'a str)>,
    matches: impl Fn(&str) -> bool,
    mut check: impl FnMut(T) -> Result<bool, String>,
) -> Result<Option<T>, String> {
    for (child, label) in children {
        if matches(label) && check(child)? {
            return Ok(Some(child));
        }
    }
    Ok(None)
}

pub(crate) fn boolean_label(passes: bool) -> &'static str {
    if passes {
        "○"
    } else {
        "×"
    }
}

pub(crate) fn classic_value_branch<T>(
    value: i32,
    mut child: impl FnMut(i32) -> Result<Option<T>, String>,
) -> Result<Option<T>, String> {
    match child(value)? {
        Some(child) => Ok(Some(child)),
        None => child(-1),
    }
}

pub(crate) fn comparison_label<T: Ord>(
    first: Option<T>,
    second: Option<T>,
) -> Option<&'static str> {
    use std::cmp::Ordering;

    Some(match first?.cmp(&second?) {
        Ordering::Less => "<",
        Ordering::Equal => "=",
        Ordering::Greater => ">",
    })
}

pub(crate) type MessageChoice<'a, T> = (usize, &'a str, Option<T>);

pub(crate) struct MessageChoices<'a, T> {
    pub(crate) entries: Vec<MessageChoice<'a, T>>,
    /// Only a fallback made by the interpreter, never an authored choice.
    pub(crate) auto_advance: Option<usize>,
}

impl<'a, T> Default for MessageChoices<'a, T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            auto_advance: None,
        }
    }
}

pub(crate) fn message_choices<'a, T: Copy>(
    children: impl IntoIterator<Item = (T, &'a str)>,
    mut check: impl FnMut(T) -> Result<bool, String>,
) -> Result<MessageChoices<'a, T>, String> {
    let mut choices = Vec::new();
    let mut first = None;
    for (index, (child, label)) in children.into_iter().enumerate() {
        if check(child)? {
            first.get_or_insert(child);
            if !label.is_empty() {
                choices.push((index, label, Some(child)));
            }
        }
    }
    // Never infer provenance from the label or the count of replies. An
    // authored option can be named "OK", even when it is the only option.
    let auto_advance = if choices.is_empty() {
        let fallback = 0;
        choices.push((fallback, "OK", first));
        Some(fallback)
    } else {
        None
    };
    Ok(MessageChoices {
        entries: choices,
        auto_advance,
    })
}

pub(crate) fn rated_speaker<'a>(
    members: impl IntoIterator<Item = (u8, &'a MemberStatus)>,
    initial: i32,
    weights: &[(String, i32)],
    mut has_coupon: impl FnMut(u8, &str) -> Result<bool, String>,
) -> Result<Option<u8>, String> {
    let mut best = 0;
    let mut candidates = Vec::new();
    for (slot, member) in members {
        if !member.matches_life_status(LifeStatus::Active)
            || member.condition_turns(TimedCondition::Silence) > 0
        {
            continue;
        }
        let mut score = if weights.is_empty() {
            1
        } else {
            i64::from(initial)
        };
        for (coupon, weight) in weights {
            if has_coupon(slot, coupon)? {
                score += i64::from(*weight);
            }
        }
        if score > best {
            best = score;
            candidates.clear();
        }
        if score == best && score > 0 {
            candidates.push(slot);
        }
    }
    Ok(random_slot(&candidates))
}

pub(crate) fn dialogue_line(
    lines: &[DialogueLine],
    mut has_coupon: impl FnMut(&str) -> Result<bool, String>,
) -> Result<Option<usize>, String> {
    'line: for (index, line) in lines.iter().enumerate() {
        for coupon in &line.coupons {
            if !has_coupon(coupon)? {
                continue 'line;
            }
        }
        return Ok(Some(index));
    }
    Ok(None)
}
