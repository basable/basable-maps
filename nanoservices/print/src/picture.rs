//! A print's request turned into the picture it asks for, and the
//! picture's identity. The paper decides the pixels: so many millimetres
//! at so many dots per inch. The scale decides what a CSS pixel of the
//! style is on that paper, and with it how much of the world the paper
//! shows at the request's zoom.

use basable_core::AppError;
use basable_maps::Look;
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// CSS pixels per inch: the unit the style's widths and sizes are in.
const CSS_DPI: f64 = 96.0;
const MM_PER_INCH: f64 = 25.4;

/// The picture a request asks for, or why it cannot be one.
pub(crate) fn picture(msg: &messages::CreatePrintRequest, max_pixels: u64) -> Result<messages::Picture, AppError> {
    let within = |name: &str, value: f64, low: f64, high: f64| {
        if value.is_finite() && (low..=high).contains(&value) { Ok(()) } else { Err(AppError::invalid_argument(format!("{name} is {value}, outside {low} to {high}"))) }
    };
    within("width_mm", msg.width_mm, 10.0, 5000.0)?;
    within("height_mm", msg.height_mm, 10.0, 5000.0)?;
    within("dpi", msg.dpi, 30.0, 2400.0)?;
    within("scale", msg.scale, 0.05, 64.0)?;
    within("zoom", msg.zoom, 0.0, 24.0)?;
    within("lon", msg.lon, -180.0, 180.0)?;
    within("lat", msg.lat, -85.05, 85.05)?;
    let ratio = msg.dpi / CSS_DPI * msg.scale;
    within("dpi times scale over 96, the pixel ratio,", ratio, 0.05, 64.0)?;
    let (width_px, height_px) = ((msg.width_mm / MM_PER_INCH * msg.dpi).round(), (msg.height_mm / MM_PER_INCH * msg.dpi).round());
    if width_px * height_px > max_pixels as f64 {
        return Err(AppError::invalid_argument(format!(
            "{} by {} mm at {} dots per inch is {width_px} by {height_px} pixels, more than the {max_pixels} a print may have; lower the dots per inch or the size",
            msg.width_mm, msg.height_mm, msg.dpi
        )));
    }
    if !msg.look.is_null() {
        let look: Look = serde_json::from_value(msg.look.clone()).map_err(|e| AppError::invalid_argument(format!("the look is not one: {e}")))?;
        look.resolve().map_err(|e| AppError::invalid_argument(format!("the look: {e}")))?;
    }
    if msg.markers.len() > 200 {
        return Err(AppError::invalid_argument("more than 200 markers"));
    }
    Ok(messages::Picture {
        look: msg.look.clone(),
        lon: msg.lon,
        lat: msg.lat,
        zoom: msg.zoom,
        width: msg.width_mm / MM_PER_INCH * CSS_DPI / msg.scale,
        height: msg.height_mm / MM_PER_INCH * CSS_DPI / msg.scale,
        ratio,
        markers: msg.markers.clone(),
        attribution: msg.attribution,
        dpi: Some(msg.dpi),
    })
}

/// A picture's identity: the hash of its document, lower-case hex, and
/// the id made of the hash's first sixteen bytes. The same request is the
/// same print on every replica, which is what makes asking twice free and
/// a retried create safe.
pub(crate) fn identity(picture: &messages::Picture) -> (String, Uuid) {
    let document = serde_json::to_vec(picture).expect("a picture serialises");
    let digest = Sha256::digest(&document);
    let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    (hash, uuid::Builder::from_custom_bytes(bytes).into_uuid())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> messages::CreatePrintRequest {
        messages::CreatePrintRequest {
            look: serde_json::json!({ "preset": "dark" }),
            lon: 4.9,
            lat: 52.37,
            zoom: 13.0,
            width_mm: 420.0,
            height_mm: 594.0,
            dpi: 300.0,
            scale: 1.0,
            markers: Vec::new(),
            attribution: true,
        }
    }

    #[test]
    fn the_paper_decides_the_pixels_and_the_scale_the_view() {
        // A2 at 300 dots per inch.
        let p = picture(&request(), 160_000_000).unwrap();
        assert_eq!(((p.width * p.ratio).round(), (p.height * p.ratio).round()), (4961.0, 7016.0));
        assert_eq!(p.ratio, 3.125);
        assert_eq!(p.dpi, Some(300.0));
        // Twice the scale: the same pixels, half the view, everything twice as large.
        let big = picture(&messages::CreatePrintRequest { scale: 2.0, ..request() }, 160_000_000).unwrap();
        assert_eq!(((big.width * big.ratio).round(), (big.height * big.ratio).round()), (4961.0, 7016.0));
        assert!((big.width - p.width / 2.0).abs() < 1e-9);
        assert_eq!(big.ratio, 6.25);
    }

    #[test]
    fn what_cannot_be_printed_is_refused_with_the_reason() {
        let e = picture(&messages::CreatePrintRequest { dpi: 1200.0, ..request() }, 160_000_000).unwrap_err();
        assert!(e.message().contains("more than the 160000000"), "{}", e.message());
        assert!(picture(&messages::CreatePrintRequest { width_mm: 0.0, ..request() }, 160_000_000).is_err());
        assert!(picture(&messages::CreatePrintRequest { zoom: 30.0, ..request() }, 160_000_000).is_err());
        assert!(picture(&messages::CreatePrintRequest { lat: f64::NAN, ..request() }, 160_000_000).is_err());
        let e = picture(&messages::CreatePrintRequest { look: serde_json::json!({ "preset": "neon" }), ..request() }, 160_000_000).unwrap_err();
        assert!(e.message().contains("neon"));
        // No look at all is the default one.
        assert!(picture(&messages::CreatePrintRequest { look: serde_json::Value::Null, ..request() }, 160_000_000).is_ok());
    }

    #[test]
    fn the_same_request_is_the_same_print() {
        let a = identity(&picture(&request(), 160_000_000).unwrap());
        let b = identity(&picture(&request(), 160_000_000).unwrap());
        assert_eq!(a, b);
        assert_eq!(a.0.len(), 64);
        assert!(!a.1.is_nil());
        let other = identity(&picture(&messages::CreatePrintRequest { zoom: 13.5, ..request() }, 160_000_000).unwrap());
        assert_ne!(a.1, other.1);
    }
}
