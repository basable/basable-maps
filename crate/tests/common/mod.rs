//! A tiny world built with pmtiles' writer: `world` with every tile of
//! zooms 0 to 3 and, above, the ancestors of two cells and their neighbours;
//! and those two cells with their zooms 7 to 9. Each tile's bytes name it,
//! so a lookup that answers from the wrong archive is caught by content.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::rc::Rc;

use basable_maps::{CELL_MIN_ZOOM, CELL_ZOOM, Cell, WORLD_MAX_ZOOM};
use bytes::Bytes;
use pmtiles::{Compression, PmTilesWriter, TileCoord, TileId, TileType};

/// Amsterdam's cell and the one east of it.
pub const AMSTERDAM: Cell = Cell { x: 262, y: 168 };
pub const NEIGHBOUR: Cell = Cell { x: 263, y: 168 };

/// What a tile holds in the fixture: text, so a test reads it back.
pub fn tile_text(z: u8, x: u32, y: u32) -> Vec<u8> {
    format!("tile {z}/{x}/{y}").into_bytes()
}

/// The archives of the fixture: `world` and the two cells.
pub struct Fixture {
    pub world: Bytes,
    pub cells: HashMap<Cell, Bytes>,
}

impl Fixture {
    pub fn build() -> Fixture {
        let world_tiles: Vec<(u8, u32, u32)> = (0..=WORLD_MAX_ZOOM)
            .flat_map(|z| {
                let n = 1u32 << z;
                if z <= 3 {
                    (0..n).flat_map(move |y| (0..n).map(move |x| (z, x, y))).collect::<Vec<_>>()
                } else {
                    let shift = CELL_ZOOM - z;
                    let (ax, ay) = (AMSTERDAM.x >> shift, AMSTERDAM.y >> shift);
                    vec![(z, ax, ay), (z, ax + 1, ay), (z, ax, ay + 1)]
                }
            })
            .collect();
        let world = write_archive(world_tiles, 0, WORLD_MAX_ZOOM);
        let mut cells = HashMap::new();
        for cell in [AMSTERDAM, NEIGHBOUR] {
            let mut tiles = Vec::new();
            for z in CELL_MIN_ZOOM..=CELL_ZOOM {
                let span = cell.span(z).unwrap();
                for id in span.first..=span.last {
                    let coord = TileCoord::from(TileId::new(id).unwrap());
                    tiles.push((coord.z(), coord.x(), coord.y()));
                }
            }
            cells.insert(cell, write_archive(tiles, CELL_MIN_ZOOM, CELL_ZOOM));
        }
        Fixture { world, cells }
    }
}

/// A `Write + Seek` over a buffer the fixture keeps a handle on, since the
/// writer consumes its output and gives it back to nobody.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Cursor<Vec<u8>>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

impl Seek for Shared {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.borrow_mut().seek(pos)
    }
}

/// An archive of the named tiles, each holding `tile_text`, stored as
/// given: the real cut copies the basemap's gzip tiles the same way.
pub fn write_archive(tiles: Vec<(u8, u32, u32)>, min_zoom: u8, max_zoom: u8) -> Bytes {
    write(PmTilesWriter::new(TileType::Mvt).precompressed(Compression::None), tiles, min_zoom, max_zoom)
}

/// The same archive with each tile gzipped by the writer, the way the
/// regions archive is made: stored and decompressed bytes then differ.
pub fn write_gzip_archive(tiles: Vec<(u8, u32, u32)>, min_zoom: u8, max_zoom: u8) -> Bytes {
    write(PmTilesWriter::new(TileType::Mvt), tiles, min_zoom, max_zoom)
}

fn write(writer: PmTilesWriter, tiles: Vec<(u8, u32, u32)>, min_zoom: u8, max_zoom: u8) -> Bytes {
    let out = Shared::default();
    let mut writer = writer.min_zoom(min_zoom).max_zoom(max_zoom).create(out.clone()).unwrap();
    let mut tiles: Vec<_> = tiles
        .into_iter()
        .map(|(z, x, y)| (basable_maps::cell::tile_id(z, x, y).unwrap(), z, x, y))
        .collect();
    tiles.sort();
    tiles.dedup();
    for (_, z, x, y) in tiles {
        writer.add_tile(TileCoord::new(z, x, y).unwrap(), &tile_text(z, x, y)).unwrap();
    }
    writer.finalize().unwrap();
    let cursor = std::mem::take(&mut *out.0.borrow_mut());
    Bytes::from(cursor.into_inner())
}
