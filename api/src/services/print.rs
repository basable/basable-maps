//! `PrintService`: the Connect service of `print`. Each
//! method validates the request, converts the buffa message into the plain
//! `messages` struct, sends it through the api sender, and converts the
//! answer back. Errors map to Connect codes through basable_connect.

use std::sync::Arc;

use basable_connect::{ConnectRouter, into_connect_error, request_ctx};
use connectrpc::{RequestContext, ServiceRequest, ServiceResult};
use interfaces::{ApiRoutes, ApiSender};
use proto::connect::print::v1::PrintService;
use proto::proto::print::v1::*;

use crate::Api;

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
        let _req = request.to_owned_message();
        // TODO: validate `_req`, convert it into `messages::CreatePrintRequest`,
        // send it with `self.sender.send_…(&ctx, m).await`,
        // and convert the answer into `CreatePrintResponse` (`Ok(connectrpc::Response::new(..))`).
        let _ = (&ctx, self.sender);
        Err(into_connect_error(crate::unimplemented_step("api.create_print")))
    }
    async fn get_print(&self, ctx: RequestContext, request: ServiceRequest<'_, GetPrintRequest>) -> ServiceResult<GetPrintResponse> {
        let ctx = request_ctx(&ctx);
        let _req = request.to_owned_message();
        // TODO: validate `_req`, convert it into `messages::GetPrintRequest`,
        // send it with `self.sender.send_…(&ctx, m).await`,
        // and convert the answer into `GetPrintResponse` (`Ok(connectrpc::Response::new(..))`).
        let _ = (&ctx, self.sender);
        Err(into_connect_error(crate::unimplemented_step("api.get_print")))
    }
}

pub fn mount<R>(connect: &mut ConnectRouter, _api: &'static Api, router: &'static R)
where
    R: ApiRoutes + Send + Sync + 'static,
{
    connect.add_service(Arc::new(PrintServiceImpl { sender: ApiSender::new(router) }));
}
