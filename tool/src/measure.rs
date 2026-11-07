//! `measure`: what a cell weighs in a build, over range requests, so spike
//! S1 can be re-run against a new build or another cell zoom. The same
//! arithmetic the cut uses, adding up the distinct tiles under a cell.

use basable_maps::cell::{span_at, tile_containing};

use crate::BoxError;
use crate::archive::Archive;

/// A named place to weigh.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub lon: f64,
    pub lat: f64,
}

impl Place {
    /// `name=lon,lat`, or `lon,lat`.
    pub fn parse(text: &str) -> Result<Place, BoxError> {
        let (name, coords) = match text.split_once('=') {
            Some((n, c)) => (n.to_owned(), c),
            None => (text.to_owned(), text),
        };
        let (lon, lat) = coords.split_once(',').ok_or("a place is name=lon,lat")?;
        Ok(Place { name, lon: lon.trim().parse()?, lat: lat.trim().parse()? })
    }
}

/// The six places spike S1 weighed.
pub fn spike_places() -> Vec<Place> {
    [
        ("Amsterdam", 4.9, 52.37),
        ("Berlin", 13.4, 52.52),
        ("London", -0.12, 51.5),
        ("Paris", 2.35, 48.86),
        ("Scottish Highlands", -4.5, 57.2),
        ("mid-Atlantic", -30.0, 40.0),
    ]
    .into_iter()
    .map(|(name, lon, lat)| Place { name: name.to_owned(), lon, lat })
    .collect()
}

/// The bytes and tile count under the cell `(cell_zoom, x, y)` at zooms
/// `from..=to`, distinct tile contents counted once, as the Python reader did.
pub async fn weigh(archive: &Archive, cell_zoom: u8, x: u32, y: u32, from: u8, to: u8) -> Result<(u64, u64), BoxError> {
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0u64;
    let mut count = 0u64;
    for z in from..=to {
        let span = span_at(cell_zoom, x, y, z)?;
        for e in archive.entries_in(span.first, span.last).await? {
            count += e.last_id().min(span.last) - e.tile_id.max(span.first) + 1;
            if seen.insert(e.offset) {
                bytes += u64::from(e.length);
            }
        }
    }
    Ok((bytes, count))
}

/// Prints the archive's shape, an addressing check, `world`'s weight and
/// each place's cell at zooms `cell_zoom - 2` to `top_zoom`.
pub async fn measure(archive: &Archive, cell_zoom: u8, top_zoom: u8, places: &[Place]) -> Result<(), BoxError> {
    let h = &archive.header;
    println!(
        "archive: zooms {}-{}, {} addressed tiles, {} distinct, {:.1} GiB of tile data, directories {:?}, root {} entries",
        h.min_zoom,
        h.max_zoom,
        h.addressed_tiles,
        h.tile_contents,
        h.data_length as f64 / (1u64 << 30) as f64,
        h.internal_compression,
        h.tile_entries
    );
    let (x, y) = tile_containing(4.9, 52.37, 12);
    match archive.tile(12, x, y).await? {
        Some(tile) => {
            let plain = crate::archive::decompress(h.tile_compression, &tile).unwrap_or_default();
            let named = plain.windows(9).any(|w| w == b"Amsterdam");
            println!("addressing check: z12 tile {x},{y} over Amsterdam: {} B, names Amsterdam: {named}", tile.len());
        }
        None => println!("addressing check: z12 tile {x},{y} over Amsterdam is missing"),
    }
    let (world, n) = weigh(archive, 0, 0, 0, 0, basable_maps::WORLD_MAX_ZOOM).await?;
    println!("world z0-{}: {} in {n} tiles", basable_maps::WORLD_MAX_ZOOM, crate::mib(world));
    let from = cell_zoom.saturating_sub(2);
    for place in places {
        let (cx, cy) = tile_containing(place.lon, place.lat, cell_zoom);
        let (bytes, count) = weigh(archive, cell_zoom, cx, cy, from, top_zoom).await?;
        println!("cell z{cell_zoom} {cx},{cy} ({}): z{from}-{top_zoom} {} in {count} tiles", place.name, crate::mib(bytes));
    }
    let t = archive.traffic();
    println!("range requests: {}, {} fetched", t.requests, crate::mib(t.bytes));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_parses_with_or_without_a_name() {
        assert_eq!(Place::parse("Amsterdam=4.9,52.37").unwrap(), Place { name: "Amsterdam".into(), lon: 4.9, lat: 52.37 });
        assert_eq!(Place::parse("4.9, 52.37").unwrap().name, "4.9, 52.37");
        assert!(Place::parse("x").is_err());
        assert_eq!(spike_places().len(), 6);
    }
}
