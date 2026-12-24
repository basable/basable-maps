//! `RenderService`: the Connect service of `render`. Each
//! method validates the request, converts the buffa message into the plain
//! `messages` struct, sends it through the api sender, and converts the
//! answer back. Errors map to Connect codes through basable_connect.

use std::sync::Arc;

use basable_connect::{ConnectRouter, IntoConnect, request_ctx};
use connectrpc::{RequestContext, Response, ServiceRequest, ServiceResult};
use interfaces::{ApiRoutes, ApiSender};
use proto::connect::render::v1::RenderService;
use proto::proto::render::v1::*;

use crate::{Api, picture};

/// The service holds the api sender (exactly the sends `api` declares),
/// built once from the router at mount.
pub struct RenderServiceImpl<R: ApiRoutes + Send + Sync + 'static> {
    sender: ApiSender<'static, R>,
}

// The generated trait returns `impl Encodable`; answering with the owned
// message is the refinement this allow names.
#[allow(refining_impl_trait)]
impl<R: ApiRoutes + Send + Sync + 'static> RenderService for RenderServiceImpl<R> {
    async fn render_static(&self, ctx: RequestContext, request: ServiceRequest<'_, RenderStaticRequest>) -> ServiceResult<RenderStaticResponse> {
        let ctx = request_ctx(&ctx);
        let req = request.to_owned_message();
        let msg = messages::RenderStaticRequest {
            picture: messages::Picture {
                look: picture::look(&req.look_json).into_connect()?,
                lon: req.lon,
                lat: req.lat,
                zoom: req.zoom,
                width: req.width,
                height: req.height,
                // An unset ratio is one device pixel per CSS pixel.
                ratio: if req.ratio == 0.0 { 1.0 } else { req.ratio },
                markers: req.markers.iter().map(|m| picture::marker(m.lon, m.lat, &m.color, &m.icon, &m.label)).collect(),
                attribution: !req.hide_attribution,
                dpi: None,
            },
        };
        let image = self.sender.send_render_static_request(&ctx, msg).await.into_connect()?;
        Ok(Response::new(RenderStaticResponse { png: image.png, width: image.width, height: image.height, ..Default::default() }))
    }
}

pub fn mount<R>(connect: &mut ConnectRouter, _api: &'static Api, router: &'static R)
where
    R: ApiRoutes + Send + Sync + 'static,
{
    connect.add_service(Arc::new(RenderServiceImpl { sender: ApiSender::new(router) }));
}
