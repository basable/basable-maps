//! The regions layer: countries and provinces as polygons, so a client can
//! fill each one with a colour of its own. The basemap holds borders only
//! as lines; this is a second, small archive beside it, made at build from
//! Natural Earth (`assets/src/regions`), read the same way: by range,
//! through a `pmtiles` backend the caller brings.
//!
//! One vector layer, [`REGIONS_LAYER`], whose features carry `level`
//! (`"country"` or `"region"`), `id`, `name`, `color` and, for a region,
//! `country`. `color` is a number no neighbour of the same level shares, so
//! a palette indexed by it never paints two neighbours alike: the look
//! picks the palette (`look::Regions`), the style does the indexing
//! (`style.rs`), and nothing is coloured on a server.
//!
//! The lookup is one archive, not a grid: zooms 0 to [`REGIONS_MAX_ZOOM`]
//! of the planet are a few megabytes, and a renderer overzooms above that.

use bytes::Bytes;
use pmtiles::{HashMapCache, PmTilesReader, SyncBackend, TileCoord};

use crate::Error;

/// The lowest zoom the regions archive holds.
pub const REGIONS_MIN_ZOOM: u8 = 0;

/// The highest zoom the regions archive holds. Natural Earth's 1:10m
/// linework has no more detail than a zoom-7 tile can carry, so a deeper
/// tile would be the same line again; the style's source says this zoom
/// and the renderer overzooms.
pub const REGIONS_MAX_ZOOM: u8 = 7;

/// The lowest zoom with provinces. Below it a province is a few pixels and
/// the tiles would carry thousands of them for nothing.
pub const REGIONS_PROVINCE_MIN_ZOOM: u8 = 3;

/// The one vector layer inside a regions tile.
pub const REGIONS_LAYER: &str = "regions";

/// The levels a feature's `level` property names, coarsest first.
pub const REGIONS_LEVELS: [&str; 2] = ["country", "region"];

/// Where the polygons come from, as the pointer document says it.
pub const REGIONS_DATA: &str = "Natural Earth 5.1.2";

/// The regions archive over a synchronous backend.
pub struct RegionTiles<B> {
    reader: PmTilesReader<B, HashMapCache>,
}

impl<B: SyncBackend + Send + Sync> RegionTiles<B> {
    /// Opens the archive: its header and root directory are read once.
    pub fn open(backend: B) -> Result<RegionTiles<B>, Error> {
        Ok(RegionTiles { reader: PmTilesReader::try_from_source_and_cache(backend, HashMapCache::default())? })
    }

    /// The bytes of a tile as the archive stores them (gzip), or `None`
    /// where there is no land. Above [`REGIONS_MAX_ZOOM`] the answer is
    /// `None` without a read: the renderer overzooms from there.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
        match coord(z, x, y)? {
            Some(coord) => Ok(self.reader.get_tile(coord)?),
            None => Ok(None),
        }
    }

    /// The bytes of a tile decompressed: what a renderer parses.
    pub fn tile_decompressed(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
        match coord(z, x, y)? {
            Some(coord) => Ok(self.reader.get_tile_decompressed(coord)?),
            None => Ok(None),
        }
    }
}

// A tile's coordinate if the archive can hold it: `None` above the top
// zoom, an error for a column or row outside its zoom.
fn coord(z: u8, x: u32, y: u32) -> Result<Option<TileCoord>, Error> {
    let coord = TileCoord::new(z, x, y).map_err(|_| Error::Coordinate { z, x, y })?;
    Ok((z <= REGIONS_MAX_ZOOM).then_some(coord))
}

#[cfg(feature = "async")]
pub use asynchronous::AsyncRegionTiles;

#[cfg(feature = "async")]
mod asynchronous {
    use bytes::Bytes;
    use pmtiles::{AsyncBackend, AsyncPmTilesReader, HashMapCache};

    use super::coord;
    use crate::Error;

    /// The regions archive over an asynchronous backend: a browser's
    /// range reads, an HTTP client's.
    pub struct AsyncRegionTiles<B> {
        reader: AsyncPmTilesReader<B, HashMapCache>,
    }

    impl<B: AsyncBackend + Send + Sync> AsyncRegionTiles<B> {
        pub async fn open(backend: B) -> Result<AsyncRegionTiles<B>, Error> {
            Ok(AsyncRegionTiles { reader: AsyncPmTilesReader::try_from_source_and_cache(backend, HashMapCache::default()).await? })
        }

        /// The bytes of a tile as the archive stores them; see [`super::RegionTiles::tile`].
        pub async fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
            match coord(z, x, y)? {
                Some(coord) => Ok(self.reader.get_tile(coord).await?),
                None => Ok(None),
            }
        }

        /// The bytes of a tile decompressed; see [`super::RegionTiles::tile_decompressed`].
        pub async fn tile_decompressed(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
            match coord(z, x, y)? {
                Some(coord) => Ok(self.reader.get_tile_decompressed(coord).await?),
                None => Ok(None),
            }
        }
    }
}
