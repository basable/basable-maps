//! The grid: a coordinate names its cell, and a cell names its tiles.
//!
//! The planet is one `world` archive with zooms 0 to 6 and a fixed grid of
//! zoom-9 cells, each an archive holding zooms 7 to 15 of its square: the
//! tiles inside it from zoom 9 up, and its one ancestor tile at zooms 7 and
//! 8, so a cell draws on its own. The manifest is sharded by zoom-6 tile, 64
//! cells to a shard. Zoom 15 is the basemap's last zoom and its full
//! detail, so the cells keep it: a city centre's cell is 100 to 113 MiB,
//! Tokyo's 196, where zooms 7 to 14 alone were 35 to 42 (measured against
//! build 20261223).

use serde::{Deserialize, Serialize};

use crate::Error;

/// The zoom of the cell grid: 262,144 cells.
pub const CELL_ZOOM: u8 = 9;
/// The lowest zoom a cell archive holds (its ancestor tile at this zoom).
pub const CELL_MIN_ZOOM: u8 = 7;
/// The highest zoom a cell archive holds; MapLibre overzooms above it.
pub const CELL_MAX_ZOOM: u8 = 15;
/// The lowest zoom of the `world` archive.
pub const WORLD_MIN_ZOOM: u8 = 0;
/// The highest zoom of the `world` archive.
pub const WORLD_MAX_ZOOM: u8 = 6;
/// The zoom of the manifest's shards: 4,096 shards of 64 cells.
pub const SHARD_ZOOM: u8 = 6;

/// The latitude Web Mercator stops at; a coordinate beyond it is clamped.
const MAX_LATITUDE: f64 = 85.051_128_779_806_59;

/// A tile's id in the PMTiles scheme: the Hilbert index at its zoom after
/// every tile of the zooms below it. `pmtiles` computes it; this is the one
/// place the crate asks.
pub fn tile_id(z: u8, x: u32, y: u32) -> Result<u64, Error> {
    let coord = pmtiles::TileCoord::new(z, x, y).map_err(|_| Error::Coordinate { z, x, y })?;
    Ok(pmtiles::TileId::from(coord).value())
}

/// The tile ids under the tile `(cell_zoom, x, y)` at zoom `z`: its one
/// ancestor tile when `z` is below the cell zoom, the contiguous run of its
/// own tiles when at or above it. The run is contiguous because the Hilbert
/// curve walks an aligned square block in one go, and the smallest corner
/// id is where it enters. The grid's own cells use [`Cell::span`]; this is
/// for weighing another cell zoom, as spike S1 did.
pub fn span_at(cell_zoom: u8, x: u32, y: u32, z: u8) -> Result<TileSpan, Error> {
    if cell_zoom > pmtiles::MAX_ZOOM || x >= 1 << cell_zoom || y >= 1 << cell_zoom {
        return Err(Error::Coordinate { z: cell_zoom, x, y });
    }
    if z < cell_zoom {
        let shift = cell_zoom - z;
        let id = tile_id(z, x >> shift, y >> shift)?;
        return Ok(TileSpan { first: id, last: id });
    }
    let shift = z - cell_zoom;
    let side = 1u64 << shift;
    let x0 = x << shift;
    let y0 = y << shift;
    let x1 = x0 + (side as u32) - 1;
    let y1 = y0 + (side as u32) - 1;
    let corners = [tile_id(z, x0, y0)?, tile_id(z, x1, y0)?, tile_id(z, x0, y1)?, tile_id(z, x1, y1)?];
    let first = *corners.iter().min().expect("four corners");
    Ok(TileSpan { first, last: first + side * side - 1 })
}

/// A contiguous run of tile ids, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileSpan {
    pub first: u64,
    pub last: u64,
}

impl TileSpan {
    /// How many tile ids the span covers.
    pub fn len(&self) -> u64 {
        self.last - self.first + 1
    }

    /// Spans are never empty; this is here for the `len` lint.
    pub fn is_empty(&self) -> bool {
        false
    }
}

/// A bounding box in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

/// The tile at zoom `z` under a coordinate, the Web Mercator way.
pub fn tile_containing(lon: f64, lat: f64, z: u8) -> (u32, u32) {
    let n = (1u64 << z) as f64;
    let lon = lon.clamp(-180.0, 180.0);
    let lat = lat.clamp(-MAX_LATITUDE, MAX_LATITUDE);
    let x = ((lon + 180.0) / 360.0 * n).floor();
    let lat_r = lat.to_radians();
    let y = ((1.0 - (lat_r.tan() + 1.0 / lat_r.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor();
    // The east and south edges belong to the last tile, not to one past it.
    let last = (1u64 << z) - 1;
    ((x as u64).min(last) as u32, (y as u64).min(last) as u32)
}

/// The degrees a tile covers.
pub fn tile_bounds(z: u8, x: u32, y: u32) -> Bounds {
    let n = (1u64 << z) as f64;
    let lon = |x: f64| x / n * 360.0 - 180.0;
    let lat = |y: f64| {
        let t = std::f64::consts::PI * (1.0 - 2.0 * y / n);
        t.sinh().atan().to_degrees()
    };
    Bounds {
        west: lon(f64::from(x)),
        east: lon(f64::from(x) + 1.0),
        north: lat(f64::from(y)),
        south: lat(f64::from(y) + 1.0),
    }
}

/// One zoom-9 cell: its column and row in the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
}

impl Cell {
    /// A cell by its column and row, refused outside the grid.
    pub fn new(x: u32, y: u32) -> Result<Cell, Error> {
        if x >= 1 << CELL_ZOOM || y >= 1 << CELL_ZOOM {
            return Err(Error::Cell { x, y });
        }
        Ok(Cell { x, y })
    }

    /// The cell under a coordinate.
    pub fn containing(lon: f64, lat: f64) -> Cell {
        let (x, y) = tile_containing(lon, lat, CELL_ZOOM);
        Cell { x, y }
    }

    /// The cells whose archives hold a tile, in the order a lookup tries
    /// them: one cell from the cell zoom up, the 4, 16 or 64 cells under the
    /// tile at zooms 8, 7 and 6 (each holds the ancestor tile, so any one
    /// that is present answers). Empty outside zooms 7 to 15.
    pub fn holding(z: u8, x: u32, y: u32) -> Vec<Cell> {
        if !(CELL_MIN_ZOOM..=CELL_MAX_ZOOM).contains(&z) || x >= 1 << z || y >= 1 << z {
            return Vec::new();
        }
        if z >= CELL_ZOOM {
            let shift = z - CELL_ZOOM;
            return vec![Cell { x: x >> shift, y: y >> shift }];
        }
        let shift = CELL_ZOOM - z;
        let side = 1u32 << shift;
        let mut cells = Vec::with_capacity((side * side) as usize);
        for cy in 0..side {
            for cx in 0..side {
                cells.push(Cell { x: (x << shift) + cx, y: (y << shift) + cy });
            }
        }
        cells
    }

    /// The tile ids this cell's archive holds at zoom `z`: its ancestor tile
    /// below the cell zoom, the contiguous run of its own tiles from it up.
    pub fn span(&self, z: u8) -> Result<TileSpan, Error> {
        if !(CELL_MIN_ZOOM..=CELL_MAX_ZOOM).contains(&z) {
            return Err(Error::Coordinate { z, x: self.x, y: self.y });
        }
        span_at(CELL_ZOOM, self.x, self.y, z)
    }

    /// The manifest shard this cell is listed in.
    pub fn shard(&self) -> Shard {
        let shift = CELL_ZOOM - SHARD_ZOOM;
        Shard { x: self.x >> shift, y: self.y >> shift }
    }

    /// The degrees this cell covers.
    pub fn bounds(&self) -> Bounds {
        tile_bounds(CELL_ZOOM, self.x, self.y)
    }
}

/// One zoom-6 tile: a shard of the manifest, 64 cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Shard {
    pub x: u32,
    pub y: u32,
}

impl Shard {
    /// A shard by its column and row, refused outside the grid.
    pub fn new(x: u32, y: u32) -> Result<Shard, Error> {
        if x >= 1 << SHARD_ZOOM || y >= 1 << SHARD_ZOOM {
            return Err(Error::Coordinate { z: SHARD_ZOOM, x, y });
        }
        Ok(Shard { x, y })
    }

    /// The shard under a coordinate.
    pub fn containing(lon: f64, lat: f64) -> Shard {
        Cell::containing(lon, lat).shard()
    }

    /// The 64 cells of this shard, row by row.
    pub fn cells(&self) -> impl Iterator<Item = Cell> {
        let shift = CELL_ZOOM - SHARD_ZOOM;
        let side = 1u32 << shift;
        let (x0, y0) = (self.x << shift, self.y << shift);
        (0..side).flat_map(move |dy| (0..side).map(move |dx| Cell { x: x0 + dx, y: y0 + dy }))
    }

    /// The degrees this shard covers.
    pub fn bounds(&self) -> Bounds {
        tile_bounds(SHARD_ZOOM, self.x, self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coordinate_names_its_cell() {
        // The Python reader of spike S1, against the same coordinates.
        assert_eq!(Cell::containing(4.9, 52.37), Cell { x: 262, y: 168 });
        assert_eq!(Cell::containing(-0.12, 51.5), Cell { x: 255, y: 170 });
        assert_eq!(Cell::containing(-30.0, 40.0), Cell { x: 213, y: 193 });
        assert_eq!(Cell::containing(151.21, -33.87), Cell { x: 471, y: 307 });
        assert_eq!(tile_containing(4.9, 52.37, 12), (2103, 1346));
    }

    #[test]
    fn the_edges_of_the_world_stay_in_the_grid() {
        assert_eq!(Cell::containing(180.0, -90.0), Cell { x: 511, y: 511 });
        assert_eq!(Cell::containing(-180.0, 90.0), Cell { x: 0, y: 0 });
        assert_eq!(Cell::containing(540.0, 0.0), Cell { x: 511, y: 256 });
    }

    #[test]
    fn tile_ids_are_pmtiles_ids() {
        // Values from the Python reader's tile_id, which decoded a known tile.
        for (z, x, y, id) in [
            (0, 0, 0, 0),
            (1, 1, 0, 4),
            (2, 1, 3, 11),
            (9, 262, 168, 310_227),
            (9, 255, 170, 126_702),
            (12, 2102, 1346, 19_854_605),
            (14, 8400, 5400, 317_672_981),
        ] {
            assert_eq!(tile_id(z, x, y).unwrap(), id, "{z}/{x}/{y}");
        }
        assert!(matches!(tile_id(2, 4, 0), Err(Error::Coordinate { .. })));
    }

    #[test]
    fn a_cell_spans_what_the_python_reader_measured() {
        let amsterdam = Cell { x: 262, y: 168 };
        let expected = [
            (7, 19_388, 19_388),
            (8, 77_556, 77_556),
            (9, 310_227, 310_227),
            (10, 1_240_909, 1_240_912),
            (11, 4_963_637, 4_963_652),
            (12, 19_854_549, 19_854_612),
            (13, 79_418_197, 79_418_452),
            (14, 317_672_789, 317_673_812),
            (15, 1_270_691_157, 1_270_695_252),
        ];
        for (z, first, last) in expected {
            assert_eq!(amsterdam.span(z).unwrap(), TileSpan { first, last }, "zoom {z}");
        }
        let sydney = Cell { x: 471, y: 307 };
        assert_eq!(sydney.span(14).unwrap(), TileSpan { first: 288_210_261, last: 288_211_284 });
        // Any cell zoom: a zoom-8 cell at zoom 9 is four tiles, at zoom 7 one.
        assert_eq!(span_at(8, 131, 84, 9).unwrap(), TileSpan { first: 310_225, last: 310_228 });
        assert_eq!(span_at(8, 131, 84, 7).unwrap(), TileSpan { first: 19_388, last: 19_388 });
        assert_eq!(sydney.span(10).unwrap().len(), 4);
        assert!(amsterdam.span(6).is_err());
        assert!(amsterdam.span(16).is_err());
    }

    #[test]
    fn every_tile_of_a_span_is_inside_the_cell() {
        // The run is one block of the Hilbert curve: every id in it decodes
        // to a tile inside the cell, and every tile of the cell is in it.
        let cell = Cell { x: 255, y: 170 };
        for z in CELL_ZOOM..=12 {
            let span = cell.span(z).unwrap();
            let shift = z - CELL_ZOOM;
            for id in span.first..=span.last {
                let coord = pmtiles::TileCoord::from(pmtiles::TileId::new(id).unwrap());
                assert_eq!((coord.z(), coord.x() >> shift, coord.y() >> shift), (z, cell.x, cell.y));
            }
        }
    }

    #[test]
    fn a_cell_belongs_to_one_shard() {
        assert_eq!(Cell { x: 262, y: 168 }.shard(), Shard { x: 32, y: 21 });
        assert_eq!(Cell { x: 255, y: 170 }.shard(), Shard { x: 31, y: 21 });
        assert_eq!(Shard::containing(151.21, -33.87), Shard { x: 58, y: 38 });
        let cells: Vec<Cell> = Shard { x: 32, y: 21 }.cells().collect();
        assert_eq!(cells.len(), 64);
        assert_eq!(cells[0], Cell { x: 256, y: 168 });
        assert_eq!(cells[63], Cell { x: 263, y: 175 });
        assert!(cells.contains(&Cell { x: 262, y: 168 }));
        assert!(cells.iter().all(|c| c.shard() == Shard { x: 32, y: 21 }));
    }

    #[test]
    fn the_cells_holding_a_tile() {
        assert_eq!(Cell::holding(15, 16800, 10800), vec![Cell { x: 262, y: 168 }]);
        assert_eq!(Cell::holding(14, 8400, 5400), vec![Cell { x: 262, y: 168 }]);
        assert_eq!(Cell::holding(9, 262, 168), vec![Cell { x: 262, y: 168 }]);
        let under_z8 = Cell::holding(8, 131, 84);
        assert_eq!(under_z8.len(), 4);
        assert_eq!(under_z8[0], Cell { x: 262, y: 168 });
        assert_eq!(under_z8[3], Cell { x: 263, y: 169 });
        assert_eq!(Cell::holding(7, 65, 42).len(), 16);
        assert!(Cell::holding(6, 32, 21).is_empty());
        assert!(Cell::holding(16, 0, 0).is_empty());
        assert!(Cell::holding(9, 512, 0).is_empty());
    }

    #[test]
    fn bounds_are_the_tile_edges() {
        let b = tile_bounds(0, 0, 0);
        assert!((b.west + 180.0).abs() < 1e-9 && (b.east - 180.0).abs() < 1e-9);
        assert!((b.north - MAX_LATITUDE).abs() < 1e-6 && (b.south + MAX_LATITUDE).abs() < 1e-6);
        let amsterdam = Cell { x: 262, y: 168 }.bounds();
        assert!(amsterdam.west < 4.9 && 4.9 < amsterdam.east);
        assert!(amsterdam.south < 52.37 && 52.37 < amsterdam.north);
    }
}
