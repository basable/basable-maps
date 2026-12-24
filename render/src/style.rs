//! The style document, compiled: its vector sources and its layers, each
//! with its filter and its properties as expressions. Strict on purpose: a
//! layer type or a property this renderer does not draw is an error when
//! the style is compiled, never a picture that quietly differs from the
//! live map.

use std::collections::HashMap;

use serde_json::Value as Json;

use crate::Error;
use crate::expr::{Expr, Scope, Value};

/// A colour, straight (not premultiplied), each part 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    /// `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)` or `rgba(r, g, b, a)`.
    pub fn parse(text: &str) -> Option<Color> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            let digit = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok();
            let pair = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            let (r, g, b, a) = match hex.len() {
                3 => (digit(0)? * 17, digit(1)? * 17, digit(2)? * 17, 255),
                6 => (pair(0)?, pair(2)?, pair(4)?, 255),
                8 => (pair(0)?, pair(2)?, pair(4)?, pair(6)?),
                _ => return None,
            };
            return Some(Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 });
        }
        let inner = text.strip_prefix("rgba(").or_else(|| text.strip_prefix("rgb("))?.strip_suffix(')')?;
        let parts: Vec<f32> = inner.split(',').map(|p| p.trim().parse::<f32>()).collect::<Result<_, _>>().ok()?;
        match parts.as_slice() {
            [r, g, b] => Some(Color { r: r / 255.0, g: g / 255.0, b: b / 255.0, a: 1.0 }),
            [r, g, b, a] => Some(Color { r: r / 255.0, g: g / 255.0, b: b / 255.0, a: *a }),
            _ => None,
        }
    }

    /// The colour with its alpha scaled by an opacity.
    pub fn faded(self, opacity: f64) -> Color {
        Color { a: self.a * opacity.clamp(0.0, 1.0) as f32, ..self }
    }

    /// The colour as eight bits a part, for grouping what is drawn alike.
    pub fn key(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }
}

/// A vector source: its name and the zooms it has tiles for.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    pub minzoom: u8,
    pub maxzoom: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerKind {
    Background,
    Fill,
    Line,
    Symbol,
}

/// One layer of the style.
#[derive(Clone, Debug)]
pub struct Layer {
    pub id: String,
    pub kind: LayerKind,
    /// The index of the layer's source in [`Style::sources`]; a background has none.
    pub source: Option<usize>,
    pub source_layer: String,
    pub minzoom: f64,
    pub maxzoom: f64,
    pub filter: Option<Expr>,
    properties: HashMap<String, Expr>,
    /// `text-font`: the stacks, first choice first.
    pub fonts: Vec<String>,
}

/// A compiled style.
#[derive(Clone, Debug)]
pub struct Style {
    pub sources: Vec<Source>,
    pub layers: Vec<Layer>,
}

const BACKGROUND: &[&str] = &["background-color", "background-opacity"];
const FILL: &[&str] = &["fill-color", "fill-opacity", "fill-antialias"];
const LINE: &[&str] = &["line-color", "line-width", "line-opacity", "line-dasharray", "line-cap", "line-join"];
const SYMBOL: &[&str] = &[
    "symbol-placement",
    "symbol-spacing",
    "symbol-sort-key",
    "text-field",
    "text-font",
    "text-size",
    "text-letter-spacing",
    "text-transform",
    "text-max-width",
    "text-offset",
    "text-anchor",
    "text-optional",
    "text-padding",
    "text-max-angle",
    "text-color",
    "text-halo-color",
    "text-halo-width",
    "text-opacity",
    "icon-image",
    "icon-size",
    "icon-optional",
    "icon-padding",
    "icon-color",
    "icon-opacity",
];

impl Style {
    /// Compiles a MapLibre style document.
    pub fn compile(document: &Json) -> Result<Style, Error> {
        let mut sources = Vec::new();
        if let Some(map) = document.get("sources").and_then(Json::as_object) {
            for (name, source) in map {
                let kind = source.get("type").and_then(Json::as_str).unwrap_or("");
                if kind != "vector" {
                    return Err(Error::Unsupported(format!("the {kind:?} source {name:?}")));
                }
                let zoom = |key: &str, default: u64| source.get(key).and_then(Json::as_u64).unwrap_or(default).min(30) as u8;
                sources.push(Source { name: name.clone(), minzoom: zoom("minzoom", 0), maxzoom: zoom("maxzoom", 22) });
            }
        }
        let layers = document.get("layers").and_then(Json::as_array).ok_or_else(|| Error::Style("no layers".into()))?;
        let mut out = Vec::new();
        for layer in layers {
            let id = layer.get("id").and_then(Json::as_str).ok_or_else(|| Error::Style("a layer without an id".into()))?.to_owned();
            let layout = layer.get("layout").and_then(Json::as_object);
            if layout.and_then(|l| l.get("visibility")).and_then(Json::as_str) == Some("none") {
                continue;
            }
            let type_name = layer.get("type").and_then(Json::as_str).unwrap_or("");
            let (kind, known) = match type_name {
                "background" => (LayerKind::Background, BACKGROUND),
                "fill" => (LayerKind::Fill, FILL),
                "line" => (LayerKind::Line, LINE),
                "symbol" => (LayerKind::Symbol, SYMBOL),
                other => return Err(Error::Unsupported(format!("the {other:?} layer {id:?}"))),
            };
            let source = match kind {
                LayerKind::Background => None,
                _ => {
                    let name = layer.get("source").and_then(Json::as_str).ok_or_else(|| Error::Style(format!("layer {id:?} names no source")))?;
                    Some(sources.iter().position(|s| s.name == name).ok_or_else(|| Error::Style(format!("layer {id:?} names the source {name:?}, which the style does not have")))?)
                }
            };
            let source_layer = layer.get("source-layer").and_then(Json::as_str).unwrap_or("").to_owned();
            if source.is_some() && source_layer.is_empty() {
                return Err(Error::Style(format!("layer {id:?} names no source-layer")));
            }
            let mut properties = HashMap::new();
            let mut fonts = Vec::new();
            let paint = layer.get("paint").and_then(Json::as_object);
            for (name, value) in layout.into_iter().flatten().chain(paint.into_iter().flatten()) {
                if name == "visibility" {
                    continue;
                }
                if !known.contains(&name.as_str()) {
                    return Err(Error::Unsupported(format!("{name:?} on the layer {id:?}")));
                }
                if name == "text-font" {
                    // A list of stack names, which would read as an expression.
                    let stacks = match value {
                        Json::Array(items) if items.first().and_then(Json::as_str) == Some("literal") => items.get(1).and_then(Json::as_array),
                        Json::Array(items) => Some(items),
                        _ => None,
                    };
                    fonts = stacks
                        .map(|s| s.iter().filter_map(Json::as_str).map(str::to_owned).collect())
                        .ok_or_else(|| Error::Unsupported(format!("a computed text-font on the layer {id:?}")))?;
                    continue;
                }
                let compiled = Expr::compile(value).map_err(|e| match e {
                    Error::Unsupported(what) => Error::Unsupported(format!("{what} ({name:?} on the layer {id:?})")),
                    Error::Style(what) => Error::Style(format!("{what} ({name:?} on the layer {id:?})")),
                    other => other,
                })?;
                properties.insert(name.clone(), compiled);
            }
            let filter = match layer.get("filter") {
                Some(f) => Some(Expr::compile(f).map_err(|e| match e {
                    Error::Unsupported(what) => Error::Unsupported(format!("{what} (the filter of the layer {id:?})")),
                    other => other,
                })?),
                None => None,
            };
            out.push(Layer {
                id,
                kind,
                source,
                source_layer,
                minzoom: layer.get("minzoom").and_then(Json::as_f64).unwrap_or(0.0),
                maxzoom: layer.get("maxzoom").and_then(Json::as_f64).unwrap_or(f64::INFINITY),
                filter,
                properties,
                fonts,
            });
        }
        Ok(Style { sources, layers: out })
    }

    /// The layers a view at `zoom` shows, in drawing order.
    pub fn visible(&self, zoom: f64) -> impl Iterator<Item = (usize, &Layer)> {
        self.layers.iter().enumerate().filter(move |(_, l)| zoom >= l.minzoom && zoom < l.maxzoom)
    }
}

impl Layer {
    pub fn has(&self, name: &str) -> bool {
        self.properties.contains_key(name)
    }

    /// Whether a feature passes the layer's filter.
    pub fn admits(&self, scope: &Scope) -> bool {
        self.filter.as_ref().is_none_or(|f| f.evaluate(scope).truthy())
    }

    pub fn value(&self, name: &str, scope: &Scope) -> Value {
        self.properties.get(name).map(|e| e.evaluate(scope)).unwrap_or(Value::Null)
    }

    pub fn number(&self, name: &str, scope: &Scope, default: f64) -> f64 {
        self.value(name, scope).as_number().filter(|n| n.is_finite()).unwrap_or(default)
    }

    pub fn flag(&self, name: &str, scope: &Scope, default: bool) -> bool {
        match self.value(name, scope) {
            Value::Bool(b) => b,
            _ => default,
        }
    }

    pub fn keyword(&self, name: &str, scope: &Scope, default: &str) -> String {
        self.value(name, scope).as_text().unwrap_or(default).to_owned()
    }

    /// A colour property; a value that is not a colour is an error, since
    /// the alternative is a feature drawn in a colour nobody chose.
    pub fn color(&self, name: &str, scope: &Scope, default: Color) -> Result<Color, Error> {
        match self.value(name, scope) {
            Value::Null => Ok(default),
            Value::Text(text) => Color::parse(&text).ok_or_else(|| Error::Style(format!("{text:?} is not a colour ({name:?} on the layer {:?})", self.id))),
            other => Err(Error::Style(format!("{other:?} is not a colour ({name:?} on the layer {:?})", self.id))),
        }
    }

    /// A list of numbers: a dash pattern, a text offset.
    pub fn numbers(&self, name: &str, scope: &Scope) -> Option<Vec<f64>> {
        match self.value(name, scope) {
            Value::List(items) => items.iter().map(Value::as_number).collect(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn colours_parse() {
        assert_eq!(Color::parse("#ffffff"), Some(Color::WHITE));
        assert_eq!(Color::parse("#000"), Some(Color::BLACK));
        let c = Color::parse("#33669980").unwrap();
        assert_eq!(c.key(), [0x33, 0x66, 0x99, 0x80]);
        assert_eq!(Color::parse("rgba(255, 0, 0, 0.5)").unwrap().key(), [255, 0, 0, 128]);
        assert_eq!(Color::parse("rgb(0,255,0)").unwrap().key(), [0, 255, 0, 255]);
        assert_eq!(Color::parse("red"), None);
        assert_eq!(Color::parse("#12345"), None);
        assert_eq!(Color::WHITE.faded(0.5).key(), [255, 255, 255, 128]);
    }

    fn style() -> Json {
        json!({
            "version": 8,
            "sources": { "basable": { "type": "vector", "tiles": ["basable://tiles/{z}/{x}/{y}"], "minzoom": 0, "maxzoom": 14 } },
            "layers": [
                { "id": "background", "type": "background", "paint": { "background-color": "#f3f0e8" } },
                { "id": "water", "type": "fill", "source": "basable", "source-layer": "water", "filter": ["==", ["geometry-type"], "Polygon"], "paint": { "fill-color": "#a9cbe3" } },
                { "id": "roads", "type": "line", "source": "basable", "source-layer": "roads", "minzoom": 8, "layout": { "line-cap": "round" }, "paint": { "line-color": "#fff", "line-width": ["interpolate", ["linear"], ["zoom"], 8, 1, 10, 3], "line-dasharray": [2.0, 1.5] } },
                { "id": "hidden", "type": "fill", "source": "basable", "source-layer": "x", "layout": { "visibility": "none" }, "paint": { "fill-pattern": "x" } },
                { "id": "places", "type": "symbol", "source": "basable", "source-layer": "places", "maxzoom": 9, "layout": { "text-field": ["get", "name"], "text-font": ["Noto Sans Regular"], "text-offset": [0, 1.0] }, "paint": { "text-color": "#333" } }
            ]
        })
    }

    #[test]
    fn a_style_compiles_into_sources_and_layers() {
        let s = Style::compile(&style()).unwrap();
        assert_eq!(s.sources, [Source { name: "basable".into(), minzoom: 0, maxzoom: 14 }]);
        // The hidden layer is gone, with the property it would have been refused for.
        assert_eq!(s.layers.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["background", "water", "roads", "places"]);
        assert_eq!(s.visible(7.9).map(|(_, l)| l.id.as_str()).collect::<Vec<_>>(), ["background", "water", "places"]);
        assert_eq!(s.visible(9.0).map(|(_, l)| l.id.as_str()).collect::<Vec<_>>(), ["background", "water", "roads"]);
        let roads = &s.layers[2];
        let scope = Scope::zoom_only(9.0);
        assert_eq!(roads.number("line-width", &scope, 1.0), 2.0);
        assert_eq!(roads.numbers("line-dasharray", &scope), Some(vec![2.0, 1.5]));
        assert_eq!(roads.keyword("line-cap", &scope, "butt"), "round");
        assert_eq!(roads.keyword("line-join", &scope, "miter"), "miter");
        assert_eq!(roads.color("line-color", &scope, Color::BLACK).unwrap(), Color::WHITE);
        let places = &s.layers[3];
        assert_eq!(places.fonts, ["Noto Sans Regular"]);
        assert_eq!(places.numbers("text-offset", &scope), Some(vec![0.0, 1.0]));
    }

    #[test]
    fn what_is_not_drawn_is_refused() {
        let mut doc = style();
        doc["layers"][1]["paint"]["fill-pattern"] = json!("waves");
        assert!(matches!(Style::compile(&doc), Err(Error::Unsupported(what)) if what.contains("fill-pattern")));
        let mut doc = style();
        doc["layers"][1]["type"] = json!("fill-extrusion");
        assert!(matches!(Style::compile(&doc), Err(Error::Unsupported(_))));
        let mut doc = style();
        doc["sources"]["photo"] = json!({ "type": "raster" });
        assert!(matches!(Style::compile(&doc), Err(Error::Unsupported(_))));
        let mut doc = style();
        doc["layers"][1]["source"] = json!("elsewhere");
        assert!(matches!(Style::compile(&doc), Err(Error::Style(_))));
        let mut doc = style();
        doc["layers"][1]["paint"]["fill-color"] = json!("teal");
        let s = Style::compile(&doc).unwrap();
        assert!(s.layers[1].color("fill-color", &Scope::zoom_only(1.0), Color::BLACK).is_err());
    }
}
