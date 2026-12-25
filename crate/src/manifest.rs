//! The manifest documents: what a build is shaped like, what `world` and
//! each cell weigh and hash, which build is current, and which regions
//! archive is. JSON, additions only: a shipped app reads these for good.

use serde::{Deserialize, Serialize};

use crate::regions::{REGIONS_DATA, REGIONS_LEVELS, REGIONS_MAX_ZOOM, REGIONS_MIN_ZOOM};
use crate::{BASEMAP, CELL_MAX_ZOOM, CELL_MIN_ZOOM, CELL_ZOOM, Error, SHARD_ZOOM, Shard, WORLD_MAX_ZOOM, WORLD_MIN_ZOOM};

/// The version of these documents. Bumped only for a change a reader of
/// the previous version could misread; a new field is not one.
pub const SCHEMA: u32 = 1;

/// An archive's size and content hash, so a client knows what a fetch
/// costs before it starts and checks the bytes before it draws from them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archive {
    pub bytes: u64,
    /// Lower-case hex of the SHA-256 of the archive.
    pub sha256: String,
}

/// A range of zooms, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoomRange {
    pub min: u8,
    pub max: u8,
}

/// `tiles/<build>/manifest.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    /// The planet build the tiles come from, `YYYYMMDD`.
    pub build: String,
    /// The tile schema, `protomaps-v4`.
    pub basemap: String,
    /// What every map drawn from these tiles must say.
    pub attribution: String,
    pub cell_zoom: u8,
    /// The zooms a cell archive holds.
    pub cell_zooms: ZoomRange,
    /// The zooms the `world` archive holds.
    pub world_zooms: ZoomRange,
    /// The zoom of the manifest's shards.
    pub shard_zoom: u8,
    pub world: Archive,
    /// How many cells the build has archives for.
    pub cells: u64,
}

impl Manifest {
    /// A manifest for a build, with the grid's constants filled in.
    pub fn new(build: impl Into<String>, world: Archive, cells: u64) -> Manifest {
        Manifest {
            schema: SCHEMA,
            build: build.into(),
            basemap: BASEMAP.to_owned(),
            attribution: crate::ATTRIBUTION.to_owned(),
            cell_zoom: CELL_ZOOM,
            cell_zooms: ZoomRange { min: CELL_MIN_ZOOM, max: CELL_MAX_ZOOM },
            world_zooms: ZoomRange { min: WORLD_MIN_ZOOM, max: WORLD_MAX_ZOOM },
            shard_zoom: SHARD_ZOOM,
            world,
            cells,
        }
    }

    pub fn from_json(json: &[u8]) -> Result<Manifest, Error> {
        Ok(serde_json::from_slice(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a manifest serialises")
    }
}

/// One cell's line in a shard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellEntry {
    pub x: u32,
    pub y: u32,
    pub bytes: u64,
    pub sha256: String,
}

/// `tiles/<build>/manifest/<x>/<y>.json`: the cells of one zoom-6 tile that
/// have an archive. A cell not listed holds nothing, and the map there is
/// `world`'s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShardDocument {
    pub schema: u32,
    pub build: String,
    pub shard: Shard,
    pub cells: Vec<CellEntry>,
}

impl ShardDocument {
    pub fn new(build: impl Into<String>, shard: Shard, mut cells: Vec<CellEntry>) -> ShardDocument {
        // Row by row, so two runs over the same bucket write the same bytes.
        cells.sort_by_key(|c| (c.y, c.x));
        ShardDocument { schema: SCHEMA, build: build.into(), shard, cells }
    }

    /// The entry of a cell, if the shard lists it.
    pub fn cell(&self, x: u32, y: u32) -> Option<&CellEntry> {
        self.cells.iter().find(|c| c.x == x && c.y == y)
    }

    pub fn from_json(json: &[u8]) -> Result<ShardDocument, Error> {
        Ok(serde_json::from_slice(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a shard serialises")
    }
}

/// `tiles/current.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Current {
    pub build: String,
    /// The build before this one, which stays until the next publish so a
    /// client that read the old pointer finishes on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

impl Current {
    pub fn from_json(json: &[u8]) -> Result<Current, Error> {
        Ok(serde_json::from_slice(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a pointer serialises")
    }
}

/// How many hex characters of the archive's hash name it in the bucket.
/// Sixteen (64 bits) is far past any chance of two archives sharing a name
/// and short enough to read in a log line.
pub const REGIONS_VERSION_LEN: usize = 16;

/// `regions/current.json`: which regions archive is in use and what it
/// holds. Written after the archive it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionsCurrent {
    pub schema: u32,
    /// The archive's name under `regions/`: the start of its SHA-256.
    pub version: String,
    pub archive: Archive,
    /// The zooms the archive holds; a renderer overzooms above `max`.
    pub zooms: ZoomRange,
    /// What a feature's `level` can say, coarsest first.
    pub levels: Vec<String>,
    /// How many colour numbers the features carry (`color` is below this).
    /// A palette of at least this many colours never paints two neighbours
    /// alike; a shorter one wraps and may.
    pub colors: u32,
    /// Where the polygons come from.
    pub source: String,
    /// The version before this one, which stays until the next change so a
    /// client that read the old pointer finishes on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

impl RegionsCurrent {
    /// The pointer for an archive, named by its hash, with the layer's
    /// constants filled in.
    pub fn new(archive: Archive, colors: u32) -> RegionsCurrent {
        RegionsCurrent {
            schema: SCHEMA,
            version: archive.sha256.chars().take(REGIONS_VERSION_LEN).collect(),
            archive,
            zooms: ZoomRange { min: REGIONS_MIN_ZOOM, max: REGIONS_MAX_ZOOM },
            levels: REGIONS_LEVELS.iter().map(|level| (*level).to_owned()).collect(),
            colors,
            source: REGIONS_DATA.to_owned(),
            previous: None,
        }
    }

    pub fn from_json(json: &[u8]) -> Result<RegionsCurrent, Error> {
        Ok(serde_json::from_slice(json)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a pointer serialises")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_round_trips_with_the_grids_constants() {
        let m = Manifest::new("20261106", Archive { bytes: 45_000_000, sha256: "ab".repeat(32) }, 262_144);
        let json = m.to_json();
        assert!(json.contains("\"cell_zoom\": 9"));
        assert!(json.contains("\"attribution\": \"© OpenStreetMap\""));
        assert!(json.contains("\"basemap\": \"protomaps-v4\""));
        assert_eq!(Manifest::from_json(json.as_bytes()).unwrap(), m);
        assert_eq!(m.cell_zooms, ZoomRange { min: 7, max: 15 });
        assert_eq!(m.world_zooms, ZoomRange { min: 0, max: 6 });
    }

    #[test]
    fn a_shard_lists_its_cells_in_order() {
        let shard = ShardDocument::new(
            "20261106",
            Shard { x: 32, y: 21 },
            vec![
                CellEntry { x: 263, y: 169, bytes: 10, sha256: "b".repeat(64) },
                CellEntry { x: 262, y: 168, bytes: 35_000_000, sha256: "a".repeat(64) },
            ],
        );
        assert_eq!(shard.cells[0].x, 262);
        assert_eq!(shard.cell(263, 169).unwrap().bytes, 10);
        assert!(shard.cell(0, 0).is_none());
        let back = ShardDocument::from_json(shard.to_json().as_bytes()).unwrap();
        assert_eq!(back, shard);
    }

    #[test]
    fn the_pointer_names_the_build_and_the_one_before() {
        let c = Current::from_json(br#"{"build":"20261106"}"#).unwrap();
        assert_eq!(c.build, "20261106");
        assert_eq!(c.previous, None);
        let c = Current { build: "20261206".into(), previous: Some("20261106".into()) };
        assert!(c.to_json().contains("\"previous\": \"20261106\""));
    }

    #[test]
    fn the_regions_pointer_names_the_archive_by_its_hash() {
        let hash = "0123456789abcdef".repeat(4);
        let r = RegionsCurrent::new(Archive { bytes: 9_000_000, sha256: hash.clone() }, 6);
        assert_eq!(r.version, "0123456789abcdef");
        assert_eq!(r.zooms, ZoomRange { min: 0, max: 7 });
        assert_eq!(r.levels, ["country", "region"]);
        let json = r.to_json();
        assert!(json.contains("\"source\": \"Natural Earth 5.1.2\""));
        assert!(json.contains("\"colors\": 6"));
        assert!(!json.contains("previous"));
        assert_eq!(RegionsCurrent::from_json(json.as_bytes()).unwrap(), r);
        let r = RegionsCurrent { previous: Some("fedcba9876543210".into()), ..r };
        assert_eq!(RegionsCurrent::from_json(r.to_json().as_bytes()).unwrap().previous.as_deref(), Some("fedcba9876543210"));
    }

    #[test]
    fn an_unknown_field_is_an_addition_not_an_error() {
        let json = br#"{"build":"20261106","next":"20261206"}"#;
        assert_eq!(Current::from_json(json).unwrap().build, "20261106");
    }
}
