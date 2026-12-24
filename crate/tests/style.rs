//! Two looks' style documents, frozen: the same look must give the same
//! document on the host, in wasm and in a phone build, and a second
//! renderer reads these files to agree with MapLibre. `golden/default.json`
//! is the default look's; `golden/regions.json` a look that fills
//! countries from a palette with two picked out. Regenerate them on
//! purpose with `UPDATE_GOLDEN=1 cargo test --test style`, and read the
//! diff.

use basable_maps::{Look, style_for};

const MAPS: &str = "https://maps.example";

const GOLDEN: &str = include_str!("golden/default.json");
const GOLDEN_REGIONS: &str = include_str!("golden/regions.json");

/// The look behind `golden/regions.json`: six colours, which is what a
/// palette needs for no two neighbours to match, an opacity, and two
/// countries picked.
const REGIONS_LOOK: &str = r##"{
  "preset": "light",
  "regions": {
    "level": "country",
    "colors": ["#e8c1a0", "#f4d6a0", "#b8d8be", "#a9cbe3", "#d7b5d8", "#f2b5a7"],
    "opacity": 0.85,
    "picked": { "NL": "#ff6600", "JP": "#bc002d" }
  }
}"##;

fn check(look: &Look, golden: &str, file: &str) {
    let style = serde_json::to_string_pretty(&style_for(look, MAPS).unwrap()).unwrap() + "\n";
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        // Under cargo only: Bazel's tests have no manifest directory to write to.
        std::fs::write(format!("{}/tests/golden/{file}", env!("CARGO_MANIFEST_DIR")), &style).unwrap();
        panic!("tests/golden/{file} regenerated; run the test again without UPDATE_GOLDEN");
    }
    assert_eq!(style, golden, "the style behind {file} changed; UPDATE_GOLDEN=1 cargo test --test style regenerates it");
}

#[test]
fn the_default_look_gives_the_golden_style() {
    check(&Look::default(), GOLDEN, "default.json");
}

#[test]
fn a_look_with_regions_gives_the_golden_style() {
    check(&Look::from_json(REGIONS_LOOK).unwrap(), GOLDEN_REGIONS, "regions.json");
}

#[test]
fn the_golden_style_is_what_the_look_says() {
    let golden: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(golden["version"], 8);
    assert_eq!(golden["metadata"]["basable-maps:look"]["preset"], "light");
    assert_eq!(golden["glyphs"], format!("{MAPS}/fonts/{{fontstack}}/{{range}}.pbf"));
}

#[test]
fn the_regions_golden_is_the_default_with_one_source_and_one_layer_more() {
    let plain: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    let mut golden: serde_json::Value = serde_json::from_str(GOLDEN_REGIONS).unwrap();
    assert_eq!(golden["metadata"]["basable-maps:look"]["regions"]["picked"]["NL"], "#ff6600");
    assert!(golden["sources"].as_object_mut().unwrap().remove("regions").is_some());
    let layers = golden["layers"].as_array_mut().unwrap();
    let at = layers.iter().position(|l| l["id"] == "regions").unwrap();
    layers.remove(at);
    golden["metadata"] = plain["metadata"].clone();
    assert_eq!(golden, plain);
}
