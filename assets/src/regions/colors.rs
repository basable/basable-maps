//! The colour numbers: which regions are neighbours, and a number for
//! each that no neighbour has. A client fills a region with the colour at
//! its number in a palette of the client's choosing, so the numbers must
//! be right once, here, and the same every time: same files in, same
//! numbers out.
//!
//! Neighbours are found on a coarse grid over the top zoom's units: two
//! regions whose outlines pass through the same cell are neighbours. That
//! needs no shared points, so it holds where the two sides of a border
//! were drawn a little apart, and it counts regions that meet at a corner
//! or lie across a narrow strait, which also look wrong in one colour.

use crate::mvt::Point;

/// How many numbers the colouring aims to stay within. A map of regions
/// that only border along lines is planar, and the order below colours
/// any planar map with six; the few extra neighbours the grid finds have
/// not needed a seventh on the real data, and the count used is reported.
pub const TARGET: usize = 6;

/// A grid cell is this many top-zoom units a side, as a shift: 16 units,
/// about a kilometre at the equator.
const CELL_SHIFT: u32 = 4;

/// The cells the outlines pass through, each with the region that did.
pub struct Outlines {
    /// The cells along one side of the world.
    side: u64,
    /// A cell and a region in one number, the cell in the high half, so
    /// sorting brings a cell's regions together.
    passes: Vec<u64>,
}

impl Outlines {
    /// For rings on a grid `world` units across.
    pub fn new(world: i32) -> Outlines {
        Outlines { side: (world as u64 >> CELL_SHIFT).max(1), passes: Vec::new() }
    }

    /// One ring of a region, on the top zoom's grid.
    pub fn ring(&mut self, region: u32, ring: &[Point]) {
        let Some(&last) = ring.last() else { return };
        let side = self.side;
        // The world's right edge is its left edge again: what ends at the
        // antimeridian is a neighbour of what starts there. The bottom
        // edge is just the last row.
        let column = |x: i64| (x.max(0) as u64 >> CELL_SHIFT) % side;
        let row = |y: i64| (y.max(0) as u64 >> CELL_SHIFT).min(side - 1);
        let mut from = last;
        for &to in ring {
            // Along the edge in steps of half a cell at most, so the edge
            // is marked all along and not only at its ends.
            let (dx, dy) = (i64::from(to[0] - from[0]), i64::from(to[1] - from[1]));
            let steps = (dx.abs().max(dy.abs()) >> (CELL_SHIFT - 1)) + 1;
            for i in 1..=steps {
                let x = i64::from(from[0]) + dx * i / steps;
                let y = i64::from(from[1]) + dy * i / steps;
                self.passes.push((row(y) * side + column(x)) << 32 | u64::from(region));
            }
            from = to;
        }
    }

    /// Each region's neighbours, in order. `regions` is how many there are.
    pub fn neighbours(mut self, regions: usize) -> Vec<Vec<u32>> {
        self.passes.sort_unstable();
        self.passes.dedup();
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        let mut at = 0;
        while at < self.passes.len() {
            let cell = self.passes[at] >> 32;
            let end = at + self.passes[at..].iter().take_while(|pass| *pass >> 32 == cell).count();
            // The regions of one cell, ascending and each once.
            let here = &self.passes[at..end];
            for (i, a) in here.iter().enumerate() {
                for b in &here[i + 1..] {
                    pairs.push((*a as u32, *b as u32));
                }
            }
            at = end;
        }
        pairs.sort_unstable();
        pairs.dedup();
        let mut neighbours = vec![Vec::new(); regions];
        for (a, b) in pairs {
            neighbours[a as usize].push(b);
            neighbours[b as usize].push(a);
        }
        for list in &mut neighbours {
            list.sort_unstable();
        }
        neighbours
    }
}

/// A number for every region, none shared with a neighbour.
///
/// The order is smallest-last: take the region with the fewest neighbours
/// left out of the map, again and again, then colour them in the reverse
/// of that. Each region then has few coloured neighbours when its turn
/// comes (five at most on a planar map), so one of six numbers is free.
/// Among the free ones it takes the least used so far: a palette's colours
/// then cover about the same number of regions each, where first-fit
/// would paint half the world in the first. Ties go to the lower number
/// and the lower region, so nothing depends on chance.
pub fn color(neighbours: &[Vec<u32>]) -> Vec<u32> {
    let n = neighbours.len();
    let mut left: Vec<usize> = neighbours.iter().map(Vec::len).collect();
    let mut taken = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for _ in 0..n {
        let Some(next) = (0..n).filter(|&region| !taken[region]).min_by_key(|&region| (left[region], region)) else { break };
        taken[next] = true;
        order.push(next);
        for &other in &neighbours[next] {
            if !taken[other as usize] {
                left[other as usize] -= 1;
            }
        }
    }
    const NONE: u32 = u32::MAX;
    let mut numbers = vec![NONE; n];
    let mut uses = vec![0usize; TARGET];
    for &region in order.iter().rev() {
        let around: Vec<u32> = neighbours[region].iter().map(|&other| numbers[other as usize]).filter(|&number| number != NONE).collect();
        let free = (0..uses.len() as u32).filter(|number| !around.contains(number)).min_by_key(|&number| (uses[number as usize], number));
        let number = free.unwrap_or_else(|| {
            // Every number so far is a neighbour's: one more.
            uses.push(0);
            uses.len() as u32 - 1
        });
        uses[number as usize] += 1;
        numbers[region] = number;
    }
    numbers
}

/// How many numbers a colouring uses: one more than its highest.
pub fn count(numbers: &[u32]) -> u32 {
    numbers.iter().max().map_or(0, |highest| highest + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Point> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    /// A board of squares, each a region, `side` units a side.
    fn board(columns: i32, rows: i32, side: i32) -> Vec<Vec<u32>> {
        let mut outlines = Outlines::new(1 << 19);
        for row in 0..rows {
            for column in 0..columns {
                outlines.ring((row * columns + column) as u32, &square(column * side, row * side, (column + 1) * side, (row + 1) * side));
            }
        }
        outlines.neighbours((columns * rows) as usize)
    }

    #[test]
    fn squares_that_touch_are_neighbours_corners_included() {
        let neighbours = board(3, 3, 1000);
        // The middle square touches all eight others; a corner one three.
        assert_eq!(neighbours[4], [0, 1, 2, 3, 5, 6, 7, 8]);
        assert_eq!(neighbours[0], [1, 3, 4]);
        // Far enough apart is not a neighbour: a cell is 16 units.
        let mut outlines = Outlines::new(1 << 19);
        outlines.ring(0, &square(0, 0, 1000, 1000));
        outlines.ring(1, &square(1040, 0, 2000, 1000));
        outlines.ring(2, &square(2008, 0, 3000, 1000));
        assert_eq!(outlines.neighbours(3), [vec![], vec![2], vec![1]]);
    }

    #[test]
    fn a_long_edge_is_a_neighbour_all_along() {
        // One long side with a point at each end only, and a small square
        // against its middle: no point in common.
        let mut outlines = Outlines::new(1 << 19);
        outlines.ring(0, &square(0, 0, 100_000, 1000));
        outlines.ring(1, &square(50_000, 1000, 50_100, 1100));
        assert_eq!(outlines.neighbours(2), [vec![1], vec![0]]);
    }

    #[test]
    fn no_two_neighbours_share_a_number_and_six_are_enough() {
        for (columns, rows) in [(1, 1), (2, 1), (5, 5), (12, 9), (30, 30)] {
            let neighbours = board(columns, rows, 1000);
            let numbers = color(&neighbours);
            for (region, list) in neighbours.iter().enumerate() {
                for &other in list {
                    assert_ne!(numbers[region], numbers[other as usize], "{region} and {other} on a {columns}x{rows} board");
                }
            }
            assert!(count(&numbers) <= TARGET as u32, "{} numbers on a {columns}x{rows} board", count(&numbers));
            assert_eq!(color(&neighbours), numbers, "the same map gives the same numbers");
        }
    }

    #[test]
    fn the_numbers_are_spread_evenly() {
        // Twelve regions with no neighbours: two of each number.
        let numbers = color(&vec![Vec::new(); 12]);
        for number in 0..6 {
            assert_eq!(numbers.iter().filter(|n| **n == number).count(), 2);
        }
        assert_eq!(count(&numbers), 6);
        assert_eq!(count(&[]), 0);
    }

    #[test]
    fn a_map_that_needs_a_seventh_gets_it() {
        // Seven regions, every one a neighbour of every other.
        let neighbours: Vec<Vec<u32>> = (0..7).map(|a| (0..7).filter(|b| *b != a).collect()).collect();
        let mut numbers = color(&neighbours);
        numbers.sort_unstable();
        assert_eq!(numbers, [0, 1, 2, 3, 4, 5, 6]);
    }
}
