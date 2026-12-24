//! The tiler: polygons in longitude and latitude cut into tiles, a zoom at
//! a time. Project to web mercator once; then for each zoom snap every
//! point to that zoom's grid, drop what the grid cannot tell apart, and
//! clip each polygon to the tiles it reaches with a small buffer.
//!
//! Neighbours share a border, and the two fills must meet along it with no
//! gap and no overlap at any zoom. A line simplifier would break that:
//! which points it keeps depends on the whole ring it is run on, and the
//! two neighbours' rings differ. Snapping does not: where a point lands
//! depends on that point alone, so the points two regions share land in
//! the same place for both, and the only points removed afterwards are
//! ones that change no shape (a repeat, a point on the straight line
//! between its neighbours). The grid is the tile's own units, which the
//! tile format rounds to anyway, so the detail lost is below what a tile
//! can say.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::mvt::{Point, area2};

/// Units across a tile, the format's customary 4096.
pub const EXTENT: i32 = 4096;

/// How far past its edge a tile's polygons reach, in units: 8 pixels of a
/// 512-pixel tile. A renderer smooths an edge over a pixel or so, and the
/// edge the clip itself makes must stay out of sight.
pub const BUFFER: i32 = 64;

/// The grid below the top zoom, in units: a quarter of a pixel as drawn,
/// half a pixel at the far end of a zoom level. The top zoom keeps every
/// unit, since it is stretched over every zoom above it.
pub const COARSE_STEP: i32 = 2;

/// A position on the unit square of web mercator: (0, 0) top left.
pub type Unit = [f64; 2];

/// A tile's column and row.
pub type Tile = (u32, u32);

/// Web mercator ends here; Antarctica's edge at the pole is drawn at the
/// bottom of the square.
const MAX_LATITUDE: f64 = 85.051_128_779_806_59;

/// A longitude and latitude on the unit square.
pub fn project(position: [f64; 2]) -> Unit {
    let x = position[0] / 360.0 + 0.5;
    let sin = position[1].clamp(-MAX_LATITUDE, MAX_LATITUDE).to_radians().sin();
    let y = 0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * std::f64::consts::PI);
    [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)]
}

/// The grid step of a zoom in an archive whose top zoom is `top`.
pub fn step(zoom: u8, top: u8) -> i32 {
    if zoom >= top { 1 } else { COARSE_STEP }
}

/// A ring on a zoom's grid, in units from the world's top left corner,
/// with nothing left that the grid cannot tell apart. Fewer than three
/// points come back as none: a ring that fell onto a line.
pub fn snap(ring: &[Unit], zoom: u8, step: i32) -> Vec<Point> {
    let world = f64::from(EXTENT) * f64::from(1u32 << zoom) / f64::from(step);
    clean(ring.iter().map(|p| [(p[0] * world).round() as i32 * step, (p[1] * world).round() as i32 * step]))
}

// (b - a) x (c - b): zero when the three are on one line.
fn cross(a: Point, b: Point, c: Point) -> i64 {
    let (abx, aby) = (i64::from(b[0] - a[0]), i64::from(b[1] - a[1]));
    let (bcx, bcy) = (i64::from(c[0] - b[0]), i64::from(c[1] - b[1]));
    abx * bcy - aby * bcx
}

// A ring without repeats and without points on the line between their
// neighbours, which covers a spur: out and straight back. None of this
// moves the outline, so a neighbour that kept a point this ring dropped
// still meets it exactly.
fn clean(points: impl Iterator<Item = Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for p in points {
        loop {
            let n = out.len();
            if n >= 1 && out[n - 1] == p {
                break;
            }
            if n >= 2 && cross(out[n - 2], out[n - 1], p) == 0 {
                out.pop();
                continue;
            }
            out.push(p);
            break;
        }
    }
    // The ring closes on itself: the same rules across the seam.
    loop {
        let n = out.len();
        if n < 3 {
            out.clear();
            return out;
        }
        if out[n - 1] == out[0] || cross(out[n - 2], out[n - 1], out[0]) == 0 {
            out.pop();
        } else if cross(out[n - 1], out[0], out[1]) == 0 {
            out.remove(0);
        } else {
            return out;
        }
    }
}

// The least and greatest coordinate of a ring along an axis.
fn span(ring: &[Point], axis: usize) -> (i32, i32) {
    ring.iter().fold((i32::MAX, i32::MIN), |(lo, hi), p| (lo.min(p[axis]), hi.max(p[axis])))
}

// Where the edge between two points crosses a line at `bound` on `axis`.
// The other coordinate is rounded to the grid, and computed from the
// edge's ends in a fixed order: the two regions an edge lies between walk
// it in opposite directions and must get the same point.
fn crossing(a: Point, b: Point, axis: usize, bound: i32) -> Point {
    let other = 1 - axis;
    let (a, b) = if a[axis] <= b[axis] { (a, b) } else { (b, a) };
    let run = i64::from(b[axis] - a[axis]);
    let rise = i64::from(b[other] - a[other]) * i64::from(bound - a[axis]);
    let mut point = [0; 2];
    point[axis] = bound;
    point[other] = a[other] + (2 * rise + run).div_euclid(2 * run) as i32;
    point
}

// Sutherland-Hodgman against one side: what of the ring lies at or above
// `bound` on `axis`, or at or below it. Where the ring leaves and comes
// back, the result runs along the bound between the two crossings; that
// stretch is in the buffer, where nobody sees it.
fn keep(ring: &[Point], axis: usize, bound: i32, above: bool) -> Vec<Point> {
    let inside = |p: Point| if above { p[axis] >= bound } else { p[axis] <= bound };
    let mut out = Vec::with_capacity(ring.len());
    let Some(&last) = ring.last() else { return out };
    let (mut prev, mut prev_in) = (last, inside(last));
    for &point in ring {
        let point_in = inside(point);
        if point_in != prev_in {
            out.push(crossing(prev, point, axis, bound));
        }
        if point_in {
            out.push(point);
        }
        (prev, prev_in) = (point, point_in);
    }
    out
}

// What of a ring lies between `lo` and `hi` on an axis, both included. A
// ring already inside is handed back as it is.
fn clip(ring: &[Point], axis: usize, lo: i32, hi: i32) -> Cow<'_, [Point]> {
    let (min, max) = span(ring, axis);
    if min >= lo && max <= hi {
        return Cow::Borrowed(ring);
    }
    if ring.is_empty() || max < lo || min > hi {
        return Cow::Owned(Vec::new());
    }
    let mut out = Cow::Borrowed(ring);
    if min < lo {
        out = Cow::Owned(keep(&out, axis, lo, true));
    }
    if max > hi {
        out = Cow::Owned(keep(&out, axis, hi, false));
    }
    Cow::Owned(clean(out.iter().copied()))
}

// The tiles along one axis whose buffered span reaches into `min..=max`.
// Tile `t` spans `t * EXTENT - BUFFER` to `(t + 1) * EXTENT + BUFFER`.
fn reached(min: i32, max: i32, side: i32) -> std::ops::RangeInclusive<i32> {
    let first = (min - BUFFER - 1).div_euclid(EXTENT).max(0);
    let last = (max + BUFFER).div_euclid(EXTENT).min(side - 1);
    first..=last
}

/// One polygon cut into the tiles of a zoom it reaches. `rings` are on
/// the zoom's grid, the outline first. Each tile gets the outline's part
/// in it and then the holes' parts, in the tile's own units, wound as the
/// tile format asks whichever way the source wound them.
pub fn cut(rings: &[Vec<Point>], zoom: u8, tiles: &mut BTreeMap<Tile, Vec<Vec<Point>>>) {
    let Some(outline) = rings.first() else { return };
    let side = 1i32 << zoom;
    let (min_x, max_x) = span(outline, 0);
    // A column at a time, then the rows of what is left: a country's ring
    // is walked once per column it crosses, not once per tile.
    for tx in reached(min_x, max_x, side) {
        let strip: Vec<Cow<'_, [Point]>> = rings.iter().map(|ring| clip(ring, 0, tx * EXTENT - BUFFER, (tx + 1) * EXTENT + BUFFER)).collect();
        if strip[0].is_empty() {
            continue;
        }
        let (min_y, max_y) = span(&strip[0], 1);
        for ty in reached(min_y, max_y, side) {
            let mut pieces = Vec::new();
            for (index, ring) in strip.iter().enumerate() {
                let mut piece = clip(ring, 1, ty * EXTENT - BUFFER, (ty + 1) * EXTENT + BUFFER).into_owned();
                let area = area2(&piece);
                if area == 0 {
                    // No outline here, so no holes either; a hole that
                    // misses the tile is just not in it.
                    if index == 0 {
                        break;
                    }
                    continue;
                }
                if (area > 0) != (index == 0) {
                    piece.reverse();
                }
                for point in &mut piece {
                    point[0] -= tx * EXTENT;
                    point[1] -= ty * EXTENT;
                }
                pieces.push(piece);
            }
            if !pieces.is_empty() {
                tiles.entry((tx as u32, ty as u32)).or_default().extend(pieces);
            }
        }
    }
}

/// A region's polygons in the tiles of a zoom: per tile its rings, each
/// outline followed by its holes. A ring whose area on the grid is under
/// `min_area2` (twice the area, in square units) is left out, and with an
/// outline its holes: an island too small to see, a lake too small to
/// miss. Neighbours agree on that too, since an enclave's outline is its
/// host's hole, point for point.
pub fn tiles_of(polygons: &[Vec<Vec<Unit>>], zoom: u8, step: i32, min_area2: i64) -> BTreeMap<Tile, Vec<Vec<Point>>> {
    let mut tiles = BTreeMap::new();
    for polygon in polygons {
        let mut rings = Vec::with_capacity(polygon.len());
        for (index, ring) in polygon.iter().enumerate() {
            let snapped = snap(ring, zoom, step);
            if area2(&snapped).abs() < min_area2.max(1) {
                if index == 0 {
                    break;
                }
                continue;
            }
            rings.push(snapped);
        }
        cut(&rings, zoom, &mut tiles);
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_is_the_unit_square() {
        assert_eq!(project([0.0, 0.0]), [0.5, 0.5]);
        assert_eq!(project([-180.0, 85.051_128_779_806_59])[0], 0.0);
        assert!(project([-180.0, 85.051_128_779_806_59])[1].abs() < 1e-12);
        assert!((project([180.0, -85.051_128_779_806_59])[1] - 1.0).abs() < 1e-12);
        // The pole is the bottom edge, not minus infinity.
        assert!((project([0.0, -90.0])[1] - 1.0).abs() < 1e-12);
        // Amsterdam is in tile 6/32/21, as the grid of the crate has it.
        let p = project([4.9, 52.37]);
        assert_eq!(((p[0] * 64.0) as u32, (p[1] * 64.0) as u32), (32, 21));
    }

    #[test]
    fn a_ring_loses_only_what_changes_no_shape() {
        let ring = |points: &[Point]| clean(points.iter().copied());
        // A repeat, the closing point, a point on a straight side.
        assert_eq!(ring(&[[0, 0], [0, 0], [5, 0], [10, 0], [10, 10], [0, 10], [0, 0]]), [[0, 0], [10, 0], [10, 10], [0, 10]]);
        // A spur out and back along the same line.
        assert_eq!(ring(&[[0, 0], [10, 0], [10, 5], [20, 5], [10, 5], [10, 10], [0, 10]]), [[0, 0], [10, 0], [10, 10], [0, 10]]);
        // The same across the seam, wherever the ring starts.
        assert_eq!(ring(&[[5, 0], [10, 0], [10, 10], [0, 10], [0, 0]]), [[10, 0], [10, 10], [0, 10], [0, 0]]);
        // Everything on one line is no ring.
        assert!(ring(&[[0, 0], [5, 5], [10, 10], [3, 3]]).is_empty());
        assert!(ring(&[[0, 0], [5, 5]]).is_empty());
    }

    #[test]
    fn the_coarse_grid_is_every_second_unit() {
        let ring = [[0.1, 0.1], [0.2, 0.1], [0.2, 0.2]];
        assert!(snap(&ring, 3, 2).iter().all(|p| p[0] % 2 == 0 && p[1] % 2 == 0));
        assert_eq!(snap(&ring, 0, 1), [[410, 410], [819, 410], [819, 819]]);
        assert_eq!(snap(&ring, 0, 2), [[410, 410], [820, 410], [820, 820]]);
        assert_eq!((step(7, 7), step(6, 7), step(0, 7)), (1, 2, 2));
    }

    fn square(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Point> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    // Rings as they are, each turned to start at its least point: where a
    // clipped ring starts is an accident of the clip.
    fn turned(rings: &[Vec<Point>]) -> Vec<Vec<Point>> {
        rings
            .iter()
            .map(|ring| {
                let start = (0..ring.len()).min_by_key(|&i| ring[i]).unwrap();
                ring[start..].iter().chain(&ring[..start]).copied().collect()
            })
            .collect()
    }

    #[test]
    fn a_polygon_is_cut_into_the_tiles_it_reaches() {
        // Zoom 1: four tiles. A square around the middle reaches all four.
        let mut tiles = BTreeMap::new();
        cut(&[square(3000, 3000, 5000, 5000)], 1, &mut tiles);
        assert_eq!(tiles.keys().copied().collect::<Vec<_>>(), [(0, 0), (0, 1), (1, 0), (1, 1)]);
        // Each tile has its corner of it, out to the buffer and no further.
        assert_eq!(turned(&tiles[&(0, 0)]), [square(3000, 3000, 4160, 4160)]);
        assert_eq!(turned(&tiles[&(1, 1)]), [square(-64, -64, 904, 904)]);
        assert_eq!(turned(&tiles[&(1, 0)]), [square(-64, 3000, 904, 4160)]);
        // One that covers a tile whole is the tile and its buffer.
        let mut tiles = BTreeMap::new();
        cut(&[square(-100_000, -100_000, 100_000, 100_000)], 2, &mut tiles);
        assert_eq!(tiles.len(), 16);
        assert!(tiles.values().all(|rings| turned(rings) == [square(-64, -64, 4160, 4160)]));
        // One only in a neighbour's buffer is in both; one past it is not.
        let mut tiles = BTreeMap::new();
        cut(&[square(4100, 100, 4150, 200)], 1, &mut tiles);
        assert_eq!(tiles.keys().copied().collect::<Vec<_>>(), [(0, 0), (1, 0)]);
        let mut tiles = BTreeMap::new();
        cut(&[square(4200, 100, 4300, 200)], 1, &mut tiles);
        assert_eq!(tiles.keys().copied().collect::<Vec<_>>(), [(1, 0)]);
    }

    #[test]
    fn outlines_come_out_clockwise_and_holes_the_other_way_however_they_went_in() {
        let outline = square(1000, 1000, 3000, 3000);
        let hole = square(1500, 1500, 2500, 2500);
        let far_hole = square(100, 100, 200, 200);
        for (outline, hole) in [
            (outline.clone(), hole.clone()),
            (outline.iter().rev().copied().collect(), hole.clone()),
            (outline.clone(), hole.iter().rev().copied().collect()),
        ] {
            let mut tiles = BTreeMap::new();
            cut(&[outline, hole, far_hole.clone()], 0, &mut tiles);
            let rings = &tiles[&(0, 0)];
            assert_eq!(rings.len(), 3);
            assert_eq!(area2(&rings[0]), 2 * 2000 * 2000);
            assert_eq!(area2(&rings[1]), -2 * 1000 * 1000);
            assert_eq!(area2(&rings[2]), -2 * 100 * 100);
        }
        // A hole that misses the tile is not in it; the outline is.
        let mut tiles = BTreeMap::new();
        cut(&[square(1000, 1000, 7000, 3000), square(6000, 1500, 6500, 2500)], 1, &mut tiles);
        assert_eq!(tiles[&(0, 0)].len(), 1);
        assert_eq!(tiles[&(1, 0)].len(), 2);
    }

    #[test]
    fn what_is_too_small_to_see_is_left_out() {
        let unit = |ring: &[Point]| ring.iter().map(|p| [f64::from(p[0]) / 4096.0, f64::from(p[1]) / 4096.0]).collect::<Vec<Unit>>();
        let land = unit(&square(1000, 1000, 3000, 3000));
        let lake = unit(&square(2000, 2000, 2002, 2002));
        let islet = unit(&square(3500, 3500, 3502, 3502));
        let tiles = tiles_of(&[vec![land.clone(), lake.clone()], vec![islet.clone()]], 0, 2, 32);
        assert_eq!(tiles[&(0, 0)], [square(1000, 1000, 3000, 3000)]);
        // With no floor but the grid itself, all three are there.
        let tiles = tiles_of(&[vec![land, lake], vec![islet]], 0, 1, 1);
        assert_eq!(tiles[&(0, 0)].len(), 3);
    }

    // A small deterministic source of numbers, so the test needs no crate.
    fn numbers(seed: u64) -> impl FnMut() -> i32 {
        let mut state = seed;
        move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as i32
        }
    }

    #[test]
    fn two_neighbours_fill_every_tile_between_them_exactly() {
        // A square of four zoom-2 tiles' worth, well past their buffers,
        // split in two by a crooked border from top to bottom; each half is
        // a region. In every tile the two halves must add up to the tile
        // and its buffer, to the unit: no gap, no overlap.
        let mut next = numbers(7);
        let (lo, hi) = (2000, 14_000);
        let mut border: Vec<Point> = vec![[8000, lo]];
        let mut y = lo;
        while y < hi - 40 {
            y += 1 + next().rem_euclid(37);
            border.push([8000 + next().rem_euclid(1500) - 750, y.min(hi - 1)]);
        }
        border.push([8000, hi]);
        let mut west = vec![[lo, lo]];
        west.extend(border.iter().copied());
        west.push([lo, hi]);
        // The other region walks the border the other way.
        let mut east = vec![[hi, hi]];
        east.extend(border.iter().rev().copied());
        east.push([hi, lo]);
        let (mut west_tiles, mut east_tiles) = (BTreeMap::new(), BTreeMap::new());
        cut(&[clean(west.into_iter())], 2, &mut west_tiles);
        cut(&[clean(east.into_iter())], 2, &mut east_tiles);
        let whole = 2 * i64::from(EXTENT + 2 * BUFFER).pow(2);
        let mut checked = 0;
        for tile in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            let area = |tiles: &BTreeMap<Tile, Vec<Vec<Point>>>| tiles.get(&tile).map_or(0, |rings| rings.iter().map(|r| area2(r)).sum::<i64>());
            assert_eq!(area(&west_tiles) + area(&east_tiles), whole, "tile {tile:?}");
            checked += 1;
            // And the border is the same line in both: every edge of one
            // that is not on the clip's own frame is an edge of the other,
            // walked the other way.
            if let (Some(w), Some(e)) = (west_tiles.get(&tile), east_tiles.get(&tile)) {
                let on_frame = |a: Point, b: Point| (0..2).any(|axis| a[axis] == b[axis] && (a[axis] == -BUFFER || a[axis] == EXTENT + BUFFER));
                let edges = |rings: &Vec<Vec<Point>>| {
                    let mut edges = Vec::new();
                    for ring in rings {
                        for (i, a) in ring.iter().enumerate() {
                            let b = ring[(i + 1) % ring.len()];
                            if !on_frame(*a, b) {
                                edges.push((*a, b));
                            }
                        }
                    }
                    edges
                };
                let mut west_edges = edges(w);
                let mut east_edges: Vec<(Point, Point)> = edges(e).into_iter().map(|(a, b)| (b, a)).collect();
                west_edges.sort();
                east_edges.sort();
                assert!(!west_edges.is_empty());
                assert_eq!(west_edges, east_edges, "tile {tile:?}");
            }
        }
        assert_eq!(checked, 4);
    }
}
