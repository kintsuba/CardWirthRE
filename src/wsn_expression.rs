use std::collections::HashMap;
use std::convert::Infallible;
use std::rc::Rc;

use dec::{Context, Decimal, Rounding};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::event::StepChange;
use crate::scenario::{ClassicStep, Flag};

// Allow more digits in literals and saved values than in arithmetic results.
type DecimalValue = Decimal<32>;

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(crate) struct Number(DecimalValue);

impl Number {
    fn parse(value: &str) -> Option<Self> {
        let mut context = Context::<DecimalValue>::default();
        let number = context.parse(value).ok()?;
        (number.is_finite() && !context.status().inexact()).then_some(Self(number))
    }

    fn context() -> Context<DecimalValue> {
        let mut context = Context::default();
        // Python's default Decimal arithmetic context.
        context.set_precision(28).unwrap();
        context.set_max_exponent(999_999).unwrap();
        context.set_min_exponent(-999_999).unwrap();
        context.set_rounding(Rounding::HalfEven);
        context
    }

    fn calculate(
        mut self,
        operation: impl FnOnce(&mut Context<DecimalValue>, &mut DecimalValue),
    ) -> Option<Self> {
        operation(&mut Self::context(), &mut self.0);
        self.0.is_finite().then_some(self)
    }

    fn trunc(mut self) -> Self {
        let mut context = Context::<DecimalValue>::default();
        context.set_rounding(Rounding::Down);
        context.round(&mut self.0);
        self
    }

    pub(crate) fn to_step(self) -> i32 {
        let integer = self.trunc().0;
        i32::try_from(integer).unwrap_or_else(|_| {
            if integer.is_negative() {
                i32::MIN
            } else {
                i32::MAX
            }
        })
    }

    fn display(self) -> String {
        // Reboot formats the Decimal through Python's binary-float "%.8f".
        let value: f64 = self.0.to_string().parse().expect("finite decimal");
        format!("{value:.8}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

impl From<i64> for Number {
    fn from(value: i64) -> Self {
        Self(DecimalValue::from(value))
    }
}

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let number: serde_json::Number = self
            .0
            .to_string()
            .parse()
            .map_err(serde::ser::Error::custom)?;
        number.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = serde_json::Number::deserialize(deserializer)?;
        Self::parse(number.as_str()).ok_or_else(|| serde::de::Error::custom("invalid WSN number"))
    }
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum Value {
    Number(Number),
    Boolean(bool),
    Text(String),
    List(Rc<Vec<Value>>),
    CardInfo([i64; 3]),
}

impl Value {
    fn list_size(&self, depth: u8, remaining: usize) -> Option<usize> {
        let remaining = remaining.checked_sub(1)?;
        match self {
            Self::List(values) => {
                let depth = depth.checked_sub(1)?;
                values
                    .iter()
                    .try_fold(remaining, |left, value| value.list_size(depth, left))
            }
            Self::Text(text) => remaining.checked_sub(text.len()),
            _ => Some(remaining),
        }
    }

    pub(crate) fn from_default(kind: &str, value: &str) -> Option<Self> {
        match kind {
            "Number" => Number::parse(value.trim()).map(Self::Number),
            "Boolean" if value.eq_ignore_ascii_case("true") => Some(Self::Boolean(true)),
            "Boolean" if value.eq_ignore_ascii_case("false") => Some(Self::Boolean(false)),
            "String" => Some(Self::Text(value.to_owned())),
            _ => None,
        }
    }

    pub(crate) fn display(&self) -> String {
        match self {
            Self::Number(value) => value.display(),
            Self::Boolean(true) => "TRUE".into(),
            Self::Boolean(false) => "FALSE".into(),
            Self::Text(value) => value.clone(),
            Self::List(values) => {
                let elements = values
                    .iter()
                    .map(|value| match value {
                        Self::Text(text) => format!("\"{}\"", text.replace('"', "\"\"")),
                        value => value.display(),
                    })
                    .collect::<Vec<_>>();
                format!("LIST({})", elements.join(", "))
            }
            Self::CardInfo([cast, card, action]) => {
                if *action == -2 {
                    format!("CARDINFO({cast}, {card})")
                } else {
                    format!("CARDINFO({cast}, {card}, {action})")
                }
            }
        }
    }
}

impl Value {
    pub(crate) fn integer<T: Into<i64>>(value: T) -> Self {
        Self::Number(value.into().into())
    }

    pub(crate) fn life_ratio(hp: u32, max_hp: u32) -> Self {
        if hp == 0 {
            return Self::integer(0);
        }
        // Reboot constructs a Decimal from the binary result of life/maxlife.
        let bits = (f64::from(hp) / f64::from(max_hp.max(1))).to_bits();
        let fraction = (bits & ((1 << 52) - 1)) | (1 << 52);
        let exponent = (bits >> 52) as i32 - 1023 - 52;
        let mut result = DecimalValue::from(fraction);
        let divisor = DecimalValue::try_from(1u128 << -exponent).expect("HP ratio fits");
        Context::<DecimalValue>::default().div(&mut result, &divisor);
        Self::Number(Number(result))
    }

    pub(crate) fn truncated_index(&self, minimum: i64) -> Option<i64> {
        let Self::Number(value) = self else {
            return None;
        };
        if *value < Number::from(minimum) {
            return None;
        }
        Some(i64::try_from(value.trunc().0).unwrap_or(i64::MAX))
    }

    pub(crate) fn exact_u8(&self) -> Option<u8> {
        let Self::Number(value) = self else {
            return None;
        };
        u8::try_from(value.0).ok()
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
        reference: &ScopedReference<'_>,
    ) {
        let mut tables = AssignmentTables {
            variants: variables,
            steps,
            flags,
        };
        self.apply_to(
            &mut tables,
            |tables, kind, name| {
                Ok::<_, Infallible>(tables.view().contains(kind, name).then_some(()))
            },
            |tables, expression| {
                let view = tables.view();
                evaluate_with_references(
                    expression,
                    -1,
                    &|kind, name| {let value=view.get(kind,name); trace_lookup(kind,"scenario",name,value.as_ref()); value.ok_or_else(||kind.missing())},
                    &|name, args| reference(name, args, view),
                )
            },
            |tables, (), name, value| tables.write_traced("scenario",name,value),
        )
        .unwrap();
    }

    pub(crate) fn apply_to<State, Destination, Error>(
        &self,
        state: &mut State,
        locate: impl Fn(&mut State, VariableKind, &str) -> Result<Option<Destination>, Error>,
        evaluate: impl Fn(&State, &str) -> Result<Value, EvaluationError>,
        write: impl Fn(&mut State, Destination, &str, AssignmentValue),
    ) -> Result<(), Error> {
        use VariableKind::{Flag, Step, Variant};
        for (kind, name) in [
            (Variant, &self.variable),
            (Step, &self.step),
            (Flag, &self.flag),
        ] {
            let Some(destination) = locate(state, kind, name)? else {
                continue;
            };
            // Each evaluation observes the writes to earlier destinations.
            let value = match (kind, evaluate(state, &self.expression)) {
                (Variant, Ok(value)) => AssignmentValue::Variant(value),
                (Step, Ok(Value::Number(value))) => AssignmentValue::Step(value.to_step()),
                (Flag, Ok(Value::Boolean(value))) => AssignmentValue::Flag(value),
                _ => continue,
            };
            write(state, destination, name, value);
        }
        Ok(())
    }
}

pub(crate) enum AssignmentValue {
    Variant(Value),
    Step(i32),
    Flag(bool),
}

pub(crate) struct AssignmentTables<'a> {
    pub(crate) variants: &'a mut Variables,
    pub(crate) steps: Option<&'a mut HashMap<String, ClassicStep>>,
    pub(crate) flags: Option<&'a mut HashMap<String, Flag>>,
}

impl AssignmentTables<'_> {
    fn view(&self) -> Tables<'_> {
        Tables {
            variants: Some(self.variants),
            steps: self.steps.as_deref(),
            flags: self.flags.as_deref(),
        }
    }

    pub(crate) fn write_traced(&mut self,scope:&str,name:&str,value:AssignmentValue) {
        if crate::debug_trace::recording_decisions(){
            if let AssignmentValue::Variant(next)=&value{
                if let Some(before)=self.variants.get(name).filter(|before|*before!=next){
                    crate::debug_trace::row(crate::debug_trace::last_node(),serde_json::json!({"kind":"variable","variable_kind":"variant","scope":scope,"name":name,"before":trace_value(Some(before)),"after":trace_value(Some(next))}));
                }
            }
        }
        let observed=if scope=="scenario" && crate::debug_step::watches("variable") {
            if let AssignmentValue::Variant(next)=&value{
                self.variants.get(name).filter(|before|*before!=next && matches!(before,Value::Number(_)|Value::Boolean(_)|Value::Text(_)) && matches!(next,Value::Number(_)|Value::Boolean(_)|Value::Text(_))).map(|before|serde_json::json!({"kind":"variable","variable_kind":"variant","scope":scope,"name":name,"before":before,"after":next}))
            }else{None}
        }else{None};
        self.write(name,value);
        if let Some(v)=observed{crate::debug_step::observe(v);}
    }
    pub(crate) fn write(&mut self, name: &str, value: AssignmentValue) {
        match value {
            AssignmentValue::Variant(value) => *self.variants.get_mut(name).unwrap() = value,
            AssignmentValue::Step(value) => {
                StepChange::Set(value).apply(self.steps.as_deref_mut().unwrap(), name);
            }
            AssignmentValue::Flag(value) => {
                self.flags
                    .as_deref_mut()
                    .unwrap()
                    .get_mut(name)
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

#[derive(Clone, Copy, Default)]
pub(crate) struct Tables<'a> {
    pub(crate) variants: Option<&'a Variables>,
    pub(crate) flags: Option<&'a HashMap<String, Flag>>,
    pub(crate) steps: Option<&'a HashMap<String, ClassicStep>>,
}

impl Tables<'_> {
    pub(crate) fn contains(&self, kind: VariableKind, name: &str) -> bool {
        match kind {
            VariableKind::Variant => self.variants.is_some_and(|table| table.contains_key(name)),
            VariableKind::Flag => self.flags.is_some_and(|table| table.contains_key(name)),
            VariableKind::Step => self.steps.is_some_and(|table| table.contains_key(name)),
        }
    }

    pub(crate) fn get(&self, kind: VariableKind, name: &str) -> Option<Value> {
        match kind {
            VariableKind::Variant => self.variants?.get(name).cloned(),
            VariableKind::Flag => Some(Value::Boolean(self.flags?.get(name)?.value)),
            VariableKind::Step => Some(Value::Number(
                i64::from(self.steps?.get(name)?.value).into(),
            )),
        }
    }

    pub(crate) fn metadata(
        local: Self,
        scenario: Self,
        function: &str,
        args: &[Value],
        expand: impl FnOnce(&str) -> String,
    ) -> Option<Value> {
        let label = |text: &str, expanded: bool| {
            Some(Value::Text(if expanded {
                expand(text)
            } else {
                text.to_owned()
            }))
        };
        match (function, args) {
            ("flagtext", [Value::Text(name), rest @ ..]) => {
                let flag = local
                    .flags
                    .and_then(|flags| flags.get(name))
                    .or_else(|| scenario.flags?.get(name))?;
                let value = match rest {
                    [] => flag.value,
                    [Value::Boolean(value)] => *value,
                    _ => return None,
                };
                label(if value { &flag.on } else { &flag.off }, flag.expand_label)
            }
            ("steptext" | "stepmax", [Value::Text(name), rest @ ..]) => {
                let step = local
                    .steps
                    .and_then(|steps| steps.get(name))
                    .or_else(|| scenario.steps?.get(name))?;
                if function == "stepmax" {
                    return rest
                        .is_empty()
                        .then(|| Value::integer(step.labels.len() as i64 - 1));
                }
                let index = match rest {
                    [] => i64::from(step.value),
                    // Reboot truncates the Decimal to an integer before checking bounds.
                    [Value::Number(value)] => i64::try_from(value.trunc().0).ok()?,
                    _ => return None,
                };
                label(
                    step.labels.get(usize::try_from(index).ok()?)?,
                    step.expand_label,
                )
            }
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum EvaluationError {
    InvalidExpression,
    VariantNotFound,
    DifferentScenario,
}

pub(crate) fn trace_value(value:Option<&Value>)->serde_json::Value {
    use serde_json::json;
    match value {
        None=>serde_json::Value::Null,
        Some(Value::Boolean(v))=>json!({"type":"boolean","value":v}),
        Some(Value::Number(v))=>json!({"type":"number","value":v}),
        Some(Value::Text(v))=>json!({"type":"text","value":crate::debug_trace::short(v),"truncated":v.chars().take(49).count()>48}),
        Some(Value::List(v))=>json!({"type":"list","count":v.len(),"truncated":true}),
        Some(Value::CardInfo(v))=>json!({"type":"card_info","value":v}),
    }
}
pub(crate) fn trace_lookup(kind:VariableKind,scope:&str,name:&str,value:Option<&Value>) {
    if crate::debug_trace::recording_decisions() {
        let kind=match kind {VariableKind::Flag=>"flag",VariableKind::Step=>"step",VariableKind::Variant=>"variant"};
        let v=match value {Some(Value::Boolean(v))=>serde_json::json!(v),Some(Value::Number(v)) if kind=="step"=>serde_json::json!(v),_=>trace_value(value)};
        crate::debug_trace::reference(kind,scope,name,v);
    }
}
impl VariableKind {
    pub(crate) fn missing(self) -> EvaluationError {
        match self {
            Self::Variant => EvaluationError::VariantNotFound,
            _ => EvaluationError::InvalidExpression,
        }
    }
}

pub(crate) fn condition(
    expression: &str,
    variables: &Variables,
    steps: Option<&HashMap<String, ClassicStep>>,
    flags: Option<&HashMap<String, Flag>>,
    reference: &ScopedReference<'_>,
) -> bool {
    let tables = Tables {
        variants: Some(variables),
        steps,
        flags,
    };
    let value=evaluate_with_references(
        expression,
        -1,
        &|kind, name| {let value=tables.get(kind,name); trace_lookup(kind,"scenario",name,value.as_ref()); value.ok_or_else(||kind.missing())},
        &|name, args| reference(name, args, tables),
    );
    let result=value==Ok(Value::Boolean(true));
    if crate::debug_trace::recording() {crate::debug_trace::decision("wsn_expression",serde_json::json!(result),serde_json::json!({"expression":crate::debug_trace::short(expression),"evaluated":trace_value(value.as_ref().ok())}));}
    result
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
type Reference<'a> = dyn Fn(&str, &[Value]) -> Option<Value> + 'a;
type ScopedReference<'a> = dyn Fn(&str, &[Value], Tables<'_>) -> Option<Value> + 'a;

#[cfg(test)]
fn evaluate_scoped(
    expression: &str,
    round: i64,
    lookup: &Lookup<'_>,
) -> Result<Value, EvaluationError> {
    evaluate_with_references(expression, round, lookup, &|_, _| None)
}

pub(crate) fn evaluate_with_references(
    expression: &str,
    round: i64,
    lookup: &Lookup<'_>,
    reference: &Reference<'_>,
) -> Result<Value, EvaluationError> {
    let mut parser = Parser { rest: expression };
    let expression = parser
        .expression(0, 0)
        .ok_or(EvaluationError::InvalidExpression)?;
    if !parser.rest.trim().is_empty() {
        return Err(EvaluationError::InvalidExpression);
    }
    let evaluator = Evaluator {
        lookup,
        reference,
        round,
    };
    let value = evaluator.eval(&expression)?.materialize(&evaluator)?;
    if let Value::List(_) = &value {
        value.list_size(64, 1_048_576).ok_or(InvalidExpression)?;
    }
    Ok(value)
}

enum Expression {
    Literal(Value),
    Symbol(String),
    Variable(String),
    Unary(&'static str, Box<Self>),
    Chain(Box<Self>, Vec<(&'static str, Self)>),
    Call(String, Vec<Self>),
}

struct Parser<'a> {
    rest: &'a str,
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

    fn expression(&mut self, minimum: u8, depth: u8) -> Option<Expression> {
        if depth >= 64 {
            return None;
        }
        let left = self.operand(depth + 1)?;
        let mut operations = Vec::new();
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
            operations.push((operator, right));
        }
        if operations.is_empty() {
            Some(left)
        } else {
            Some(Expression::Chain(Box::new(left), operations))
        }
    }

    fn operand(&mut self, depth: u8) -> Option<Expression> {
        if self.symbol("(") {
            let value = self.expression(0, depth)?;
            return self.symbol(")").then_some(value);
        }
        if self.symbol("@\"") {
            return self.literal().map(Expression::Variable);
        }
        if self.symbol("\"") {
            return self
                .literal()
                .map(|text| Expression::Literal(Value::Text(text)));
        }
        for operator in ["-", "+"] {
            if self.symbol(operator) {
                return Some(Expression::Unary(
                    operator,
                    Box::new(self.expression(6, depth)?),
                ));
            }
        }
        let rest = self.rest.trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        if end != 0 {
            self.rest = &rest[end..];
            return Some(Expression::Literal(Value::Number(Number::parse(
                &rest[..end],
            )?)));
        }
        let word = self.word().to_ascii_lowercase();
        if word.is_empty() {
            return None;
        }
        if word == "not" {
            return Some(Expression::Unary(
                "not",
                Box::new(self.expression(2, depth)?),
            ));
        }
        if !self.symbol("(") {
            return Some(Expression::Symbol(word));
        }
        let mut arguments = Vec::new();
        while !self.symbol(")") {
            arguments.push(self.expression(0, depth)?);
            if self.symbol(")") {
                break;
            }
            if !self.symbol(",") {
                return None;
            }
        }
        Some(Expression::Call(word, arguments))
    }
}

struct Evaluator<'a> {
    lookup: &'a Lookup<'a>,
    reference: &'a Reference<'a>,
    round: i64,
}

type EvalResult<T> = Result<T, EvaluationError>;
use EvaluationError::InvalidExpression;

// Only expression-local list elements need to be deferred. Values crossing an
// event boundary or written to the save file have already been evaluated.
#[derive(Clone)]
enum Element<'a> {
    Pending(&'a Expression),
    Stored(Value),
    Ready(Evaluated<'a>),
}

#[derive(Clone)]
enum Evaluated<'a> {
    Ready(Value),
    List(Vec<Element<'a>>),
}

impl<'a> Element<'a> {
    fn eval(&self, evaluator: &Evaluator<'_>) -> EvalResult<Evaluated<'a>> {
        match self {
            Self::Pending(expression) => evaluator.eval(expression),
            Self::Stored(value) => Ok(Evaluated::from_value(value.clone())),
            Self::Ready(value) => Ok(value.clone()),
        }
    }
}

impl<'a> Evaluated<'a> {
    fn from_value(value: Value) -> Self {
        match value {
            Value::List(elements) => {
                Self::List(elements.iter().cloned().map(Element::Stored).collect())
            }
            value => Self::Ready(value),
        }
    }

    fn materialize(self, evaluator: &Evaluator<'_>) -> EvalResult<Value> {
        match self {
            Self::Ready(value) => Ok(value),
            Self::List(elements) => {
                let values = elements
                    .into_iter()
                    .map(|element| match element {
                        Element::Stored(value) => Ok(value),
                        element => element.eval(evaluator)?.materialize(evaluator),
                    })
                    .collect::<EvalResult<Vec<_>>>()?;
                Ok(Value::List(Rc::new(values)))
            }
        }
    }

    fn number(self) -> EvalResult<Number> {
        match self {
            Self::Ready(Value::Number(value)) => Ok(value),
            _ => Err(InvalidExpression),
        }
    }

    fn index(self, minimum: i64) -> EvalResult<usize> {
        let value = self.number()?;
        if value < Number::from(minimum) {
            return Err(InvalidExpression);
        }
        Ok(usize::try_from(value.trunc().0).unwrap_or(usize::MAX))
    }

    fn list(self) -> EvalResult<Vec<Element<'a>>> {
        match self {
            Self::List(elements) => Ok(elements),
            _ => Err(InvalidExpression),
        }
    }

    fn into_elements(self) -> Vec<Element<'a>> {
        match self {
            Self::List(elements) => elements,
            value => vec![Element::Ready(value)],
        }
    }
}

impl Evaluator<'_> {
    fn eval<'a>(&self, expression: &'a Expression) -> EvalResult<Evaluated<'a>> {
        use Evaluated::Ready;
        match expression {
            Expression::Literal(value) => Ok(Ready(value.clone())),
            Expression::Symbol(word) => symbol_value(word).map(Ready).ok_or(InvalidExpression),
            Expression::Variable(name) => {
                (self.lookup)(VariableKind::Variant, name).map(Evaluated::from_value)
            }
            Expression::Unary(operator, expression) => {
                let value = self.eval(expression)?;
                match (*operator, value) {
                    ("not", Ready(Value::Boolean(value))) => Ok(Ready(Value::Boolean(!value))),
                    ("+", Ready(Value::Number(value))) => Ok(Ready(Value::Number(value))),
                    ("-", Ready(Value::Number(value))) => value
                        .calculate(|context, number| context.minus(number))
                        .map(|value| Ready(Value::Number(value)))
                        .ok_or(InvalidExpression),
                    _ => Err(InvalidExpression),
                }
            }
            Expression::Chain(first, operations) => {
                let mut left = self.eval(first)?;
                for (operator, right) in operations {
                    left = self.binary(operator, left, self.eval(right)?)?;
                }
                Ok(left)
            }
            Expression::Call(name, arguments) => self.call(name, arguments),
        }
    }

    fn call<'a>(&self, name: &str, arguments: &'a [Expression]) -> EvalResult<Evaluated<'a>> {
        use Evaluated::{List, Ready};
        if name == "list" {
            return Ok(List(arguments.iter().map(Element::Pending).collect()));
        }
        if let ("if", [condition, on_true, on_false]) = (name, arguments) {
            return match self.eval(condition)? {
                Ready(Value::Boolean(true)) => self.eval(on_true),
                Ready(Value::Boolean(false)) => self.eval(on_false),
                _ => Err(InvalidExpression),
            };
        }
        let mut arguments = arguments
            .iter()
            .map(|arg| self.eval(arg))
            .collect::<EvalResult<Vec<_>>>()?;
        let result = match (name, arguments.as_mut_slice()) {
            ("battleround", []) => Value::Number(self.round.into()),
            ("skintype", []) => (self.reference)(name, &[])
                .unwrap_or_else(|| Value::Text(crate::skin::DEFAULT_TYPE.into())),
            ("var" | "flagvalue" | "stepvalue", [Ready(Value::Text(name_arg))]) => {
                let kind = match name {
                    "var" => VariableKind::Variant,
                    "flagvalue" => VariableKind::Flag,
                    _ => VariableKind::Step,
                };
                return (self.lookup)(kind, name_arg).map(Evaluated::from_value);
            }
            ("str", [Ready(value @ (Value::Number(_) | Value::Boolean(_) | Value::Text(_)))]) => {
                Value::Text(value.display())
            }
            ("int", [Ready(Value::Number(value))]) => Value::Number(value.trunc()),
            ("int", [Ready(Value::Text(value))]) => Value::Number(
                Number::parse(value.trim())
                    .ok_or(InvalidExpression)?
                    .trunc(),
            ),
            ("value", [Ready(Value::Number(value))]) => Value::Number(*value),
            ("value", [Ready(Value::Text(value))]) => {
                let value = value.trim();
                // Reboot accepts only a plain decimal string (not +, exponent or
                // inf/NaN, and at least one ASCII digit).
                let digits = value.strip_prefix('-').unwrap_or(value);
                if digits.is_empty()
                    || !digits.chars().any(|c| c.is_ascii_digit())
                    || digits.chars().any(|c| !c.is_ascii_digit() && c != '.')
                    || digits.matches('.').count() > 1
                {
                    return Err(InvalidExpression);
                }
                Value::Number(Number::parse(value).ok_or(InvalidExpression)?)
            }
            ("len" | "find" | "left" | "right" | "mid", _) => {
                return Self::text_call(name, arguments).map(Ready);
            }
            ("dice", [times, sides]) => {
                let times = times.clone().index(0)?;
                let sides = sides.clone().index(0)?;
                Self::roll_dice(times, sides, crate::scenario_runtime::random_below)?
            }
            ("min" | "max", [_, ..]) => {
                let mut values = arguments.into_iter().map(Evaluated::number);
                let mut best = values.next().ok_or(InvalidExpression)??;
                for value in values {
                    let value = value?;
                    if (name == "min" && value < best) || (name == "max" && value > best) {
                        best = value;
                    }
                }
                Value::Number(best)
            }
            ("at" | "llen" | "lfind" | "lleft" | "lright" | "lmid", _) => {
                return self.list_call(name, arguments);
            }
            _ => {
                let args = arguments
                    .into_iter()
                    .map(|arg| arg.materialize(self))
                    .collect::<EvalResult<Vec<_>>>()?;
                (self.reference)(name, &args).ok_or(InvalidExpression)?
            }
        };
        Ok(Ready(result))
    }

    fn text_call(name: &str, arguments: Vec<Evaluated<'_>>) -> EvalResult<Value> {
        use Evaluated::Ready;
        let count = arguments.len();
        let mut args = arguments.into_iter();
        let Some(Ready(Value::Text(text))) = args.next() else {
            return Err(InvalidExpression);
        };
        let length = text.chars().count();
        match (name, count) {
            ("len", 1) => Ok(Value::integer(length as i64)),
            ("find", 2 | 3) => {
                let Some(Ready(Value::Text(target))) = args.next() else {
                    return Err(InvalidExpression);
                };
                let start = args.next().map(|i| i.index(0)).transpose()?.unwrap_or(1);
                let Some(start) = start.checked_sub(1) else {
                    return Ok(Value::integer(0));
                };
                // Python string indexes are Unicode code points, not UTF-8 bytes.
                let Some((byte, _)) = target.char_indices().nth(start) else {
                    return Ok(Value::integer(0));
                };
                let result = target[byte..].find(&text).map_or(0, |offset| {
                    start + target[byte..byte + offset].chars().count() + 1
                });
                Ok(Value::integer(result as i64))
            }
            ("left" | "right", 2) => {
                let take = args.next().ok_or(InvalidExpression)?.index(0)?.min(length);
                let skip = if name == "right" { length - take } else { 0 };
                Ok(Value::Text(text.chars().skip(skip).take(take).collect()))
            }
            ("mid", 2 | 3) => {
                let start = args.next().ok_or(InvalidExpression)?.index(1)? - 1;
                if start >= length {
                    return Ok(Value::Text(String::new()));
                }
                let take = args
                    .next()
                    .map(|i| i.index(0))
                    .transpose()?
                    .unwrap_or(length);
                Ok(Value::Text(text.chars().skip(start).take(take).collect()))
            }
            _ => Err(InvalidExpression),
        }
    }

    fn roll_dice(
        times: usize,
        sides: usize,
        mut roll_below: impl FnMut(u32) -> u32,
    ) -> EvalResult<Value> {
        if times == 0 || sides == 0 {
            return Ok(Value::integer(0));
        }
        // Bound authored work rather than hanging on pathological expressions.
        if times > 1_048_576 {
            return Err(InvalidExpression);
        }
        let sides = u32::try_from(sides).map_err(|_| InvalidExpression)?;
        let sum = (0..times)
            .map(|_| i64::from(roll_below(sides)) + 1)
            .sum::<i64>();
        Ok(Value::integer(sum))
    }

    fn list_call<'a>(
        &self,
        name: &str,
        arguments: Vec<Evaluated<'a>>,
    ) -> EvalResult<Evaluated<'a>> {
        use Evaluated::{List, Ready};
        let count = arguments.len();
        let mut args = arguments.into_iter();
        let first = args.next().ok_or(InvalidExpression)?;
        match (name, count) {
            ("llen", 1) => Ok(Ready(Value::Number((first.list()?.len() as i64).into()))),
            ("at", 2) => {
                let list = first.list()?;
                let index = args.next().ok_or(InvalidExpression)?.index(1)? - 1;
                list.get(index).ok_or(InvalidExpression)?.eval(self)
            }
            ("lfind", 2 | 3) => {
                let list = args.next().ok_or(InvalidExpression)?.list()?;
                let start = args
                    .next()
                    .map(|index| index.index(0))
                    .transpose()?
                    .unwrap_or(1);
                if start != 0 {
                    for (i, item) in list.iter().enumerate().skip(start - 1) {
                        if self.equal(&first, &item.eval(self)?, true)? {
                            return Ok(Ready(Value::Number(((i + 1) as i64).into())));
                        }
                    }
                }
                Ok(Ready(Value::Number(0.into())))
            }
            ("lleft" | "lright", 2) => {
                let mut list = first.list()?;
                let length = args
                    .next()
                    .ok_or(InvalidExpression)?
                    .index(0)?
                    .min(list.len());
                if name == "lleft" {
                    list.truncate(length);
                } else {
                    list.drain(..list.len() - length);
                }
                Ok(List(list))
            }
            ("lmid", 2 | 3) => {
                let mut list = first.list()?;
                let start = args.next().ok_or(InvalidExpression)?.index(1)? - 1;
                if start >= list.len() {
                    return Ok(List(Vec::new()));
                }
                list.drain(..start);
                if let Some(length) = args.next() {
                    list.truncate(length.index(0)?);
                }
                Ok(List(list))
            }
            _ => Err(InvalidExpression),
        }
    }

    fn equal(&self, left: &Evaluated<'_>, right: &Evaluated<'_>, nested: bool) -> EvalResult<bool> {
        use Evaluated::{List, Ready};
        match (left, right) {
            (List(left), List(right)) => {
                for (a, b) in left.iter().zip(right) {
                    if !self.equal(&a.eval(self)?, &b.eval(self)?, true)? {
                        return Ok(false);
                    }
                }
                Ok(left.len() == right.len())
            }
            (List(_), _) | (_, List(_)) => {
                if nested {
                    Ok(false)
                } else {
                    Err(InvalidExpression)
                }
            }
            (Ready(left), Ready(right)) => match (left, right) {
                (Value::Number(_), Value::Number(_))
                | (Value::Boolean(_), Value::Boolean(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::CardInfo(_), Value::CardInfo(_)) => Ok(left == right),
                _ if nested => Ok(false),
                (Value::CardInfo(_), _) | (_, Value::CardInfo(_)) => Err(InvalidExpression),
                (Value::Text(_), _) | (_, Value::Text(_)) => Ok(left.display() == right.display()),
                _ => Err(InvalidExpression),
            },
        }
    }

    fn binary<'a>(
        &self,
        operator: &str,
        left: Evaluated<'a>,
        right: Evaluated<'a>,
    ) -> EvalResult<Evaluated<'a>> {
        use Evaluated::{List, Ready};
        match (operator, left, right) {
            (op @ ("=" | "<>"), left, right) => Ok(Ready(Value::Boolean(
                self.equal(&left, &right, false)? == (op == "="),
            ))),
            ("~", left @ List(_), right) | ("~", left, right @ List(_)) => {
                let mut elements = left.into_elements();
                elements.extend(right.into_elements());
                Ok(List(elements))
            }
            (op @ ("<" | "<=" | ">" | ">="), List(left), List(right)) => {
                // Reboot looks for any pair satisfying the strict operator,
                // then compares lengths if none of the pairs did.
                let strict = if op.starts_with('<') { "<" } else { ">" };
                for (a, b) in left.iter().zip(&right) {
                    if let Ready(Value::Boolean(true)) =
                        self.binary(strict, a.eval(self)?, b.eval(self)?)?
                    {
                        return Ok(Ready(Value::Boolean(true)));
                    }
                }
                let left = Value::Number((left.len() as i64).into());
                let right = Value::Number((right.len() as i64).into());
                binary(op, left, right).map(Ready).ok_or(InvalidExpression)
            }
            (op, Ready(left), Ready(right)) => {
                binary(op, left, right).map(Ready).ok_or(InvalidExpression)
            }
            _ => Err(InvalidExpression),
        }
    }
}

fn symbol_value(word: &str) -> Option<Value> {
    match word {
        "true" => return Some(Value::Boolean(true)),
        "false" => return Some(Value::Boolean(false)),
        "newline" => return Some(Value::Text("\n".into())),
        _ => {}
    }
    let number = match word {
        "player" | "skill" | "rare" => 1,
        "enemy" | "item" | "premier" => 2,
        "friend" | "beast" => 3,
        "actioncard" => -1,
        "poison" => 8,
        "sleep" => 9,
        "bind" => 10,
        "paralyze" => 11,
        "confuse" => 12,
        "overheat" => 13,
        "brave" => 14,
        "panic" => 15,
        "silence" => 16,
        "faceup" => 17,
        "antimagic" => 18,
        "enhaction" => 19,
        "enhavoid" => 20,
        "enhresist" => 21,
        "enhdefense" => 22,
        _ => return None,
    };
    Some(Value::Number(number.into()))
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
        ("or", Boolean(left), Boolean(right)) => Some(Boolean(left || right)),
        ("and", Boolean(left), Boolean(right)) => Some(Boolean(left && right)),
        (op @ ("+" | "-" | "*" | "/" | "%"), Number(left), Number(right)) => left
            .calculate(|context, value| match op {
                "+" => context.add(value, &right.0),
                "-" => context.sub(value, &right.0),
                "*" => context.mul(value, &right.0),
                "/" => context.div(value, &right.0),
                _ => context.rem(value, &right.0),
            })
            .map(Number),
        ("<", Number(left), Number(right)) => Some(Boolean(left < right)),
        (">", Number(left), Number(right)) => Some(Boolean(left > right)),
        ("<=", Number(left), Number(right)) => Some(Boolean(left <= right)),
        (">=", Number(left), Number(right)) => Some(Boolean(left >= right)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{
        evaluate, Assignment, ClassicStep, Evaluator, Flag, HashMap, Number, Value, Variables,
    };

    #[test]
    fn assignment_evaluates_once_per_existing_destination_in_write_order() {
        let mut variants = Variables::from([("variant".into(), Value::integer(0))]);
        let mut steps = HashMap::from([(
            "step".into(),
            ClassicStep {
                value: 0,
                labels: vec!["0".into(), "1".into(), "2".into()],
                expand_label: false,
            },
        )]);
        let mut flags = HashMap::from([(
            "flag".into(),
            Flag {
                value: false,
                on: "on".into(),
                off: "off".into(),
                expand_label: false,
            },
        )]);
        let mut assignment = Assignment {
            expression: r#"IF(STEPVALUE("step") = 0, TESTROLL(), TESTROLL() = STEPVALUE("step"))"#
                .into(),
            variable: "variant".into(),
            step: "step".into(),
            flag: "flag".into(),
        };
        let rolls = RefCell::new([4, 5, 2].into_iter());
        let roll = |name: &str, arguments: &[Value], _: super::Tables<'_>| {
            assert_eq!(name, "testroll");
            assert!(arguments.is_empty());
            Some(Value::integer(
                rolls.borrow_mut().next().expect("unexpected extra roll"),
            ))
        };
        assignment.apply(&mut variants, Some(&mut steps), Some(&mut flags), &roll);
        assert_eq!(rolls.take().next(), None);
        assert_eq!(variants["variant"], Value::integer(4));
        assert_eq!(steps["step"].value, 2);
        assert!(flags["flag"].value);

        assignment.step = "missing".into();
        *rolls.borrow_mut() = [1, 1, 0].into_iter();
        assignment.apply(&mut variants, Some(&mut steps), Some(&mut flags), &roll);
        assert_eq!(rolls.take().next(), Some(0));
        assert_eq!(variants["variant"], Value::Boolean(false));
        assert_eq!(steps["step"].value, 2);
        assert!(!flags["flag"].value);
    }

    #[test]
    fn decimal_arithmetic_rounds_to_28_digits_and_keeps_remainder_sign() {
        let variables = Variables::new();
        for expression in [
            "0.1 * 3 = 0.3",
            "0.3 / 0.1 = 3",
            "-1.2 % 0.5 = -0.2",
            "1.0000000000000000000000000005 + 0 = 1",
            "1.0000000000000000000000000015 + 0 = 1.000000000000000000000000002",
        ] {
            assert_eq!(
                evaluate(expression, &variables, 0),
                Some(Value::Boolean(true)),
                "{expression}"
            );
        }
        assert_eq!(evaluate("1 / 0", &variables, 0), None);
    }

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
            ("mIn(3.5)", "3.5"),
            ("MIN(9, -2.5, MIN(4, 1))", "-2.5"),
            ("MIN(1,)", "1"),
        ] {
            assert_eq!(
                evaluate(expression, &variables, 0),
                Some(Value::Number(Number::parse(expected).unwrap()))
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

    #[test]
    fn text_numeric_and_dice_functions_match_reboot() {
        let variables = Variables::new();
        for expression in [
            r#"LEN("日本😀") = 3"#,
            r#"LEN("") = 0"#,
            r#"FIND("本", "日本本") = 2"#,
            r#"FIND("本", "日本本", 3.9) = 3"#,
            r#"FIND("", "日本", 2) = 2"#,
            r#"FIND("", "") = 0"#,
            r#"FIND("", "日本", 3) = 0"#,
            r#"FIND("日", "日本", 0.9) = 0"#,
            r#"FIND("無", "日本") = 0"#,
            r#"LEFT("日本😀", 2.9) = "日本""#,
            r#"RIGHT("日本😀", 2) = "本😀""#,
            r#"RIGHT("日本", 20) = "日本""#,
            r#"RIGHT("日本", 0) = """#,
            r#"MID("日本😀", 2) = "本😀""#,
            r#"MID("日本😀", 2.9, 1.9) = "本""#,
            r#"MID("日本", 3, FALSE) = """#,
            r#"LEN(MID("日本", 2, 0)) = 0"#,
            r#"VALUE(" -0.25 ") = -0.25"#,
            r#"VALUE(".25") = 0.25"#,
            r#"VALUE("1.") = 1"#,
            r#"VALUE(0.1234567890123456789) = 0.1234567890123456789"#,
            r#"DICE(3.9, 1.9) = 3"#,
            r#"DICE(0, 6) = 0"#,
            r#"DICE(6, 0.9) = 0"#,
            r#"DICE(2, 6) >= 2 AND DICE(2, 6) <= 12"#,
        ] {
            assert_eq!(
                evaluate(expression, &variables, 0),
                Some(Value::Boolean(true)),
                "{expression}"
            );
        }
        for expression in [
            "LEN(5)",
            r#"LEN("a","b")"#,
            r#"FIND("a","b",-0.1)"#,
            r#"LEFT("a",-1)"#,
            "RIGHT(TRUE,1)",
            r#"MID("abc",0)"#,
            r#"MID("abc",1,FALSE)"#,
            r#"VALUE("+1")"#,
            r#"VALUE("1e3")"#,
            r#"VALUE(".")"#,
            r#"VALUE("１")"#,
            r#"VALUE("1.2.3")"#,
            "VALUE(FALSE)",
            "DICE(2,-1)",
            "DICE(1)",
            "DICE(TRUE,6)",
            "DICE(1048577,6)",
        ] {
            assert_eq!(evaluate(expression, &variables, 0), None, "{expression}");
        }
        let mut rolls = [0, 5, 2].into_iter();
        assert_eq!(
            Evaluator::roll_dice(3, 6, |sides| {
                assert_eq!(sides, 6);
                rolls.next().unwrap()
            }),
            Ok(Value::integer(10))
        );
        assert_eq!(rolls.next(), None);
    }
}
