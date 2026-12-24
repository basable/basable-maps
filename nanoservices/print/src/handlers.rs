//! The handler trait implementation: one method per message this
//! nanoservice handles (routing.yaml). Handlers are the INTENT boundary:
//! they validate, write desired state through the typed store (`create`,
//! `update_spec`, `mark_deleted`, `nudge`) or the repository, dispatch
//! request-path adapters `Unfenced`, and send through `s` (the sender that
//! exposes exactly the declared sends). They never write status.

use basable_core::{AppError, Ctx};
use basable_processingobject::{CreateOptions, Error, NamespacedName, Object, Phase};
use interfaces::{PrintHandler, PrintRoutes, PrintSender};
use uuid::Uuid;

use crate::types::print::{PUBLIC_ID_PREFIX, Spec, Status, phase};
use crate::{Print, picture};

/// The one namespace prints are named in: a print belongs to nobody, its
/// name is its request's hash.
const NAMESPACE: Uuid = Uuid::from_u128(0x7072_696e_7473_4000_8000_6261_7361_626c);

// Messages stay qualified: a message may share its name with this
// component (an `order` nanoservice handling an `Order` response).
impl<R: PrintRoutes> PrintHandler<R> for Print {
    async fn handle_create_print_request(&self, _ctx: &Ctx, msg: messages::CreatePrintRequest, _s: PrintSender<'_, R>) -> Result<messages::Print, AppError> {
        let picture = picture::picture(&msg, self.settings.max_pixels)?;
        let (hash, id) = picture::identity(&picture);
        let spec = Spec { request: serde_json::to_value(&picture).map_err(|e| AppError::internal(e.to_string()))?, request_hash: hash.clone() };
        let status = Status { phase: phase::RENDERING.to_owned(), ..Status::default() };
        // The id is the request's: a second ask adopts the first one's print.
        let r = match self.print_store.create(id, NamespacedName::new(NAMESPACE, hash), &spec, &status, CreateOptions::none()).await {
            Ok(r) => r,
            Err(Error::Deleting(_)) => {
                return Err(AppError::failed_precondition("this print expired and is being taken down; ask again in a minute"));
            }
            Err(e) => return Err(AppError::internal(format!("the print could not be recorded: {e}"))),
        };
        let object = self.print_store.read(&r).await.map_err(|e| AppError::internal(e.to_string()))?;
        Ok(self.message(&object))
    }

    async fn handle_get_print_request(&self, _ctx: &Ctx, msg: messages::GetPrintRequest, _s: PrintSender<'_, R>) -> Result<messages::Print, AppError> {
        let id = match basable_publicid::decode_with_prefix(&msg.id) {
            Ok((prefix, id)) if prefix == PUBLIC_ID_PREFIX => id,
            _ => return Err(AppError::invalid_argument(format!("{:?} is not a print's id", msg.id))),
        };
        match self.print_store.read(&self.print_store.r#ref(id)).await {
            Ok(object) => Ok(self.message(&object)),
            Err(Error::NotFound(_)) => Err(AppError::not_found("no such print; it may have expired")),
            Err(e) => Err(AppError::internal(e.to_string())),
        }
    }
}

impl Print {
    /// A print as it is reported: where it stands and, once done, where
    /// its file is.
    pub(crate) fn message(&self, object: &Object<Spec, Status>) -> messages::Print {
        let status = &object.status;
        let created_at = object.meta.generation_changed_at;
        // A print the worker gave up on, or one being taken down, is not
        // one to wait for: say so instead of "rendering" for ever.
        let (phase, failure) = if object.meta.deleting() {
            (phase::FAILED, Some("this print expired".to_owned()))
        } else if status.phase != phase::DONE && object.meta.phase == Phase::Blocked {
            (phase::FAILED, Some(status.failure.clone().unwrap_or_else(|| object.meta.last_error.clone())))
        } else {
            (status.phase.as_str(), status.failure.clone())
        };
        let done = phase == phase::DONE;
        messages::Print {
            id: object.meta.external_id.clone(),
            phase: phase.to_owned(),
            url: status.object_key.as_ref().filter(|_| done).map(|key| format!("{}/{key}", self.settings.public_url)),
            bytes: status.bytes.filter(|_| done),
            width_px: status.width_px.filter(|_| done),
            height_px: status.height_px.filter(|_| done),
            failure,
            created_at,
            expires_at: created_at + self.settings.retention,
        }
    }
}
