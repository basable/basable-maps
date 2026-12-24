//! The reconciler of `print` and its worker policy.
//!
//! The pass is LEVEL-TRIGGERED: read the whole claim-time snapshot
//! (`claim.object` — meta, spec, status) and do whatever that state still
//! requires. A print that is not done is drawn (a send to `render`) and
//! its file written under the claim; a print that is asked to go has its
//! file deleted and leaves only once the bucket says the file is gone.
//! Drawing again after a lost attempt costs time and nothing else: the
//! key is the print's id and the bytes are the same.
//!
//! `WorkerConfig`'s scheduling fields (resync, backoff, max_attempts,
//! attempt_timeout) MUST be identical on every replica.

use std::time::Duration;

use basable_core::{BoxError, Code, Ctx};
use basable_externaleffect::DispatchError;
use basable_processingobject::{Claim, NoAfterComplete, Outcome, Postgres, Reconciler as ReconcilerTrait, Worker, WorkerConfig};
use bytes::Bytes;

use super::{Adapter, Spec, Status, phase};
use crate::Print;
use crate::effects::{DeletePrintArgs, PutPrintArgs};

/// The pass's two handles: this nanoservice's sender (exactly its declared
/// sends, built once from the router) and the component itself.
pub struct Reconciler<R: 'static> {
    pub(crate) sender: interfaces::PrintSender<'static, R>,
    pub(crate) this: &'static Print,
}

/// Where a print's file is: under its public id, so the address is
/// known before the file is and cannot be guessed without the request.
pub fn object_key(external_id: &str) -> String {
    format!("prints/{external_id}.png")
}

impl<R> ReconcilerTrait<Spec, Status, Postgres<Adapter>> for Reconciler<R>
where
    R: interfaces::PrintRoutes + Send + Sync + 'static,
{
    async fn reconcile(&self, ctx: &Ctx, claim: &mut Claim<Spec, Status, Postgres<Adapter>>) -> Result<Outcome<Status>, BoxError> {
        if claim.object.meta.deleting() {
            return self.reconcile_deleting(ctx, claim).await;
        }
        let mut status = claim.object.status.clone();
        // Done and failed are where a print rests; the spec never changes.
        if status.phase == phase::DONE || status.phase == phase::FAILED {
            return Ok(Outcome::converged(None));
        }
        let key = object_key(&claim.object.meta.external_id);

        // The request was checked when it was made; one that no longer
        // reads is this code's change, and no retry will read it.
        let picture: messages::Picture = match serde_json::from_value(claim.object.spec.request.clone()) {
            Ok(picture) => picture,
            Err(e) => return Ok(failed(status, format!("the request no longer reads: {e}"))),
        };
        let rendered = match self.sender.send_render_print_request(ctx, messages::RenderPrintRequest { picture }).await {
            Ok(rendered) => rendered,
            // What the request itself is refused for will be refused again.
            Err(e) if matches!(e.code(), Code::InvalidArgument | Code::OutOfRange | Code::FailedPrecondition) => {
                return Ok(failed(status, e.message().to_owned()));
            }
            // Anything else may pass: the renderer busy, the bucket away.
            Err(e) => return Ok(Outcome::retry(None, e)),
        };

        let written = match self.this.calls.put_print.dispatch(ctx, &*claim, PutPrintArgs { key: key.clone(), png: Bytes::from(rendered.png) }).await {
            Ok(written) => written,
            Err(DispatchError::OwnershipLost) => return Ok(Outcome::retry(None, "ownership lost")),
            // May have landed: the next pass writes the same bytes again.
            Err(DispatchError::Ambiguous(e)) => return Ok(Outcome::retry(None, e)),
            Err(DispatchError::Definitive(e)) => return Ok(Outcome::blocked(None, e)),
            Err(DispatchError::ReplayWindowElapsed { .. }) => return Ok(Outcome::retry(None, "replay window elapsed: hold")),
        };
        status.phase = phase::DONE.to_owned();
        status.object_key = Some(key);
        status.bytes = Some(written.bytes as i64);
        status.width_px = Some(rendered.width as i32);
        status.height_px = Some(rendered.height as i32);
        status.failure = None;
        Ok(Outcome::converged(Some(status)))
    }
}

/// A print that cannot be made: said in its status, and at rest.
fn failed(mut status: Status, why: String) -> Outcome<Status> {
    status.phase = phase::FAILED.to_owned();
    status.failure = Some(why);
    Outcome::converged(Some(status))
}

impl<R> Reconciler<R>
where
    R: interfaces::PrintRoutes + Send + Sync + 'static,
{
    async fn reconcile_deleting(&self, ctx: &Ctx, claim: &mut Claim<Spec, Status, Postgres<Adapter>>) -> Result<Outcome<Status>, BoxError> {
        // By the key the id gives, not the status's: a file whose write
        // landed and whose status did not is taken down too.
        let key = object_key(&claim.object.meta.external_id);
        match self.this.calls.delete_print.dispatch(ctx, &*claim, DeletePrintArgs { key }).await {
            // The adapter answers only once the bucket said the file is gone.
            Ok(_) => Ok(Outcome::delete()),
            Err(DispatchError::OwnershipLost) => Ok(Outcome::retry(None, "ownership lost")),
            Err(DispatchError::Ambiguous(e)) | Err(DispatchError::Definitive(e)) => Ok(Outcome::retry(None, e)),
            Err(DispatchError::ReplayWindowElapsed { .. }) => Ok(Outcome::retry(None, "replay window elapsed: hold")),
        }
    }
}

/// The worker this nanoservice's `loops()` (lib.rs) runs for this type: one
/// per replica, identical policy everywhere. The app starts it and joins it
/// on shutdown.
pub fn worker<R>(router: &'static R, this: &'static Print) -> Worker<Spec, Status, Postgres<Adapter>, Reconciler<R>, NoAfterComplete>
where
    R: interfaces::PrintRoutes + Send + Sync + 'static,
{
    worker_with(router, this, policy())
}

/// The worker under a policy of the caller's: a test runs it with a short
/// poll and backoff.
pub fn worker_with<R>(router: &'static R, this: &'static Print, policy: WorkerConfig) -> Worker<Spec, Status, Postgres<Adapter>, Reconciler<R>, NoAfterComplete>
where
    R: interfaces::PrintRoutes + Send + Sync + 'static,
{
    Worker::new(this.print_store.clone(), policy, Reconciler { sender: interfaces::PrintSender::new(router), this }, NoAfterComplete).expect("print.print: a valid worker policy")
}

/// The policy. A poster is drawn in seconds and uploaded in a minute; ten
/// minutes is for the slowest pod and the largest paper. Eight attempts,
/// backing off, then the print is parked and reported as failed: a person
/// is waiting for it.
pub fn policy() -> WorkerConfig {
    WorkerConfig { resync: Duration::from_secs(6 * 3600), attempt_timeout: Duration::from_secs(10 * 60), max_attempts: 8, ..WorkerConfig::default() }
}
