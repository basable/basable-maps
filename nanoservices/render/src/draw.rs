//! One picture: a request's look and view checked, the tiles under the
//! view read from the current build, and the renderer run off the async
//! threads. The same for a static image and a print; what differs is how
//! many pixels each may ask for.

use std::sync::Arc;
use std::time::{Duration, Instant};

use basable_core::{AppError, Ctx};
use basable_maps::manifest::RegionsCurrent;
use basable_maps::{AsyncRegionTiles, AsyncTiles, Current, Look, keys};
use basable_maps_render::{Attribution, Color, Job, Marker, Style, TileData, TileId, View, render, wanted};
use futures::{StreamExt, TryStreamExt, stream};

use crate::Render;
use crate::bucket::{Build, Reader, open};

/// How long the pointer to the current build is believed before it is
/// read again: a publish moves it once a month, and a picture drawn from
/// the build before is still a true one.
const POINTER_TTL: Duration = Duration::from_secs(60);

/// How long a picture waits for a free slot before it is told to come back.
const SLOT_WAIT: Duration = Duration::from_secs(20);

/// A marker's colour when it names none.
const MARKER_COLOR: &str = "#d43d3d";

pub(crate) struct Drawn {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub build: String,
}

impl Render {
    /// Draws a picture of at most `max_pixels`.
    pub(crate) async fn draw(&self, ctx: &Ctx, picture: messages::Picture, max_pixels: u64) -> Result<Drawn, AppError> {
        // What the caller can fix comes first, before anything is read.
        let look: Look = if picture.look.is_null() {
            Look::default()
        } else {
            serde_json::from_value(picture.look).map_err(|e| AppError::invalid_argument(format!("the look is not one: {e}")))?
        };
        let resolved = look.resolve().map_err(|e| AppError::invalid_argument(format!("the look: {e}")))?;
        let view = View { lon: picture.lon, lat: picture.lat, zoom: picture.zoom, width: picture.width, height: picture.height, ratio: picture.ratio };
        view.check().map_err(|e| AppError::invalid_argument(e.to_string()))?;
        let (width, height) = view.pixels();
        if width as u64 * height as u64 > max_pixels {
            return Err(AppError::invalid_argument(format!(
                "{width} by {height} pixels is more than the {max_pixels} this draws at once; lower the size, the ratio or the dots per inch"
            )));
        }
        if picture.markers.len() > 200 {
            return Err(AppError::invalid_argument("more than 200 markers"));
        }
        let mut markers = Vec::with_capacity(picture.markers.len());
        for m in &picture.markers {
            let text = m.color.as_deref().unwrap_or(MARKER_COLOR);
            let color = Color::parse(text).ok_or_else(|| AppError::invalid_argument(format!("a marker's colour {text:?} is not #rrggbb")))?;
            if !(-180.0..=180.0).contains(&m.lon) || !(-90.0..=90.0).contains(&m.lat) {
                return Err(AppError::invalid_argument(format!("a marker at {}, {} is not on the map", m.lon, m.lat)));
            }
            if m.label.as_ref().is_some_and(|l| l.chars().count() > 80) {
                return Err(AppError::invalid_argument("a marker's label is longer than 80 characters"));
            }
            markers.push(Marker { lon: m.lon, lat: m.lat, color, icon: m.icon.clone(), label: m.label.clone(), scale: 1.0 });
        }
        let document = basable_maps::style_for(&look, &self.maps_url).map_err(|e| AppError::invalid_argument(format!("the look: {e}")))?;
        // The crate's own style: one this renderer does not read is a bug here, not the caller's.
        let style = Style::compile(&document).map_err(|e| AppError::internal(format!("the style: {e}")))?;
        let tiles = wanted(&style, &view);
        if tiles.len() > self.limits.tiles {
            return Err(AppError::invalid_argument(format!(
                "the view needs {} tiles, more than the {} one picture may; zoom out or make the view smaller",
                tiles.len(),
                self.limits.tiles
            )));
        }

        // One slot per picture, taken before the tiles are read so that
        // what waits holds nothing.
        let slot = match tokio::time::timeout(SLOT_WAIT, Arc::clone(&self.slots).acquire_owned()).await {
            Ok(Ok(slot)) => slot,
            _ => return Err(AppError::resource_exhausted("the renderer is busy; ask again in a moment")),
        };

        let reader = Reader { call: Arc::clone(&self.calls.read_range), cache: Arc::clone(&self.cache), ctx: ctx.clone() };
        let build = self.current_build(&reader).await?;
        let (regions, tiles): (Vec<TileId>, Vec<TileId>) = tiles.into_iter().partition(|t| t.source == basable_maps::style::REGIONS_SOURCE);
        let mut fetched = self.fetch(&reader, &build, tiles).await?;
        if !regions.is_empty() {
            fetched.extend(self.fetch_regions(&reader, regions).await?);
        }

        let assets = Arc::clone(&self.assets);
        let attribution = picture.attribution.then(|| Attribution {
            text: basable_maps::ATTRIBUTION.to_owned(),
            color: Color::parse(&resolved.colors.labels).unwrap_or(Color::BLACK),
            halo: Color::parse(&resolved.colors.land).unwrap_or(Color::WHITE),
        });
        let dpi = picture.dpi;
        // Drawing is arithmetic, seconds of it for a poster: off the
        // threads that answer requests.
        let drawn = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let mut job = Job::new(&style, view, &fetched, &assets.fonts, &assets.icons);
            job.markers = &markers;
            job.marker_font = "Noto Sans Medium".to_owned();
            job.attribution_font = "Noto Sans Regular".to_owned();
            job.attribution = attribution;
            job.dpi = dpi;
            job.threads = std::thread::available_parallelism().map(usize::from).unwrap_or(1);
            let mut png = Vec::new();
            render(&job, &mut png).map(|report| (png, report))
        })
        .await
        .map_err(|e| AppError::internal(format!("the drawing stopped: {e}")))?;
        let (png, report) = drawn.map_err(|e| match e {
            basable_maps_render::Error::Size(what) => AppError::invalid_argument(what),
            basable_maps_render::Error::Font(stack) => AppError::failed_precondition(format!("the renderer has no font face for {stack:?}")),
            other => AppError::internal(other.to_string()),
        })?;
        Ok(Drawn { png, width: report.width, height: report.height, build })
    }

    /// The build `tiles/current.json` names.
    async fn current_build(&self, reader: &Reader) -> Result<String, AppError> {
        if let Some((read_at, build)) = self.pointer.lock().unwrap_or_else(|p| p.into_inner()).clone()
            && read_at.elapsed() < POINTER_TTL
        {
            return Ok(build);
        }
        let bytes = reader
            .whole(&keys::current())
            .await
            .map_err(|e| AppError::unavailable(format!("the tiles could not be read: {e}")))?
            .ok_or_else(|| AppError::unavailable("no build of the tiles is published yet"))?;
        let current = Current::from_json(&bytes).map_err(|e| AppError::internal(format!("tiles/current.json: {e}")))?;
        *self.pointer.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), current.build.clone()));
        Ok(current.build)
    }

    /// The tiles a view wants, each as itself or, where the build has no
    /// such tile, as its nearest ancestor.
    async fn fetch(&self, reader: &Reader, build: &str, tiles: Vec<TileId>) -> Result<Vec<TileData>, AppError> {
        let unavailable = |e: basable_maps::Error| AppError::unavailable(format!("the tiles could not be read: {e}"));
        let lookup = AsyncTiles::open(Build { reader: reader.clone(), build: build.to_owned() }).await.map_err(unavailable)?;
        let lookup = &lookup;
        let found: Vec<Option<TileData>> = stream::iter(tiles.into_iter().filter(|t| t.source == basable_maps::style::SOURCE).map(|wanted| async move {
            let (mut z, mut x, mut y) = (wanted.z, wanted.x, wanted.y);
            loop {
                if let Some(bytes) = lookup.tile_decompressed(z, x, y).await? {
                    return Ok::<_, basable_maps::Error>(Some(TileData { wanted, found: (z, x, y), bytes: bytes.to_vec() }));
                }
                if z == 0 {
                    return Ok(None);
                }
                (z, x, y) = (z - 1, x / 2, y / 2);
            }
        }))
        .buffer_unordered(16)
        .try_collect()
        .await
        .map_err(unavailable)?;
        Ok(found.into_iter().flatten().collect())
    }

    /// The regions tiles a look that fills regions wants, from the archive
    /// `regions/current.json` names. A tile the archive lacks holds no
    /// land; its ancestor is not asked, since it would say the same.
    async fn fetch_regions(&self, reader: &Reader, tiles: Vec<TileId>) -> Result<Vec<TileData>, AppError> {
        let unavailable = |e: basable_maps::Error| AppError::unavailable(format!("the regions could not be read: {e}"));
        let believed = self.regions_pointer.lock().unwrap_or_else(|p| p.into_inner()).clone().filter(|(read_at, _)| read_at.elapsed() < POINTER_TTL);
        let version = match believed {
            Some((_, version)) => version,
            None => {
                let bytes = reader
                    .whole(&keys::regions_current())
                    .await
                    .map_err(|e| AppError::unavailable(format!("the regions could not be read: {e}")))?
                    .ok_or_else(|| AppError::unavailable("the look fills regions, and no regions archive is published yet"))?;
                let current = RegionsCurrent::from_json(&bytes).map_err(|e| AppError::internal(format!("regions/current.json: {e}")))?;
                *self.regions_pointer.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), current.version.clone()));
                current.version
            }
        };
        let key = keys::regions_archive(&version);
        let backend = open(reader, key.clone()).await.map_err(unavailable)?.ok_or_else(|| AppError::unavailable(format!("{key} is named by the pointer and is not there")))?;
        let archive = AsyncRegionTiles::open(backend).await.map_err(unavailable)?;
        let archive = &archive;
        let found: Vec<Option<TileData>> = stream::iter(tiles.into_iter().map(|wanted| async move {
            let bytes = archive.tile_decompressed(wanted.z, wanted.x, wanted.y).await?;
            Ok::<_, basable_maps::Error>(bytes.map(|bytes| TileData::exact(wanted, bytes.to_vec())))
        }))
        .buffer_unordered(16)
        .try_collect()
        .await
        .map_err(unavailable)?;
        Ok(found.into_iter().flatten().collect())
    }
}
