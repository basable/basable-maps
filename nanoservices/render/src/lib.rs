//! `render`: Draws a look and a view into pixels from the tiles in the bucket. Owns nothing.
//!
//! Read `AGENTS.md` in this directory and `docs/DIRECTIVE.md` before editing.
//! What this nanoservice owns is what it is: 0 processing-object
//! type(s), 0 plain table(s), 1 external call(s).
//!
//! The drawing itself is the `basable-maps-render` crate's (`//render`),
//! which knows nothing of a bucket or a request. This nanoservice is what
//! stands between the two: it reads the tiles of a view by byte range
//! through its one adapter, keeps what it read (an archive never changes
//! under its key), holds the font faces and the icons, and lets only so
//! many pictures be drawn at once.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use basable_core::BoxError;
use basable_maps_render::{Fonts, Icons};
use tokio::sync::Semaphore;

mod bucket;
mod draw;
pub mod effects;
pub mod handlers;
pub mod provider;
pub mod simulator;

/// The faces the crate's styles name (`crate/src/style.rs`), by stack and
/// by the file each is under `<assets>/ttf/`.
pub const FACES: [(&str, &str); 3] =
    [("Noto Sans Regular", "NotoSans-Regular.ttf"), ("Noto Sans Medium", "NotoSans-Medium.ttf"), ("Noto Sans Italic", "NotoSans-Italic.ttf")];

/// What a picture may cost. The same on every replica, from the
/// environment, with defaults that fit the smallest environment.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most pixels of a static image (`STATIC_MAX_PIXELS`).
    pub static_pixels: u64,
    /// The most pixels of a print (`PRINT_MAX_PIXELS`): A0 at 300 dots per
    /// inch is 139 million.
    pub print_pixels: u64,
    /// The most tiles one picture may need (`RENDER_MAX_TILES`): what
    /// bounds the memory of a view zoomed far in over a large paper.
    pub tiles: usize,
    /// How many pictures are drawn at once (`RENDER_CONCURRENCY`).
    pub concurrency: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { static_pixels: 8 << 20, print_pixels: 160_000_000, tiles: 400, concurrency: 2 }
    }
}

impl Limits {
    pub fn from_env() -> Limits {
        let d = Limits::default();
        let read = |name: &str, default: u64| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok()).filter(|v| *v > 0).unwrap_or(default);
        Limits {
            static_pixels: read("STATIC_MAX_PIXELS", d.static_pixels),
            print_pixels: read("PRINT_MAX_PIXELS", d.print_pixels),
            tiles: read("RENDER_MAX_TILES", d.tiles as u64) as usize,
            concurrency: read("RENDER_CONCURRENCY", d.concurrency as u64) as usize,
        }
    }
}

/// What the renderer draws with: the font faces and the icons. Read once;
/// the faces borrow their files' bytes, which live as long as the process.
pub struct Assets {
    pub(crate) fonts: Fonts<'static>,
    pub(crate) icons: Icons,
}

impl Assets {
    /// From a directory holding `ttf/<file>` for every face of [`FACES`]
    /// and `svg/<name>.svg` for every icon: `/render-assets` in the image.
    pub fn load(dir: &Path) -> Result<Assets, BoxError> {
        let mut fonts = Fonts::new();
        for (stack, file) in FACES {
            let path = dir.join("ttf").join(file);
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            // One allocation per face for the life of the process: a face
            // is parsed in place, so its bytes must outlive it.
            fonts.add(stack, Box::leak(bytes.into_boxed_slice()))?;
        }
        let mut icons = Icons::new();
        let svg = dir.join("svg");
        let mut names: Vec<_> = std::fs::read_dir(&svg).map_err(|e| format!("{}: {e}", svg.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
        names.sort();
        for path in names {
            if path.extension().is_some_and(|e| e == "svg")
                && let Some(name) = path.file_stem().and_then(|s| s.to_str())
            {
                icons.add(name, &std::fs::read_to_string(&path)?)?;
            }
        }
        Ok(Assets { fonts, icons })
    }

    /// No faces and no icons: a map without labels still draws.
    pub fn none() -> Assets {
        Assets { fonts: Fonts::new(), icons: Icons::new() }
    }

    fn from_env() -> Assets {
        let dir = std::env::var("RENDER_ASSETS_DIR").unwrap_or_else(|_| "/render-assets".to_owned());
        match Assets::load(Path::new(&dir)) {
            Ok(assets) => assets,
            Err(e) => {
                tracing::error!(error = %e, dir, "render: the fonts and icons could not be read; a picture with labels will be refused");
                Assets::none()
            }
        }
    }
}

/// The component. One value per process, shared by every handler and worker
/// (`&self` everywhere; in-memory state, if any, behind `std::sync::Mutex`
/// or atomics and never held across an `.await`).
pub struct Render {
    pub(crate) calls: effects::Calls,
    /// The byte ranges already read. An archive's key names its build, so
    /// its bytes never change and what was read once is good for good.
    pub(crate) cache: Arc<bucket::Cache>,
    /// Which build is current, and when that was read.
    pub(crate) pointer: Mutex<Option<(Instant, String)>>,
    /// Which regions archive is current, likewise.
    pub(crate) regions_pointer: Mutex<Option<(Instant, String)>>,
    pub(crate) assets: Arc<Assets>,
    pub(crate) limits: Limits,
    /// One permit per picture being drawn.
    pub(crate) slots: Arc<Semaphore>,
    /// The public address of the bucket, which the style names for its
    /// fonts and icons. The renderer fetches neither; it is there so the
    /// style is the one a browser would get.
    pub(crate) maps_url: String,
}

impl Render {
    /// Builds the component. Called once from `app/src/main.rs`.
    pub fn new(_app: &basable_app::App) -> Self {
        // Production wires the bucket; tests wire the simulator.
        Render::with(effects::Calls::from_env(), Assets::from_env(), Limits::from_env())
    }

    /// The component over the given adapters, assets and limits.
    pub fn with(calls: effects::Calls, assets: Assets, limits: Limits) -> Self {
        Self {
            calls,
            cache: Arc::new(bucket::Cache::new(bucket::CACHE_BYTES)),
            pointer: Mutex::new(None),
            regions_pointer: Mutex::new(None),
            assets: Arc::new(assets),
            limits,
            slots: Arc::new(Semaphore::new(limits.concurrency.max(1))),
            maps_url: std::env::var("S3_PUBLIC_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "https://maps.invalid".to_owned()),
        }
    }
}

/// This nanoservice runs no loop of its own (no processing-object type, no
/// schedule): it answers messages. A type or a schedule it gains brings a
/// `loops()` here.
impl<R: 'static> basable_app::Component<R> for Render {}
