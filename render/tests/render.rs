//! The renderer over the crate's own styles and tiles built here: what is
//! drawn is read back from the PNG, pixel by pixel.

use basable_maps::{Look, style_for};
use basable_maps_render::mvt::{Builder, Kind, Value};
use basable_maps_render::{Attribution, Color, Fonts, Icons, Job, Marker, Report, Style, TileData, TileId, View, render, wanted};

const MAPS: &str = "https://maps.invalid";

// The default look's colours (looks/light.json).
const LAND: [u8; 3] = [0xf3, 0xf0, 0xe8];
const WATER: [u8; 3] = [0xa9, 0xcb, 0xe3];
const ROADS: [u8; 3] = [0xff, 0xff, 0xff];

/// Amsterdam's tile at zoom 12.
const TILE: (u8, u32, u32) = (12, 2103, 1346);

struct Faces {
    regular: Vec<u8>,
    medium: Vec<u8>,
    italic: Vec<u8>,
}

fn faces() -> Faces {
    let read = |var: &str| std::fs::read(std::env::var(var).unwrap_or_else(|_| panic!("{var} is not set"))).unwrap_or_else(|e| panic!("{var}: {e}"));
    Faces { regular: read("FONT_REGULAR"), medium: read("FONT_MEDIUM"), italic: read("FONT_ITALIC") }
}

fn fonts(faces: &Faces) -> Fonts<'_> {
    let mut fonts = Fonts::new();
    fonts.add("Noto Sans Regular", &faces.regular).unwrap();
    fonts.add("Noto Sans Medium", &faces.medium).unwrap();
    fonts.add("Noto Sans Italic", &faces.italic).unwrap();
    fonts
}

fn icons() -> Icons {
    let mut icons = Icons::new();
    icons.add("cafe", &std::fs::read_to_string(std::env::var("ICON_CAFE").expect("ICON_CAFE")).unwrap()).unwrap();
    icons
}

fn default_style() -> Style {
    Style::compile(&style_for(&Look::default(), MAPS).unwrap()).unwrap()
}

/// The middle of a tile, as a view's centre.
fn middle(z: u8, x: f64, y: f64) -> (f64, f64) {
    let n = (1u32 << z) as f64;
    let lon = x / n * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    (lon, lat)
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

/// A tile with land everywhere, a lake over its left half, a highway
/// across it three quarters down, a wood in the top right and a town.
fn tile() -> Vec<u8> {
    let mut b = Builder::new();
    b.feature("earth", Kind::Polygon, &[("kind", text("earth"))], &[vec![(-64, -64), (4160, -64), (4160, 4160), (-64, 4160)]]);
    b.feature("water", Kind::Polygon, &[("kind", text("lake"))], &[vec![(-64, -64), (2048, -64), (2048, 4160), (-64, 4160)]]);
    b.feature("landuse", Kind::Polygon, &[("kind", text("forest"))], &[vec![(2560, 256), (3840, 256), (3840, 1280), (2560, 1280)]]);
    b.feature("roads", Kind::Line, &[("kind", text("highway")), ("name", text("Ringweg"))], &[vec![(-64, 3072), (4160, 3072)]]);
    b.feature("places", Kind::Point, &[("kind", text("locality")), ("kind_detail", text("city")), ("name", text("Testdorp"))], &[vec![(3072, 2048)]]);
    b.build()
}

fn id(z: u8, x: u32, y: u32) -> TileId {
    TileId { source: "basable".into(), z, x, y }
}

struct Picture {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    dpi: Option<u32>,
    report: Report,
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// How many pixels of a box are darker than a mid grey.
    fn dark(&self, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
        let mut n = 0;
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                let [r, g, b] = self.at(x, y);
                if (r as u32 + g as u32 + b as u32) < 3 * 110 {
                    n += 1;
                }
            }
        }
        n
    }
}

fn draw(job: &Job) -> Picture {
    let mut bytes = Vec::new();
    let report = render(job, &mut bytes).unwrap();
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    rgb.truncate(info.buffer_size());
    let dpi = reader.info().pixel_dims.map(|d| (d.xppu as f64 * 0.0254).round() as u32);
    assert_eq!((info.width, info.height), (report.width, report.height));
    Picture { width: info.width, height: info.height, rgb, dpi, report }
}

/// A view of exactly the test tile, one device pixel per CSS pixel.
fn tile_view(ratio: f64) -> View {
    let (lon, lat) = middle(TILE.0, TILE.1 as f64 + 0.5, TILE.2 as f64 + 0.5);
    View { lon, lat, zoom: 12.0, width: 512.0, height: 512.0, ratio }
}

#[test]
fn every_preset_and_every_switch_compiles() {
    for preset in basable_maps::look::presets() {
        let mut look = Look::preset(&preset.name);
        look.borders.county = Some(true);
        look.borders.locality = Some(true);
        look.labels = Some(true);
        let document = style_for(&look, MAPS).unwrap();
        let style = Style::compile(&document).unwrap_or_else(|e| panic!("{}: {e}", preset.name));
        assert_eq!(style.sources.len(), 1);
        assert_eq!(style.layers.len(), document["layers"].as_array().unwrap().len());
        // Every property evaluates at every zoom the map has, on a feature with nothing on it.
        let empty = Builder::new().feature("x", Kind::Point, &[], &[vec![(0, 0)]]).build();
        let tile = basable_maps_render::mvt::decode(&empty, |_| true).unwrap();
        let layer = tile.layer("x").unwrap();
        for zoom in 0..=20 {
            let scope = basable_maps_render::expr::Scope { zoom: zoom as f64, feature: Some((layer, &layer.features[0])) };
            for l in &style.layers {
                for name in ["fill-color", "line-color", "text-color", "text-halo-color", "icon-color", "background-color"] {
                    l.color(name, &scope, Color::BLACK).unwrap_or_else(|e| panic!("{} {}: {e}", preset.name, l.id));
                }
            }
        }
    }
}

#[test]
fn the_view_asks_for_the_tiles_under_it() {
    let style = default_style();
    assert_eq!(wanted(&style, &tile_view(1.0)), [id(12, 2103, 1346)]);
    // Twice as wide: the neighbours on both sides.
    let wide = View { width: 1024.0, ..tile_view(1.0) };
    assert_eq!(wanted(&style, &wide), [id(12, 2102, 1346), id(12, 2103, 1346), id(12, 2104, 1346)]);
    // Past the source's last zoom the tiles of that zoom are taken.
    let close = View { zoom: 16.4, width: 300.0, height: 300.0, ..tile_view(1.0) };
    assert!(wanted(&style, &close).iter().all(|t| t.z == 14));
}

#[test]
fn a_tile_is_drawn_in_the_looks_colours() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), tile())];
    let picture = draw(&Job::new(&style, tile_view(1.0), &tiles, &fonts, &icons));
    assert_eq!((picture.width, picture.height), (512, 512));
    // The lake over the left half, land on the right.
    assert_eq!(picture.at(100, 100), WATER);
    assert_eq!(picture.at(250, 300), WATER);
    assert_eq!(picture.at(300, 300), LAND);
    // The highway three quarters down, across both.
    assert_eq!(picture.at(100, 384), ROADS);
    assert_eq!(picture.at(400, 384), ROADS);
    assert_eq!(picture.at(400, 370), LAND);
    // The wood is the green colour at 0.7 over the land: neither of the two.
    let wood = picture.at(400, 100);
    assert!(wood != LAND && wood[1] > wood[0] && wood[1] > wood[2], "{wood:?}");
    // The town's name around its point, in the label colour.
    assert!(picture.dark(334, 236, 434, 276) > 40, "no label");
    assert!(picture.report.features >= 4);
    assert!(picture.report.labels >= 1);
}

#[test]
fn a_higher_ratio_is_the_same_picture_larger() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), tile())];
    let mut job = Job::new(&style, tile_view(3.0), &tiles, &fonts, &icons);
    job.dpi = Some(288.0);
    let picture = draw(&job);
    assert_eq!((picture.width, picture.height), (1536, 1536));
    assert_eq!(picture.dpi, Some(288));
    assert_eq!(picture.at(300, 300), WATER);
    assert_eq!(picture.at(900, 900), LAND);
    // The road is three times as wide: white well above and below its middle.
    let one = draw(&Job::new(&style, tile_view(1.0), &tiles, &fonts, &icons));
    let run = |p: &Picture, x: u32| (0..p.height).filter(|y| p.at(x, *y) == ROADS).count();
    let (thin, thick) = (run(&one, 400), run(&picture, 1200));
    assert!(thin >= 1 && (thick as f64 / thin as f64 - 3.0).abs() < 1.2, "{thin} then {thick}");
    // And the name three times as large.
    assert!(picture.dark(1002, 708, 1302, 828) > 9 * 30);
}

#[test]
fn bands_and_threads_do_not_show() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), tile())];
    // 4608 pixels wide: a band is 910 rows, so the picture is several.
    let mut job = Job::new(&style, tile_view(9.0), &tiles, &fonts, &icons);
    let one = draw(&job);
    job.threads = 4;
    let four = draw(&job);
    assert_eq!(one.rgb, four.rgb);
    // Down a column of the lake and one of the land, every row is the same colour.
    // (The highway crosses both around row 3456.)
    for y in (0..one.height).filter(|y| !(3300..3620).contains(y)) {
        assert_eq!(one.at(1000, y), WATER, "row {y}");
    }
    for y in (0..one.height).filter(|y| !(3300..3620).contains(y)) {
        assert_eq!(one.at(2500, y), LAND, "row {y}");
    }
}

#[test]
fn tiles_join_without_a_seam() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    // A wood across the edge between two tiles, each tile holding its
    // part with the tile's buffer: the parts overlap by 128 units.
    let mut left = Builder::new();
    left.feature("landuse", Kind::Polygon, &[("kind", text("forest"))], &[vec![(2048, 1024), (4160, 1024), (4160, 3072), (2048, 3072)]]);
    let mut right = Builder::new();
    right.feature("landuse", Kind::Polygon, &[("kind", text("forest"))], &[vec![(-64, 1024), (2048, 1024), (2048, 3072), (-64, 3072)]]);
    let tiles = [TileData::exact(id(12, 2103, 1346), left.build()), TileData::exact(id(12, 2104, 1346), right.build())];
    // Centred on the shared edge, at a zoom that puts it between pixels.
    let (lon, lat) = middle(12, 2104.0, 1346.5);
    let view = View { lon, lat, zoom: 12.37, width: 401.0, height: 300.0, ratio: 1.0 };
    let picture = draw(&Job::new(&style, view, &tiles, &fonts, &icons));
    let wood = picture.at(60, 150);
    assert_ne!(wood, LAND);
    for x in 60..340 {
        assert_eq!(picture.at(x, 150), wood, "column {x}: a seam, or a second coat where the tiles overlap");
    }
}

#[test]
fn an_ancestor_stands_in_for_a_missing_tile() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    // Zoom 11's tile over the test tile: its lake covers its own left
    // half, which is all of the zoom 12 tile's column 2102 and none of 2103.
    let mut parent = Builder::new();
    parent.feature("water", Kind::Polygon, &[("kind", text("lake"))], &[vec![(0, 0), (2048, 0), (2048, 4096), (0, 4096)]]);
    let bytes = parent.build();
    let view = View { width: 1024.0, ..tile_view(1.0) };
    let asked = wanted(&style, &view);
    assert_eq!(asked.len(), 3);
    // 2102 and 2103 come back as their parent 11/1051/673; 2104 has nothing at all.
    let tiles: Vec<TileData> = asked.iter().filter(|t| t.x != 2104).map(|t| TileData { wanted: t.clone(), found: (11, 1051, 673), bytes: bytes.clone() }).collect();
    let picture = draw(&Job::new(&style, view, &tiles, &fonts, &icons));
    assert_eq!(picture.at(128, 256), WATER);
    assert_eq!(picture.at(250, 256), WATER);
    assert_eq!(picture.at(262, 256), LAND);
    assert_eq!(picture.at(900, 256), LAND);
    // A tile that is not an ancestor of what it is given for is refused.
    let wrong = [TileData { wanted: id(12, 2103, 1346), found: (11, 10, 10), bytes }];
    let mut out = Vec::new();
    assert!(render(&Job::new(&style, tile_view(1.0), &wrong, &fonts, &icons), &mut out).is_err());
}

#[test]
fn markers_and_the_attribution_are_drawn_over_the_map() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), tile())];
    let view = tile_view(2.0);
    let red = Color { r: 0.8, g: 0.1, b: 0.1, a: 1.0 };
    let markers = [
        Marker { lon: view.lon, lat: view.lat, color: red, icon: None, label: Some("Here".into()), scale: 1.0 },
        Marker { lon: view.lon + 0.02, lat: view.lat + 0.02, color: red, icon: Some("cafe".into()), label: None, scale: 1.0 },
    ];
    let mut job = Job::new(&style, view, &tiles, &fonts, &icons);
    job.markers = &markers;
    job.attribution = Some(Attribution { text: "© OpenStreetMap".into(), color: Color::parse("#3a3a3a").unwrap(), halo: Color::parse("#f3f0e8").unwrap() });
    let picture = draw(&job);
    // The pin's head is 20 CSS pixels above the place: red around a white dot.
    let (x, y) = (512, 512 - 40);
    assert_eq!(picture.at(x, y), [255, 255, 255]);
    let ring = picture.at(x - 12, y);
    assert!(ring[0] > 180 && ring[1] < 60, "{ring:?}");
    // Its label under the tip, and the credit in the corner.
    assert!(picture.dark(482, 518, 542, 548) > 30, "no marker label");
    assert!(picture.dark(1024 - 190, 1024 - 34, 1024, 1024) > 60, "no attribution");
    // Without them the corner is plain land.
    let plain = draw(&Job::new(&style, view, &tiles, &fonts, &icons));
    assert_eq!(plain.dark(1024 - 190, 1024 - 34, 1024, 1024), 0);
}

#[test]
fn a_street_is_named_along_its_line_once_across_tiles() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    // A road on a slope through two zoom 14 tiles, named in both.
    let road = |from: (i32, i32), to: (i32, i32)| {
        let mut b = Builder::new();
        b.feature("roads", Kind::Line, &[("kind", text("major_road")), ("name", text("Lange Laan"))], &[vec![from, to]]);
        b.build()
    };
    let tiles = [TileData::exact(id(14, 8412, 5384), road((1024, 3072), (4160, 1504))), TileData::exact(id(14, 8413, 5384), road((-64, 1568), (3072, 0)))];
    let (lon, lat) = middle(14, 8413.0, 5384.4);
    let view = View { lon, lat, zoom: 14.0, width: 500.0, height: 300.0, ratio: 2.0 };
    let picture = draw(&Job::new(&style, view, &tiles, &fonts, &icons));
    // The road is 500 CSS pixels long in the view; names repeat every 250,
    // and the two tiles' pieces do not both name the stretch at the seam.
    assert!((1..=2).contains(&picture.report.labels), "{} labels", picture.report.labels);
    assert!(picture.dark(0, 0, picture.width, picture.height) > 100);
    // A name in a script the faces lack is left out, not drawn as boxes.
    let mut b = Builder::new();
    b.feature("places", Kind::Point, &[("kind", text("locality")), ("name", text("東京"))], &[vec![(2048, 2048)]]);
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), b.build())];
    let picture = draw(&Job::new(&style, tile_view(1.0), &tiles, &fonts, &icons));
    assert_eq!(picture.report.labels, 0);
}

#[test]
fn what_cannot_be_drawn_is_an_error() {
    let faces = faces();
    let (fonts, icons, style) = (fonts(&faces), icons(), default_style());
    let mut out = Vec::new();
    // No pixels.
    let none = View { width: 0.2, ..tile_view(1.0) };
    assert!(render(&Job::new(&style, none, &[], &fonts, &icons), &mut out).is_err());
    // Bytes that are not a tile.
    let bad = [TileData::exact(id(TILE.0, TILE.1, TILE.2), b"tile 12/2103/1346".to_vec())];
    assert!(render(&Job::new(&style, tile_view(1.0), &bad, &fonts, &icons), &mut out).is_err());
    // A label and no face for its stack.
    let tiles = [TileData::exact(id(TILE.0, TILE.1, TILE.2), tile())];
    let empty = Fonts::new();
    assert!(render(&Job::new(&style, tile_view(1.0), &tiles, &empty, &icons), &mut out).is_err());
    // No tiles at all is a picture of the background.
    let picture = draw(&Job::new(&style, tile_view(1.0), &[], &fonts, &icons));
    assert_eq!(picture.at(10, 10), LAND);
}
