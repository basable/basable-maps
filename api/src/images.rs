//! `GET /api/static.png`: a picture of the map by its address, for a
//! page's `<img>`, a message, a link preview. A raw route beside the
//! Connect router, because what it answers is the image itself and what
//! asks for it is a browser that sends nothing but the address:
//!
//! ```text
//! /api/static.png?center=4.9,52.37&zoom=12&size=600x400
//!     &ratio=2                    device pixels per CSS pixel, 1 if absent
//!     &preset=dark                a ready look, or
//!     &look={"preset":"paper"}    a look document (URL-encoded)
//!     &markers=4.9,52.37,d43d3d,cafe,Dam;4.88,52.36
//!                                 lon,lat[,colour[,icon[,label]]], several by `;`
//!     &attribution=0              no credit in the corner (then show it beside the picture)
//! ```
//!
//! One messenger send to `render`, like a webhook route's one send.

use std::collections::HashMap;
use std::time::Duration;

use axum::Router;
use axum::extract::Query;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use basable_core::{AppError, Ctx};
use interfaces::{ApiRoutes, ApiSender};

use crate::picture;

/// How long one picture may take before the request is given up.
const TIMEOUT: Duration = Duration::from_secs(30);

pub fn routes<R>(router: &'static R) -> Router
where
    R: ApiRoutes + Send + Sync + 'static,
{
    let sender = ApiSender::new(router);
    Router::new().route(
        "/api/static.png",
        get(move |Query(query): Query<HashMap<String, String>>| async move {
            let ctx = Ctx::new(uuid::Uuid::new_v4().to_string()).with_timeout(TIMEOUT);
            let msg = match request(&query) {
                Ok(msg) => msg,
                Err(e) => return refusal(e),
            };
            match sender.send_render_static_request(&ctx, msg).await {
                Ok(image) => (
                    [
                        (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
                        // The same address is the same picture until the
                        // tiles' next build, a month away.
                        (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400")),
                        (header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*")),
                    ],
                    image.png,
                )
                    .into_response(),
                Err(e) => refusal(e),
            }
        }),
    )
}

/// An error as a plain answer: the status its code maps to and the reason
/// as text, which is what a person opening the address sees.
fn refusal(e: AppError) -> Response {
    let status = StatusCode::from_u16(e.code().http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, [(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8")), (header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"))], format!("{}\n", e.message()))
        .into_response()
}

fn request(query: &HashMap<String, String>) -> Result<messages::RenderStaticRequest, AppError> {
    let required = |name: &str| query.get(name).map(String::as_str).ok_or_else(|| AppError::invalid_argument(format!("{name} is missing")));
    let number = |name: &str, text: &str| text.trim().parse::<f64>().map_err(|_| AppError::invalid_argument(format!("{name}: {text:?} is not a number")));
    let pair = |name: &str, separator: char| -> Result<(f64, f64), AppError> {
        let text = required(name)?;
        let (a, b) = text.split_once(separator).ok_or_else(|| AppError::invalid_argument(format!("{name} is two numbers with {separator:?} between")))?;
        Ok((number(name, a)?, number(name, b)?))
    };
    let (lon, lat) = pair("center", ',')?;
    let (width, height) = pair("size", 'x')?;
    let look = match (query.get("look"), query.get("preset")) {
        (Some(json), _) => picture::look(json)?,
        (None, Some(preset)) => serde_json::json!({ "preset": preset }),
        (None, None) => serde_json::Value::Null,
    };
    let mut markers = Vec::new();
    for text in query.get("markers").map(String::as_str).unwrap_or("").split(';').filter(|m| !m.trim().is_empty()) {
        let parts: Vec<&str> = text.splitn(5, ',').collect();
        if parts.len() < 2 {
            return Err(AppError::invalid_argument(format!("the marker {text:?} is lon,lat[,colour[,icon[,label]]]")));
        }
        let part = |i: usize| parts.get(i).copied().unwrap_or("");
        markers.push(picture::marker(number("markers", parts[0])?, number("markers", parts[1])?, part(2), part(3), part(4)));
    }
    Ok(messages::RenderStaticRequest {
        picture: messages::Picture {
            look,
            lon,
            lat,
            zoom: number("zoom", required("zoom")?)?,
            width,
            height,
            ratio: match query.get("ratio") {
                Some(r) => number("ratio", r)?,
                None => 1.0,
            },
            markers,
            attribution: !matches!(query.get("attribution").map(String::as_str), Some("0" | "false" | "no")),
            dpi: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn an_address_becomes_a_picture() {
        let msg = request(&query(&[("center", "4.9,52.37"), ("zoom", "12.5"), ("size", "600x400")])).unwrap();
        let p = msg.picture;
        assert_eq!((p.lon, p.lat, p.zoom, p.width, p.height, p.ratio), (4.9, 52.37, 12.5, 600.0, 400.0, 1.0));
        assert!(p.look.is_null() && p.markers.is_empty() && p.attribution);

        let msg = request(&query(&[
            ("center", "4.9, 52.37"),
            ("zoom", "12"),
            ("size", "300x200"),
            ("ratio", "2"),
            ("preset", "dark"),
            ("markers", "4.9,52.37,d43d3d,cafe,Dam, the square;4.88,52.36"),
            ("attribution", "0"),
        ]))
        .unwrap();
        let p = msg.picture;
        assert_eq!(p.look["preset"], "dark");
        assert_eq!(p.ratio, 2.0);
        assert!(!p.attribution);
        assert_eq!(p.markers.len(), 2);
        assert_eq!(p.markers[0].color.as_deref(), Some("#d43d3d"));
        assert_eq!(p.markers[0].label.as_deref(), Some("Dam, the square"));
        assert_eq!(p.markers[1].icon, None);

        // A look document wins over a preset.
        let msg = request(&query(&[("center", "0,0"), ("zoom", "1"), ("size", "10x10"), ("preset", "dark"), ("look", r#"{"preset":"paper"}"#)])).unwrap();
        assert_eq!(msg.picture.look["preset"], "paper");
    }

    #[test]
    fn what_is_missing_or_wrong_is_said() {
        let e = request(&query(&[("zoom", "12"), ("size", "600x400")])).unwrap_err();
        assert!(e.message().contains("center"));
        let e = request(&query(&[("center", "4.9"), ("zoom", "12"), ("size", "600x400")])).unwrap_err();
        assert!(e.message().contains("center"));
        let e = request(&query(&[("center", "4.9,52.37"), ("zoom", "twelve"), ("size", "600x400")])).unwrap_err();
        assert!(e.message().contains("zoom"));
        assert!(request(&query(&[("center", "4.9,52.37"), ("zoom", "12"), ("size", "600")])).is_err());
        assert!(request(&query(&[("center", "4.9,52.37"), ("zoom", "12"), ("size", "6x4"), ("markers", "4.9")])).is_err());
        assert!(request(&query(&[("center", "4.9,52.37"), ("zoom", "12"), ("size", "6x4"), ("look", "{")])).is_err());
    }
}
