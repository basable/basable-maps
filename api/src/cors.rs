//! Cross-origin reads and calls: the API has no login and no cookie, so a
//! page on any origin may call it, as any page may read the tiles. A
//! browser asks first (`OPTIONS`) before a JSON `POST`; that question is
//! answered here, and every answer says any origin may read it.

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};

/// Wraps routes so that pages on other origins may use them.
pub fn open(routes: Router) -> Router {
    routes.layer(middleware::from_fn(answer))
}

async fn answer(request: Request, next: Next) -> Response {
    if request.method() == Method::OPTIONS {
        return (
            StatusCode::NO_CONTENT,
            [
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*")),
                (header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS")),
                // What a Connect client sends: the content type and the protocol's own headers.
                (header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type, connect-protocol-version, connect-timeout-ms, x-request-id")),
                (header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("86400")),
            ],
        )
            .into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    response
}
