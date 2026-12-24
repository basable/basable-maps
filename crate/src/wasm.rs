//! The crate for a browser: the lookup over a JavaScript range reader and
//! the style, through wasm-bindgen. The page registers a MapLibre protocol
//! for [`crate::style::TILE_SCHEME`] and answers each tile from `Maps::tile`.

use std::sync::Arc;

use bytes::Bytes;
use js_sys::{Function, Promise, Uint8Array};
use pmtiles::{AsyncBackend, BackendResponse, PmtError, PmtResult};
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use crate::lookup::{AsyncArchives, AsyncTiles};
use crate::regions::AsyncRegionTiles;
use crate::{Cell, Error, Look, keys};

/// What a reader asks for first: the header and the root directory. A
/// cell's probe read fetches this much, and the reader's first read is
/// then served from it.
const HEAD: usize = 16_384;

/// A range reader the page provides: `(key, offset, length) => Promise<Uint8Array | null>`,
/// `null` when the object does not exist. One thread in a browser, which
/// `SendWrapper` says to the type system.
#[derive(Clone)]
struct Reader(SendWrapper<Function>);

impl Reader {
    async fn read(&self, key: &str, offset: u64, length: usize) -> PmtResult<Option<Bytes>> {
        let promise = self
            .0
            .call3(&JsValue::NULL, &JsValue::from_str(key), &JsValue::from_f64(offset as f64), &JsValue::from_f64(length as f64))
            .map_err(js_error)?;
        let value = JsFuture::from(Promise::from(promise)).await.map_err(js_error)?;
        if value.is_null() || value.is_undefined() {
            return Ok(None);
        }
        Ok(Some(Bytes::from(Uint8Array::new(&value).to_vec())))
    }
}

fn js_error(value: JsValue) -> PmtError {
    let text = value.as_string().unwrap_or_else(|| format!("{value:?}"));
    PmtError::Reading(std::io::Error::other(text))
}

/// One archive in the bucket, read by range through the page's reader.
struct Backend {
    reader: Reader,
    key: String,
    head: Bytes,
}

impl AsyncBackend for Backend {
    fn read(&self, offset: u64, length: usize) -> impl std::future::Future<Output = PmtResult<BackendResponse>> + Send {
        SendWrapper::new(async move {
            let end = offset.saturating_add(length as u64);
            if end <= self.head.len() as u64 {
                let start = offset as usize;
                return Ok(BackendResponse::new(self.head.slice(start..start + length)));
            }
            let bytes = self.reader.read(&self.key, offset, length).await?.ok_or_else(|| {
                PmtError::Reading(std::io::Error::new(std::io::ErrorKind::NotFound, self.key.clone()))
            })?;
            Ok(BackendResponse::new(bytes))
        })
    }
}

struct Bucket {
    reader: Reader,
    build: String,
}

impl Reader {
    /// An archive under a key, `None` when the bucket has no such object.
    async fn open(&self, key: String) -> Result<Option<Backend>, Error> {
        let Some(head) = self.read(&key, 0, HEAD).await? else {
            return Ok(None);
        };
        Ok(Some(Backend { reader: self.clone(), key, head }))
    }

    /// An archive that must be there: one a pointer document named.
    async fn open_named(&self, key: String) -> Result<Backend, Error> {
        self.open(key.clone()).await?.ok_or_else(|| {
            Error::Archive(PmtError::Reading(std::io::Error::new(std::io::ErrorKind::NotFound, key)))
        })
    }
}

impl AsyncArchives for Bucket {
    type Backend = Backend;

    async fn world(&self) -> Result<Backend, Error> {
        self.reader.open_named(keys::world(&self.build)).await
    }

    async fn cell(&self, cell: Cell) -> Result<Option<Backend>, Error> {
        self.reader.open(keys::cell(&self.build, cell)).await
    }
}

/// The lookup for a page. `Maps.open(build, read)` resolves to one.
#[wasm_bindgen]
pub struct Maps {
    tiles: Arc<AsyncTiles<Bucket>>,
}

#[wasm_bindgen]
impl Maps {
    /// Opens `world` of a build through `read`, a
    /// `(key, offset, length) => Promise<Uint8Array | null>` that answers a
    /// byte range of an object under the maps address, `null` when the
    /// object does not exist.
    pub fn open(build: String, read: Function) -> Promise {
        let reader = Reader(SendWrapper::new(read));
        future_to_promise(async move {
            let tiles = AsyncTiles::open(Bucket { reader, build }).await.map_err(to_js)?;
            Ok(JsValue::from(Maps { tiles: Arc::new(tiles) }))
        })
    }

    /// A tile's bytes decompressed, ready for MapLibre, as a `Uint8Array`,
    /// or `undefined` where no archive holds it. A protocol handler hands
    /// MapLibre the bytes it parses, so the gzip the archive stores is
    /// undone here, not by the browser.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> Promise {
        let tiles = Arc::clone(&self.tiles);
        future_to_promise(async move {
            match tiles.tile_decompressed(z, x, y).await.map_err(to_js)? {
                Some(bytes) => Ok(JsValue::from(Uint8Array::from(bytes.as_ref()))),
                None => Ok(JsValue::UNDEFINED),
            }
        })
    }

    /// Forgets a cell, so the next tile in it reads the archive afresh.
    pub fn forget(&self, x: u32, y: u32) {
        self.tiles.forget(Cell { x, y });
    }
}

/// The regions archive for a page. `Regions.open(version, read)` resolves
/// to one; `version` is what `regions/current.json` says.
#[wasm_bindgen]
pub struct Regions {
    tiles: Arc<AsyncRegionTiles<Backend>>,
}

#[wasm_bindgen]
impl Regions {
    /// Opens the regions archive of a version through `read`, the same
    /// range reader `Maps.open` takes.
    pub fn open(version: String, read: Function) -> Promise {
        let reader = Reader(SendWrapper::new(read));
        future_to_promise(async move {
            let backend = reader.open_named(keys::regions_archive(&version)).await.map_err(to_js)?;
            let tiles = AsyncRegionTiles::open(backend).await.map_err(to_js)?;
            Ok(JsValue::from(Regions { tiles: Arc::new(tiles) }))
        })
    }

    /// A regions tile's bytes decompressed, ready for MapLibre, as a
    /// `Uint8Array`, or `undefined` where there is no land or the zoom is
    /// above the archive's.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> Promise {
        let tiles = Arc::clone(&self.tiles);
        future_to_promise(async move {
            match tiles.tile_decompressed(z, x, y).await.map_err(to_js)? {
                Some(bytes) => Ok(JsValue::from(Uint8Array::from(bytes.as_ref()))),
                None => Ok(JsValue::UNDEFINED),
            }
        })
    }
}

fn to_js(error: Error) -> JsValue {
    JsValue::from_str(&error.to_string())
}

/// The style document (JSON text) for a look (JSON text) with the fonts
/// and icons at `maps`.
#[wasm_bindgen(js_name = styleFor)]
pub fn style_for(look: &str, maps: &str) -> Result<String, JsValue> {
    let look = Look::from_json(look).map_err(to_js)?;
    let style = crate::style_for(&look, maps).map_err(to_js)?;
    Ok(style.to_string())
}

/// Every preset, as JSON text.
#[wasm_bindgen]
pub fn presets() -> String {
    serde_json::to_string(crate::look::presets()).expect("presets serialise")
}

/// The zoom-9 cell under a coordinate, as `[x, y]`.
#[wasm_bindgen(js_name = cellContaining)]
pub fn cell_containing(lon: f64, lat: f64) -> Vec<u32> {
    let cell = Cell::containing(lon, lat);
    vec![cell.x, cell.y]
}

/// The object key of a cell's archive.
#[wasm_bindgen(js_name = cellKey)]
pub fn cell_key(build: &str, x: u32, y: u32) -> String {
    keys::cell(build, Cell { x, y })
}

/// The object key of the shard listing a cell.
#[wasm_bindgen(js_name = shardKey)]
pub fn shard_key(build: &str, x: u32, y: u32) -> String {
    keys::shard(build, Cell { x, y }.shard())
}

/// The object key of a build's manifest.
#[wasm_bindgen(js_name = manifestKey)]
pub fn manifest_key(build: &str) -> String {
    keys::manifest(build)
}

/// The object key of the current-build pointer.
#[wasm_bindgen(js_name = currentKey)]
pub fn current_key() -> String {
    keys::current()
}

/// The object key of the regions pointer, whose `version` `Regions.open`
/// takes.
#[wasm_bindgen(js_name = regionsKey)]
pub fn regions_key() -> String {
    keys::regions_current()
}
