use super::*;
use crate::wsn_expression::{
    Assignment, AssignmentTables, AssignmentValue, EvaluationError, Tables, Value as VariableValue,
    VariableKind,
};

enum AssignmentScope {
    Card,
    Scenario,
}

impl event::Scene {
    pub(crate) fn expand_wsn_text(&self, text: &str) -> String {
        expand_wsn_text(
            text,
            None,
            Tables::default(),
            Tables {
                variants: Some(&self.wsn_variables),
                flags: self.flags.as_ref().ok(),
                steps: self.steps.as_ref().ok(),
            },
        )
    }
}

impl EventState {

    pub(super) fn trace_variable(&self, kind:&str, name:&str) -> (&'static str, serde_json::Value) {
        use serde_json::json;
        if kind=="variant" {
            if let Some(v)=self.local_variables().and_then(|local|local.variants.get(name)){return ("card",crate::wsn_expression::trace_value(Some(v)));}
            if self.foreign_card(){return ("unknown",serde_json::Value::Null);}
            return ("scenario",crate::wsn_expression::trace_value(self.wsn_variables.get(name)));
        }
        if let Some(local)=self.local_variables() {
            if kind=="flag" { if let Some(v)=local.flags.get(name) {return ("card",json!(v.value));} }
            else if let Some(v)=local.steps.get(name) {return ("card",json!(v.value));}
        }
        if self.foreign_card() {return ("unknown",serde_json::Value::Null);}
        if self.variables.is_none() && (kind=="flag" || (!self.classic && self.wsn_files.is_none())) {return ("unloaded",serde_json::Value::Null);}
        if kind=="flag" {("scenario",json!(self.variables.as_ref().and_then(|v|v.flags.get(name)).map(|v|v.value)))}
        else if self.classic || self.wsn_files.is_some() {("scenario",json!(self.classic_steps.as_ref().ok().and_then(|v|v.get(name)).map(|v|v.value)))}
        else {("scenario",json!(self.variables.as_ref().and_then(|v|v.steps.get(name)).map(|v|v.value)))}
    }

    fn local_variables(&self) -> Option<&crate::wsn_variables::Local> {
        if self.scenario_ignition {
            return None;
        }
        self.card_activation
            .as_ref()?
            .wsn_scope
            .as_ref()?
            .local
            .as_ref()
    }

    fn local_variables_mut(&mut self) -> Option<&mut crate::wsn_variables::Local> {
        if self.scenario_ignition {
            return None;
        }
        self.card_activation
            .as_mut()?
            .wsn_scope
            .as_mut()?
            .local
            .as_mut()
    }

    pub(super) fn foreign_card(&self) -> bool {
        !self.scenario_ignition
            && self
                .card_activation
                .as_ref()
                .is_some_and(|card| card.wsn_scope.is_some() && card.foreign_wsn)
    }

    pub(super) fn event_flag(&mut self, name: &str) -> Result<Option<&Flag>, String> {
        self.variables()?;
        let foreign = self.foreign_card();
        let scenario = self.variables.as_ref().unwrap();
        Ok(self
            .local_variables()
            .and_then(|local| local.flags.get(name))
            .or_else(|| (!foreign).then(|| scenario.flags.get(name)).flatten()))
    }

    pub(super) fn event_flag_mut(&mut self, name: &str) -> Result<Option<&mut Flag>, String> {
        if self
            .local_variables()
            .is_some_and(|local| local.flags.contains_key(name))
        {
            return Ok(self.local_variables_mut().unwrap().flags.get_mut(name));
        }
        if self.foreign_card() {
            return Ok(None);
        }
        Ok(self.variables()?.flags.get_mut(name))
    }

    pub(super) fn event_step(&self, name: &str) -> Result<Option<&ClassicStep>, String> {
        if let Some(step) = self
            .local_variables()
            .and_then(|local| local.steps.get(name))
        {
            return Ok(Some(step));
        }
        if self.foreign_card() {
            return Ok(None);
        }
        Ok(self.classic_steps.as_ref().map_err(Clone::clone)?.get(name))
    }

    pub(super) fn event_steps_mut(
        &mut self,
        name: &str,
    ) -> Result<Option<&mut HashMap<String, ClassicStep>>, String> {
        if self
            .local_variables()
            .is_some_and(|local| local.steps.contains_key(name))
        {
            return Ok(Some(&mut self.local_variables_mut().unwrap().steps));
        }
        if self.foreign_card() {
            return Ok(None);
        }
        self.classic_steps
            .as_mut()
            .map(Some)
            .map_err(|error| error.clone())
    }

    fn local_wsn_tables(&self) -> Tables<'_> {
        self.local_variables()
            .map_or_else(Tables::default, |local| Tables {
                variants: Some(&local.variants),
                flags: Some(&local.flags),
                steps: Some(&local.steps),
            })
    }

    pub(super) fn scenario_wsn_tables(&self) -> Tables<'_> {
        Tables {
            variants: Some(&self.wsn_variables),
            flags: self.variables.as_ref().map(|variables| &variables.flags),
            steps: self.classic_steps.as_ref().ok(),
        }
    }

    pub(super) fn evaluate_wsn(&self, expression: &str) -> Result<VariableValue, EvaluationError> {
        let local = self.local_wsn_tables();
        let scenario = self.scenario_wsn_tables();
        crate::wsn_expression::evaluate_with_references(
            expression,
            self.wsn_round(),
            &|kind, name| {
                if let Some(value) = local.get(kind, name) {
                    crate::wsn_expression::trace_lookup(kind,"card",name,Some(&value));
                    return Ok(value);
                }
                let value = scenario.get(kind, name).ok_or_else(|| kind.missing())?;
                if self.foreign_card() {
                    return Err(EvaluationError::DifferentScenario);
                }
                crate::wsn_expression::trace_lookup(kind,"scenario",name,Some(&value));
                Ok(value)
            },
            &|name, arguments| {
                WsnReferences::for_event(self).get_scoped(
                    name,
                    arguments,
                    local,
                    if self.foreign_card() {
                        Tables::default()
                    } else {
                        scenario
                    },
                )
            },
        )
    }

    pub(super) fn assign_wsn(&mut self, assignment: &Assignment) -> Result<(), String> {
        assignment.apply_to(
            self,
            Self::locate_assignment,
            Self::evaluate_wsn,
            Self::write_assignment,
        )
    }

    fn locate_assignment(
        &mut self,
        kind: VariableKind,
        name: &str,
    ) -> Result<Option<AssignmentScope>, String> {
        if let VariableKind::Flag = kind {
            self.variables()?;
        }
        if self.local_wsn_tables().contains(kind, name) {
            return Ok(Some(AssignmentScope::Card));
        }
        if self.foreign_card() {
            return Ok(None);
        }
        if let VariableKind::Step = kind {
            self.classic_steps.as_ref().map_err(Clone::clone)?;
        }
        Ok(self
            .scenario_wsn_tables()
            .contains(kind, name)
            .then_some(AssignmentScope::Scenario))
    }

    fn write_assignment(&mut self, scope: AssignmentScope, name: &str, value: AssignmentValue) {
        let mut tables = match scope {
            AssignmentScope::Card => {
                let local = self.local_variables_mut().unwrap();
                AssignmentTables {
                    variants: &mut local.variants,
                    steps: Some(&mut local.steps),
                    flags: Some(&mut local.flags),
                }
            }
            AssignmentScope::Scenario => AssignmentTables {
                variants: &mut self.wsn_variables,
                steps: self.classic_steps.as_mut().ok(),
                flags: self
                    .variables
                    .as_mut()
                    .map(|variables| &mut variables.flags),
            },
        };
        tables.write_traced(match scope {AssignmentScope::Card=>"card",AssignmentScope::Scenario=>"scenario"},name,value);
    }

    pub(super) fn expand_event_wsn_text(&self, text: &str) -> String {
        self.expand_wsn_text_with_names(text, None)
    }

    pub(super) fn expand_wsn_text_with_names(
        &self,
        text: &str,
        names: Option<&ClassicBackgroundNames<'_>>,
    ) -> String {
        expand_wsn_text(
            text,
            names,
            self.local_wsn_tables(),
            if self.foreign_card() {
                Tables::default()
            } else {
                self.scenario_wsn_tables()
            },
        )
    }
}

impl NextVariables {
    pub(super) fn expand_text(&self, text: &str, expand_step_labels: bool) -> String {
        scenario::expand_variables(text, &['%', '$'], |marker, name| match marker {
            '%' => self.flags.get(name).map(|flag| Cow::Borrowed(flag.label())),
            _ => self.steps.get(name).and_then(|step| match &step.labels {
                None => Some(Cow::Owned(step.value.to_string())),
                Some(labels) => labels.get(step.value as usize).map(|label| {
                    if expand_step_labels && step.expand_label {
                        Cow::Owned(self.expand_text(label, false))
                    } else {
                        Cow::Borrowed(label.as_str())
                    }
                }),
            }),
        })
    }
}

impl EventState {
    fn wsn_round(&self) -> i64 {
        self.battle
            .as_ref()
            .map_or(-1, |_| i64::from(self.battle_round.number))
    }

    pub(super) fn wsn_condition(&self, expression: &str) -> bool {
        let value=self.evaluate_wsn(expression);
        let result=value==Ok(crate::wsn_expression::Value::Boolean(true));
        if crate::debug_trace::recording(){crate::debug_trace::decision("wsn_expression",serde_json::json!(result),serde_json::json!({"expression":crate::debug_trace::short(expression),"evaluated":crate::wsn_expression::trace_value(value.as_ref().ok())}));}
        result
    }

    pub(super) fn variables(&mut self) -> Result<&mut NextVariables, String> {
        if self.variables.is_none() {
            self.variables = Some(crate::scenario::inspect(&self.summary)?.next_variables?);
            if crate::debug_trace::recording() { crate::debug_trace::capture_loaded(self.variables.as_ref().unwrap()); }
        }
        Ok(self.variables.as_mut().unwrap())
    }
}

pub(super) fn expand_wsn_text(
    text: &str,
    names: Option<&ClassicBackgroundNames<'_>>,
    local: Tables<'_>,
    scenario: Tables<'_>,
) -> String {
    expand_wsn_text_once(text, names, local, scenario, true)
}

fn expand_wsn_text_once(
    text: &str,
    names: Option<&ClassicBackgroundNames<'_>>,
    local: Tables<'_>,
    scenario: Tables<'_>,
    nested: bool,
) -> String {
    let markers: &[_] = if names.is_some() {
        &['%', '$', '@', '#']
    } else {
        &['%', '$', '@']
    };
    scenario::expand_variables(text, markers, |marker, name| {
        if marker == '#' {
            return names?.lookup(name).map(Cow::Borrowed);
        }
        let value = display_wsn_value(local, scenario, marker, name)?;
        if nested && value.expand {
            Some(Cow::Owned(expand_wsn_text_once(&value.value, names, local, scenario, false)))
        } else {
            Some(value.value)
        }
    })
}

use crate::dialogue_text::Substitution;

fn display_wsn_value<'a>(
    local: Tables<'a>,
    scenario: Tables<'a>,
    marker: char,
    name: &str,
) -> Option<Substitution<'a>> {
    match marker {
        '%' => {
            let flag = local
                .flags
                .and_then(|flags| flags.get(name))
                .or_else(|| scenario.flags?.get(name))?;
            Some(Substitution {
                value: Cow::Borrowed(flag.label()),
                expand: flag.expand_label,
            })
        }
        '$' => {
            let step = local
                .steps
                .and_then(|steps| steps.get(name))
                .or_else(|| scenario.steps?.get(name))?;
            Some(Substitution {
                value: Cow::Borrowed(step.label()),
                expand: step.expand_label,
            })
        }
        '@' => {
            let value = local
                .variants
                .and_then(|vars| vars.get(name))
                .or_else(|| scenario.variants?.get(name))?;
            Some(Substitution {
                value: Cow::Owned(value.display()),
                expand: false,
            })
        }
        _ => None,
    }
}

impl event::Scene {
    pub(crate) fn dialogue_variable(&self, marker: char, name: &str) -> Option<Substitution<'_>> {
        display_wsn_value(
            Tables::default(),
            Tables {
                variants: self.wsn_files.is_some().then_some(&self.wsn_variables),
                flags: self.flags.as_ref().ok(),
                steps: self.steps.as_ref().ok(),
            },
            marker,
            name,
        )
    }
}

pub(crate) fn virtual_dialogue_step<'a>(
    name: &str,
    selected: Option<u8>,
    member_name: impl FnOnce(usize) -> Option<&'a str>,
) -> Option<Substitution<'a>> {
    let value = if name.eq_ignore_ascii_case("??SelectedPlayer") {
        Cow::Owned(selected.map_or(0, |slot| u16::from(slot) + 1).to_string())
    } else {
        let (prefix, suffix) = name.split_at_checked("??Player".len())?;
        if !prefix.eq_ignore_ascii_case("??Player") {
            return None;
        }
        let [digit @ b'1'..=b'6'] = suffix.as_bytes() else {
            return None;
        };
        Cow::Borrowed(member_name(usize::from(*digit - b'1')).unwrap_or(""))
    };
    // Names are values, not authored dialogue syntax.
    Some(Substitution {
        value,
        expand: false,
    })
}

impl Session {
    fn dialogue_virtual_step(&self, marker: char, name: &str) -> Option<Substitution<'_>> {
        if marker != '$' {
            return None;
        }
        let selected = match self.state.selected {
            Some(Selected::Party(slot)) if slot < self.state.party_size => Some(slot),
            _ => None,
        };
        virtual_dialogue_step(name, selected, |slot| self.member_name(slot))
    }

    pub(crate) fn dialogue_variable(&self, marker: char, name: &str) -> Option<Substitution<'_>> {
        let state = &self.state;
        if state.wsn_files.is_some() || state.foreign_card() {
            return display_wsn_value(
                state.local_wsn_tables(),
                if state.foreign_card() {
                    Tables::default()
                } else {
                    state.scenario_wsn_tables()
                },
                marker,
                name,
            )
            .or_else(|| self.dialogue_virtual_step(marker, name));
        }
        if marker == '$' {
            if let Some(step) = state
                .variables
                .as_ref()
                .and_then(|vars| vars.steps.get(name))
            {
                return Some(Substitution {
                    value: if let Some(labels) = &step.labels {
                        Cow::Borrowed(labels.get(step.value as usize)?)
                    } else {
                        Cow::Owned(step.value.to_string())
                    },
                    expand: step.expand_label,
                });
            }
        }
        display_wsn_value(Tables::default(), state.scenario_wsn_tables(), marker, name).or_else(
            || {
                (!state.classic)
                    .then(|| self.dialogue_virtual_step(marker, name))
                    .flatten()
            },
        )
    }
}
