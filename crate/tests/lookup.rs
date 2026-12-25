//! The lookup over the fixture through memory sources: `world` answers the
//! zooms below the cell zoom, the right cell the ones above it, and a cell
//! that is not there answers nothing.

mod common;

use std::cell::Cell as Counter;

use basable_maps::{Archives, Cell, Error, RegionTiles, Tiles};
use bytes::Bytes;
use common::{AMSTERDAM, Fixture, NEIGHBOUR, tile_text};

/// The fixture's archives as a caller would bring them: a buffer each, and
/// a count of how often a cell was asked for.
struct Memory {
    fixture: Fixture,
    asked: Counter<u32>,
}

impl Archives for Memory {
    type Backend = Bytes;

    fn world(&self) -> Result<Bytes, Error> {
        Ok(self.fixture.world.clone())
    }

    fn cell(&self, cell: Cell) -> Result<Option<Bytes>, Error> {
        self.asked.set(self.asked.get() + 1);
        Ok(self.fixture.cells.get(&cell).cloned())
    }
}

fn open() -> Tiles<Memory> {
    Tiles::open(Memory { fixture: Fixture::build(), asked: Counter::new(0) }).unwrap()
}

#[test]
fn world_answers_below_the_cell_zoom() {
    let tiles = open();
    assert_eq!(tiles.tile(0, 0, 0).unwrap().unwrap(), tile_text(0, 0, 0));
    assert_eq!(tiles.tile(3, 5, 2).unwrap().unwrap(), tile_text(3, 5, 2));
    assert_eq!(tiles.tile(6, 32, 21).unwrap().unwrap(), tile_text(6, 32, 21));
    // A tile the sparse world has nothing for.
    assert_eq!(tiles.tile(6, 0, 0).unwrap(), None);
    // Decompressed is the same thing when nothing was compressed.
    assert_eq!(tiles.tile_decompressed(3, 5, 2).unwrap().unwrap(), tile_text(3, 5, 2));
}

#[test]
fn the_right_cell_answers_from_the_cell_zoom_up() {
    let tiles = open();
    assert_eq!(tiles.tile(9, 262, 168).unwrap().unwrap(), tile_text(9, 262, 168));
    assert_eq!(tiles.tile(9, 263, 168).unwrap().unwrap(), tile_text(9, 263, 168));
    // The ancestor tiles at zooms 7 and 8 come from the first present cell
    // under them.
    assert_eq!(tiles.tile(8, 131, 84).unwrap().unwrap(), tile_text(8, 131, 84));
    assert_eq!(tiles.tile(7, 65, 42).unwrap().unwrap(), tile_text(7, 65, 42));
    // A cell the fixture does not have.
    assert_eq!(tiles.tile(9, 0, 0).unwrap(), None);
    // Above the cells' top zoom the fixture holds nothing (the real cells
    // go to 15); above 15 the answer is always None.
    assert_eq!(tiles.tile(10, 524, 336).unwrap(), None);
    assert_eq!(tiles.tile(15, 0, 0).unwrap(), None);
    assert_eq!(tiles.tile(16, 0, 0).unwrap(), None);
}

#[test]
fn a_cell_is_asked_for_once() {
    let tiles = open();
    for _ in 0..3 {
        tiles.tile(9, 262, 168).unwrap();
        tiles.tile(9, 1, 1).unwrap();
    }
    // One question per cell, present or not: AMSTERDAM and (1, 1).
    assert_eq!(tiles.archives().asked.get(), 2);
    tiles.forget(AMSTERDAM);
    tiles.tile(9, 262, 168).unwrap();
    assert_eq!(tiles.archives().asked.get(), 3);
}

#[test]
fn a_coordinate_outside_its_zoom_is_an_error_not_a_miss() {
    let tiles = open();
    assert!(matches!(tiles.tile(2, 4, 0), Err(Error::Coordinate { z: 2, x: 4, y: 0 })));
}

#[test]
fn every_tile_of_a_cell_is_in_its_archive() {
    let tiles = open();
    for cell in [AMSTERDAM, NEIGHBOUR] {
        for z in 7..=9 {
            let span = cell.span(z).unwrap();
            for id in span.first..=span.last {
                let c = pmtiles::TileCoord::from(pmtiles::TileId::new(id).unwrap());
                assert_eq!(tiles.tile(c.z(), c.x(), c.y()).unwrap().unwrap(), tile_text(c.z(), c.x(), c.y()));
            }
        }
    }
}

/// A regions archive as the build makes it: gzip tiles, zooms 0 to 7, and
/// no tile where there is no land.
fn regions_archive() -> Bytes {
    common::write_gzip_archive(vec![(0, 0, 0), (3, 4, 2), (7, 65, 42)], 0, 7)
}

#[test]
fn the_regions_archive_answers_its_zooms_and_nothing_above() {
    let regions = RegionTiles::open(regions_archive()).unwrap();
    assert_eq!(regions.tile_decompressed(0, 0, 0).unwrap().unwrap(), tile_text(0, 0, 0));
    assert_eq!(regions.tile_decompressed(7, 65, 42).unwrap().unwrap(), tile_text(7, 65, 42));
    // As stored, a tile is gzip: what a shell forwards with a Content-Encoding.
    let stored = regions.tile(3, 4, 2).unwrap().unwrap();
    assert_eq!(&stored[..2], [0x1f, 0x8b]);
    assert_ne!(stored, tile_text(3, 4, 2));
    // The sea, and every zoom above the archive's: a renderer overzooms.
    assert_eq!(regions.tile(3, 0, 0).unwrap(), None);
    assert_eq!(regions.tile(8, 131, 84).unwrap(), None);
    assert_eq!(regions.tile_decompressed(14, 0, 0).unwrap(), None);
    assert!(matches!(regions.tile(2, 4, 0), Err(Error::Coordinate { z: 2, x: 4, y: 0 })));
}

#[cfg(feature = "async")]
mod asynchronous {
    use super::*;
    use basable_maps::AsyncRegionTiles;
    use basable_maps::lookup::{AsyncArchives, AsyncTiles, Blocking};

    struct AsyncMemory(Fixture);

    impl AsyncArchives for AsyncMemory {
        type Backend = Blocking<Bytes>;

        async fn world(&self) -> Result<Blocking<Bytes>, Error> {
            Ok(Blocking(self.0.world.clone()))
        }

        async fn cell(&self, cell: Cell) -> Result<Option<Blocking<Bytes>>, Error> {
            Ok(self.0.cells.get(&cell).cloned().map(Blocking))
        }
    }

    /// Runs a future on this thread: the memory backend never waits.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let mut future = std::pin::pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    #[test]
    fn the_async_lookup_answers_the_same() {
        let tiles = block_on(AsyncTiles::open(AsyncMemory(Fixture::build()))).unwrap();
        assert_eq!(block_on(tiles.tile(3, 5, 2)).unwrap().unwrap(), tile_text(3, 5, 2));
        assert_eq!(block_on(tiles.tile(9, 263, 168)).unwrap().unwrap(), tile_text(9, 263, 168));
        assert_eq!(block_on(tiles.tile_decompressed(7, 65, 42)).unwrap().unwrap(), tile_text(7, 65, 42));
        assert_eq!(block_on(tiles.tile(9, 0, 0)).unwrap(), None);
    }

    #[test]
    fn the_async_regions_archive_answers_the_same() {
        let regions = block_on(AsyncRegionTiles::open(Blocking(regions_archive()))).unwrap();
        assert_eq!(block_on(regions.tile_decompressed(7, 65, 42)).unwrap().unwrap(), tile_text(7, 65, 42));
        assert_eq!(&block_on(regions.tile(0, 0, 0)).unwrap().unwrap()[..2], [0x1f, 0x8b]);
        assert_eq!(block_on(regions.tile(3, 0, 0)).unwrap(), None);
        assert_eq!(block_on(regions.tile(8, 131, 84)).unwrap(), None);
    }
}

/// The README's app example: cells kept as files, opened as `std::fs::File`.
#[test]
fn kept_files_answer_too() {
    struct Kept {
        dir: std::path::PathBuf,
    }
    impl Archives for Kept {
        type Backend = std::fs::File;
        fn world(&self) -> Result<std::fs::File, Error> {
            Ok(std::fs::File::open(self.dir.join("world.pmtiles"))?)
        }
        fn cell(&self, cell: Cell) -> Result<Option<std::fs::File>, Error> {
            Ok(std::fs::File::open(self.dir.join(format!("{}-{}.pmtiles", cell.x, cell.y))).ok())
        }
    }
    let fixture = Fixture::build();
    let dir = std::env::temp_dir().join(format!("basable-maps-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("world.pmtiles"), &fixture.world).unwrap();
    for (cell, bytes) in &fixture.cells {
        std::fs::write(dir.join(format!("{}-{}.pmtiles", cell.x, cell.y)), bytes).unwrap();
    }
    let tiles = Tiles::open(Kept { dir: dir.clone() }).unwrap();
    assert_eq!(tiles.tile(2, 1, 3).unwrap().unwrap(), tile_text(2, 1, 3));
    assert_eq!(tiles.tile(9, 262, 168).unwrap().unwrap(), tile_text(9, 262, 168));
    assert_eq!(tiles.tile(9, 300, 300).unwrap(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}
