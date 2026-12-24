//! basable-maps-render: a look's style and the tiles of a view drawn into
//! a PNG on the CPU, at any size.
//!
//! The live map is MapLibre's, on the device's GPU. This crate draws what
//! that cannot: an image made where there is no screen (a static map for a
//! page or a message), and one larger than a graphics card's largest
//! texture (a poster at print resolution). It reads the same style
//! document `basable-maps` gives MapLibre, so a look is one thing on a
//! screen and on paper.
//!
//! Nothing here talks to a network. The caller asks [`wanted`] which
//! tiles a view needs, fetches them however it does, and hands them to
//! [`render`] with the font faces and the icons:
//!
//! ```text
//! let style = Style::compile(&basable_maps::style_for(&look, maps)?)?;
//! let view = View { lon: 4.9, lat: 52.37, zoom: 12.0, width: 600.0, height: 400.0, ratio: 2.0 };
//! let tiles = fetch(wanted(&style, &view));            // decompressed vector tiles
//! render(&Job::new(&style, view, &tiles, &fonts, &icons), &mut png)?;
//! ```

pub mod expr;
pub mod mvt;
pub mod style;
pub mod view;

mod error;
mod overlay;
mod raster;
mod scene;
mod symbols;
mod text;

use std::io::Write;

pub use error::Error;
pub use style::{Color, Style};
pub use symbols::Icons;
pub use text::Fonts;
pub use view::{TileId, View, wanted};

/// A tile for the picture: the one that was wanted and what was found for
/// it, which is the tile itself or, where the archive has none, an
/// ancestor that covers it and is drawn enlarged in its place.
#[derive(Clone, Debug)]
pub struct TileData {
    pub wanted: TileId,
    /// Zoom, column and row of the tile `bytes` is.
    pub found: (u8, u32, u32),
    /// The vector tile, decompressed.
    pub bytes: Vec<u8>,
}

impl TileData {
    /// The wanted tile itself.
    pub fn exact(wanted: TileId, bytes: Vec<u8>) -> TileData {
        let found = (wanted.z, wanted.x, wanted.y);
        TileData { wanted, found, bytes }
    }
}

/// A pin on a place.
#[derive(Clone, Debug)]
pub struct Marker {
    pub lon: f64,
    pub lat: f64,
    pub color: Color,
    /// The name of an icon to show in the pin's head; a white dot without.
    pub icon: Option<String>,
    /// Text under the pin.
    pub label: Option<String>,
    /// 1 is the usual size.
    pub scale: f64,
}

/// The credit every map drawn from the tiles carries, in the corner.
#[derive(Clone, Debug)]
pub struct Attribution {
    pub text: String,
    pub color: Color,
    pub halo: Color,
}

/// One picture to draw.
pub struct Job<'a> {
    pub style: &'a Style,
    pub view: View,
    pub tiles: &'a [TileData],
    pub fonts: &'a Fonts<'a>,
    pub icons: &'a Icons,
    pub markers: &'a [Marker],
    /// The colour of a marker's label and of the halo around it.
    pub marker_text: Color,
    pub marker_halo: Color,
    /// The font stacks for a marker's label and for the attribution; the
    /// first face added stands in for one that is not there.
    pub marker_font: String,
    pub attribution_font: String,
    pub attribution: Option<Attribution>,
    /// Written into the PNG so that it opens at its printed size.
    pub dpi: Option<f64>,
    /// How many bands are drawn at once.
    pub threads: usize,
}

impl<'a> Job<'a> {
    /// A job with no markers and no attribution, on one thread.
    pub fn new(style: &'a Style, view: View, tiles: &'a [TileData], fonts: &'a Fonts<'a>, icons: &'a Icons) -> Job<'a> {
        Job {
            style,
            view,
            tiles,
            fonts,
            icons,
            markers: &[],
            marker_text: Color { r: 0.13, g: 0.13, b: 0.13, a: 1.0 },
            marker_halo: Color { r: 1.0, g: 1.0, b: 1.0, a: 0.9 },
            marker_font: String::new(),
            attribution_font: String::new(),
            attribution: None,
            dpi: None,
            threads: 1,
        }
    }
}

/// What was drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub width: u32,
    pub height: u32,
    /// Shapes drawn (fills and lines), after everything off the picture went.
    pub features: u64,
    /// Labels and icons that found a place.
    pub labels: u64,
}

/// Draws a job and writes the PNG, band by band, to `out`.
pub fn render(job: &Job, out: &mut dyn Write) -> Result<Report, Error> {
    job.view.check()?;
    let scene = scene::build(job)?;
    raster::write(&scene, job.dpi, job.threads, out)?;
    Ok(Report { width: scene.width, height: scene.height, features: scene.features, labels: scene.labels.len() as u64 })
}
