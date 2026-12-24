//! The handler trait implementation: one method per message this
//! nanoservice handles (routing.yaml). Handlers are the INTENT boundary:
//! they validate, write desired state through the typed store (`create`,
//! `update_spec`, `mark_deleted`, `nudge`) or the repository, dispatch
//! request-path adapters `Unfenced`, and send through `s` (the sender that
//! exposes exactly the declared sends). They never write status.

use basable_core::{AppError, Ctx};
use interfaces::{RenderHandler, RenderRoutes, RenderSender};

use crate::Render;

// Messages stay qualified: a message may share its name with this
// component (an `order` nanoservice handling an `Order` response).
impl<R: RenderRoutes> RenderHandler<R> for Render {
    async fn handle_render_print_request(&self, _ctx: &Ctx, _msg: messages::RenderPrintRequest, _s: RenderSender<'_, R>) -> Result<messages::RenderedPrint, AppError> {
        Err(crate::unimplemented_step("render.handle_render_print_request"))
    }
    async fn handle_render_static_request(&self, _ctx: &Ctx, _msg: messages::RenderStaticRequest, _s: RenderSender<'_, R>) -> Result<messages::StaticImage, AppError> {
        Err(crate::unimplemented_step("render.handle_render_static_request"))
    }
}
