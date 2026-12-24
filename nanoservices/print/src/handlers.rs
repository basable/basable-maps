//! The handler trait implementation: one method per message this
//! nanoservice handles (routing.yaml). Handlers are the INTENT boundary:
//! they validate, write desired state through the typed store (`create`,
//! `update_spec`, `mark_deleted`, `nudge`) or the repository, dispatch
//! request-path adapters `Unfenced`, and send through `s` (the sender that
//! exposes exactly the declared sends). They never write status.

use basable_core::{AppError, Ctx};
use interfaces::{PrintHandler, PrintRoutes, PrintSender};

use crate::Print;

// Messages stay qualified: a message may share its name with this
// component (an `order` nanoservice handling an `Order` response).
impl<R: PrintRoutes> PrintHandler<R> for Print {
    async fn handle_create_print_request(&self, _ctx: &Ctx, _msg: messages::CreatePrintRequest, _s: PrintSender<'_, R>) -> Result<messages::Print, AppError> {
        Err(crate::unimplemented_step("print.handle_create_print_request"))
    }
    async fn handle_get_print_request(&self, _ctx: &Ctx, _msg: messages::GetPrintRequest, _s: PrintSender<'_, R>) -> Result<messages::Print, AppError> {
        Err(crate::unimplemented_step("print.handle_get_print_request"))
    }
}
