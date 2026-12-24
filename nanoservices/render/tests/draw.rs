//! The nanoservice over a bucket in memory: a build with a `world` and one
//! cell, written with pmtiles' own writer and holding real vector tiles,
//! drawn through the same adapter, cache and renderer a deployment uses.

use std::cell::RefCell;
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use basable_core::{Code, Ctx};
use basable_maps::{Cell, keys};
use basable_maps_render::mvt::{Builder, Kind, Value};
use pmtiles::{Compression, PmTilesWriter, TileCoord, TileType};
use render::effects::Calls;
use render::simulator::{Fault, Simulator};
use render::{Assets, Limits, Render};

const BUILD: &str = "20261223";
const LAND: [u8; 3] = [0xf3, 0xf0, 0xe8];
const WATER: [u8; 3] = [0xa9, 0xcb, 0xe3];

/// Amsterdam's cell and its tile at zoom 12.
const CELL: Cell = Cell { x: 262, y: 168 };
const TILE: (u8, u32, u32) = (12, 2103, 1346);

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Cursor<Vec<u8>>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

impl Seek for Shared {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.borrow_mut().seek(pos)
    }
}

fn archive(mut tiles: Vec<((u8, u32, u32), Vec<u8>)>, min_zoom: u8, max_zoom: u8) -> Vec<u8> {
    let out = Shared::default();
    let mut writer = PmTilesWriter::new(TileType::Mvt).precompressed(Compression::None).min_zoom(min_zoom).max_zoom(max_zoom).create(out.clone()).unwrap();
    tiles.sort_by_key(|((z, x, y), _)| basable_maps::cell::tile_id(*z, *x, *y).unwrap());
    for ((z, x, y), bytes) in tiles {
        writer.add_tile(TileCoord::new(z, x, y).unwrap(), &bytes).unwrap();
    }
    writer.finalize().unwrap();
    let cursor = std::mem::take(&mut *out.0.borrow_mut());
    cursor.into_inner()
}

/// A tile that is land with a lake over its left half and a named town.
fn half_lake(town: &str) -> Vec<u8> {
    let mut b = Builder::new();
    b.feature("earth", Kind::Polygon, &[("kind", Value::Text("earth".into()))], &[vec![(-64, -64), (4160, -64), (4160, 4160), (-64, 4160)]]);
    b.feature("water", Kind::Polygon, &[("kind", Value::Text("lake".into()))], &[vec![(-64, -64), (2048, -64), (2048, 4160), (-64, 4160)]]);
    b.feature("places", Kind::Point, &[("kind", Value::Text("locality".into())), ("name", Value::Text(town.into()))], &[vec![(3072, 2048)]]);
    b.build()
}

/// A tile that is water everywhere.
fn sea() -> Vec<u8> {
    let mut b = Builder::new();
    b.feature("water", Kind::Polygon, &[("kind", Value::Text("ocean".into()))], &[vec![(-64, -64), (4160, -64), (4160, 4160), (-64, 4160)]]);
    b.build()
}

/// The bucket of a build: `world` holding zoom 3's tile over Europe (half
/// lake) and zoom 6's ancestor of the cell (all sea); the cell holding
/// zoom 12's tile (half lake); and the pointer.
fn bucket() -> Arc<Simulator> {
    let sim = Arc::new(Simulator::new());
    sim.put(keys::current(), format!("{{\"build\":\"{BUILD}\"}}").into_bytes());
    sim.put(keys::world(BUILD), archive(vec![((3, 4, 2), half_lake("Europa")), ((6, 32, 21), sea())], 0, 6));
    sim.put(keys::cell(BUILD, CELL), archive(vec![(TILE, half_lake("Amsterdam"))], 7, 14));
    sim
}

fn assets() -> Assets {
    Assets::load(Path::new(&std::env::var("RENDER_ASSETS_DIR").expect("RENDER_ASSETS_DIR"))).expect("the build's faces and icons")
}

fn component(sim: &Arc<Simulator>) -> Render {
    Render::with(Calls::new(Arc::clone(sim)), assets(), Limits { static_pixels: 1 << 20, print_pixels: 16 << 20, ..Limits::default() })
}

/// The middle of a tile, as a view's centre.
fn middle(z: u8, x: f64, y: f64) -> (f64, f64) {
    let n = (1u32 << z) as f64;
    (x / n * 360.0 - 180.0, (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees())
}

/// A view of exactly one tile, 512 CSS pixels a side.
fn view_of(tile: (u8, u32, u32)) -> messages::Picture {
    let (lon, lat) = middle(tile.0, tile.1 as f64 + 0.5, tile.2 as f64 + 0.5);
    messages::Picture { look: serde_json::Value::Null, lon, lat, zoom: tile.0 as f64, width: 512.0, height: 512.0, ratio: 1.0, markers: Vec::new(), attribution: true, dpi: None }
}

struct Decoded {
    width: u32,
    rgb: Vec<u8>,
    dpi: Option<u32>,
}

impl Decoded {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

fn decode(png: &[u8]) -> Decoded {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    rgb.truncate(info.buffer_size());
    let dpi = reader.info().pixel_dims.map(|d| (d.xppu as f64 * 0.0254).round() as u32);
    Decoded { width: info.width, rgb, dpi }
}

#[tokio::test]
async fn a_static_image_is_drawn_from_world_and_from_a_cell() {
    let sim = bucket();
    let render = component(&sim);
    let ctx = Ctx::background();

    // Zoom 3: `world`'s tile.
    let image = render.static_image(&ctx, view_of((3, 4, 2))).await.unwrap();
    assert_eq!((image.width, image.height), (512, 512));
    let picture = decode(&image.png);
    assert_eq!(picture.at(100, 100), WATER);
    assert_eq!(picture.at(300, 100), LAND);

    // Zoom 12: the cell's tile, at twice the pixels.
    let image = render.static_image(&ctx, messages::Picture { ratio: 2.0, ..view_of(TILE) }).await.unwrap();
    assert_eq!((image.width, image.height), (1024, 1024));
    let picture = decode(&image.png);
    assert_eq!(picture.at(200, 600), WATER);
    assert_eq!(picture.at(600, 200), LAND);
    // The credit is in the corner: something dark there.
    let dark = (880..1024).flat_map(|x| (990..1024).map(move |y| (x, y))).filter(|(x, y)| picture.at(*x, *y).iter().map(|c| *c as u32).sum::<u32>() < 330).count();
    assert!(dark > 40, "no attribution");
}

#[tokio::test]
async fn what_was_read_once_is_not_read_again() {
    let sim = bucket();
    let render = component(&sim);
    let ctx = Ctx::background();
    render.static_image(&ctx, view_of(TILE)).await.unwrap();
    let first = sim.calls("read_range");
    assert!(first >= 3, "the pointer, world's head, the cell's head and its tile: {first}");
    // The same picture again: the pointer is still believed and every
    // range is kept, so the bucket hears nothing.
    render.static_image(&ctx, view_of(TILE)).await.unwrap();
    assert_eq!(sim.calls("read_range"), first);
}

#[tokio::test]
async fn where_the_build_has_no_tile_an_ancestor_is_enlarged() {
    let sim = bucket();
    let render = component(&sim);
    // The tile east of the cell's one: the cell has none, nor has any
    // other cell, so zoom 6's ancestor in `world` answers: all sea.
    let image = render.static_image(&Ctx::background(), view_of((12, 2104, 1346))).await.unwrap();
    let picture = decode(&image.png);
    assert_eq!(picture.at(100, 100), WATER);
    assert_eq!(picture.at(400, 400), WATER);
}

#[tokio::test]
async fn a_print_is_larger_and_carries_its_resolution() {
    let sim = bucket();
    let render = component(&sim);
    let ctx = Ctx::background();
    // 2048 by 2048 pixels: over the static limit of this test, under the print's.
    let poster = messages::Picture { ratio: 4.0, dpi: Some(300.0), ..view_of(TILE) };
    let refused = render.static_image(&ctx, poster.clone()).await.unwrap_err();
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert!(refused.message().contains("2048 by 2048"), "{}", refused.message());
    let print = render.print(&ctx, poster).await.unwrap();
    assert_eq!((print.width, print.height, print.build.as_str()), (2048, 2048, BUILD));
    let picture = decode(&print.png);
    assert_eq!(picture.dpi, Some(300));
    assert_eq!(picture.at(400, 1200), WATER);
    assert_eq!(picture.at(1200, 400), LAND);
}

#[tokio::test]
async fn a_request_that_cannot_be_drawn_says_why() {
    let sim = bucket();
    let render = component(&sim);
    let ctx = Ctx::background();
    let bad = |change: fn(&mut messages::Picture)| {
        let mut p = view_of(TILE);
        change(&mut p);
        p
    };
    for (picture, word) in [
        (bad(|p| p.look = serde_json::json!({ "preset": "neon" })), "neon"),
        (bad(|p| p.look = serde_json::json!({ "preset": "light", "colors": { "water": "blue" } })), "blue"),
        (bad(|p| p.look = serde_json::json!("dark")), "look"),
        (bad(|p| p.zoom = 40.0), "zoom"),
        (bad(|p| p.width = 0.0), "pixels"),
        (bad(|p| p.markers = vec![messages::Marker { lon: 4.9, lat: 52.37, color: Some("red".into()), icon: None, label: None }]), "red"),
        (bad(|p| p.markers = vec![messages::Marker { lon: 400.0, lat: 52.37, color: None, icon: None, label: None }]), "not on the map"),
    ] {
        let e = render.static_image(&ctx, picture).await.unwrap_err();
        assert_eq!(e.code(), Code::InvalidArgument, "{}", e.message());
        assert!(e.message().contains(word), "{:?} should say {word:?}", e.message());
    }
    // None of those asked the bucket for anything.
    assert_eq!(sim.calls("read_range"), 0);
}

#[tokio::test]
async fn a_bucket_without_a_build_or_out_of_reach_is_unavailable() {
    let ctx = Ctx::background();
    // Nothing published.
    let empty = Arc::new(Simulator::new());
    let e = component(&empty).static_image(&ctx, view_of(TILE)).await.unwrap_err();
    assert_eq!(e.code(), Code::Unavailable);
    assert!(e.message().contains("no build"), "{}", e.message());
    // The bucket refuses: nothing is drawn, and the next ask goes through.
    let sim = bucket();
    let render = component(&sim);
    sim.inject("read_range", Fault::Refused, 1);
    let e = render.static_image(&ctx, view_of(TILE)).await.unwrap_err();
    assert_eq!(e.code(), Code::Unavailable);
    render.static_image(&ctx, view_of(TILE)).await.unwrap();
}

#[tokio::test]
async fn markers_are_drawn_with_the_builds_icons() {
    let sim = bucket();
    let render = component(&sim);
    let mut picture = view_of(TILE);
    picture.markers = vec![messages::Marker { lon: picture.lon, lat: picture.lat, color: Some("#0066cc".into()), icon: Some("cafe".into()), label: Some("Koffie".into()) }];
    let image = render.static_image(&Ctx::background(), picture).await.unwrap();
    let decoded = decode(&image.png);
    // The pin's head, 20 pixels above the place, is the marker's blue
    // around a white cup.
    let ring = decoded.at(256 - 7, 256 - 20);
    assert!(ring[2] > 150 && ring[0] < 60, "{ring:?}");
}
