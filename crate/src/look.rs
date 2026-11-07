//! A look: a preset plus what the person changed. Data, kept wherever the
//! using project keeps a setting; it costs no tiles and no server, because
//! the tiles are drawn on the device from the style the look becomes.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::Error;

/// The seven colours a look sets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colors {
    pub land: String,
    pub water: String,
    pub green: String,
    pub roads: String,
    pub buildings: String,
    pub labels: String,
    pub borders: String,
}

/// Which border levels show. The basemap's `boundaries` layer says each
/// line's level, so a level is switched off by leaving its layer out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Borders {
    pub country: bool,
    pub region: bool,
    pub county: bool,
    pub locality: bool,
}

/// A ready look, as shipped under `looks/`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub title: String,
    /// Whether the look is a dark one, for a page that follows the system.
    pub dark: bool,
    pub colors: Colors,
    pub border_width: f64,
    pub borders: Borders,
    pub labels: bool,
}

/// The colours a look overrides; one left out is the preset's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub green: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buildings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub borders: Option<String>,
}

/// The border switches a look overrides; one left out is the preset's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BorderOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub county: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locality: Option<bool>,
}

/// A look: a preset and the changes on top of it. The document a using
/// project stores; `Look::default()` is the `light` preset unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub preset: String,
    #[serde(default, skip_serializing_if = "ColorOverrides::is_empty")]
    pub colors: ColorOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f64>,
    #[serde(default, skip_serializing_if = "BorderOverrides::is_empty")]
    pub borders: BorderOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<bool>,
}

impl Default for Look {
    fn default() -> Look {
        Look::preset(DEFAULT_PRESET)
    }
}

/// A look with every choice made: a preset with the overrides applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub preset: String,
    pub dark: bool,
    pub colors: Colors,
    pub border_width: f64,
    pub borders: Borders,
    pub labels: bool,
}

/// The preset a look starts from when none is named.
pub const DEFAULT_PRESET: &str = "light";

// The presets travel inside the crate, so a phone with no network has them
// and every platform agrees on what "light" is.
const PRESET_SOURCES: [&str; 5] = [
    include_str!("../../looks/light.json"),
    include_str!("../../looks/dark.json"),
    include_str!("../../looks/paper.json"),
    include_str!("../../looks/forest.json"),
    include_str!("../../looks/blueprint.json"),
];

/// Every preset the crate carries, in the order a page lists them.
pub fn presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        PRESET_SOURCES
            .iter()
            .map(|json| serde_json::from_str(json).expect("a preset under looks/ is valid"))
            .collect()
    })
}

/// One preset by name.
pub fn preset(name: &str) -> Option<&'static Preset> {
    presets().iter().find(|p| p.name == name)
}

impl Look {
    /// A preset, unchanged.
    pub fn preset(name: &str) -> Look {
        Look {
            preset: name.to_owned(),
            colors: ColorOverrides::default(),
            border_width: None,
            borders: BorderOverrides::default(),
            labels: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Look, Error> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a look serialises")
    }

    /// The preset with this look's changes on top. Fails on a preset the
    /// crate does not carry or a colour that is not `#rrggbb`/`#rrggbbaa`.
    pub fn resolve(&self) -> Result<Resolved, Error> {
        let preset = preset(&self.preset).ok_or_else(|| Error::UnknownPreset(self.preset.clone()))?;
        let pick = |over: &Option<String>, base: &String| -> Result<String, Error> {
            let value = over.as_ref().unwrap_or(base);
            check_color(value)?;
            Ok(value.clone())
        };
        let colors = Colors {
            land: pick(&self.colors.land, &preset.colors.land)?,
            water: pick(&self.colors.water, &preset.colors.water)?,
            green: pick(&self.colors.green, &preset.colors.green)?,
            roads: pick(&self.colors.roads, &preset.colors.roads)?,
            buildings: pick(&self.colors.buildings, &preset.colors.buildings)?,
            labels: pick(&self.colors.labels, &preset.colors.labels)?,
            borders: pick(&self.colors.borders, &preset.colors.borders)?,
        };
        let borders = Borders {
            country: self.borders.country.unwrap_or(preset.borders.country),
            region: self.borders.region.unwrap_or(preset.borders.region),
            county: self.borders.county.unwrap_or(preset.borders.county),
            locality: self.borders.locality.unwrap_or(preset.borders.locality),
        };
        Ok(Resolved {
            preset: preset.name.clone(),
            dark: preset.dark,
            colors,
            // A width below zero or above a thumb's breadth is a mistake, not a look.
            border_width: self.border_width.unwrap_or(preset.border_width).clamp(0.0, 10.0),
            borders,
            labels: self.labels.unwrap_or(preset.labels),
        })
    }
}

impl ColorOverrides {
    pub fn is_empty(&self) -> bool {
        *self == ColorOverrides::default()
    }
}

impl BorderOverrides {
    pub fn is_empty(&self) -> bool {
        *self == BorderOverrides::default()
    }
}

/// `#rrggbb` or `#rrggbbaa`, lower or upper case. MapLibre would accept
/// names and `rgb()` too, but one form keeps a stored look portable and a
/// typo visible.
pub fn check_color(value: &str) -> Result<(), Error> {
    let hex = value.strip_prefix('#').ok_or_else(|| Error::Color(value.to_owned()))?;
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(Error::Color(value.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_presets_load_and_the_default_is_light() {
        let names: Vec<&str> = presets().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["light", "dark", "paper", "forest", "blueprint"]);
        assert_eq!(Look::default().preset, "light");
        assert!(preset("dark").unwrap().dark);
        assert!(preset("nothing").is_none());
    }

    #[test]
    fn a_look_is_the_preset_with_its_changes_on_top() {
        let look = Look::from_json(r##"{"preset":"dark","colors":{"water":"#000080"},"borders":{"county":true},"border_width":2.5,"labels":false}"##).unwrap();
        let r = look.resolve().unwrap();
        assert_eq!(r.colors.water, "#000080");
        assert_eq!(r.colors.land, preset("dark").unwrap().colors.land);
        assert_eq!(r.borders, Borders { country: true, region: true, county: true, locality: false });
        assert_eq!(r.border_width, 2.5);
        assert!(!r.labels);
        assert!(r.dark);
    }

    #[test]
    fn a_look_serialises_only_what_it_changes() {
        let look = Look::default();
        assert_eq!(look.to_json(), "{\n  \"preset\": \"light\"\n}");
        let mut look = Look::preset("paper");
        look.colors.roads = Some("#ffffff".into());
        look.borders.locality = Some(true);
        let json = look.to_json();
        assert!(json.contains("\"roads\": \"#ffffff\""));
        assert!(json.contains("\"locality\": true"));
        assert!(!json.contains("\"land\""));
        assert_eq!(Look::from_json(&json).unwrap(), look);
    }

    #[test]
    fn mistakes_are_refused() {
        assert!(matches!(Look::preset("neon").resolve(), Err(Error::UnknownPreset(_))));
        let mut look = Look::default();
        look.colors.land = Some("red".into());
        assert!(matches!(look.resolve(), Err(Error::Color(_))));
        look.colors.land = Some("#12345".into());
        assert!(matches!(look.resolve(), Err(Error::Color(_))));
        look.colors.land = Some("#AABBCCDD".into());
        assert!(look.resolve().is_ok());
        let look = Look { border_width: Some(100.0), ..Look::default() };
        assert_eq!(look.resolve().unwrap().border_width, 10.0);
    }
}
