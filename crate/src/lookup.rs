//! The tile lookup: a zoom, a column and a row answered with the tile's
//! bytes from `world` below the cell zoom and from the right cell above it.
//!
//! The caller brings the archives as `pmtiles` backends, over whatever it
//! has: `bytes::Bytes` for a buffer in memory, `std::fs::File` for a kept
//! cell, or its own type over a range-reading HTTP source. The lookup opens
//! each archive once and keeps its directories.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use pmtiles::{HashMapCache, PmTilesReader, SyncBackend, TileCoord};

use crate::{CELL_MAX_ZOOM, Cell, Error, WORLD_MAX_ZOOM};

/// Where the archives come from. `world` is always there; a cell is `None`
/// when the build has no archive for it (nothing there: the map is
/// `world`'s) or the device does not keep it.
pub trait Archives {
    type Backend: SyncBackend + Send + Sync;

    fn world(&self) -> Result<Self::Backend, Error>;
    fn cell(&self, cell: Cell) -> Result<Option<Self::Backend>, Error>;
}

type Reader<B> = PmTilesReader<B, HashMapCache>;
// Opened cells, and the cells known to be absent (`None`), so a missing
// cell costs one question, not one per tile.
type Cells<B> = Mutex<HashMap<Cell, Option<Arc<Reader<B>>>>>;

/// The lookup over synchronous backends.
pub struct Tiles<A: Archives> {
    archives: A,
    world: Reader<A::Backend>,
    cells: Cells<A::Backend>,
}

impl<A: Archives> Tiles<A> {
    /// Opens `world`; cells are opened as tiles ask for them.
    pub fn open(archives: A) -> Result<Tiles<A>, Error> {
        let world = PmTilesReader::try_from_source_and_cache(archives.world()?, HashMapCache::default())?;
        Ok(Tiles { archives, world, cells: Mutex::new(HashMap::new()) })
    }

    /// The bytes of a tile as the archive stores them (gzip, for the
    /// basemap's tiles), or `None` where no archive holds it. Above the
    /// cell zoom range the answer is `None`: MapLibre overzooms from 14.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
        self.find(z, x, y, |reader, coord| reader.get_tile(coord))
    }

    /// The bytes of a tile decompressed: what a renderer parses. A shell
    /// that hands MapLibre tile bytes itself, instead of letting a browser
    /// decode a `Content-Encoding`, wants this one.
    pub fn tile_decompressed(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
        self.find(z, x, y, |reader, coord| reader.get_tile_decompressed(coord))
    }

    /// Forgets a cell's reader, for a device that dropped or replaced it.
    pub fn forget(&self, cell: Cell) {
        self.cells.lock().expect("lookup lock").remove(&cell);
    }

    /// The archives the lookup was opened with.
    pub fn archives(&self) -> &A {
        &self.archives
    }

    fn find(
        &self,
        z: u8,
        x: u32,
        y: u32,
        get: impl Fn(&Reader<A::Backend>, TileCoord) -> Result<Option<Bytes>, pmtiles::PmtError>,
    ) -> Result<Option<Bytes>, Error> {
        let coord = TileCoord::new(z, x, y).map_err(|_| Error::Coordinate { z, x, y })?;
        if z <= WORLD_MAX_ZOOM {
            return Ok(get(&self.world, coord)?);
        }
        if z > CELL_MAX_ZOOM {
            return Ok(None);
        }
        for cell in Cell::holding(z, x, y) {
            if let Some(reader) = self.cell_reader(cell)? {
                return Ok(get(&reader, coord)?);
            }
        }
        Ok(None)
    }

    fn cell_reader(&self, cell: Cell) -> Result<Option<Arc<Reader<A::Backend>>>, Error> {
        if let Some(known) = self.cells.lock().expect("lookup lock").get(&cell) {
            return Ok(known.clone());
        }
        let reader = match self.archives.cell(cell)? {
            Some(backend) => Some(Arc::new(PmTilesReader::try_from_source_and_cache(backend, HashMapCache::default())?)),
            None => None,
        };
        self.cells.lock().expect("lookup lock").insert(cell, reader.clone());
        Ok(reader)
    }
}

#[cfg(feature = "async")]
pub use asynchronous::{AsyncArchives, AsyncTiles, Blocking};

#[cfg(feature = "async")]
mod asynchronous {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use bytes::Bytes;
    use pmtiles::{AsyncBackend, AsyncPmTilesReader, BackendResponse, HashMapCache, PmtResult, SyncBackend, TileCoord};

    use crate::{CELL_MAX_ZOOM, Cell, Error, WORLD_MAX_ZOOM};

    /// A synchronous backend run as an asynchronous one: each read is done
    /// before its future is returned. For a caller that mixes kept files
    /// with a network source behind one async lookup.
    pub struct Blocking<B>(pub B);

    impl<B: SyncBackend + Sync + Send> AsyncBackend for Blocking<B> {
        fn read(&self, offset: u64, length: usize) -> impl std::future::Future<Output = PmtResult<BackendResponse>> + Send {
            std::future::ready(self.0.read(offset, length))
        }
    }

    /// [`super::Archives`] for a caller whose reads are futures. The
    /// futures need not be `Send`: a browser's are not.
    #[allow(async_fn_in_trait)]
    pub trait AsyncArchives {
        type Backend: AsyncBackend + Send + Sync;

        async fn world(&self) -> Result<Self::Backend, Error>;
        async fn cell(&self, cell: Cell) -> Result<Option<Self::Backend>, Error>;
    }

    type Reader<B> = AsyncPmTilesReader<B, HashMapCache>;
    type Cells<B> = Mutex<HashMap<Cell, Option<Arc<Reader<B>>>>>;

    /// The lookup over asynchronous backends.
    pub struct AsyncTiles<A: AsyncArchives> {
        archives: A,
        world: Arc<Reader<A::Backend>>,
        cells: Cells<A::Backend>,
    }

    impl<A: AsyncArchives> AsyncTiles<A> {
        pub async fn open(archives: A) -> Result<AsyncTiles<A>, Error> {
            let backend = archives.world().await?;
            let world = AsyncPmTilesReader::try_from_source_and_cache(backend, HashMapCache::default()).await?;
            Ok(AsyncTiles { archives, world: Arc::new(world), cells: Mutex::new(HashMap::new()) })
        }

        /// The bytes of a tile as the archive stores them; see [`super::Tiles::tile`].
        pub async fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
            let Some((reader, coord)) = self.locate(z, x, y).await? else {
                return Ok(None);
            };
            Ok(reader.get_tile(coord).await?)
        }

        /// The bytes of a tile decompressed; see [`super::Tiles::tile_decompressed`].
        pub async fn tile_decompressed(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, Error> {
            let Some((reader, coord)) = self.locate(z, x, y).await? else {
                return Ok(None);
            };
            Ok(reader.get_tile_decompressed(coord).await?)
        }

        // The reader that holds a tile, if any: `world` or the first present
        // cell under it.
        async fn locate(&self, z: u8, x: u32, y: u32) -> Result<Option<(Arc<Reader<A::Backend>>, TileCoord)>, Error> {
            let coord = TileCoord::new(z, x, y).map_err(|_| Error::Coordinate { z, x, y })?;
            if z <= WORLD_MAX_ZOOM {
                return Ok(Some((Arc::clone(&self.world), coord)));
            }
            if z > CELL_MAX_ZOOM {
                return Ok(None);
            }
            for cell in Cell::holding(z, x, y) {
                if let Some(reader) = self.cell_reader(cell).await? {
                    return Ok(Some((reader, coord)));
                }
            }
            Ok(None)
        }

        pub fn forget(&self, cell: Cell) {
            self.cells.lock().expect("lookup lock").remove(&cell);
        }

        pub fn archives(&self) -> &A {
            &self.archives
        }

        async fn cell_reader(&self, cell: Cell) -> Result<Option<Arc<Reader<A::Backend>>>, Error> {
            // The lock is taken and dropped around the await, never across it.
            let known = self.cells.lock().expect("lookup lock").get(&cell).cloned();
            if let Some(known) = known {
                return Ok(known);
            }
            let reader = match self.archives.cell(cell).await? {
                Some(backend) => {
                    Some(Arc::new(AsyncPmTilesReader::try_from_source_and_cache(backend, HashMapCache::default()).await?))
                }
                None => None,
            };
            self.cells.lock().expect("lookup lock").insert(cell, reader.clone());
            Ok(reader)
        }
    }
}
