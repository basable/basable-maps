//! The view: which part of the world is drawn, how large, and at what
//! pixel ratio. The numbers are MapLibre's, so a view copied from a live
//! map (`getCenter`, `getZoom`, the container's size) draws the same
//! picture here: at zoom `z` the world is `512 * 2^z` CSS pixels wide, and
//! `ratio` device pixels stand for each CSS pixel.
//!
//! A print is the same view at a higher ratio. Widths, text sizes and
//! dashes are CSS pixels in the style and grow with the ratio, so a poster
//! is the screen's picture enlarged, not a different one.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use crate::Error;
use crate::style::Style;

/// The side of a tile in CSS pixels at its own zoom, as MapLibre lays
/// vector tiles out.
pub const TILE_SIZE: f64 = 512.0;

/// Web Mercator ends here; a view's centre is kept inside it.
pub const MAX_LATITUDE: f64 = 85.051_128_78;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The centre, degrees.
    pub lon: f64,
    pub lat: f64,
    /// MapLibre's zoom, fractions included.
    pub zoom: f64,
    /// The view's size in CSS pixels.
    pub width: f64,
    pub height: f64,
    /// Device pixels per CSS pixel: 1 for a plain image, 2 for a dense
    /// screen, `dpi / 96` and up for a print.
    pub ratio: f64,
}

/// A tile of a source, by the style's name for the source.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileId {
    pub source: String,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

impl View {
    /// Refuses a view that draws nothing or is absurd; what is too large
    /// to afford is the caller's rule, not this one's.
    pub fn check(&self) -> Result<(), Error> {
        let finite = [self.lon, self.lat, self.zoom, self.width, self.height, self.ratio].iter().all(|v| v.is_finite());
        if !finite {
            return Err(Error::Size("the view has a number that is not one".into()));
        }
        if !(-180.0..=180.0).contains(&self.lon) || !(-MAX_LATITUDE..=MAX_LATITUDE).contains(&self.lat) {
            return Err(Error::Size(format!("the centre {}, {} is not on the map", self.lon, self.lat)));
        }
        if !(0.0..=24.0).contains(&self.zoom) {
            return Err(Error::Size(format!("zoom {} is outside 0 to 24", self.zoom)));
        }
        if !(self.ratio > 0.0 && self.ratio <= 64.0) {
            return Err(Error::Size(format!("the pixel ratio {} is outside 0 to 64", self.ratio)));
        }
        let (w, h) = self.pixels();
        if w == 0 || h == 0 {
            return Err(Error::Size("the view has no pixels".into()));
        }
        if w > 200_000 || h > 200_000 {
            return Err(Error::Size(format!("{w} by {h} pixels is more than a PNG's side should be")));
        }
        Ok(())
    }

    /// The output's size in device pixels.
    pub fn pixels(&self) -> (u32, u32) {
        ((self.width * self.ratio).round().max(0.0) as u32, (self.height * self.ratio).round().max(0.0) as u32)
    }

    /// The world's side in CSS pixels at this zoom.
    pub fn world(&self) -> f64 {
        TILE_SIZE * 2f64.powf(self.zoom)
    }

    /// The view's top left corner in world CSS pixels.
    pub fn origin(&self) -> (f64, f64) {
        let world = self.world();
        (mercator_x(self.lon) * world - self.width / 2.0, mercator_y(self.lat) * world - self.height / 2.0)
    }

    /// A coordinate's place in the output, device pixels from the top left.
    pub fn project(&self, lon: f64, lat: f64) -> (f64, f64) {
        let world = self.world();
        let (ox, oy) = self.origin();
        // The copy of the world nearest the centre, so a marker across the
        // antimeridian lands where the map shows it.
        let mut x = mercator_x(lon) * world;
        let centre = mercator_x(self.lon) * world;
        if x - centre > world / 2.0 {
            x -= world;
        } else if centre - x > world / 2.0 {
            x += world;
        }
        ((x - ox) * self.ratio, (mercator_y(lat.clamp(-MAX_LATITUDE, MAX_LATITUDE)) * world - oy) * self.ratio)
    }

    /// The zoom a source's tiles are taken at: the view's, rounded down
    /// and kept inside what the source has. Above its last zoom the tiles
    /// of that zoom are enlarged, as MapLibre does.
    pub fn tile_zoom(&self, minzoom: u8, maxzoom: u8) -> u8 {
        (self.zoom.floor() as i64).clamp(minzoom as i64, maxzoom.max(minzoom) as i64) as u8
    }

    /// The tiles of one zoom under the view, as (column, row) with the
    /// column not wrapped: a column below 0 or past the last is the world's
    /// neighbouring copy, drawn from the same tile.
    pub fn covering(&self, z: u8) -> Vec<(i64, u32)> {
        let n = 1i64 << z;
        let size = self.world() / n as f64;
        let (ox, oy) = self.origin();
        // A view that ends exactly on a tile's edge does not reach into the
        // next tile; the sliver is there to forgive the arithmetic's last digit.
        let sliver = 1e-6;
        let first_col = (ox / size + sliver).floor() as i64;
        let last_col = ((ox + self.width) / size - sliver).ceil() as i64 - 1;
        let first_row = ((oy / size + sliver).floor() as i64).clamp(0, n - 1);
        let last_row = (((oy + self.height) / size - sliver).ceil() as i64 - 1).clamp(0, n - 1);
        let mut out = Vec::new();
        if oy + self.height <= 0.0 || oy >= self.world() {
            return out;
        }
        for row in first_row..=last_row {
            for col in first_col..=last_col.max(first_col) {
                out.push((col, row as u32));
            }
        }
        out
    }

    /// A tile's rectangle in the output, device pixels: left, top, right, bottom.
    pub fn tile_rect(&self, z: u8, col: i64, row: u32) -> [f64; 4] {
        let size = self.world() / (1i64 << z) as f64;
        let (ox, oy) = self.origin();
        let left = (col as f64 * size - ox) * self.ratio;
        let top = (row as f64 * size - oy) * self.ratio;
        [left, top, left + size * self.ratio, top + size * self.ratio]
    }
}

/// Every tile the view needs from the style's sources: for each source a
/// visible layer draws from, the tiles under the view at the source's
/// zoom. The caller fetches them and, where one is missing, may hand in
/// an ancestor instead ([`crate::TileData::found`]).
pub fn wanted(style: &Style, view: &View) -> Vec<TileId> {
    let mut out = BTreeSet::new();
    for (index, source) in style.sources.iter().enumerate() {
        if !style.visible(view.zoom).any(|(_, l)| l.source == Some(index)) {
            continue;
        }
        let z = view.tile_zoom(source.minzoom, source.maxzoom);
        let n = 1i64 << z;
        for (col, row) in view.covering(z) {
            out.insert(TileId { source: source.name.clone(), z, x: col.rem_euclid(n) as u32, y: row });
        }
    }
    out.into_iter().collect()
}

/// Longitude as a fraction of the world's width, 0 at the antimeridian's west side.
pub fn mercator_x(lon: f64) -> f64 {
    (lon + 180.0) / 360.0
}

/// Latitude as a fraction of the world's height, 0 at the top.
pub fn mercator_y(lat: f64) -> f64 {
    let phi = lat.clamp(-MAX_LATITUDE, MAX_LATITUDE) * PI / 180.0;
    0.5 - (phi.tan() + 1.0 / phi.cos()).ln() / (2.0 * PI)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(lon: f64, lat: f64, zoom: f64, width: f64, height: f64, ratio: f64) -> View {
        View { lon, lat, zoom, width, height, ratio }
    }

    #[test]
    fn the_centre_is_the_middle_of_the_picture() {
        let v = view(4.9, 52.37, 12.3, 600.0, 400.0, 2.0);
        assert_eq!(v.pixels(), (1200, 800));
        let (x, y) = v.project(4.9, 52.37);
        assert!((x - 600.0).abs() < 1e-6 && (y - 400.0).abs() < 1e-6);
        // East is right, north is up.
        assert!(v.project(4.95, 52.37).0 > x);
        assert!(v.project(4.9, 52.40).1 < y);
    }

    #[test]
    fn the_tiles_under_a_view_are_maplibres() {
        // At zoom 0 one tile is the world, 512 CSS pixels.
        let v = view(0.0, 0.0, 0.0, 512.0, 512.0, 1.0);
        assert_eq!(v.covering(0), [(0, 0)]);
        assert_eq!(v.tile_rect(0, 0, 0), [0.0, 0.0, 512.0, 512.0]);
        // Amsterdam at zoom 12: tile 12/2103/1346 holds the centre.
        let v = view(4.9, 52.37, 12.0, 512.0, 512.0, 1.0);
        let tiles = v.covering(12);
        assert!(tiles.contains(&(2103, 1346)));
        assert!(tiles.len() <= 9);
        // A fractional zoom still takes the tiles of the zoom below.
        assert_eq!(view(4.9, 52.37, 12.9, 100.0, 100.0, 1.0).tile_zoom(0, 14), 12);
        assert_eq!(view(4.9, 52.37, 16.5, 100.0, 100.0, 1.0).tile_zoom(0, 14), 14);
        assert_eq!(view(4.9, 52.37, 2.0, 100.0, 100.0, 1.0).tile_zoom(3, 7), 3);
    }

    #[test]
    fn a_view_across_the_antimeridian_takes_both_sides() {
        let v = view(179.9, 0.0, 3.0, 600.0, 300.0, 1.0);
        let cols: BTreeSet<i64> = v.covering(3).into_iter().map(|(c, _)| c).collect();
        assert!(cols.contains(&7) && cols.contains(&8), "{cols:?}");
        // A marker just across the line is to the right of the centre, not a world away.
        let (x, _) = v.project(-179.9, 0.0);
        assert!(x > 300.0 && x < 600.0, "{x}");
    }

    #[test]
    fn a_view_wider_than_the_world_repeats_it_and_stops_at_the_poles() {
        let v = view(0.0, 0.0, 0.0, 1200.0, 800.0, 1.0);
        let tiles = v.covering(0);
        assert_eq!(tiles.iter().map(|t| t.0).collect::<Vec<_>>(), [-1, 0, 1]);
        assert!(tiles.iter().all(|t| t.1 == 0));
    }

    #[test]
    fn absurd_views_are_refused() {
        assert!(view(4.9, 52.37, 12.0, 600.0, 400.0, 1.0).check().is_ok());
        assert!(view(4.9, 52.37, 12.0, 0.0, 400.0, 1.0).check().is_err());
        assert!(view(4.9, 95.0, 12.0, 600.0, 400.0, 1.0).check().is_err());
        assert!(view(4.9, 52.37, 30.0, 600.0, 400.0, 1.0).check().is_err());
        assert!(view(4.9, 52.37, 12.0, 600.0, 400.0, 0.0).check().is_err());
        assert!(view(4.9, 52.37, f64::NAN, 600.0, 400.0, 1.0).check().is_err());
    }
}
