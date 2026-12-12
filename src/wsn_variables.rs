use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use roxmltree::Node;
use serde::{Deserialize, Serialize};

use crate::scenario::{ClassicStep, Flag};
use crate::wsn::{self, child, elements, text};
use crate::wsn_expression::{Value, Variables};

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct SavedValues {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) flags: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) steps: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) variants: BTreeMap<String, Value>,
}

impl SavedValues {
    pub(crate) fn is_empty(&self) -> bool {
        self.flags.is_empty() && self.steps.is_empty() && self.variants.is_empty()
    }

    pub(crate) fn apply(
        &self,
        flags: &mut HashMap<String, Flag>,
        steps: &mut HashMap<String, ClassicStep>,
        variants: &mut Variables,
    ) {
        for (name, &value) in &self.flags {
            if let Some(flag) = flags.get_mut(name) {
                flag.value = value;
            }
        }
        for (name, &value) in &self.steps {
            crate::event::StepChange::Set(value).apply(steps, name);
        }
        for (name, value) in &self.variants {
            if let Some(variant) = variants.get_mut(name) {
                *variant = value.clone();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Initialize {
    Leave,
    EventExit,
    Complete,
    None,
}

#[derive(Clone)]
pub(crate) struct Definitions {
    flags: BTreeMap<String, Initialize>,
    steps: BTreeMap<String, Initialize>,
    variants: BTreeMap<String, Initialize>,
}

impl Definitions {
    pub(crate) fn read(root: Node<'_, '_>) -> Self {
        fn policies(root: Node<'_, '_>, tag: &str) -> BTreeMap<String, Initialize> {
            elements(child(root, tag))
                .map(|node| {
                    let initialize = match node.attribute("initialize") {
                        Some("None") => Initialize::None,
                        Some("EventExit") => Initialize::EventExit,
                        Some("Complete") => Initialize::Complete,
                        _ => Initialize::Leave,
                    };
                    (text(node, "Name").to_owned(), initialize)
                })
                .collect()
        }
        Self {
            flags: policies(root, "Flags"),
            steps: policies(root, "Steps"),
            variants: policies(root, "Variants"),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.flags.is_empty() && self.steps.is_empty() && self.variants.is_empty()
    }

    fn capture(
        &self,
        flags: &HashMap<String, Flag>,
        steps: &HashMap<String, ClassicStep>,
        variants: &Variables,
        keep: impl Fn(Initialize) -> bool,
    ) -> SavedValues {
        SavedValues {
            flags: collect(&self.flags, flags, &keep, |flag| flag.value),
            steps: collect(&self.steps, steps, &keep, |step| step.value),
            variants: collect(&self.variants, variants, &keep, Value::clone),
        }
    }

    pub(crate) fn scenario_values(
        &self,
        complete: bool,
        flags: &HashMap<String, Flag>,
        steps: &HashMap<String, ClassicStep>,
        variants: &Variables,
    ) -> SavedValues {
        self.capture(flags, steps, variants, |policy| {
            policy == Initialize::None || (!complete && policy == Initialize::Complete)
        })
    }
}

fn collect<T, U>(
    definitions: &BTreeMap<String, Initialize>,
    values: &HashMap<String, T>,
    keep: impl Fn(Initialize) -> bool,
    value: impl Fn(&T) -> U,
) -> BTreeMap<String, U> {
    definitions
        .iter()
        .filter(|(_, policy)| keep(**policy))
        .filter_map(|(name, _)| Some((name.clone(), value(values.get(name)?))))
        .collect()
}

pub(crate) fn variants(root: Node<'_, '_>, current: bool) -> Variables {
    elements(child(root, "Variants"))
        .filter_map(|variable| {
            let (kind, value) = if current && variable.attribute("type").is_some() {
                ("type", "value")
            } else {
                ("defaulttype", "defaultvalue")
            };
            Some((
                text(variable, "Name").to_owned(),
                variant_value(variable, kind, value, 64)?,
            ))
        })
        .collect()
}

fn variant_value(node: Node<'_, '_>, kind: &str, value: &str, depth: u8) -> Option<Value> {
    let kind = node.attribute(kind).unwrap_or("String");
    match kind {
        "List" => {
            let depth = depth.checked_sub(1)?;
            let values = node
                .children()
                .filter(|element| element.has_tag_name("Value"))
                .map(|element| variant_value(element, "type", "value", depth))
                .collect::<Option<Vec<_>>>()?;
            Some(Value::List(Rc::new(values)))
        }
        "Structure" if text(node, "StructureName").eq_ignore_ascii_case("cardinfo") => {
            let members = node
                .children()
                .filter(|element| element.has_tag_name("Member"))
                .collect::<Vec<_>>();
            let read = |member: Node<'_, '_>, name: &str| {
                if !member.attribute("name")?.eq_ignore_ascii_case(name)
                    || member.attribute("type")? != "Number"
                {
                    return None;
                }
                member.attribute("value")?.parse::<i64>().ok()
            };
            let (cast, card, action) = match members.as_slice() {
                [cast, card] => (*cast, *card, -2),
                [cast, card, action] => (*cast, *card, read(*action, "ACTIONCARDID")?),
                _ => return None,
            };
            let cast = read(cast, "CASTINDEX")?;
            let card = read(card, "CARDINDEX")?;
            (cast >= -2 && card >= 0).then_some(Value::CardInfo([cast, card, action]))
        }
        _ => Value::from_default(kind, node.attribute(value).unwrap_or_default()),
    }
}

#[derive(Clone)]
pub(crate) struct Local {
    pub(crate) identity: Rc<()>,
    pub(crate) flags: HashMap<String, Flag>,
    pub(crate) steps: HashMap<String, ClassicStep>,
    pub(crate) variants: Variables,
    definitions: Definitions,
    defaults: SavedValues,
}

impl Local {
    pub(crate) fn read(root: Node<'_, '_>) -> Result<Option<Self>, String> {
        let definitions = Definitions::read(root);
        if definitions.is_empty() {
            return Ok(None);
        }
        let mut flags = wsn::flags(root)?;
        let mut steps = wsn::steps(root)?;
        let defaults = definitions.capture(&flags, &steps, &variants(root, false), |_| true);
        for flag in elements(child(root, "Flags")) {
            if let Some(value) = flag.attribute("value") {
                flags.get_mut(text(flag, "Name")).unwrap().value =
                    wsn::bool_value(value, "flag value")?;
            }
        }
        for step in elements(child(root, "Steps")) {
            if let Some(value) = step.attribute("value") {
                crate::event::StepChange::Set(wsn::number(value, "step value")?)
                    .apply(&mut steps, text(step, "Name"));
            }
        }
        Ok(Some(Self {
            identity: Rc::new(()),
            flags,
            steps,
            variants: variants(root, true),
            definitions,
            defaults,
        }))
    }

    pub(crate) fn apply(&mut self, values: &SavedValues) {
        values.apply(&mut self.flags, &mut self.steps, &mut self.variants);
    }

    pub(crate) fn event_exit(&mut self) {
        let defaults = self
            .definitions
            .capture_from(&self.defaults, Initialize::EventExit);
        self.apply(&defaults);
    }

    pub(crate) fn values(&self) -> SavedValues {
        self.definitions
            .capture(&self.flags, &self.steps, &self.variants, |_| true)
    }

    pub(crate) fn leave(&mut self) {
        let defaults = self
            .definitions
            .capture_from(&self.defaults, Initialize::Leave);
        self.apply(&defaults);
    }
}

impl Definitions {
    fn capture_from(&self, values: &SavedValues, policy: Initialize) -> SavedValues {
        fn filter<T: Clone>(
            values: &BTreeMap<String, T>,
            definitions: &BTreeMap<String, Initialize>,
            policy: Initialize,
        ) -> BTreeMap<String, T> {
            values
                .iter()
                .filter(|(name, _)| definitions.get(*name) == Some(&policy))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        }
        SavedValues {
            flags: filter(&values.flags, &self.flags, policy),
            steps: filter(&values.steps, &self.steps, policy),
            variants: filter(&values.variants, &self.variants, policy),
        }
    }
}

pub(crate) fn restore_scenario(
    scene: &mut crate::event::Scene,
    inn: &crate::inn::InnState,
) -> Result<(), String> {
    let Some([title, author]) = &scene.wsn_identity else {
        return Ok(());
    };
    if let Some(saved) = inn
        .wsn_scenario_variables
        .get(title)
        .and_then(|authors| authors.get(author))
    {
        saved.apply(
            scene.flags.as_mut().map_err(|error| error.clone())?,
            scene.steps.as_mut().map_err(|error| error.clone())?,
            &mut scene.wsn_variables,
        );
    }
    Ok(())
}

pub(crate) fn save_scenario(
    path: &std::path::Path,
    identity: &[String; 2],
    complete: bool,
    flags: &HashMap<String, Flag>,
    steps: &HashMap<String, ClassicStep>,
    variants: &Variables,
    inn: &mut crate::inn::InnState,
) -> Result<(), String> {
    let xml = wsn::Files::open(path)?.summary()?;
    let definitions = Definitions::read(wsn::parse(&xml, "Summary.xml")?.root_element());
    let saved = definitions.scenario_values(complete, flags, steps, variants);
    let [title, author] = identity;
    if saved.is_empty() {
        if let Some(authors) = inn.wsn_scenario_variables.get_mut(title) {
            authors.remove(author);
            if authors.is_empty() {
                inn.wsn_scenario_variables.remove(title);
            }
        }
    } else {
        inn.wsn_scenario_variables
            .entry(title.clone())
            .or_default()
            .insert(author.clone(), saved);
    }
    Ok(())
}

pub(crate) fn reset_party_cards(party: &mut crate::event::Party) -> Result<(), String> {
    use crate::event::{BackpackCard, EquippedItem, WsnItem};
    fn reset(data: &mut WsnItem) -> Result<(), String> {
        let doc = wsn::parse(&data.xml, "stored WSN card")?;
        if let Some(mut local) = Local::read(doc.root_element())? {
            local.apply(&data.variables);
            local.leave();
            data.variables = local.values();
        }
        Ok(())
    }

    for entry in &mut party.backpack {
        let wsn = match entry {
            BackpackCard::ClassicItem(card) | BackpackCard::ClassicBeast(card) => &mut card.wsn,
            BackpackCard::NextSkill(card) => &mut card.wsn,
            _ => continue,
        };
        if let Some(data) = wsn {
            reset(data)?;
        }
    }
    for member in party.members.iter_mut().flatten() {
        for item in &mut member.items {
            if let EquippedItem::Classic(item) = item {
                if let Some(data) = &mut item.wsn {
                    reset(data)?;
                }
            }
        }
        for data in member
            .skills
            .iter_mut()
            .filter_map(|card| card.wsn.as_mut())
            .chain(
                member
                    .wsn_attachments
                    .iter_mut()
                    .filter_map(|card| card.wsn.as_mut()),
            )
        {
            reset(data)?;
        }
    }
    Ok(())
}
