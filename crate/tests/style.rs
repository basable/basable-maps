//! The default look's style document, frozen: the same look must give the
//! same document on the host, in wasm and in a phone build. Regenerate
//! `golden/default.json` on purpose with
//! `UPDATE_GOLDEN=1 cargo test --test style`, and read the diff.

use basable_maps::{Look, style_for};

const MAPS: &str = "https://maps.example";

const GOLDEN: &str = include_str!("golden/default.json");

#[test]
fn the_default_look_gives_the_golden_style() {
    let style = serde_json::to_string_pretty(&style_for(&Look::default(), MAPS).unwrap()).unwrap() + "\n";
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        // Under cargo only: Bazel's tests have no manifest directory to write to.
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/default.json"), &style).unwrap();
        panic!("tests/golden/default.json regenerated; run the test again without UPDATE_GOLDEN");
    }
    assert_eq!(style, GOLDEN, "the default style changed; UPDATE_GOLDEN=1 cargo test --test style regenerates it");
}

#[test]
fn the_golden_style_is_what_the_look_says() {
    let golden: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(golden["version"], 8);
    assert_eq!(golden["metadata"]["basable-maps:look"]["preset"], "light");
    assert_eq!(golden["glyphs"], format!("{MAPS}/fonts/{{fontstack}}/{{range}}.pbf"));
}
