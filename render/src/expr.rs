//! The style's expressions: the subset of MapLibre's expression language
//! the crate's styles use, compiled once and evaluated per feature. An
//! operator outside the subset is refused at compile time, so a style this
//! renderer would draw wrongly is never drawn at all.

use serde_json::Value as Json;

use crate::Error;
use crate::mvt::{self, Kind};

/// What an expression evaluates to.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Value>),
}

impl Value {
    fn from_json(json: &Json) -> Value {
        match json {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
            Json::String(s) => Value::Text(s.clone()),
            Json::Array(items) => Value::List(items.iter().map(Value::from_json).collect()),
            Json::Object(_) => Value::Null,
        }
    }

    fn from_property(value: Option<&mvt::Value>) -> Value {
        match value {
            None => Value::Null,
            Some(mvt::Value::Text(s)) => Value::Text(s.clone()),
            Some(mvt::Value::Number(n)) => Value::Number(*n),
            Some(mvt::Value::Bool(b)) => Value::Bool(*b),
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn truthy(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    /// The value as a label's text: what `text-field` shows.
    pub fn to_text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) if n.fract() == 0.0 && n.abs() < 1.0e15 => format!("{}", *n as i64),
            Value::Number(n) => n.to_string(),
            Value::Text(s) => s.clone(),
            Value::List(_) => String::new(),
        }
    }
}

/// What an expression is evaluated against: the view's zoom and, inside a
/// layer, one feature.
pub struct Scope<'a> {
    pub zoom: f64,
    pub feature: Option<(&'a mvt::Layer, &'a mvt::Feature)>,
}

impl<'a> Scope<'a> {
    pub fn zoom_only(zoom: f64) -> Scope<'static> {
        Scope { zoom, feature: None }
    }

    fn property(&self, name: &str) -> Value {
        match self.feature {
            Some((layer, feature)) => Value::from_property(layer.property(feature, name)),
            None => Value::Null,
        }
    }

    fn kind(&self) -> Option<Kind> {
        self.feature.map(|(_, f)| f.kind)
    }
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Value),
    Get(String),
    Has(String),
    GeometryType,
    Zoom,
    Eq(Box<Expr>, Box<Expr>),
    Ne(Box<Expr>, Box<Expr>),
    Compare(Ordering, Box<Expr>, Box<Expr>),
    In(Box<Expr>, Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
    Not(Box<Expr>),
    Case { branches: Vec<(Expr, Expr)>, fallback: Box<Expr> },
    Match { input: Box<Expr>, arms: Vec<(Vec<Value>, Expr)>, fallback: Box<Expr> },
    Coalesce(Vec<Expr>),
    Interpolate { base: f64, input: Box<Expr>, stops: Vec<(f64, Expr)> },
    Step { input: Box<Expr>, first: Box<Expr>, stops: Vec<(f64, Expr)> },
    Arithmetic(Operator, Vec<Expr>),
    ToText(Box<Expr>),
    ToNumber(Box<Expr>),
    Concat(Vec<Expr>),
}

#[derive(Clone, Copy, Debug)]
pub enum Ordering {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Clone, Copy, Debug)]
pub enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
}

impl Expr {
    /// Compiles a style value: a JSON array whose first item is a string
    /// is an expression, anything else is itself.
    pub fn compile(json: &Json) -> Result<Expr, Error> {
        let Json::Array(items) = json else {
            return Ok(Expr::Literal(Value::from_json(json)));
        };
        let Some(Json::String(op)) = items.first() else {
            // An array of numbers, as `text-offset` or a dash pattern is.
            return Ok(Expr::Literal(Value::from_json(json)));
        };
        let args = &items[1..];
        let arity = |n: usize| -> Result<(), Error> {
            if args.len() == n { Ok(()) } else { Err(Error::Style(format!("{op:?} takes {n} argument(s), not {}", args.len()))) }
        };
        let one = |i: usize| -> Result<Box<Expr>, Error> { Ok(Box::new(Expr::compile(&args[i])?)) };
        let all = || -> Result<Vec<Expr>, Error> { args.iter().map(Expr::compile).collect() };
        let name = |i: usize| -> Result<String, Error> {
            args[i].as_str().map(str::to_owned).ok_or_else(|| Error::Unsupported(format!("{op:?} with a computed property name")))
        };
        Ok(match op.as_str() {
            "literal" => {
                arity(1)?;
                Expr::Literal(Value::from_json(&args[0]))
            }
            "get" => {
                arity(1)?;
                Expr::Get(name(0)?)
            }
            "has" => {
                arity(1)?;
                Expr::Has(name(0)?)
            }
            "geometry-type" => {
                arity(0)?;
                Expr::GeometryType
            }
            "zoom" => {
                arity(0)?;
                Expr::Zoom
            }
            "==" => {
                arity(2)?;
                Expr::Eq(one(0)?, one(1)?)
            }
            "!=" => {
                arity(2)?;
                Expr::Ne(one(0)?, one(1)?)
            }
            "<" | "<=" | ">" | ">=" => {
                arity(2)?;
                let ordering = match op.as_str() {
                    "<" => Ordering::Less,
                    "<=" => Ordering::LessOrEqual,
                    ">" => Ordering::Greater,
                    _ => Ordering::GreaterOrEqual,
                };
                Expr::Compare(ordering, one(0)?, one(1)?)
            }
            "in" => {
                arity(2)?;
                Expr::In(one(0)?, one(1)?)
            }
            "all" => Expr::All(all()?),
            "any" => Expr::Any(all()?),
            "!" => {
                arity(1)?;
                Expr::Not(one(0)?)
            }
            "case" => {
                if args.len() < 3 || args.len() % 2 == 0 {
                    return Err(Error::Style("\"case\" takes condition and output pairs and a fallback".into()));
                }
                let mut branches = Vec::new();
                for pair in args[..args.len() - 1].as_chunks::<2>().0 {
                    branches.push((Expr::compile(&pair[0])?, Expr::compile(&pair[1])?));
                }
                Expr::Case { branches, fallback: one(args.len() - 1)? }
            }
            "match" => {
                if args.len() < 4 || args.len() % 2 != 0 {
                    return Err(Error::Style("\"match\" takes an input, label and output pairs and a fallback".into()));
                }
                let mut arms = Vec::new();
                for pair in args[1..args.len() - 1].as_chunks::<2>().0 {
                    // A label is one literal or a list of them, never an expression.
                    let labels = match &pair[0] {
                        Json::Array(labels) => labels.iter().map(Value::from_json).collect(),
                        label => vec![Value::from_json(label)],
                    };
                    arms.push((labels, Expr::compile(&pair[1])?));
                }
                Expr::Match { input: one(0)?, arms, fallback: one(args.len() - 1)? }
            }
            "coalesce" => Expr::Coalesce(all()?),
            "interpolate" => {
                if args.len() < 4 || args.len() % 2 != 0 {
                    return Err(Error::Style("\"interpolate\" takes a curve, an input and stop pairs".into()));
                }
                let base = match &args[0] {
                    Json::Array(curve) => match (curve.first().and_then(Json::as_str), curve.get(1).and_then(Json::as_f64)) {
                        (Some("linear"), _) => 1.0,
                        (Some("exponential"), Some(base)) => base,
                        _ => return Err(Error::Unsupported(format!("the interpolation {}", args[0]))),
                    },
                    other => return Err(Error::Style(format!("{other} is not an interpolation curve"))),
                };
                Expr::Interpolate { base, input: one(1)?, stops: stops(&args[2..])? }
            }
            "step" => {
                if args.len() < 2 || args.len() % 2 != 0 {
                    return Err(Error::Style("\"step\" takes an input, a first output and stop pairs".into()));
                }
                Expr::Step { input: one(0)?, first: one(1)?, stops: stops(&args[2..])? }
            }
            "+" | "-" | "*" | "/" | "%" => {
                let operator = match op.as_str() {
                    "+" => Operator::Add,
                    "-" => Operator::Subtract,
                    "*" => Operator::Multiply,
                    "/" => Operator::Divide,
                    _ => Operator::Modulo,
                };
                if args.is_empty() || (matches!(operator, Operator::Divide | Operator::Modulo) && args.len() != 2) {
                    return Err(Error::Style(format!("{op:?} with {} argument(s)", args.len())));
                }
                Expr::Arithmetic(operator, all()?)
            }
            "to-string" => {
                arity(1)?;
                Expr::ToText(one(0)?)
            }
            "to-number" => {
                arity(1)?;
                Expr::ToNumber(one(0)?)
            }
            "concat" => Expr::Concat(all()?),
            other => return Err(Error::Unsupported(format!("the expression {other:?}"))),
        })
    }

    pub fn evaluate(&self, scope: &Scope) -> Value {
        match self {
            Expr::Literal(v) => v.clone(),
            Expr::Get(name) => scope.property(name),
            Expr::Has(name) => Value::Bool(scope.property(name) != Value::Null),
            Expr::GeometryType => scope.kind().map(|k| Value::Text(k.name().to_owned())).unwrap_or(Value::Null),
            Expr::Zoom => Value::Number(scope.zoom),
            Expr::Eq(a, b) => Value::Bool(a.evaluate(scope) == b.evaluate(scope)),
            Expr::Ne(a, b) => Value::Bool(a.evaluate(scope) != b.evaluate(scope)),
            Expr::Compare(ordering, a, b) => {
                let result = match (a.evaluate(scope), b.evaluate(scope)) {
                    (Value::Number(a), Value::Number(b)) => a.partial_cmp(&b),
                    (Value::Text(a), Value::Text(b)) => Some(a.cmp(&b)),
                    _ => None,
                };
                Value::Bool(match (ordering, result) {
                    (_, None) => false,
                    (Ordering::Less, Some(o)) => o.is_lt(),
                    (Ordering::LessOrEqual, Some(o)) => o.is_le(),
                    (Ordering::Greater, Some(o)) => o.is_gt(),
                    (Ordering::GreaterOrEqual, Some(o)) => o.is_ge(),
                })
            }
            Expr::In(needle, haystack) => {
                let needle = needle.evaluate(scope);
                Value::Bool(match haystack.evaluate(scope) {
                    Value::List(items) => items.contains(&needle),
                    Value::Text(text) => needle.as_text().is_some_and(|n| text.contains(n)),
                    _ => false,
                })
            }
            Expr::All(items) => Value::Bool(items.iter().all(|e| e.evaluate(scope).truthy())),
            Expr::Any(items) => Value::Bool(items.iter().any(|e| e.evaluate(scope).truthy())),
            Expr::Not(e) => Value::Bool(!e.evaluate(scope).truthy()),
            Expr::Case { branches, fallback } => {
                for (condition, output) in branches {
                    if condition.evaluate(scope).truthy() {
                        return output.evaluate(scope);
                    }
                }
                fallback.evaluate(scope)
            }
            Expr::Match { input, arms, fallback } => {
                let input = input.evaluate(scope);
                for (labels, output) in arms {
                    if labels.contains(&input) {
                        return output.evaluate(scope);
                    }
                }
                fallback.evaluate(scope)
            }
            Expr::Coalesce(items) => items.iter().map(|e| e.evaluate(scope)).find(|v| *v != Value::Null).unwrap_or(Value::Null),
            Expr::Interpolate { base, input, stops } => {
                let Some(x) = input.evaluate(scope).as_number() else { return Value::Null };
                let (first, last) = (&stops[0], &stops[stops.len() - 1]);
                if x <= first.0 {
                    return first.1.evaluate(scope);
                }
                if x >= last.0 {
                    return last.1.evaluate(scope);
                }
                let upper = stops.iter().position(|s| s.0 > x).expect("x is below the last stop");
                let (lo, hi) = (&stops[upper - 1], &stops[upper]);
                let t = interpolation_factor(*base, x, lo.0, hi.0);
                match (lo.1.evaluate(scope), hi.1.evaluate(scope)) {
                    (Value::Number(a), Value::Number(b)) => Value::Number(a + (b - a) * t),
                    // Anything that is not a number does not blend: it holds until the next stop.
                    (a, _) => a,
                }
            }
            Expr::Step { input, first, stops } => {
                let Some(x) = input.evaluate(scope).as_number() else { return Value::Null };
                let mut output: &Expr = first;
                for (stop, value) in stops {
                    if x >= *stop {
                        output = value;
                    }
                }
                output.evaluate(scope)
            }
            Expr::Arithmetic(operator, items) => {
                let mut numbers = Vec::with_capacity(items.len());
                for item in items {
                    match item.evaluate(scope).as_number() {
                        Some(n) => numbers.push(n),
                        None => return Value::Null,
                    }
                }
                Value::Number(match operator {
                    Operator::Add => numbers.iter().sum(),
                    Operator::Multiply => numbers.iter().product(),
                    Operator::Subtract if numbers.len() == 1 => -numbers[0],
                    Operator::Subtract => numbers[0] - numbers[1..].iter().sum::<f64>(),
                    Operator::Divide => numbers[0] / numbers[1],
                    Operator::Modulo => numbers[0] % numbers[1],
                })
            }
            Expr::ToText(e) => Value::Text(e.evaluate(scope).to_text()),
            Expr::ToNumber(e) => match e.evaluate(scope) {
                Value::Number(n) => Value::Number(n),
                Value::Text(s) => s.trim().parse().map(Value::Number).unwrap_or(Value::Null),
                Value::Bool(b) => Value::Number(b as u8 as f64),
                _ => Value::Null,
            },
            Expr::Concat(items) => Value::Text(items.iter().map(|e| e.evaluate(scope).to_text()).collect()),
        }
    }
}

fn stops(pairs: &[Json]) -> Result<Vec<(f64, Expr)>, Error> {
    let mut out: Vec<(f64, Expr)> = Vec::new();
    for pair in pairs.as_chunks::<2>().0 {
        let stop = pair[0].as_f64().ok_or_else(|| Error::Style(format!("{} is not a stop", pair[0])))?;
        if out.last().is_some_and(|last| last.0 >= stop) {
            return Err(Error::Style("stops must rise".into()));
        }
        out.push((stop, Expr::compile(&pair[1])?));
    }
    if out.is_empty() {
        return Err(Error::Style("an interpolation without stops".into()));
    }
    Ok(out)
}

// MapLibre's exponential interpolation: base 1 is linear.
fn interpolation_factor(base: f64, x: f64, lo: f64, hi: f64) -> f64 {
    let span = hi - lo;
    let progress = x - lo;
    if span == 0.0 {
        0.0
    } else if (base - 1.0).abs() < 1e-9 {
        progress / span
    } else {
        (base.powf(progress) - 1.0) / (base.powf(span) - 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mvt::{Builder, decode};
    use serde_json::json;

    fn eval(json: Json, zoom: f64, properties: &[(&str, mvt::Value)]) -> Value {
        let mut b = Builder::new();
        b.feature("l", Kind::Line, properties, &[vec![(0, 0), (1, 1)]]);
        let tile = decode(&b.build(), |_| true).unwrap();
        let layer = tile.layer("l").unwrap();
        Expr::compile(&json).unwrap().evaluate(&Scope { zoom, feature: Some((layer, &layer.features[0])) })
    }

    fn text(s: &str) -> mvt::Value {
        mvt::Value::Text(s.into())
    }

    #[test]
    fn the_filters_the_styles_use() {
        let road = [("kind", text("major_road")), ("name", text("Damrak"))];
        assert_eq!(eval(json!(["==", ["get", "kind"], "major_road"]), 0.0, &road), Value::Bool(true));
        assert_eq!(eval(json!(["==", ["get", "kind"], "path"]), 0.0, &road), Value::Bool(false));
        assert_eq!(eval(json!(["in", ["get", "kind"], ["literal", ["highway", "major_road"]]]), 0.0, &road), Value::Bool(true));
        assert_eq!(eval(json!(["in", ["get", "kind"], ["literal", ["rail"]]]), 0.0, &road), Value::Bool(false));
        assert_eq!(eval(json!(["all", ["has", "name"], ["==", ["geometry-type"], "LineString"]]), 0.0, &road), Value::Bool(true));
        assert_eq!(eval(json!(["all", ["has", "ref"], ["has", "name"]]), 0.0, &road), Value::Bool(false));
        assert_eq!(eval(json!(["any", ["has", "ref"], ["!", ["has", "ref"]]]), 0.0, &road), Value::Bool(true));
        assert_eq!(eval(json!(["!=", ["get", "kind"], "path"]), 0.0, &road), Value::Bool(true));
        assert_eq!(eval(json!([">=", ["zoom"], 12]), 12.5, &road), Value::Bool(true));
    }

    #[test]
    fn match_and_case_choose() {
        let river = [("kind_detail", text("river")), ("is_tunnel", mvt::Value::Bool(true)), ("color", mvt::Value::Number(8.0))];
        assert_eq!(eval(json!(["match", ["get", "kind_detail"], "river", 1.0, "canal", 0.7, 0.3]), 0.0, &river), Value::Number(1.0));
        assert_eq!(eval(json!(["match", ["get", "kind_detail"], ["stream", "river"], 4, 0.3]), 0.0, &river), Value::Number(4.0));
        assert_eq!(eval(json!(["match", ["get", "kind_detail"], "canal", 0.7, 0.3]), 0.0, &river), Value::Number(0.3));
        assert_eq!(eval(json!(["case", ["==", ["get", "is_tunnel"], true], 0.5, 1.0]), 0.0, &river), Value::Number(0.5));
        assert_eq!(eval(json!(["case", ["==", ["get", "is_bridge"], true], 0.5, 1.0]), 0.0, &river), Value::Number(1.0));
        // A region's colour number picks from a palette, wrapping past its end.
        let palette = json!(["match", ["%", ["get", "color"], 6], 0, "#a", 1, "#b", 2, "#c", "#f"]);
        assert_eq!(eval(palette, 0.0, &river), Value::Text("#c".into()));
        assert_eq!(eval(json!(["coalesce", ["get", "ref"], ["get", "kind_detail"]]), 0.0, &river), Value::Text("river".into()));
        assert_eq!(eval(json!(["-", ["get", "color"]]), 0.0, &river), Value::Number(-8.0));
    }

    #[test]
    fn interpolation_follows_maplibres_curves() {
        let none = [];
        let linear = json!(["interpolate", ["linear"], ["zoom"], 2, 11, 6, 16]);
        assert_eq!(eval(linear.clone(), 1.0, &none), Value::Number(11.0));
        assert_eq!(eval(linear.clone(), 4.0, &none), Value::Number(13.5));
        assert_eq!(eval(linear, 9.0, &none), Value::Number(16.0));
        // Exponential 1.6 between 14 and 18: nearer the low stop's value than a line would be.
        let Value::Number(w) = eval(json!(["interpolate", ["exponential", 1.6], ["zoom"], 14, 2.0, 18, 10.0]), 16.0, &none) else { panic!() };
        let expected = 2.0 + 8.0 * (1.6f64.powi(2) - 1.0) / (1.6f64.powi(4) - 1.0);
        assert!((w - expected).abs() < 1e-9 && w < 6.0);
        // Stops whose outputs are expressions of the feature.
        let river = [("kind_detail", text("river"))];
        let width = json!(["interpolate", ["exponential", 1.6], ["zoom"], 9, ["match", ["get", "kind_detail"], "river", 1.0, 0.3], 14, ["match", ["get", "kind_detail"], "river", 4.0, 1.0]]);
        assert_eq!(eval(width.clone(), 9.0, &river), Value::Number(1.0));
        assert_eq!(eval(width, 14.0, &river), Value::Number(4.0));
        assert_eq!(eval(json!(["step", ["zoom"], "a", 5, "b", 10, "c"]), 7.0, &none), Value::Text("b".into()));
    }

    #[test]
    fn what_is_not_drawn_is_refused_when_compiled() {
        assert!(matches!(Expr::compile(&json!(["heatmap-density"])), Err(Error::Unsupported(_))));
        assert!(matches!(Expr::compile(&json!(["interpolate", ["cubic-bezier", 0, 0, 1, 1], ["zoom"], 1, 1])), Err(Error::Unsupported(_))));
        assert!(matches!(Expr::compile(&json!(["match", ["get", "a"], 1])), Err(Error::Style(_))));
        // An array that does not start with a name is data.
        assert_eq!(Expr::compile(&json!([0, 1.0])).unwrap().evaluate(&Scope::zoom_only(0.0)), Value::List(vec![Value::Number(0.0), Value::Number(1.0)]));
    }
}
