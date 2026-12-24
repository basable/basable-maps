//! A look: a preset plus what the person changed. Data, kept wherever the
//! using project keeps a setting; it costs no tiles and no server, because
//! the tiles are drawn on the device from the style the look becomes.

use std::collections::BTreeMap;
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

/// Which regions a look fills: whole countries, or their provinces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RegionLevel {
    Country,
    Region,
}

impl RegionLevel {
    /// The value of a feature's `level` property in the regions tiles.
    pub fn as_str(self) -> &'static str {
        match self {
            RegionLevel::Country => "country",
            RegionLevel::Region => "region",
        }
    }
}

/// Regions filled with colour: every country or province from a palette,
/// neighbours never alike, and the ones picked out in a colour of their
/// own. The tiles say only a colour number per region; which colour that
/// is, is this look's, so two people draw the same tiles differently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Regions {
    pub level: RegionLevel,
    /// The palette, indexed by a region's colour number modulo its length.
    /// As long as the regions pointer's `colors`, no two neighbours match.
    pub colors: Vec<String>,
    /// How opaque the fill is, 0 to 1; left out, 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// Regions with a colour of their own, by `id` (`"NL"`, `"NL-NH"`):
    /// the countries someone visited. Ordered, so the same look gives the
    /// same style.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub picked: BTreeMap<String, String>,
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
    /// Left out, the map has no regions layer and asks for no regions tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<Regions>,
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
    pub regions: Option<ResolvedRegions>,
}

/// A look's regions with every choice made and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedRegions {
    pub level: RegionLevel,
    /// At least one colour.
    pub colors: Vec<String>,
    pub opacity: f64,
    pub picked: BTreeMap<String, String>,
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
            regions: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Look, Error> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a look serialises")
    }

    /// The preset with this look's changes on top. Fails on a preset the
    /// crate does not carry, a colour that is not `#rrggbb`/`#rrggbbaa`, or
    /// regions with no palette.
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
            regions: self.regions.as_ref().map(Regions::resolve).transpose()?,
        })
    }
}

impl Regions {
    fn resolve(&self) -> Result<ResolvedRegions, Error> {
        if self.colors.is_empty() {
            return Err(Error::Palette);
        }
        for color in self.colors.iter().chain(self.picked.values()) {
            check_color(color)?;
        }
        // Outside 0 to 1 is a mistake, not a look; JSON cannot say NaN, but
        // a caller building the look in code can.
        let opacity = self.opacity.filter(|o| o.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0);
        Ok(ResolvedRegions { level: self.level, colors: self.colors.clone(), opacity, picked: self.picked.clone() })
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

    #[test]
    fn regions_are_left_out_until_a_look_asks_for_them() {
        assert_eq!(Look::default().resolve().unwrap().regions, None);
        let json = r##"{"preset":"light","regions":{"level":"country","colors":["#e8c1a0","#f4d6a0"],"picked":{"NL":"#ff6600","BE":"#000000"}}}"##;
        let look = Look::from_json(json).unwrap();
        let regions = look.resolve().unwrap().regions.unwrap();
        assert_eq!(regions.level, RegionLevel::Country);
        assert_eq!(regions.colors, ["#e8c1a0", "#f4d6a0"]);
        assert_eq!(regions.opacity, 1.0);
        // By id, whatever order the document had them in.
        assert_eq!(regions.picked.keys().collect::<Vec<_>>(), ["BE", "NL"]);
        // Only what is set is written: no opacity here, no picks there.
        let written = look.to_json();
        assert!(!written.contains("opacity"));
        assert_eq!(Look::from_json(&written).unwrap(), look);
        let plain = Look::from_json(r##"{"preset":"dark","regions":{"level":"region","colors":["#112233"],"opacity":0.4}}"##).unwrap();
        assert!(!plain.to_json().contains("picked"));
        assert_eq!(plain.resolve().unwrap().regions.unwrap().opacity, 0.4);
        assert_eq!(plain.regions.as_ref().unwrap().level.as_str(), "region");
    }

    #[test]
    fn regions_mistakes_are_refused() {
        let regions = |colors: &[&str], opacity: Option<f64>| Look {
            regions: Some(Regions {
                level: RegionLevel::Country,
                colors: colors.iter().map(|c| (*c).to_owned()).collect(),
                opacity,
                picked: BTreeMap::new(),
            }),
            ..Look::default()
        };
        assert!(matches!(regions(&[], None).resolve(), Err(Error::Palette)));
        assert!(matches!(regions(&["#fff"], None).resolve(), Err(Error::Color(_))));
        assert_eq!(regions(&["#ffffff"], Some(7.0)).resolve().unwrap().regions.unwrap().opacity, 1.0);
        assert_eq!(regions(&["#ffffff"], Some(-1.0)).resolve().unwrap().regions.unwrap().opacity, 0.0);
        assert_eq!(regions(&["#ffffff"], Some(f64::NAN)).resolve().unwrap().regions.unwrap().opacity, 1.0);
        let mut look = regions(&["#ffffff"], None);
        look.regions.as_mut().unwrap().picked.insert("NL".into(), "orange".into());
        assert!(matches!(look.resolve(), Err(Error::Color(_))));
        assert!(Look::from_json(r##"{"preset":"light","regions":{"level":"county","colors":["#ffffff"]}}"##).is_err());
    }
}
