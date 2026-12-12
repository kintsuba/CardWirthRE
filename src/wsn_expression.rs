use std::collections::HashMap;

use crate::event::StepChange;
use crate::scenario::{ClassicStep, Flag};

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum Value {
    Number(f64),
    Boolean(bool),
    Text(String),
}

impl Value {
    pub(crate) fn from_default(kind: &str, value: &str) -> Option<Self> {
        match kind {
            "Number" => Self::number(value.parse().ok()?),
            "Boolean" if value.eq_ignore_ascii_case("true") => Some(Self::Boolean(true)),
            "Boolean" if value.eq_ignore_ascii_case("false") => Some(Self::Boolean(false)),
            "String" => Some(Self::Text(value.to_owned())),
            _ => None,
        }
    }

    pub(crate) fn display(&self) -> String {
        match self {
            Self::Number(value) => format!("{value:.8}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned(),
            Self::Boolean(true) => "TRUE".into(),
            Self::Boolean(false) => "FALSE".into(),
            Self::Text(value) => value.clone(),
        }
    }

    fn number(value: f64) -> Option<Self> {
        value.is_finite().then_some(Self::Number(value))
    }
}

pub(crate) type Variables = HashMap<String, Value>;

#[derive(Clone)]
pub(crate) struct Assignment {
    pub(crate) expression: String,
    pub(crate) variable: String,
    pub(crate) step: String,
    pub(crate) flag: String,
}

impl Assignment {
    pub(crate) fn apply(
        &self,
        variables: &mut Variables,
        mut steps: Option<&mut HashMap<String, ClassicStep>>,
        mut flags: Option<&mut HashMap<String, Flag>>,
        round: i64,
    ) {
        let evaluate = |variables: &Variables,
                        steps: Option<&HashMap<String, ClassicStep>>,
                        flags: Option<&HashMap<String, Flag>>| {
            evaluate_scoped(&self.expression, round, &|kind, name| {
                Tables {
                    variants: Some(variables),
                    steps,
                    flags,
                }
                .get(kind, name)
                .ok_or(EvaluationError::InvalidExpression)
            })
        };
        if variables.contains_key(&self.variable) {
            if let Ok(value) = evaluate(variables, steps.as_deref(), flags.as_deref()) {
                variables.insert(self.variable.clone(), value);
            }
        }
        if steps
            .as_deref()
            .is_some_and(|steps| steps.contains_key(&self.step))
        {
            if let Ok(Value::Number(value)) =
                evaluate(variables, steps.as_deref(), flags.as_deref())
            {
                StepChange::Set(value as i32).apply(steps.as_deref_mut().unwrap(), &self.step);
            }
        }
        if flags
            .as_deref()
            .is_some_and(|flags| flags.contains_key(&self.flag))
        {
            if let Ok(Value::Boolean(value)) =
                evaluate(variables, steps.as_deref(), flags.as_deref())
            {
                flags
                    .as_deref_mut()
                    .unwrap()
                    .get_mut(&self.flag)
                    .unwrap()
                    .value = value;
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum VariableKind {
    Variant,
    Flag,
    Step,
}

#[derive(Default)]
pub(crate) struct Tables<'a> {
    pub(crate) variants: Option<&'a Variables>,
    pub(crate) flags: Option<&'a HashMap<String, Flag>>,
    pub(crate) steps: Option<&'a HashMap<String, ClassicStep>>,
}

impl Tables<'_> {
    pub(crate) fn get(&self, kind: VariableKind, name: &str) -> Option<Value> {
        match kind {
            VariableKind::Variant => self.variants?.get(name).cloned(),
            VariableKind::Flag => Some(Value::Boolean(self.flags?.get(name)?.value)),
            VariableKind::Step => Some(Value::Number(f64::from(self.steps?.get(name)?.value))),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum EvaluationError {
    InvalidExpression,
    DifferentScenario,
}

pub(crate) fn condition(
    expression: &str,
    variables: &Variables,
    steps: Option<&HashMap<String, ClassicStep>>,
    flags: Option<&HashMap<String, Flag>>,
    round: i64,
) -> bool {
    evaluate_scoped(expression, round, &|kind, name| {
        Tables {
            variants: Some(variables),
            steps,
            flags,
        }
        .get(kind, name)
        .ok_or(EvaluationError::InvalidExpression)
    }) == Ok(Value::Boolean(true))
}

#[cfg(test)]
fn evaluate(expression: &str, variables: &Variables, round: i64) -> Option<Value> {
    evaluate_scoped(expression, round, &|_, name| {
        variables
            .get(name)
            .cloned()
            .ok_or(EvaluationError::InvalidExpression)
    })
    .ok()
}

type Lookup<'a> = dyn Fn(VariableKind, &str) -> Result<Value, EvaluationError> + 'a;

pub(crate) fn evaluate_scoped(
    expression: &str,
    round: i64,
    lookup: &Lookup<'_>,
) -> Result<Value, EvaluationError> {
    let mut parser = Parser {
        rest: expression,
        lookup,
        error: EvaluationError::InvalidExpression,
        round,
    };
    let value = parser.expression(0, 0).ok_or(parser.error)?;
    if !parser.rest.trim().is_empty() {
        return Err(EvaluationError::InvalidExpression);
    }
    Ok(value)
}

struct Parser<'a> {
    rest: &'a str,
    lookup: &'a Lookup<'a>,
    error: EvaluationError,
    round: i64,
}

impl Parser<'_> {
    fn variable(&mut self, kind: VariableKind, name: &str) -> Option<Value> {
        match (self.lookup)(kind, name) {
            Ok(value) => Some(value),
            Err(error) => {
                self.error = error;
                None
            }
        }
    }

    fn symbol(&mut self, symbol: &str) -> bool {
        let rest = self.rest.trim_start();
        if let Some(tail) = rest.strip_prefix(symbol) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> &str {
        let rest = self.rest.trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        self.rest = tail;
        word
    }

    fn literal(&mut self) -> Option<String> {
        let mut value = String::new();
        loop {
            let quote = self.rest.find('"')?;
            value.push_str(&self.rest[..quote]);
            self.rest = &self.rest[quote + 1..];
            if let Some(tail) = self.rest.strip_prefix('"') {
                value.push('"');
                self.rest = tail;
            } else {
                return Some(value);
            }
        }
    }

    fn expression(&mut self, minimum: u8, depth: u8) -> Option<Value> {
        if depth >= 64 {
            return None;
        }
        let mut left = self.operand(depth + 1)?;
        const OPERATORS: &[(&str, u8)] = &[
            ("or", 0),
            ("and", 1),
            ("<=", 3),
            (">=", 3),
            ("<>", 3),
            ("<", 3),
            (">", 3),
            ("=", 3),
            ("+", 4),
            ("-", 4),
            ("~", 4),
            ("*", 5),
            ("/", 5),
            ("%", 5),
        ];
        loop {
            let rest = self.rest.trim_start();
            let Some(&(operator, precedence)) =
                OPERATORS.iter().find(|&&(operator, precedence)| {
                    precedence >= minimum
                        && if matches!(operator, "or" | "and") {
                            let end = rest
                                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                                .unwrap_or(rest.len());
                            rest[..end].eq_ignore_ascii_case(operator)
                        } else {
                            rest.starts_with(operator)
                        }
                })
            else {
                break;
            };
            self.rest = &rest[operator.len()..];
            let right = self.expression(precedence + 1, depth + 1)?;
            left = binary(operator, left, right)?;
        }
        Some(left)
    }

    fn operand(&mut self, depth: u8) -> Option<Value> {
        if self.symbol("(") {
            let value = self.expression(0, depth)?;
            return self.symbol(")").then_some(value);
        }
        if self.symbol("@\"") {
            let name = self.literal()?;
            return self.variable(VariableKind::Variant, &name);
        }
        if self.symbol("\"") {
            return self.literal().map(Value::Text);
        }
        let negative = self.symbol("-");
        if negative || self.symbol("+") {
            let Value::Number(value) = self.expression(6, depth)? else {
                return None;
            };
            return Value::number(if negative { -value } else { value });
        }
        let rest = self.rest.trim_start();
        if rest.starts_with(|c: char| c.is_ascii_digit()) {
            let end = rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(rest.len());
            self.rest = &rest[end..];
            return Value::number(rest[..end].parse().ok()?);
        }
        let word = self.word().to_ascii_lowercase();
        match word.as_str() {
            "true" => return Some(Value::Boolean(true)),
            "false" => return Some(Value::Boolean(false)),
            "newline" => return Some(Value::Text("\n".into())),
            "not" => match self.expression(2, depth)? {
                Value::Boolean(value) => return Some(Value::Boolean(!value)),
                _ => return None,
            },
            _ => {}
        }
        if !self.symbol("(") {
            return None;
        }
        if word == "battleround" {
            return self.symbol(")").then_some(Value::Number(self.round as f64));
        }
        let value = self.expression(0, depth)?;
        if word == "min" {
            return self.minimum(value, depth);
        }
        if !self.symbol(")") {
            return None;
        }
        match (word.as_str(), value) {
            ("var", Value::Text(name)) => self.variable(VariableKind::Variant, &name),
            ("flagvalue", Value::Text(name)) => self.variable(VariableKind::Flag, &name),
            ("stepvalue", Value::Text(name)) => self.variable(VariableKind::Step, &name),
            ("str", value) => Some(Value::Text(value.display())),
            ("int", Value::Number(value)) => Value::number(value.trunc()),
            ("int", Value::Text(value)) => Value::number(value.trim().parse::<f64>().ok()?.trunc()),
            _ => None,
        }
    }

    fn minimum(&mut self, first: Value, depth: u8) -> Option<Value> {
        let Value::Number(mut minimum) = first else {
            return None;
        };
        loop {
            if self.symbol(")") {
                return Some(Value::Number(minimum));
            }
            if !self.symbol(",") {
                return None;
            }
            // Reboot allows a comma after the last argument.
            if self.symbol(")") {
                return Some(Value::Number(minimum));
            }
            let Value::Number(value) = self.expression(0, depth)? else {
                return None;
            };
            if value < minimum {
                minimum = value;
            }
        }
    }
}

fn binary(operator: &str, left: Value, right: Value) -> Option<Value> {
    use Value::{Boolean, Number, Text};
    match (operator, left, right) {
        ("~", left, right) => {
            let mut text = left.display();
            let right = right.display();
            if text.len() + right.len() > 1_048_576 {
                return None;
            }
            text.push_str(&right);
            Some(Text(text))
        }
        (op @ ("=" | "<>"), left, right) => {
            let equal = match (&left, &right) {
                (Text(_), _) | (_, Text(_)) => left.display() == right.display(),
                (Number(left), Number(right)) => left == right,
                (Boolean(left), Boolean(right)) => left == right,
                _ => return None,
            };
            Some(Boolean(equal == (op == "=")))
        }
        ("or", Boolean(left), Boolean(right)) => Some(Boolean(left || right)),
        ("and", Boolean(left), Boolean(right)) => Some(Boolean(left && right)),
        ("+", Number(left), Number(right)) => Value::number(left + right),
        ("-", Number(left), Number(right)) => Value::number(left - right),
        ("*", Number(left), Number(right)) => Value::number(left * right),
        ("/", Number(left), Number(right)) => Value::number(left / right),
        ("%", Number(left), Number(right)) => Value::number(left % right),
        ("<", Number(left), Number(right)) => Some(Boolean(left < right)),
        (">", Number(left), Number(right)) => Some(Boolean(left > right)),
        ("<=", Number(left), Number(right)) => Some(Boolean(left <= right)),
        (">=", Number(left), Number(right)) => Some(Boolean(left >= right)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{evaluate, Value, Variables};

    #[test]
    fn newline_is_a_case_insensitive_string_constant() {
        let variables = Variables::new();
        assert_eq!(
            evaluate(r#""A" ~ NeWlInE ~ "B""#, &variables, 0),
            Some(Value::Text("A\nB".into()))
        );
        assert_eq!(evaluate("NEWLINE()", &variables, 0), None);
    }

    #[test]
    fn min_requires_one_or_more_numeric_arguments() {
        let variables = Variables::new();
        for (expression, expected) in [
            ("mIn(3.5)", 3.5),
            ("MIN(9, -2.5, MIN(4, 1))", -2.5),
            ("MIN(1,)", 1.0),
        ] {
            assert_eq!(
                evaluate(expression, &variables, 0),
                Some(Value::Number(expected))
            );
        }
        for expression in [
            "MIN()",
            "MIN(,2)",
            "MIN(1,,2)",
            "MIN(1, \"0\")",
            "MIN(1, FALSE)",
        ] {
            assert_eq!(evaluate(expression, &variables, 0), None, "{expression}");
        }
    }
}
