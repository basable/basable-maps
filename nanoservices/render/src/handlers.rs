//! The handler trait implementation: one method per message this
//! nanoservice handles (routing.yaml). Both draw one picture; a static
//! image is bounded so that it can be answered in a response, a print by
//! what a pod can hold.

use basable_core::{AppError, Ctx};
use interfaces::{RenderHandler, RenderRoutes, RenderSender};

use crate::Render;

// Messages stay qualified: a message may share its name with this
// component (an `order` nanoservice handling an `Order` response).
impl<R: RenderRoutes> RenderHandler<R> for Render {
    async fn handle_render_print_request(&self, ctx: &Ctx, msg: messages::RenderPrintRequest, _s: RenderSender<'_, R>) -> Result<messages::RenderedPrint, AppError> {
        self.print(ctx, msg.picture).await
    }

    async fn handle_render_static_request(&self, ctx: &Ctx, msg: messages::RenderStaticRequest, _s: RenderSender<'_, R>) -> Result<messages::StaticImage, AppError> {
        self.static_image(ctx, msg.picture).await
    }
}

impl Render {
    /// A print's pixels: a picture as large as a print may be.
    pub async fn print(&self, ctx: &Ctx, picture: messages::Picture) -> Result<messages::RenderedPrint, AppError> {
        let drawn = self.draw(ctx, picture, self.limits.print_pixels).await?;
        Ok(messages::RenderedPrint { png: drawn.png, width: drawn.width, height: drawn.height, build: drawn.build })
    }

    /// A static image's pixels: a picture small enough for a response.
    pub async fn static_image(&self, ctx: &Ctx, picture: messages::Picture) -> Result<messages::StaticImage, AppError> {
        let drawn = self.draw(ctx, picture, self.limits.static_pixels).await?;
        Ok(messages::StaticImage { png: drawn.png, width: drawn.width, height: drawn.height })
    }
}
