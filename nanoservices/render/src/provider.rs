//! The provider seam: the narrow trait `effects.rs` sends through, the
//! real client over the public bucket, and the noop for environments
//! without one. A provider answers with a `BoxError` that carries its own
//! verdict on its own call: `definitive(..)` for a refusal that proves
//! nothing happened, `TransportError::wrap(..)` for everything whose
//! outcome is unknowable. For a read the distinction only decides whether
//! asking again can help.

use std::future::Future;
use std::sync::Arc;

use basable_core::{BoxError, Ctx};
use basable_externaleffect::{TransportError, definitive};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};

use crate::effects::*;

/// Exactly the calls this nanoservice makes. The futures are `Send`
/// because a worker dispatches them.
pub trait Provider: Send + Sync + 'static {
    fn read_range(&self, ctx: Ctx, args: ReadRangeArgs) -> impl Future<Output = Result<ReadRangeResult, BoxError>> + Send;
}

/// The public bucket, over `object_store`: S3 through the platform's
/// `object-storage` Secret in a deployment, a store in memory in a test.
pub struct BucketProvider {
    pub store: Arc<dyn ObjectStore>,
}

impl BucketProvider {
    /// The environment's public bucket, or `None` when the Secret is not
    /// there (a laptop). `object_store` reads the `AWS_*` names itself.
    pub fn from_env() -> Result<Option<BucketProvider>, BoxError> {
        let Some(bucket) = std::env::var("S3_PUBLIC_BUCKET").ok().filter(|b| !b.is_empty()) else {
            return Ok(None);
        };
        let store = AmazonS3Builder::from_env().with_bucket_name(bucket).build()?;
        Ok(Some(BucketProvider { store: Arc::new(store) }))
    }
}

impl Provider for BucketProvider {
    async fn read_range(&self, _ctx: Ctx, args: ReadRangeArgs) -> Result<ReadRangeResult, BoxError> {
        let path = Path::from(args.object.as_str());
        let read = match args.length {
            Some(length) => self.store.get_range(&path, args.offset..args.offset + length as u64).await,
            None => match self.store.get(&path).await {
                Ok(result) => result.bytes().await,
                Err(e) => Err(e),
            },
        };
        match read {
            Ok(bytes) => Ok(ReadRangeResult { bytes: Some(bytes) }),
            Err(object_store::Error::NotFound { .. }) => Ok(ReadRangeResult { bytes: None }),
            // Anything else may pass: a reset connection, a busy store.
            Err(e) => Err(TransportError::wrap(e)),
        }
    }
}

/// No bucket configured (local dev): every read is refused, so nothing is
/// asked and nothing is ambiguous.
pub struct NoopProvider;

impl Provider for NoopProvider {
    async fn read_range(&self, _ctx: Ctx, _args: ReadRangeArgs) -> Result<ReadRangeResult, BoxError> {
        Err(definitive("render.read_range: no bucket is configured (S3_PUBLIC_BUCKET)"))
    }
}
