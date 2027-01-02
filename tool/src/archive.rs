//! A PMTiles v3 archive read by range over an object store, walked by
//! tile-id span: what the Python reader of spike S1 did, in Rust. pmtiles'
//! own readers answer one tile at a time and keep their directories to
//! themselves; a cut needs every entry of a span, so this reads the header
//! and the directories itself. The format is small: a 127-byte header,
//! then directories of varints.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use flate2::bufread::GzDecoder;
use object_store::{ObjectStore, ObjectStoreExt};
use object_store::path::Path;
use pmtiles::{Compression, TileType};

use crate::BoxError;

/// The header's size; the root directory follows within the first 16 KiB.
pub const HEADER_LEN: usize = 127;
/// What a reader fetches first: the header and, in a well-made archive,
/// the whole root directory.
pub const INITIAL_LEN: usize = 16_384;

/// The fields of the header a cut reads.
#[derive(Clone, Debug)]
pub struct Header {
    pub root_offset: u64,
    pub root_length: u64,
    pub metadata_offset: u64,
    pub metadata_length: u64,
    pub leaf_offset: u64,
    pub leaf_length: u64,
    pub data_offset: u64,
    pub data_length: u64,
    pub addressed_tiles: u64,
    pub tile_entries: u64,
    pub tile_contents: u64,
    pub clustered: bool,
    pub internal_compression: Compression,
    pub tile_compression: Compression,
    pub tile_type: TileType,
    pub min_zoom: u8,
    pub max_zoom: u8,
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Result<Header, BoxError> {
        if bytes.len() < HEADER_LEN || &bytes[..7] != b"PMTiles" {
            return Err("not a PMTiles archive".into());
        }
        if bytes[7] != 3 {
            return Err(format!("PMTiles version {} is not 3", bytes[7]).into());
        }
        let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
        let compression = |at: usize| -> Result<Compression, BoxError> {
            Ok(match bytes[at] {
                1 => Compression::None,
                2 => Compression::Gzip,
                3 => Compression::Brotli,
                4 => Compression::Zstd,
                other => return Err(format!("compression {other} unknown").into()),
            })
        };
        let tile_type = match bytes[99] {
            1 => TileType::Mvt,
            2 => TileType::Png,
            3 => TileType::Jpeg,
            4 => TileType::Webp,
            5 => TileType::Avif,
            6 => TileType::Mlt,
            _ => TileType::Unknown,
        };
        Ok(Header {
            root_offset: u64_at(8),
            root_length: u64_at(16),
            metadata_offset: u64_at(24),
            metadata_length: u64_at(32),
            leaf_offset: u64_at(40),
            leaf_length: u64_at(48),
            data_offset: u64_at(56),
            data_length: u64_at(64),
            addressed_tiles: u64_at(72),
            tile_entries: u64_at(80),
            tile_contents: u64_at(88),
            clustered: bytes[96] == 1,
            internal_compression: compression(97)?,
            tile_compression: compression(98)?,
            tile_type,
            min_zoom: bytes[100],
            max_zoom: bytes[101],
        })
    }
}

/// One directory entry: a tile, a run of identical tiles, or (run 0) a
/// leaf directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tile_id: u64,
    pub run_length: u32,
    pub length: u32,
    pub offset: u64,
}

impl Entry {
    pub fn is_leaf(&self) -> bool {
        self.run_length == 0
    }

    /// The last tile id of the run.
    pub fn last_id(&self) -> u64 {
        self.tile_id + u64::from(self.run_length.max(1)) - 1
    }
}

fn varint(buf: &[u8], pos: &mut usize) -> Result<u64, BoxError> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *buf.get(*pos).ok_or("directory ends inside a varint")?;
        *pos += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Ok(value);
        }
        shift += 7;
        if shift > 63 {
            return Err("varint too long".into());
        }
    }
}

/// Parses a decompressed directory.
pub fn parse_directory(buf: &[u8]) -> Result<Vec<Entry>, BoxError> {
    let mut pos = 0;
    let n = varint(buf, &mut pos)? as usize;
    let mut entries = vec![Entry { tile_id: 0, run_length: 0, length: 0, offset: 0 }; n];
    let mut id = 0u64;
    for e in &mut entries {
        id += varint(buf, &mut pos)?;
        e.tile_id = id;
    }
    for e in &mut entries {
        e.run_length = varint(buf, &mut pos)? as u32;
    }
    for e in &mut entries {
        e.length = varint(buf, &mut pos)? as u32;
    }
    for i in 0..n {
        let v = varint(buf, &mut pos)?;
        entries[i].offset = if v == 0 {
            let prev = entries.get(i.wrapping_sub(1)).ok_or("first offset is relative")?;
            prev.offset + u64::from(prev.length)
        } else {
            v - 1
        };
    }
    Ok(entries)
}

pub fn decompress(compression: Compression, bytes: &[u8]) -> Result<Vec<u8>, BoxError> {
    match compression {
        Compression::None => Ok(bytes.to_vec()),
        Compression::Gzip => {
            let mut out = Vec::with_capacity(bytes.len() * 3);
            GzDecoder::new(bytes).read_to_end(&mut out)?;
            Ok(out)
        }
        other => Err(format!("{other:?} directories are not supported; builds use gzip").into()),
    }
}

/// How often the source was asked, and for how much: measure's report.
#[derive(Debug, Default)]
pub struct Traffic {
    pub requests: u64,
    pub bytes: u64,
}

/// How many entries of leaf directories an archive keeps decoded. A planet
/// build has hundreds of millions of entries in a few thousand leaves, and
/// an entry is 24 bytes here: kept as they were touched, with no bound,
/// they were what grew the first planet cut to its pod's 1 GiB after a
/// third of the world, four times over (2027-01-01). Two million entries
/// are 48 MiB, and hold the leaves a shard's cells share many times over,
/// since tile ids run along a curve and neighbours sit in the same leaves.
pub const LEAF_CACHE_ENTRIES: usize = 2_000_000;

/// The leaf directories kept decoded, the least recently read dropped
/// first once they hold more than `budget` entries. The leaf just read
/// always stays, whatever its size: the caller is holding it anyway.
struct Leaves {
    kept: HashMap<u64, (Arc<Vec<Entry>>, u64)>,
    entries: usize,
    budget: usize,
    clock: u64,
}

impl Leaves {
    fn new(budget: usize) -> Leaves {
        Leaves { kept: HashMap::new(), entries: 0, budget, clock: 0 }
    }

    fn get(&mut self, offset: u64) -> Option<Arc<Vec<Entry>>> {
        self.clock += 1;
        let (leaf, read) = self.kept.get_mut(&offset)?;
        *read = self.clock;
        Some(Arc::clone(leaf))
    }

    fn insert(&mut self, offset: u64, leaf: Arc<Vec<Entry>>) {
        self.clock += 1;
        self.entries += leaf.len();
        if let Some((old, _)) = self.kept.insert(offset, (leaf, self.clock)) {
            self.entries -= old.len();
        }
        while self.entries > self.budget {
            let oldest = self.kept.iter().filter(|(at, _)| **at != offset).min_by_key(|(_, (_, read))| *read).map(|(at, _)| *at);
            let Some(oldest) = oldest else { break };
            if let Some((gone, _)) = self.kept.remove(&oldest) {
                self.entries -= gone.len();
            }
        }
    }
}

/// An archive in an object store, its header and root directory read once,
/// its leaf directories kept as they are touched, up to
/// `LEAF_CACHE_ENTRIES`.
pub struct Archive {
    store: Arc<dyn ObjectStore>,
    path: Path,
    pub header: Header,
    root: Vec<Entry>,
    leaves: Mutex<Leaves>,
    traffic: Mutex<Traffic>,
}

impl Archive {
    pub async fn open(store: Arc<dyn ObjectStore>, path: Path) -> Result<Archive, BoxError> {
        let traffic = Mutex::new(Traffic::default());
        let head = store.get_range(&path, 0..INITIAL_LEN as u64).await?;
        {
            let mut t = traffic.lock().expect("traffic");
            t.requests += 1;
            t.bytes += head.len() as u64;
        }
        let header = Header::parse(&head)?;
        let root_end = header.root_offset + header.root_length;
        if root_end > head.len() as u64 {
            return Err("root directory past the first 16 KiB".into());
        }
        let root = parse_directory(&decompress(
            header.internal_compression,
            &head[header.root_offset as usize..root_end as usize],
        )?)?;
        Ok(Archive { store, path, header, root, leaves: Mutex::new(Leaves::new(LEAF_CACHE_ENTRIES)), traffic })
    }

    pub fn traffic(&self) -> Traffic {
        let t = self.traffic.lock().expect("traffic");
        Traffic { requests: t.requests, bytes: t.bytes }
    }

    /// `length` bytes at `offset` of the archive.
    pub async fn read(&self, offset: u64, length: u64) -> Result<Bytes, BoxError> {
        let bytes = self.store.get_range(&self.path, offset..offset + length).await?;
        if bytes.len() as u64 != length {
            return Err(format!("read {} bytes at {offset}, wanted {length}", bytes.len()).into());
        }
        let mut t = self.traffic.lock().expect("traffic");
        t.requests += 1;
        t.bytes += length;
        Ok(bytes)
    }

    /// The archive's metadata, decompressed JSON text.
    pub async fn metadata(&self) -> Result<String, BoxError> {
        if self.header.metadata_length == 0 {
            return Ok("{}".to_owned());
        }
        let raw = self.read(self.header.metadata_offset, self.header.metadata_length).await?;
        Ok(String::from_utf8(decompress(self.header.internal_compression, &raw)?)?)
    }

    async fn leaf(&self, offset: u64, length: u32) -> Result<Arc<Vec<Entry>>, BoxError> {
        if let Some(leaf) = self.leaves.lock().expect("leaves").get(offset) {
            return Ok(leaf);
        }
        let raw = self.read(self.header.leaf_offset + offset, u64::from(length)).await?;
        let leaf = Arc::new(parse_directory(&decompress(self.header.internal_compression, &raw)?)?);
        self.leaves.lock().expect("leaves").insert(offset, Arc::clone(&leaf));
        Ok(leaf)
    }

    /// Every tile entry whose run intersects `[first, last]`, in tile-id
    /// order. Leaf directories are read as they are touched; one level of
    /// leaves, as the builds have.
    pub async fn entries_in(&self, first: u64, last: u64) -> Result<Vec<Entry>, BoxError> {
        let mut out = Vec::new();
        for (i, e) in self.root.iter().enumerate() {
            if e.is_leaf() {
                // A leaf covers the ids from its own up to the next entry's.
                let span_end = self.root.get(i + 1).map_or(u64::MAX, |n| n.tile_id - 1);
                if e.tile_id <= last && span_end >= first {
                    for l in self.leaf(e.offset, e.length).await?.iter() {
                        if !l.is_leaf() && l.tile_id <= last && l.last_id() >= first {
                            out.push(*l);
                        }
                    }
                }
            } else if e.tile_id <= last && e.last_id() >= first {
                out.push(*e);
            }
        }
        Ok(out)
    }

    /// One tile's stored bytes, for a check that the addressing is right.
    pub async fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Bytes>, BoxError> {
        let id = basable_maps::cell::tile_id(z, x, y)?;
        let Some(e) = self.entries_in(id, id).await?.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(self.read(self.header.data_offset + e.offset, u64::from(e.length)).await?))
    }

    /// The bytes of `entries`' tiles, fetched in as few range reads as the
    /// layout allows: entries sorted by offset are read in one request per
    /// run of neighbours, so a cell of a thousand tiles costs a handful of
    /// requests, not a thousand.
    pub async fn fetch(&self, entries: &[Entry]) -> Result<HashMap<(u64, u32), Bytes>, BoxError> {
        let mut wanted: Vec<(u64, u32)> = entries.iter().map(|e| (e.offset, e.length)).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut out = HashMap::with_capacity(wanted.len());
        let mut i = 0;
        while i < wanted.len() {
            // Grow the read while the next tile is close and the read stays
            // small enough to hold twice over.
            let start = wanted[i].0;
            let mut end = start + u64::from(wanted[i].1);
            let mut j = i + 1;
            while j < wanted.len() {
                let (o, l) = wanted[j];
                if o > end + MAX_GAP || o + u64::from(l) - start > MAX_READ {
                    break;
                }
                end = end.max(o + u64::from(l));
                j += 1;
            }
            let chunk = self.read(self.header.data_offset + start, end - start).await?;
            for &(o, l) in &wanted[i..j] {
                let from = (o - start) as usize;
                out.insert((o, l), chunk.slice(from..from + l as usize));
            }
            i = j;
        }
        Ok(out)
    }
}

/// A gap between two tiles worth reading through rather than asking twice.
const MAX_GAP: u64 = 256 * 1024;
/// The most one range read asks for.
const MAX_READ: u64 = 16 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_round_trips_through_the_varints() {
        // Three entries: a tile, a run of two sharing it, and a leaf.
        // count=3; ids 5, +0, +7; runs 1, 2, 0; lengths 10, 10, 20; offsets 1 (=0), 1 (=0), 0 (=prev end 10).
        let buf = [3u8, 5, 0, 7, 1, 2, 0, 10, 10, 20, 1, 1, 0];
        let entries = parse_directory(&buf).unwrap();
        assert_eq!(entries[0], Entry { tile_id: 5, run_length: 1, length: 10, offset: 0 });
        assert_eq!(entries[1], Entry { tile_id: 5, run_length: 2, length: 10, offset: 0 });
        assert_eq!(entries[2], Entry { tile_id: 12, run_length: 0, length: 20, offset: 10 });
        assert!(entries[2].is_leaf());
        assert_eq!(entries[1].last_id(), 6);
    }

    fn leaf_of(entries: usize) -> Arc<Vec<Entry>> {
        Arc::new(vec![Entry { tile_id: 0, run_length: 1, length: 1, offset: 0 }; entries])
    }

    #[test]
    fn the_leaves_kept_stay_under_their_budget() {
        let mut leaves = Leaves::new(10);
        // A walk over far more leaves than the budget holds, as a planet
        // cut is: what is kept never passes the budget.
        for offset in 0..1_000u64 {
            leaves.insert(offset, leaf_of(4));
            assert!(leaves.entries <= 10, "{} entries kept after leaf {offset}", leaves.entries);
            assert_eq!(leaves.entries, leaves.kept.values().map(|(l, _)| l.len()).sum::<usize>());
        }
        assert_eq!(leaves.kept.len(), 2);
        assert!(leaves.get(999).is_some() && leaves.get(998).is_some());
        assert!(leaves.get(0).is_none());
    }

    #[test]
    fn the_leaf_read_longest_ago_goes_first() {
        let mut leaves = Leaves::new(10);
        leaves.insert(1, leaf_of(4));
        leaves.insert(2, leaf_of(4));
        // 1 is read again, so 2 is the older of the two when 3 needs room.
        assert!(leaves.get(1).is_some());
        leaves.insert(3, leaf_of(4));
        assert!(leaves.get(2).is_none());
        assert!(leaves.get(1).is_some() && leaves.get(3).is_some());
    }

    #[test]
    fn a_leaf_larger_than_the_budget_is_kept_alone() {
        let mut leaves = Leaves::new(10);
        leaves.insert(1, leaf_of(4));
        leaves.insert(2, leaf_of(50));
        assert!(leaves.get(1).is_none());
        assert_eq!(leaves.get(2).map(|l| l.len()), Some(50));
        // The next one takes its place.
        leaves.insert(3, leaf_of(4));
        assert!(leaves.get(2).is_none());
        assert_eq!(leaves.entries, 4);
        // The same leaf put twice is counted once.
        leaves.insert(3, leaf_of(4));
        assert_eq!(leaves.entries, 4);
    }

    #[test]
    fn a_header_is_refused_unless_it_is_v3() {
        assert!(Header::parse(b"nothing").is_err());
        let mut h = vec![0u8; HEADER_LEN];
        h[..7].copy_from_slice(b"PMTiles");
        h[7] = 2;
        assert!(Header::parse(&h).unwrap_err().to_string().contains("version 2"));
        h[7] = 3;
        h[97] = 2;
        h[98] = 2;
        h[99] = 1;
        h[101] = 15;
        let header = Header::parse(&h).unwrap();
        assert_eq!(header.internal_compression, Compression::Gzip);
        assert_eq!(header.tile_type, TileType::Mvt);
        assert_eq!(header.max_zoom, 15);
    }
}
