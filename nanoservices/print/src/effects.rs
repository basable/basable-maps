//! The external-effect adapters: one validated `Call` per external call
//! this nanoservice makes, with the strategy the plan declared (the
//! Directive §6). `send` is the ONE dispatch path; a raw provider call
//! anywhere else fails review. Audited one by one in tests/effects_audit.rs.
//!
//! A print's file lives under a key made from the print's id, and the
//! same print is always the same bytes for a build of the tiles, so
//! writing it twice leaves what writing it once does, and so does
//! deleting it twice: both are idempotent by their key.

use std::sync::Arc;
use std::time::Duration;

use basable_externaleffect::{Adapter, Call, Classifier, LateCall, Strategy, key_fn, send_fn};
use bytes::Bytes;

use crate::provider::{BucketProvider, NoopProvider, Provider};

/// The validated adapter set, built once at construction. Each call is
/// shared (`Arc`) so the audit can hold the very handle production
/// dispatches through.
pub struct Calls {
    pub put_print: Arc<Call<PutPrintArgs, PutPrintArgs, PutPrintResult>>,
    pub delete_print: Arc<Call<DeletePrintArgs, DeletePrintArgs, DeletePrintResult>>,
}

/// Arguments of `put_print` (bucket).
#[derive(Debug, Clone)]
pub struct PutPrintArgs {
    /// The object's key in the public bucket, `prints/<public id>.png`:
    /// the deterministic identity of this effect.
    pub key: String,
    /// The PNG.
    pub png: Bytes,
}

/// What `put_print` returns.
#[derive(Debug, Clone)]
pub struct PutPrintResult {
    /// How many bytes are under the key now.
    pub bytes: u64,
}

/// Arguments of `delete_print` (bucket).
#[derive(Debug, Clone)]
pub struct DeletePrintArgs {
    /// The object's key in the public bucket.
    pub key: String,
}

/// What `delete_print` returns: it returns at all only once the bucket
/// said there is nothing under the key.
#[derive(Debug, Clone)]
pub struct DeletePrintResult {}

impl Calls {
    /// Picks the provider from the environment, once, at construction: the
    /// public bucket when the platform's `object-storage` Secret names one
    /// (`S3_PUBLIC_BUCKET` with the `AWS_*` variables), the noop otherwise.
    pub fn from_env() -> Self {
        match BucketProvider::from_env() {
            Ok(Some(provider)) => Calls::new(Arc::new(provider)),
            Ok(None) => {
                tracing::warn!("print: S3_PUBLIC_BUCKET is not set, so no print can be stored; every print will wait");
                Calls::new(Arc::new(NoopProvider))
            }
            Err(e) => {
                tracing::error!(error = %e, "print: the bucket's configuration is not usable; every print will wait");
                Calls::new(Arc::new(NoopProvider))
            }
        }
    }

    /// Builds every adapter over one provider; the tests pass the simulator.
    pub fn new<P: Provider>(provider: Arc<P>) -> Self {
        Self {
            put_print: Arc::new(
                Call::new(Adapter {
                    operation: "put_print".into(),
                    key: Some(key_fn(|a: &PutPrintArgs| a.key.clone())),
                    send: {
                        let p = Arc::clone(&provider);
                        send_fn(move |ctx, args: PutPrintArgs| {
                            let p = Arc::clone(&p);
                            async move { p.put_print(ctx, args).await }
                        })
                    },
                    classify: Some(Classifier::transport()),
                    // A poster is tens of megabytes on its way to the bucket.
                    call_timeout: Duration::from_secs(300),
                    irreversible: false,
                    late_call: LateCall::Convergent,
                    strategy: Strategy::Idempotent,
                })
                .expect("print.put_print: invalid adapter"),
            ),
            delete_print: Arc::new(
                Call::new(Adapter {
                    operation: "delete_print".into(),
                    key: Some(key_fn(|a: &DeletePrintArgs| a.key.clone())),
                    send: {
                        let p = Arc::clone(&provider);
                        send_fn(move |ctx, args: DeletePrintArgs| {
                            let p = Arc::clone(&p);
                            async move { p.delete_print(ctx, args).await }
                        })
                    },
                    classify: Some(Classifier::transport()),
                    call_timeout: Duration::from_secs(30),
                    irreversible: false,
                    late_call: LateCall::Convergent,
                    strategy: Strategy::Idempotent,
                })
                .expect("print.delete_print: invalid adapter"),
            ),
        }
    }
}
