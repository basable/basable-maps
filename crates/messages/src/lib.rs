//! The messages nanoservices exchange. Every `message:` named in
//! `routing.yaml` is a struct here — the messenger codegen references them by
//! name, so a missing one is a build error naming it.
//!
//! Rules: a message carries the SENDER's generation when it hands derived
//! state to another nanoservice (the Directive §7); it names things by the
//! caller's seam (a name, never an id the receiver mints); only derived
//! state crosses. Keep them plain data: no methods that reach a database.

#![allow(unused_imports)]

use serde::{Deserialize, Serialize};
use uuid::Uuid;

// basable:messages-modules-begin — the ledger's snapshot types, when a nanoservice owns the ledger
// basable:messages-modules-end

// basable:messages-begin — declare one struct per message in routing.yaml.

/// A pin on a place, drawn over the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub lon: f64,
    pub lat: f64,
    /// `#rrggbb`; the renderer's red when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The name of an icon for the pin's head; a white dot when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Text under the pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One picture: a look, a view as a live map would have it (its centre,
/// MapLibre's zoom, its size in CSS pixels) and how many device pixels
/// each CSS pixel becomes. A static image and a print are both one of
/// these; they differ in how large `ratio` may make them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// The look document, as `basable-maps` stores it: a preset and what
    /// was changed. The renderer is the one who reads it.
    pub look: serde_json::Value,
    pub lon: f64,
    pub lat: f64,
    pub zoom: f64,
    pub width: f64,
    pub height: f64,
    pub ratio: f64,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Whether the credit is drawn in the corner. Whoever turns it off
    /// prints it elsewhere: the tiles' licence asks for it on every map.
    pub attribution: bool,
    /// Written into the PNG, so that it opens at its printed size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi: Option<f64>,
}

/// `CreatePrintRequest` — answered with `Print` (see routing.yaml). A
/// print is asked for by its paper: the picture's size in millimetres and
/// the dots per inch it is printed at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreatePrintRequest {
    pub look: serde_json::Value,
    pub lon: f64,
    pub lat: f64,
    /// MapLibre's zoom of the view the paper shows.
    pub zoom: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub dpi: f64,
    /// How large the style's widths and text are on the paper: 1 draws a
    /// CSS pixel as 1/96 inch; a preview `w` CSS pixels wide is enlarged
    /// exactly by `width_mm / 25.4 * 96 / w`.
    pub scale: f64,
    #[serde(default)]
    pub markers: Vec<Marker>,
    pub attribution: bool,
}

/// `GetPrintRequest` — answered with `Print` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GetPrintRequest {
    /// The print's public id, `prt_…`.
    pub id: String,
}

/// `RenderPrintRequest` — answered with `RenderedPrint` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderPrintRequest {
    pub picture: Picture,
}

/// `RenderStaticRequest` — answered with `StaticImage` (see routing.yaml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderStaticRequest {
    pub picture: Picture,
}

/// A print as its owner reports it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Print {
    /// The public id, `prt_…`: the same request gets the same one.
    pub id: String,
    /// `rendering`, `done` or `failed`.
    pub phase: String,
    /// Where the PNG is, once it is done.
    pub url: Option<String>,
    pub bytes: Option<i64>,
    pub width_px: Option<i32>,
    pub height_px: Option<i32>,
    /// Why it failed, in words for the person who asked.
    pub failure: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// When the file is taken down.
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

/// A print's pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderedPrint {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The build of the tiles it was drawn from.
    pub build: String,
}

/// A static image's pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}
// basable:messages-end
