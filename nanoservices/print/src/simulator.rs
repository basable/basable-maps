//! The in-memory simulator of the bucket: objects by key, idempotent by
//! key, with faults injected. Drives the effect audit and the integration
//! tests; the receiver's store the audit's `landed_count` observes.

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
    /// Per-operation fault: the next N calls fail this way.
    faults: HashMap<&'static str, (Fault, u32)>,
}

#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// A transport failure after the write landed (ack loss): a
    /// `TransportError`, which every classifier holds ambiguous.
    AckLoss,
    /// A structured refusal before anything landed: `definitive(..)`.
    Refused,
}

impl Simulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// What is under a key, if anything.
    pub fn object(&self, key: &str) -> Option<Bytes> {
        self.lock().objects.get(key).cloned()
    }

    /// How many objects the bucket holds.
    pub fn objects(&self) -> usize {
        self.lock().objects.len()
    }

    /// How many distinct keys landed for an operation.
    pub fn landed_count(&self, op: &'static str) -> usize {
        self.lock().landed.get(op).map_or(0, HashSet::len)
    }

    /// Whether `key` landed for an operation.
    pub fn landed(&self, op: &'static str, key: &str) -> bool {
        self.lock().landed.get(op).is_some_and(|k| k.contains(key))
    }

    pub fn inject(&self, op: &'static str, fault: Fault, times: u32) {
        self.lock().faults.insert(op, (fault, times));
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A poisoned lock means a test panicked mid-call; the state is still
        // worth reading for the assertion that follows.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    // The fault to apply to this call, if one is waiting; a refusal is
    // answered here, before anything lands.
    fn begin(&self, op: &'static str, key: &str) -> Result<Option<Fault>, BoxError> {
        let mut inner = self.lock();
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
        Ok(fault)
    }

    fn end(op: &'static str, fault: Option<Fault>) -> Result<(), BoxError> {
        match fault {
            Some(Fault::AckLoss) => Err(TransportError::wrap(format!("{op}: connection reset after the write"))),
            _ => Ok(()),
        }
    }
}

impl Provider for Simulator {
    async fn put_print(&self, _ctx: Ctx, args: PutPrintArgs) -> Result<PutPrintResult, BoxError> {
        let fault = self.begin("put_print", &args.key)?;
        let bytes = args.png.len() as u64;
        self.lock().objects.insert(args.key, args.png);
        Simulator::end("put_print", fault)?;
        Ok(PutPrintResult { bytes })
    }

    async fn delete_print(&self, _ctx: Ctx, args: DeletePrintArgs) -> Result<DeletePrintResult, BoxError> {
        let fault = self.begin("delete_print", &args.key)?;
        self.lock().objects.remove(&args.key);
        Simulator::end("delete_print", fault)?;
        Ok(DeletePrintResult {})
    }
}
