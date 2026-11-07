//! basable-maps: the world's map as files, drawn and styled on the device.
//!
//! What must be the same on every client lives here: the cell arithmetic
//! (which archive holds a tile), the manifest documents, a tile lookup over
//! the `pmtiles` crate's byte-range backends, and a look turned into a
//! MapLibre style document. Nothing here talks to a network: the caller
//! brings a file, a memory buffer or a range-reading source.
//!
//! The archive layout under the bucket's `tiles/` prefix:
//!
//! ```text
//! tiles/current.json                     { "build": "<build>" }
//! tiles/<build>/manifest.json            the build's shape and `world`
//! tiles/<build>/manifest/<x>/<y>.json    one zoom-6 tile's 64 cells: bytes, sha256
//! tiles/<build>/world.pmtiles            zooms 0 to 6, the planet
//! tiles/<build>/cells/<x>/<y>.pmtiles    one zoom-9 cell, zooms 7 to 14
//! ```

pub mod cell;
pub mod keys;
pub mod look;
pub mod lookup;
pub mod manifest;
pub mod style;
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub mod wasm;

mod error;

pub use cell::{Bounds, CELL_MAX_ZOOM, CELL_MIN_ZOOM, CELL_ZOOM, Cell, SHARD_ZOOM, Shard, TileSpan, WORLD_MAX_ZOOM, WORLD_MIN_ZOOM};
pub use error::Error;
pub use look::{Borders, Colors, Look, Preset};
pub use lookup::{Archives, Tiles};
#[cfg(feature = "async")]
pub use lookup::{AsyncArchives, AsyncTiles};
pub use manifest::{Archive, CellEntry, Current, Manifest, SCHEMA, ShardDocument};
pub use style::{ATTRIBUTION, TILE_URL, style_for, style_with_tiles};

/// The tile schema every build is cut from. A new major version of the
/// basemap renames layers, so it would be a new tree beside this one.
pub const BASEMAP: &str = "protomaps-v4";
