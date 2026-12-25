//! The object keys under the bucket, the contract every client has built in.
//! Additions only, for good: a shipped app cannot be redeployed.

use crate::{Cell, Shard};

/// The prefix everything of the map lives under.
pub const PREFIX: &str = "tiles";

/// `tiles/current.json`: which build is in use. Moved last by a publish.
pub fn current() -> String {
    format!("{PREFIX}/current.json")
}

/// `tiles/<build>/manifest.json`: the build's shape and its `world`.
pub fn manifest(build: &str) -> String {
    format!("{PREFIX}/{build}/manifest.json")
}

/// `tiles/<build>/manifest/<x>/<y>.json`: one shard's 64 cells.
pub fn shard(build: &str, shard: Shard) -> String {
    format!("{PREFIX}/{build}/manifest/{}/{}.json", shard.x, shard.y)
}

/// `tiles/<build>/world.pmtiles`: zooms 0 to 6 of the planet.
pub fn world(build: &str) -> String {
    format!("{PREFIX}/{build}/world.pmtiles")
}

/// `tiles/<build>/cells/<x>/<y>.pmtiles`: one cell, zooms 7 to 15.
pub fn cell(build: &str, cell: Cell) -> String {
    format!("{PREFIX}/{build}/cells/{}/{}.pmtiles", cell.x, cell.y)
}

/// `tiles/<build>/`: everything of one build, for a prune.
pub fn build_prefix(build: &str) -> String {
    format!("{PREFIX}/{build}/")
}

/// The prefix the regions layer lives under, beside `tiles/`. Its own
/// tree, since it is made at build from other data and changes on another
/// clock than a planet build.
pub const REGIONS_PREFIX: &str = "regions";

/// `regions/current.json`: which regions archive is in use. Written after
/// the archive it names.
pub fn regions_current() -> String {
    format!("{REGIONS_PREFIX}/current.json")
}

/// `regions/<version>.pmtiles`: countries and provinces as polygons, zooms
/// 0 to 7. The version is the start of the archive's hash, so a changed
/// archive is a new object and never replaces bytes a browser is reading
/// by range.
pub fn regions_archive(version: &str) -> String {
    format!("{REGIONS_PREFIX}/{version}.pmtiles")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_are_the_plans() {
        assert_eq!(current(), "tiles/current.json");
        assert_eq!(manifest("20261106"), "tiles/20261106/manifest.json");
        assert_eq!(shard("20261106", Shard { x: 32, y: 21 }), "tiles/20261106/manifest/32/21.json");
        assert_eq!(world("20261106"), "tiles/20261106/world.pmtiles");
        assert_eq!(cell("20261106", Cell { x: 262, y: 168 }), "tiles/20261106/cells/262/168.pmtiles");
        assert_eq!(build_prefix("20261106"), "tiles/20261106/");
    }

    #[test]
    fn the_regions_have_a_tree_of_their_own() {
        assert_eq!(regions_current(), "regions/current.json");
        assert_eq!(regions_archive("0123456789abcdef"), "regions/0123456789abcdef.pmtiles");
    }
}
