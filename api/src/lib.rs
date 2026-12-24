//! The Connect boundary of the application. `Api` is a sends-only
//! nanoservice: it implements the connect-rust service traits generated from
//! `proto/`, validates each request, converts the buffa request into the
//! plain `messages` struct, sends it through its generated sender, converts
//! the answer back, and maps `AppError` to a Connect code
//! (`basable_connect`). Raw routes live beside the Connect router: the
//! picture by its address (`images.rs`, `GET /api/static.png`) and, should
//! the project gain one, inbound webhooks (`webhooks/`), each ONE
//! messenger send.
//!
//! There is no login: the plan says `auth: none`, so `app/src/main.rs`
//! mounts no session layer and every route is public. What bounds a caller
//! is what a picture may cost (`render`'s limits).

use basable_connect::ConnectRouter;

pub mod cors;
pub mod images;
mod picture;
pub mod services;
pub mod webhooks;

/// The sends-only component. It holds nothing: each Connect service and
/// webhook route builds its `ApiSender` once, at mount, from the `&'static`
/// router `main.rs` hands in, and sends through that.
#[derive(Debug, Default, Clone, Copy)]
pub struct Api;

/// The API runs no loop of its own: it serves requests. (Every component
/// implements `Component`; the app starts the loops of all of them.)
impl<R: 'static> basable_app::Component<R> for Api {}

impl Api {
    pub fn new() -> Self {
        Api
    }

    /// Mounts every generated Connect service onto one router. Services are
    /// registered in `services/mod.rs` by the scaffolder, one per
    /// nanoservice that declares an API.
    pub fn connect_router<R>(&'static self, router: &'static R) -> ConnectRouter
    where
        R: interfaces::ApiRoutes + Send + Sync + 'static,
    {
        let mut connect = ConnectRouter::new();
        services::mount_all(&mut connect, self, router);
        connect
    }

    /// The Connect services as axum routes, answering under `/api/` and at
    /// the root, for pages on any origin.
    ///
    /// The HTTPRoute sends `/api/...` to the app with the prefix still on
    /// it, and a Connect router knows a procedure by its bare path
    /// (`/print.v1.PrintService/CreatePrint`), so asked as the route
    /// delivers it every call would be "method not found" (seen on a
    /// laptop, 2026-12-25). Nesting under `/api` takes the prefix off; the
    /// root stays for a caller inside the cluster and for a gateway that
    /// strips the prefix itself.
    pub fn connect_routes<R>(&'static self, router: &'static R) -> axum::Router
    where
        R: interfaces::ApiRoutes + Send + Sync + 'static,
    {
        let services = self.connect_router(router).into_axum();
        cors::open(axum::Router::new().nest("/api", services.clone()).merge(services))
    }

    /// The raw (non-Connect) routes: the picture by its address, and
    /// inbound webhooks.
    pub fn raw_routes<R>(&'static self, router: &'static R) -> axum::Router
    where
        R: interfaces::ApiRoutes + Send + Sync + 'static,
    {
        images::routes(router).merge(webhooks::routes(self, router))
    }
}
