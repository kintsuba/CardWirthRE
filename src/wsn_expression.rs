use std::collections::HashMap;

use crate::event::StepChange;
use crate::scenario::{ClassicStep, Flag};

#[derive(Clone, Debug, PartialEq)]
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
        steps: Option<&mut HashMap<String, ClassicStep>>,
        flags: Option<&mut HashMap<String, Flag>>,
        round: i64,
    ) {
        if variables.contains_key(&self.variable) {
            if let Some(value) = evaluate(&self.expression, variables, round) {
                variables.insert(self.variable.clone(), value);
            }
        }
        if let Some(steps) = steps.filter(|steps| steps.contains_key(&self.step)) {
            if let Some(Value::Number(value)) = evaluate(&self.expression, variables, round) {
                StepChange::Set(value as i32).apply(steps, &self.step);
            }
        }
        if let Some(flag) = flags.and_then(|flags| flags.get_mut(&self.flag)) {
            if let Some(Value::Boolean(value)) = evaluate(&self.expression, variables, round) {
                flag.value = value;
            }
        }
    }
}

pub(crate) fn condition(expression: &str, variables: &Variables, round: i64) -> bool {
    evaluate(expression, variables, round) == Some(Value::Boolean(true))
}

fn evaluate(expression: &str, variables: &Variables, round: i64) -> Option<Value> {
    let mut parser = Parser {
        rest: expression,
        variables,
        round,
    };
    let value = parser.expression(0, 0)?;
    parser.rest.trim().is_empty().then_some(value)
}

struct Parser<'a> {
    rest: &'a str,
    variables: &'a Variables,
    round: i64,
}

impl Parser<'_> {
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
            return self.variables.get(&name).cloned();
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
            ("var", Value::Text(name)) => self.variables.get(&name).cloned(),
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
