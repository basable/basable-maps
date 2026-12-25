//! `cut`: `world` and every cell with anything in it, each assembled from
//! the source's directories and tiles through pmtiles' stream writer and
//! put in the public bucket under its key. A cell whose object already
//! carries the hash is skipped, so a run that was cut short continues; a
//! cell the previous run's shard lists and the bucket still holds is
//! skipped without being cut again. The pod holds a few cells at a time,
//! bounded by their bytes ([`IN_FLIGHT_MIB`]), not only by their count.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

use basable_maps::{Bounds, CELL_MAX_ZOOM, CELL_MIN_ZOOM, Cell, CellEntry, SHARD_ZOOM, Shard, ShardDocument, WORLD_MAX_ZOOM, cell, keys};
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use object_store::ObjectStore;
use pmtiles::{PmTilesWriter, TileCoord, TileId, TileType};
use tokio::sync::Semaphore;

use crate::archive::{Archive, Entry};
use crate::bucket::{get, head, put_archive, put_json, sha256};
use crate::{BoxError, mib};

/// Which cells a run cuts: the planet, the shards under a bounding box, or
/// a list of shards (preview publishes the Netherlands this way).
#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    All,
    Bbox(Bounds),
    Shards(Vec<Shard>),
}

impl Selection {
    /// The shards of the selection, row by row.
    pub fn shards(&self) -> Vec<Shard> {
        match self {
            Selection::All => {
                let n = 1u32 << SHARD_ZOOM;
                (0..n).flat_map(|y| (0..n).map(move |x| Shard { x, y })).collect()
            }
            Selection::Bbox(b) => {
                let (x0, y0) = cell::tile_containing(b.west, b.north, SHARD_ZOOM);
                let (x1, y1) = cell::tile_containing(b.east, b.south, SHARD_ZOOM);
                (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| Shard { x, y })).collect()
            }
            Selection::Shards(shards) => shards.clone(),
        }
    }

    /// `w,s,e,n` in degrees.
    pub fn parse_bbox(text: &str) -> Result<Selection, BoxError> {
        let parts: Vec<f64> = text.split(',').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>()?;
        let [west, south, east, north] = parts[..] else {
            return Err("a bounding box is west,south,east,north".into());
        };
        if west >= east || south >= north {
            return Err("a bounding box has west < east and south < north".into());
        }
        Ok(Selection::Bbox(Bounds { west, south, east, north }))
    }

    /// `x/y,x/y,...` of zoom-6 tiles.
    pub fn parse_shards(text: &str) -> Result<Selection, BoxError> {
        let mut shards = Vec::new();
        for part in text.split(',') {
            let (x, y) = part.trim().split_once('/').ok_or("a shard is x/y")?;
            shards.push(Shard::new(x.parse()?, y.parse()?)?);
        }
        Ok(Selection::Shards(shards))
    }
}

/// What a cut did, for the log and the tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub cells_cut: u64,
    pub cells_skipped: u64,
    pub cells_empty: u64,
    pub bytes_uploaded: u64,
    pub shards_written: u64,
}

/// The whole cut: `world`, then the selection's shards.
pub async fn cut(
    source: Arc<Archive>,
    public: Arc<dyn ObjectStore>,
    build: &str,
    selection: &Selection,
    jobs: usize,
) -> Result<Report, BoxError> {
    let mut report = Report::default();
    cut_world(&source, &*public, build, &mut report).await?;
    for shard in selection.shards() {
        cut_shard(Arc::clone(&source), Arc::clone(&public), build, shard, jobs, &mut report).await?;
    }
    println!(
        "cut {build}: {} cells cut, {} skipped, {} empty, {} uploaded, {} shards written",
        report.cells_cut, report.cells_skipped, report.cells_empty, mib(report.bytes_uploaded), report.shards_written
    );
    Ok(report)
}

/// `world`: every tile of zooms 0 to 6, with the build's own metadata.
pub async fn cut_world(source: &Archive, public: &dyn ObjectStore, build: &str, report: &mut Report) -> Result<(), BoxError> {
    let key = keys::world(build);
    let last = pmtiles::PYRAMID_SIZE_BY_ZOOM[usize::from(WORLD_MAX_ZOOM) + 1] - 1;
    let entries = source.entries_in(0, last).await?;
    let metadata = source.metadata().await?;
    let bytes = assemble(source, &entries, 0, WORLD_MAX_ZOOM, world_bounds(), metadata).await?;
    let hash = sha256(&bytes);
    if head(public, &key).await? == Some((bytes.len() as u64, Some(hash.clone()))) {
        println!("world: {} already there", mib(bytes.len() as u64));
        return Ok(());
    }
    report.bytes_uploaded += bytes.len() as u64;
    println!("world: {} in {} entries, uploading", mib(bytes.len() as u64), entries.len());
    put_archive(public, &key, bytes, &hash).await
}

fn world_bounds() -> Bounds {
    cell::tile_bounds(0, 0, 0)
}

/// The tile bytes of the cells being cut at once, in MiB. `--jobs` bounds
/// how many cells are in flight; this bounds what they weigh, because a
/// cell is held in memory about twice over (its tiles as fetched, and the
/// archive written from them) and cells differ a hundredfold: the ocean is
/// a few hundred bytes, a city centre 100 MiB, Tokyo 196. Four city cells
/// at once would pass the Job's limit; under this budget they take turns,
/// and a cell heavier than the whole budget is cut alone.
pub const IN_FLIGHT_MIB: u32 = 256;

/// What a cell takes of the budget: the MiB of its distinct tiles, at
/// least one, at most all of it.
fn weight(entries: &[Entry]) -> u32 {
    let mut seen = HashSet::new();
    let bytes: u64 = entries.iter().filter(|e| seen.insert((e.offset, e.length))).map(|e| u64::from(e.length)).sum();
    u32::try_from(bytes.div_ceil(1 << 20)).unwrap_or(IN_FLIGHT_MIB).clamp(1, IN_FLIGHT_MIB)
}

/// One shard: its 64 cells, then its document.
pub async fn cut_shard(
    source: Arc<Archive>,
    public: Arc<dyn ObjectStore>,
    build: &str,
    shard: Shard,
    jobs: usize,
    report: &mut Report,
) -> Result<(), BoxError> {
    let key = keys::shard(build, shard);
    let previous = match get(&*public, &key).await? {
        Some(json) => Some(ShardDocument::from_json(&json)?),
        None => None,
    };
    let build = build.to_owned();
    let budget = Arc::new(Semaphore::new(IN_FLIGHT_MIB as usize));
    let results: Vec<Result<Outcome, BoxError>> = stream::iter(shard.cells())
        .map(|cell| {
            let source = Arc::clone(&source);
            let public = Arc::clone(&public);
            let budget = Arc::clone(&budget);
            let build = build.clone();
            let listed = previous.as_ref().and_then(|p| p.cell(cell.x, cell.y).cloned());
            async move { cut_cell(&source, &*public, &build, cell, listed, &budget).await }
        })
        .buffer_unordered(jobs.max(1))
        .collect()
        .await;
    let mut entries = Vec::new();
    for result in results {
        match result? {
            Outcome::Cut(entry, bytes) => {
                report.cells_cut += 1;
                report.bytes_uploaded += bytes;
                entries.push(entry);
            }
            Outcome::Skipped(entry) => {
                report.cells_skipped += 1;
                entries.push(entry);
            }
            Outcome::Empty => report.cells_empty += 1,
        }
    }
    let document = ShardDocument::new(&build, shard, entries);
    if previous.as_ref() == Some(&document) {
        return Ok(());
    }
    if document.cells.is_empty() {
        // Nothing under this zoom-6 tile: no shard, as the contract says.
        return Ok(());
    }
    let total: u64 = document.cells.iter().map(|c| c.bytes).sum();
    println!("shard {}/{}: {} cells, {}", shard.x, shard.y, document.cells.len(), mib(total));
    put_json(&*public, &key, document.to_json()).await?;
    report.shards_written += 1;
    Ok(())
}

enum Outcome {
    Cut(CellEntry, u64),
    Skipped(CellEntry),
    Empty,
}

async fn cut_cell(
    source: &Archive,
    public: &dyn ObjectStore,
    build: &str,
    cell: Cell,
    listed: Option<CellEntry>,
    budget: &Semaphore,
) -> Result<Outcome, BoxError> {
    let key = keys::cell(build, cell);
    let there = head(public, &key).await?;
    // Listed by the last run and still there as listed: nothing to cut.
    if let (Some(listed), Some((bytes, Some(hash)))) = (&listed, &there)
        && listed.bytes == *bytes
        && listed.sha256 == *hash
    {
        return Ok(Outcome::Skipped(listed.clone()));
    }
    let mut entries = Vec::new();
    for z in CELL_MIN_ZOOM..=CELL_MAX_ZOOM {
        let span = cell.span(z)?;
        entries.extend(source.entries_in(span.first, span.last).await?);
    }
    if entries.is_empty() {
        return Ok(Outcome::Empty);
    }
    // Held until the archive is in the bucket: from here the cell's tiles
    // and then its archive are in memory.
    let _held = budget.acquire_many(weight(&entries)).await?;
    let metadata = format!(
        r#"{{"name":"basable-maps {build} cell {}/{}","attribution":"{}"}}"#,
        cell.x,
        cell.y,
        basable_maps::ATTRIBUTION
    );
    let bytes = assemble(source, &entries, CELL_MIN_ZOOM, CELL_MAX_ZOOM, cell.bounds(), metadata).await?;
    let hash = sha256(&bytes);
    let entry = CellEntry { x: cell.x, y: cell.y, bytes: bytes.len() as u64, sha256: hash.clone() };
    if there == Some((entry.bytes, Some(hash.clone()))) {
        return Ok(Outcome::Skipped(entry));
    }
    let uploaded = bytes.len() as u64;
    put_archive(public, &key, bytes, &hash).await?;
    Ok(Outcome::Cut(entry, uploaded))
}

/// A `Write + Seek` over a buffer the caller keeps a handle on, since the
/// writer consumes its output.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Cursor<Vec<u8>>>>);

impl Write for Buffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("buffer").write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().expect("buffer").flush()
    }
}

impl Seek for Buffer {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.lock().expect("buffer").seek(pos)
    }
}

/// An archive of `entries`' tiles, fetched from the source and written in
/// tile-id order through the stream writer, which stores identical tiles
/// once. The tiles are copied as stored: the source's compression is the
/// archive's.
async fn assemble(
    source: &Archive,
    entries: &[Entry],
    min_zoom: u8,
    max_zoom: u8,
    bounds: Bounds,
    metadata: String,
) -> Result<Bytes, BoxError> {
    let tiles = source.fetch(entries).await?;
    let header = source.header.clone();
    let mut entries = entries.to_vec();
    entries.sort_by_key(|e| e.tile_id);
    entries.dedup();
    // The writer hashes and compresses the directories: CPU, off the
    // runtime's threads.
    let bytes = tokio::task::spawn_blocking(move || write(entries, tiles, header, min_zoom, max_zoom, bounds, metadata)).await??;
    Ok(bytes)
}

fn write(
    entries: Vec<Entry>,
    tiles: HashMap<(u64, u32), Bytes>,
    header: crate::archive::Header,
    min_zoom: u8,
    max_zoom: u8,
    bounds: Bounds,
    metadata: String,
) -> Result<Bytes, BoxError> {
    let out = Buffer::default();
    let center = ((bounds.west + bounds.east) / 2.0, (bounds.south + bounds.north) / 2.0);
    let mut writer = PmTilesWriter::new(if header.tile_type == TileType::Unknown { TileType::Mvt } else { header.tile_type })
        .precompressed(header.tile_compression)
        .min_zoom(min_zoom)
        .max_zoom(max_zoom)
        .bounds(bounds.west, bounds.south, bounds.east, bounds.north)
        .center(center.0, center.1)
        .center_zoom(min_zoom)
        .metadata(metadata)
        .create(out.clone())?;
    for e in &entries {
        let data = tiles.get(&(e.offset, e.length)).ok_or("a tile the fetch did not bring")?;
        for id in e.tile_id..=e.last_id() {
            let coord = TileCoord::from(TileId::new(id)?);
            writer.add_tile(coord, data)?;
        }
    }
    writer.finalize()?;
    let cursor = std::mem::take(&mut *out.0.lock().expect("buffer"));
    Ok(Bytes::from(cursor.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_names_its_shards() {
        assert_eq!(Selection::All.shards().len(), 4096);
        let nl = Selection::parse_bbox("3.3,50.7,7.3,53.6").unwrap();
        let shards = nl.shards();
        assert!(shards.contains(&Shard { x: 32, y: 21 }));
        assert!(shards.len() <= 4);
        assert_eq!(Selection::parse_shards("32/21, 33/21").unwrap(), Selection::Shards(vec![Shard { x: 32, y: 21 }, Shard { x: 33, y: 21 }]));
        assert!(Selection::parse_bbox("1,2,3").is_err());
        assert!(Selection::parse_bbox("5,2,3,4").is_err());
        assert!(Selection::parse_shards("64/0").is_err());
    }

    #[test]
    fn a_cell_weighs_its_distinct_tiles_within_the_budget() {
        let tile = |tile_id, offset, length| Entry { tile_id, run_length: 1, length, offset };
        // The ocean: one small tile named by every id. It still takes a permit.
        assert_eq!(weight(&[tile(1, 0, 300), tile(2, 0, 300), tile(3, 0, 300)]), 1);
        // Two tiles of 3 MiB, one of them named twice, and a third of 1 byte: 6 MiB and a bit.
        let three = 3 << 20;
        assert_eq!(weight(&[tile(1, 0, three), tile(2, 0, three), tile(3, u64::from(three), three), tile(4, 99, 1)]), 7);
        // Heavier than the whole budget: all of it, so the cell is cut alone and never waits for ever.
        let heavy: Vec<Entry> = (0..200).map(|i| tile(i, i << 32, 2 << 20)).collect();
        assert_eq!(weight(&heavy), IN_FLIGHT_MIB);
    }
}
