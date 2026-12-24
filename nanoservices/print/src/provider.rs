//! The provider seam: the narrow trait `effects.rs` sends through, the
//! real client over the public bucket, and the noop for environments
//! without one. A provider answers with a `BoxError` that carries its own
//! verdict on its own call: `definitive(..)` for a refusal that proves
//! nothing happened, `TransportError::wrap(..)` for everything whose
//! outcome is unknowable (a reset connection, a busy store), which every
//! classifier holds ambiguous.

use std::future::Future;
use std::sync::Arc;

use basable_core::{BoxError, Ctx};
use basable_externaleffect::{TransportError, definitive};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path;
use object_store::{Attribute, AttributeValue, Attributes, ObjectStore, ObjectStoreExt, PutOptions, PutPayload};

use crate::effects::*;

/// Exactly the calls this nanoservice makes. The futures are `Send`
/// because a worker dispatches them.
pub trait Provider: Send + Sync + 'static {
    fn put_print(&self, ctx: Ctx, args: PutPrintArgs) -> impl Future<Output = Result<PutPrintResult, BoxError>> + Send;
    fn delete_print(&self, ctx: Ctx, args: DeletePrintArgs) -> impl Future<Output = Result<DeletePrintResult, BoxError>> + Send;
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
    async fn put_print(&self, _ctx: Ctx, args: PutPrintArgs) -> Result<PutPrintResult, BoxError> {
        let bytes = args.png.len() as u64;
        // No ACL: the bucket decides what is public. The type, so a
        // browser shows the picture instead of saving it.
        let attributes = Attributes::from_iter([(Attribute::ContentType, AttributeValue::from("image/png"))]);
        let options = PutOptions { attributes, ..Default::default() };
        self.store.put_opts(&Path::from(args.key.as_str()), PutPayload::from(args.png), options).await.map_err(TransportError::wrap)?;
        Ok(PutPrintResult { bytes })
    }

    async fn delete_print(&self, _ctx: Ctx, args: DeletePrintArgs) -> Result<DeletePrintResult, BoxError> {
        let path = Path::from(args.key.as_str());
        match self.store.delete(&path).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
            Err(e) => return Err(TransportError::wrap(e)),
        }
        // A teardown settles on confirmed absence only: ask.
        match self.store.head(&path).await {
            Err(object_store::Error::NotFound { .. }) => Ok(DeletePrintResult {}),
            Ok(_) => Err(TransportError::wrap(format!("{} is still there after its delete", args.key))),
            Err(e) => Err(TransportError::wrap(e)),
        }
    }
}

/// No bucket configured (local dev): every call is refused, so nothing
/// is sent and nothing is ambiguous.
pub struct NoopProvider;

impl Provider for NoopProvider {
    async fn put_print(&self, _ctx: Ctx, _args: PutPrintArgs) -> Result<PutPrintResult, BoxError> {
        Err(definitive("print.put_print: no bucket is configured (S3_PUBLIC_BUCKET)"))
    }
    async fn delete_print(&self, _ctx: Ctx, _args: DeletePrintArgs) -> Result<DeletePrintResult, BoxError> {
        Err(definitive("print.delete_print: no bucket is configured (S3_PUBLIC_BUCKET)"))
    }
}
