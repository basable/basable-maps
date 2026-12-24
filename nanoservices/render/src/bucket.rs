//! The bucket as the lookup needs it: byte ranges of objects, read
//! through the one adapter and kept. An archive's key holds its build and
//! a build is never rewritten, so a range read once is right for as long
//! as the process lives; the cache is bounded by bytes and forgets the
//! ranges asked for longest ago.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use basable_core::{BoxError, Ctx};
use basable_externaleffect::{Call, DispatchError, Unfenced};
use basable_maps::lookup::AsyncArchives;
use basable_maps::{Cell, Error, keys};
use bytes::Bytes;
use pmtiles::{AsyncBackend, BackendResponse, PmtError, PmtResult};

use crate::effects::{ReadRangeArgs, ReadRangeResult};

/// How much the cache keeps: directories and tiles of the places people
/// ask for most, a small share of the pod's memory.
pub(crate) const CACHE_BYTES: usize = 96 << 20;

/// What a reader asks for first: the header and the root directory.
const HEAD: usize = 16_384;

pub(crate) struct Cache {
    limit: usize,
    inner: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    ranges: HashMap<String, (Bytes, u64)>,
    bytes: usize,
    clock: u64,
}

impl Cache {
    pub(crate) fn new(limit: usize) -> Cache {
        Cache { limit, inner: Mutex::new(Kept::default()) }
    }

    fn get(&self, key: &str) -> Option<Bytes> {
        let mut kept = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        kept.clock += 1;
        let now = kept.clock;
        kept.ranges.get_mut(key).map(|(bytes, used)| {
            *used = now;
            bytes.clone()
        })
    }

    fn put(&self, key: String, bytes: Bytes) {
        // A range larger than a tenth of the cache would push out too much.
        if bytes.len() > self.limit / 10 {
            return;
        }
        let mut kept = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        kept.clock += 1;
        let now = kept.clock;
        if let Some((old, _)) = kept.ranges.insert(key, (bytes.clone(), now)) {
            kept.bytes -= old.len();
        }
        kept.bytes += bytes.len();
        if kept.bytes > self.limit {
            // Over the limit: forget the ranges asked for longest ago, down
            // to three quarters, so this is not done on every put.
            let mut by_age: Vec<(u64, String, usize)> = kept.ranges.iter().map(|(k, (b, used))| (*used, k.clone(), b.len())).collect();
            by_age.sort_unstable();
            let target = self.limit / 4 * 3;
            for (_, key, len) in by_age {
                if kept.bytes <= target {
                    break;
                }
                kept.ranges.remove(&key);
                kept.bytes -= len;
            }
        }
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.inner.lock().unwrap().bytes
    }
}

/// Range reads of the bucket for one request: the adapter, the cache, and
/// the request's context, so a caller who gave up stops the reading.
#[derive(Clone)]
pub(crate) struct Reader {
    pub call: Arc<Call<ReadRangeArgs, ReadRangeArgs, ReadRangeResult>>,
    pub cache: Arc<Cache>,
    pub ctx: Ctx,
}

impl Reader {
    /// `length` bytes at `offset` of an object (fewer where it ends
    /// first), or `None` when there is no such object.
    pub(crate) async fn range(&self, object: &str, offset: u64, length: usize) -> Result<Option<Bytes>, BoxError> {
        let args = ReadRangeArgs { object: object.to_owned(), offset, length: Some(length) };
        let key = args.key();
        if let Some(bytes) = self.cache.get(&key) {
            return Ok(Some(bytes));
        }
        let read = self.dispatch(args).await?;
        if let Some(bytes) = &read {
            self.cache.put(key, bytes.clone());
        }
        Ok(read)
    }

    /// A whole object, for a small document that does change: never kept.
    pub(crate) async fn whole(&self, object: &str) -> Result<Option<Bytes>, BoxError> {
        self.dispatch(ReadRangeArgs { object: object.to_owned(), offset: 0, length: None }).await
    }

    // A handler's read holds no claim: the request is the recovery.
    async fn dispatch(&self, args: ReadRangeArgs) -> Result<Option<Bytes>, BoxError> {
        match self.call.dispatch(&self.ctx, &Unfenced, args).await {
            Ok(result) => Ok(result.bytes),
            Err(DispatchError::Ambiguous(e)) | Err(DispatchError::Definitive(e)) => Err(e),
            Err(DispatchError::OwnershipLost) => Err("read_range: ownership lost".into()),
            Err(DispatchError::ReplayWindowElapsed { .. }) => Err("read_range: replay window elapsed".into()),
        }
    }
}

/// One archive in the bucket, as a `pmtiles` backend.
pub(crate) struct Backend {
    reader: Reader,
    object: String,
}

impl AsyncBackend for Backend {
    async fn read(&self, offset: u64, length: usize) -> PmtResult<BackendResponse> {
        match self.reader.range(&self.object, offset, length).await {
            Ok(Some(bytes)) => Ok(BackendResponse::new(bytes)),
            Ok(None) => Err(PmtError::Reading(std::io::Error::new(std::io::ErrorKind::NotFound, self.object.clone()))),
            Err(e) => Err(PmtError::Reading(std::io::Error::other(e.to_string()))),
        }
    }
}

/// The archives of one build, for the crate's lookup.
pub(crate) struct Build {
    pub reader: Reader,
    pub build: String,
}

/// An archive that is there, found by reading its head: the read the
/// archive's reader makes first, so it is asked of the bucket once.
/// `None` when there is no such object.
pub(crate) async fn open(reader: &Reader, object: String) -> Result<Option<Backend>, Error> {
    match reader.range(&object, 0, HEAD).await {
        Ok(Some(_)) => Ok(Some(Backend { reader: reader.clone(), object })),
        Ok(None) => Ok(None),
        Err(e) => Err(Error::Archive(PmtError::Reading(std::io::Error::other(e.to_string())))),
    }
}

impl AsyncArchives for Build {
    type Backend = Backend;

    async fn world(&self) -> Result<Backend, Error> {
        let key = keys::world(&self.build);
        open(&self.reader, key.clone()).await?.ok_or_else(|| Error::Archive(PmtError::Reading(std::io::Error::new(std::io::ErrorKind::NotFound, key))))
    }

    async fn cell(&self, cell: Cell) -> Result<Option<Backend>, Error> {
        open(&self.reader, keys::cell(&self.build, cell)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_keeps_what_was_asked_for_last() {
        let cache = Cache::new(1000);
        let chunk = |n: usize| Bytes::from(vec![0u8; n]);
        cache.put("a".into(), chunk(90));
        cache.put("b".into(), chunk(90));
        assert_eq!(cache.get("a").map(|b| b.len()), Some(90));
        // Too large to keep at all.
        cache.put("huge".into(), chunk(500));
        assert!(cache.get("huge").is_none());
        // Fill past the limit: the oldest go, the one just asked for stays.
        for i in 0..12 {
            cache.put(format!("f{i}"), chunk(90));
            assert!(cache.get("a").is_some());
        }
        assert!(cache.bytes() <= 1000);
        assert!(cache.get("b").is_none());
        assert!(cache.get("f11").is_some());
        // The same key again replaces and does not count twice.
        let before = cache.bytes();
        cache.put("a".into(), chunk(90));
        assert_eq!(cache.bytes(), before);
    }
}
