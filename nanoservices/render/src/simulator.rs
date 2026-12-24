//! The in-memory simulator of the bucket: objects by key, read by range,
//! with faults injected. Drives the effect audit and the tests; the
//! receiver's store the audit's `landed_count` observes.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use basable_core::{BoxError, Ctx};
use basable_externaleffect::{TransportError, definitive};
use bytes::Bytes;

use crate::effects::*;
use crate::provider::Provider;

#[derive(Default)]
pub struct Simulator {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// What the bucket holds.
    objects: HashMap<String, Bytes>,
    /// The distinct keys that landed, per operation.
    landed: HashMap<&'static str, HashSet<String>>,
    /// How many calls reached the bucket, per operation: what a cache saves.
    calls: HashMap<&'static str, u64>,
    /// Per-operation fault: the next N calls fail this way.
    faults: HashMap<&'static str, (Fault, u32)>,
}

#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// A transport failure after the call landed (ack loss): a
    /// `TransportError`, which every classifier holds ambiguous.
    AckLoss,
    /// A structured refusal before anything landed: `definitive(..)`.
    Refused,
}

impl Simulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts an object into the bucket.
    pub fn put(&self, key: impl Into<String>, bytes: impl Into<Bytes>) {
        self.lock().objects.insert(key.into(), bytes.into());
    }

    /// How many distinct keys landed for an operation.
    pub fn landed_count(&self, op: &'static str) -> usize {
        self.lock().landed.get(op).map_or(0, HashSet::len)
    }

    /// Whether `key` landed for an operation.
    pub fn landed(&self, op: &'static str, key: &str) -> bool {
        self.lock().landed.get(op).is_some_and(|k| k.contains(key))
    }

    /// How many calls of an operation reached the bucket.
    pub fn calls(&self, op: &'static str) -> u64 {
        self.lock().calls.get(op).copied().unwrap_or(0)
    }

    pub fn inject(&self, op: &'static str, fault: Fault, times: u32) {
        self.lock().faults.insert(op, (fault, times));
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A poisoned lock means a test panicked mid-call; the state is still
        // worth reading for the assertion that follows.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn apply(&self, op: &'static str, key: &str) -> Result<(), BoxError> {
        let mut inner = self.lock();
        *inner.calls.entry(op).or_default() += 1;
        let fault = match inner.faults.get_mut(op) {
            Some((f, n)) if *n > 0 => {
                *n -= 1;
                Some(*f)
            }
            _ => None,
        };
        if let Some(Fault::Refused) = fault {
            return Err(definitive(format!("{op}: refused")));
        }
        inner.landed.entry(op).or_default().insert(key.to_owned());
        if let Some(Fault::AckLoss) = fault {
            return Err(TransportError::wrap(format!("{op}: connection reset after the call")));
        }
        Ok(())
    }
}

impl Provider for Simulator {
    async fn read_range(&self, _ctx: Ctx, args: ReadRangeArgs) -> Result<ReadRangeResult, BoxError> {
        self.apply("read_range", &args.key())?;
        let inner = self.lock();
        let Some(object) = inner.objects.get(&args.object) else {
            return Ok(ReadRangeResult { bytes: None });
        };
        let start = (args.offset as usize).min(object.len());
        let end = match args.length {
            Some(length) => (start + length).min(object.len()),
            None => object.len(),
        };
        Ok(ReadRangeResult { bytes: Some(object.slice(start..end)) })
    }
}
