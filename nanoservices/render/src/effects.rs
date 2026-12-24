//! The external-effect adapters: one validated `Call` per external call
//! this nanoservice makes, with the strategy the plan declared (the
//! Directive §6). `send` is the ONE dispatch path; a raw provider call
//! anywhere else fails review. Audited one by one in tests/effects_audit.rs.
//!
//! `render` makes one call: a byte range of an object in the public
//! bucket, where the tiles are. A read changes nothing, so it is
//! idempotent in the plainest sense, and a failed one is simply asked again.

use std::sync::Arc;
use std::time::Duration;

use basable_externaleffect::{Adapter, Call, Classifier, LateCall, Strategy, key_fn, send_fn};
use bytes::Bytes;

use crate::provider::{BucketProvider, NoopProvider, Provider};

/// The validated adapter set, built once at construction. Each call is
/// shared (`Arc`) so the audit can hold the very handle production
/// dispatches through.
pub struct Calls {
    pub read_range: Arc<Call<ReadRangeArgs, ReadRangeArgs, ReadRangeResult>>,
}

/// Arguments of `read_range` (tiles): which bytes of which object.
#[derive(Debug, Clone)]
pub struct ReadRangeArgs {
    /// The object's key under the bucket.
    pub object: String,
    pub offset: u64,
    /// How many bytes; `None` is the whole object, for a small document.
    pub length: Option<usize>,
}

impl ReadRangeArgs {
    /// The deterministic identity of this read: the same bytes of the same
    /// object, whoever asks and however often.
    pub fn key(&self) -> String {
        match self.length {
            Some(length) => format!("{}@{}+{}", self.object, self.offset, length),
            None => format!("{}@all", self.object),
        }
    }
}

/// What `read_range` returns.
#[derive(Debug, Clone)]
pub struct ReadRangeResult {
    /// The bytes, fewer than asked where the object ends first; `None`
    /// when there is no such object, which for a cell is an answer (the
    /// build has nothing there), not a failure.
    pub bytes: Option<Bytes>,
}

impl Calls {
    /// Picks the provider from the environment, once, at construction: the
    /// public bucket when the platform's `object-storage` Secret names one
    /// (`S3_PUBLIC_BUCKET` with the `AWS_*` variables), the noop otherwise.
    pub fn from_env() -> Self {
        match BucketProvider::from_env() {
            Ok(Some(provider)) => Calls::new(Arc::new(provider)),
            Ok(None) => {
                tracing::warn!("render: S3_PUBLIC_BUCKET is not set, so no tiles can be read; every picture will be refused");
                Calls::new(Arc::new(NoopProvider))
            }
            Err(e) => {
                tracing::error!(error = %e, "render: the bucket's configuration is not usable; every picture will be refused");
                Calls::new(Arc::new(NoopProvider))
            }
        }
    }

    /// Builds every adapter over one provider; the tests pass the simulator.
    pub fn new<P: Provider>(provider: Arc<P>) -> Self {
        Self {
            read_range: Arc::new(
                Call::new(Adapter {
                    operation: "read_range".into(),
                    key: Some(key_fn(|a: &ReadRangeArgs| a.key())),
                    send: {
                        let p = Arc::clone(&provider);
                        send_fn(move |ctx, args: ReadRangeArgs| {
                            let p = Arc::clone(&p);
                            async move { p.read_range(ctx, args).await }
                        })
                    },
                    classify: Some(Classifier::transport()),
                    call_timeout: Duration::from_secs(30),
                    irreversible: false,
                    late_call: LateCall::Convergent,
                    strategy: Strategy::Idempotent,
                })
                .expect("render.read_range: invalid adapter"),
            ),
        }
    }
}
