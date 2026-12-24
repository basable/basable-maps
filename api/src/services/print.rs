//! `PrintService`: the Connect service of `print`. Each
//! method validates the request, converts the buffa message into the plain
//! `messages` struct, sends it through the api sender, and converts the
//! answer back. Errors map to Connect codes through basable_connect.

use std::sync::Arc;

use basable_connect::{ConnectRouter, IntoConnect, request_ctx};
use connectrpc::{RequestContext, Response, ServiceRequest, ServiceResult};
use interfaces::{ApiRoutes, ApiSender};
use proto::connect::print::v1::PrintService;
use proto::proto::print::v1::*;

use crate::{Api, picture};

/// The service holds the api sender (exactly the sends `api` declares),
/// built once from the router at mount.
pub struct PrintServiceImpl<R: ApiRoutes + Send + Sync + 'static> {
    sender: ApiSender<'static, R>,
}

// The generated trait returns `impl Encodable`; answering with the owned
// message is the refinement this allow names.
#[allow(refining_impl_trait)]
impl<R: ApiRoutes + Send + Sync + 'static> PrintService for PrintServiceImpl<R> {
    async fn create_print(&self, ctx: RequestContext, request: ServiceRequest<'_, CreatePrintRequest>) -> ServiceResult<CreatePrintResponse> {
        let ctx = request_ctx(&ctx);
        let req = request.to_owned_message();
        let msg = messages::CreatePrintRequest {
            look: picture::look(&req.look_json).into_connect()?,
            lon: req.lon,
            lat: req.lat,
            zoom: req.zoom,
            width_mm: req.width_mm,
            height_mm: req.height_mm,
            // Unset is the usual: 300 dots per inch, a CSS pixel as 1/96 inch.
            dpi: if req.dpi == 0.0 { 300.0 } else { req.dpi },
            scale: if req.scale == 0.0 { 1.0 } else { req.scale },
            markers: req.markers.iter().map(|m| picture::marker(m.lon, m.lat, &m.color, &m.icon, &m.label)).collect(),
            attribution: !req.hide_attribution,
        };
        let print = self.sender.send_create_print_request(&ctx, msg).await.into_connect()?;
        Ok(Response::new(CreatePrintResponse { print: wire(print).into(), ..Default::default() }))
    }

    async fn get_print(&self, ctx: RequestContext, request: ServiceRequest<'_, GetPrintRequest>) -> ServiceResult<GetPrintResponse> {
        let ctx = request_ctx(&ctx);
        let req = request.to_owned_message();
        let print = self.sender.send_get_print_request(&ctx, messages::GetPrintRequest { id: req.id }).await.into_connect()?;
        Ok(Response::new(GetPrintResponse { print: wire(print).into(), ..Default::default() }))
    }
}

/// A print as the wire has it: what is not known yet is empty or zero.
fn wire(p: messages::Print) -> Print {
    Print {
        id: p.id,
        phase: p.phase,
        url: p.url.unwrap_or_default(),
        bytes: p.bytes.unwrap_or(0),
        width_px: p.width_px.unwrap_or(0),
        height_px: p.height_px.unwrap_or(0),
        failure: p.failure.unwrap_or_default(),
        created_at_ms: p.created_at.timestamp_millis(),
        expires_at_ms: p.expires_at.timestamp_millis(),
        ..Default::default()
    }
}

pub fn mount<R>(connect: &mut ConnectRouter, _api: &'static Api, router: &'static R)
where
    R: ApiRoutes + Send + Sync + 'static,
{
    connect.add_service(Arc::new(PrintServiceImpl { sender: ApiSender::new(router) }));
}
