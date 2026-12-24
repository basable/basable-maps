//! A look turned into a MapLibre style document for the Protomaps v4 tile
//! schema. The same look gives the same document on every platform: a
//! vector in `tests/style.rs` holds the default look's.
//!
//! The style names one address, `<maps>`, for the fonts and the icons, and
//! one tile source whose URL template the shell answers: a protocol handler
//! in a browser, an interceptor on a phone, each from the lookup in this
//! crate. No other host is named, so a map sends nothing anywhere else.
//!
//! A look that fills regions adds a second source, the regions archive,
//! and one fill layer over the land. Its colour is an expression in a
//! small fixed vocabulary (`regions_fill`), because the style is also read
//! by a renderer of our own for print, which knows only that much.

use serde_json::{Map, Value, json};

use crate::look::ResolvedRegions;
use crate::{CELL_MAX_ZOOM, Error, Look, REGIONS_LAYER, REGIONS_MAX_ZOOM, REGIONS_MIN_ZOOM};

/// What every map drawn from these tiles says: the tiles are a produced
/// work of the OpenStreetMap database (ODbL).
pub const ATTRIBUTION: &str = "© OpenStreetMap";

/// The scheme a shell registers to answer tile requests from the lookup.
pub const TILE_SCHEME: &str = "basable";

/// The tile URL template the style's one source uses by default. Not an
/// address on any host: `basable://` is answered on the device.
pub const TILE_URL: &str = "basable://tiles/{z}/{x}/{y}";

/// The source's name inside the style, which `source-layer`s hang off.
pub const SOURCE: &str = "basable";

/// The tile URL template of the regions source, answered on the device
/// from the regions archive (`RegionTiles`) the way [`TILE_URL`] is from
/// the lookup.
pub const REGIONS_TILE_URL: &str = "basable://regions/{z}/{x}/{y}";

/// The regions source's name inside the style, and the id of its layer.
pub const REGIONS_SOURCE: &str = "regions";

/// The style for a look, with the fonts and icons at `maps` (the public
/// address of the maps bucket, no trailing slash), the tiles at
/// [`TILE_URL`] and, for a look that fills regions, those at
/// [`REGIONS_TILE_URL`].
pub fn style_for(look: &Look, maps: &str) -> Result<Value, Error> {
    style_with_urls(look, maps, TILE_URL, REGIONS_TILE_URL)
}

/// [`style_for`] with the tile URL template of the caller's choosing, for
/// a shell that answers tiles under another scheme.
pub fn style_with_tiles(look: &Look, maps: &str, tiles: &str) -> Result<Value, Error> {
    style_with_urls(look, maps, tiles, REGIONS_TILE_URL)
}

/// [`style_with_tiles`] with the regions' URL template chosen too. It is
/// named only in the style of a look that fills regions.
pub fn style_with_urls(look: &Look, maps: &str, tiles: &str, regions_tiles: &str) -> Result<Value, Error> {
    let r = look.resolve()?;
    let maps = maps.trim_end_matches('/');
    let c = &r.colors;

    let mut layers = Vec::new();

    layers.push(json!({
        "id": "background",
        "type": "background",
        "paint": { "background-color": c.land }
    }));
    layers.push(json!({
        "id": "earth",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "earth",
        "paint": { "fill-color": c.land }
    }));

    // The regions, straight over the land and under everything else, so
    // forest, water, roads and labels still read on top of the colour.
    if let Some(regions) = &r.regions {
        layers.push(json!({
            "id": REGIONS_SOURCE,
            "type": "fill",
            "source": REGIONS_SOURCE,
            "source-layer": REGIONS_LAYER,
            "filter": ["==", ["get", "level"], regions.level.as_str()],
            "paint": { "fill-color": regions_fill(regions), "fill-opacity": regions.opacity }
        }));
    }

    // Low-zoom land cover (Daylight, zooms 0 to 7), paired with landuse from
    // OpenStreetMap at the zooms above it.
    layers.push(json!({
        "id": "landcover",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "landcover",
        "maxzoom": 8,
        "filter": ["in", ["get", "kind"], ["literal", ["forest", "grassland", "scrub", "farmland"]]],
        "paint": {
            "fill-color": c.green,
            "fill-opacity": ["match", ["get", "kind"], "forest", 0.7, "scrub", 0.45, "grassland", 0.35, 0.25]
        }
    }));
    layers.push(json!({
        "id": "landuse-green",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "landuse",
        "filter": ["in", ["get", "kind"], ["literal", GREEN_KINDS]],
        "paint": {
            "fill-color": c.green,
            "fill-opacity": ["match", ["get", "kind"], ["forest", "wood", "nature_reserve", "national_park"], 0.7, ["park", "garden", "grass", "meadow"], 0.6, 0.4]
        }
    }));
    // Built-up uses take a hint of the building colour, so a hospital or a
    // campus reads as a block without a colour of its own.
    layers.push(json!({
        "id": "landuse-built",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "landuse",
        "minzoom": 10,
        "filter": ["in", ["get", "kind"], ["literal", BUILT_KINDS]],
        "paint": { "fill-color": c.buildings, "fill-opacity": 0.35 }
    }));
    layers.push(json!({
        "id": "water",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "water",
        "filter": ["==", ["geometry-type"], "Polygon"],
        "paint": { "fill-color": c.water }
    }));
    layers.push(json!({
        "id": "water-line",
        "type": "line",
        "source": SOURCE,
        "source-layer": "water",
        "minzoom": 9,
        "filter": ["==", ["geometry-type"], "LineString"],
        "paint": {
            "line-color": c.water,
            "line-width": ["interpolate", ["exponential", 1.6], ["zoom"],
                9, ["match", ["get", "kind_detail"], "river", 1.0, "canal", 0.7, 0.3],
                14, ["match", ["get", "kind_detail"], "river", 4.0, "canal", 2.5, 1.0]]
        }
    }));
    layers.push(json!({
        "id": "buildings",
        "type": "fill",
        "source": SOURCE,
        "source-layer": "buildings",
        "minzoom": 12,
        "filter": ["==", ["get", "kind"], "building"],
        "paint": {
            "fill-color": c.buildings,
            "fill-opacity": ["interpolate", ["linear"], ["zoom"], 12, 0.4, 14, 0.85]
        }
    }));

    // Roads, thinnest first so the wider ones draw over them.
    for (id, kind, stops, dashes) in [
        ("roads-path", "path", [(13, 0.4), (14, 1.0), (18, 3.0)], Some(json!([2.0, 1.5]))),
        ("roads-minor", "minor_road", [(11, 0.4), (14, 2.0), (18, 10.0)], None),
        ("roads-major", "major_road", [(8, 0.5), (14, 3.5), (18, 14.0)], None),
        ("roads-highway", "highway", [(6, 0.8), (14, 5.0), (18, 18.0)], None),
        ("roads-rail", "rail", [(10, 0.5), (14, 1.5), (18, 3.0)], Some(json!([3.0, 2.0]))),
    ] {
        let mut width = vec![json!("interpolate"), json!(["exponential", 1.6]), json!(["zoom"])];
        for (z, w) in stops {
            width.push(json!(z));
            width.push(json!(w));
        }
        let mut paint = json!({
            "line-color": c.roads,
            "line-width": width,
            "line-opacity": ["case", ["==", ["get", "is_tunnel"], true], 0.5, 1.0]
        });
        if let Some(dashes) = dashes {
            paint["line-dasharray"] = dashes;
        }
        layers.push(json!({
            "id": id,
            "type": "line",
            "source": SOURCE,
            "source-layer": "roads",
            "filter": ["==", ["get", "kind"], kind],
            "layout": { "line-cap": "round", "line-join": "round" },
            "paint": paint
        }));
    }

    // One layer per border level, present only when the level is on, so a
    // switch is a layer and not a filter a reader has to find.
    let levels: [(&str, bool, f64, Option<Value>); 4] = [
        ("country", r.borders.country, 1.0, None),
        ("region", r.borders.region, 0.7, Some(json!([4.0, 2.0]))),
        ("county", r.borders.county, 0.5, Some(json!([3.0, 2.0]))),
        ("locality", r.borders.locality, 0.4, Some(json!([2.0, 2.0]))),
    ];
    for (level, on, factor, dashes) in levels {
        if !on {
            continue;
        }
        let w = r.border_width * factor;
        let mut paint = json!({
            "line-color": c.borders,
            "line-width": ["interpolate", ["linear"], ["zoom"], 2, w, 10, w * 2.0]
        });
        if let Some(dashes) = dashes {
            paint["line-dasharray"] = dashes;
        }
        layers.push(json!({
            "id": format!("boundaries-{level}"),
            "type": "line",
            "source": SOURCE,
            "source-layer": "boundaries",
            "filter": ["==", ["get", "kind"], level],
            "paint": paint
        }));
    }

    if r.labels {
        let halo = json!({ "text-color": c.labels, "text-halo-color": c.land, "text-halo-width": 1.2 });
        layers.push(json!({
            "id": "water-label",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "water",
            "minzoom": 5,
            "filter": ["all", ["==", ["geometry-type"], "Point"], ["has", "name"]],
            "layout": {
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Italic"],
                "text-size": 12,
                "text-letter-spacing": 0.1
            },
            "paint": { "text-color": c.labels, "text-halo-color": c.water, "text-halo-width": 1.0 }
        }));
        layers.push(json!({
            "id": "roads-label",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "roads",
            "minzoom": 13,
            "filter": ["all", ["has", "name"], ["in", ["get", "kind"], ["literal", ["highway", "major_road", "minor_road"]]]],
            "layout": {
                "symbol-placement": "line",
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Regular"],
                "text-size": 11
            },
            "paint": halo
        }));
        layers.push(json!({
            "id": "pois",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "pois",
            "minzoom": 14,
            "filter": ["all", ["has", "name"], ["in", ["get", "kind"], ["literal", ICON_KINDS]]],
            "layout": {
                "icon-image": ["get", "kind"],
                "icon-size": 0.8,
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Regular"],
                "text-size": 11,
                "text-offset": [0, 1.0],
                "text-anchor": "top",
                "text-optional": true
            },
            "paint": { "text-color": c.labels, "text-halo-color": c.land, "text-halo-width": 1.2, "icon-color": c.labels }
        }));
        layers.push(json!({
            "id": "places-neighbourhood",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "places",
            "minzoom": 12,
            "filter": ["in", ["get", "kind"], ["literal", ["neighbourhood", "macrohood"]]],
            "layout": {
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Regular"],
                "text-size": 11,
                "text-transform": "uppercase",
                "text-letter-spacing": 0.15
            },
            "paint": halo
        }));
        layers.push(json!({
            "id": "places-locality",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "places",
            "minzoom": 4,
            "filter": ["==", ["get", "kind"], "locality"],
            "layout": {
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Regular"],
                "text-size": ["interpolate", ["linear"], ["zoom"], 4, ["match", ["get", "kind_detail"], "city", 12, 10], 12, ["match", ["get", "kind_detail"], "city", 18, "town", 14, 12]],
                "text-max-width": 8
            },
            "paint": halo
        }));
        layers.push(json!({
            "id": "places-region",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "places",
            "minzoom": 4,
            "maxzoom": 9,
            "filter": ["==", ["get", "kind"], "region"],
            "layout": {
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Regular"],
                "text-size": 11,
                "text-transform": "uppercase",
                "text-letter-spacing": 0.2
            },
            "paint": { "text-color": c.labels, "text-halo-color": c.land, "text-halo-width": 1.2, "text-opacity": 0.8 }
        }));
        layers.push(json!({
            "id": "places-country",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "places",
            "minzoom": 2,
            "maxzoom": 8,
            "filter": ["==", ["get", "kind"], "country"],
            "layout": {
                "text-field": ["get", "name"],
                "text-font": ["Noto Sans Medium"],
                "text-size": ["interpolate", ["linear"], ["zoom"], 2, 11, 6, 16],
                "text-transform": "uppercase",
                "text-letter-spacing": 0.1,
                "text-max-width": 7
            },
            "paint": halo
        }));
    }

    let mut sources = Map::new();
    sources.insert(
        SOURCE.to_owned(),
        json!({
            "type": "vector",
            "tiles": [tiles],
            "minzoom": 0,
            "maxzoom": CELL_MAX_ZOOM,
            "attribution": ATTRIBUTION
        }),
    );
    // Only a look that fills regions names their source, so a map without
    // them never asks for a regions tile. No attribution: Natural Earth is
    // in the public domain and asks for none.
    if r.regions.is_some() {
        sources.insert(
            REGIONS_SOURCE.to_owned(),
            json!({
                "type": "vector",
                "tiles": [regions_tiles],
                "minzoom": REGIONS_MIN_ZOOM,
                "maxzoom": REGIONS_MAX_ZOOM
            }),
        );
    }

    Ok(json!({
        "version": 8,
        "name": format!("basable-maps {}", r.preset),
        "metadata": { "basable-maps:look": look, "basable-maps:dark": r.dark },
        "glyphs": format!("{maps}/fonts/{{fontstack}}/{{range}}.pbf"),
        "sprite": format!("{maps}/icons/sprite"),
        "sources": sources,
        "layers": layers
    }))
}

/// The `fill-color` of the regions layer. Only these forms, which the
/// print renderer shares with MapLibre: `["match", input, label, output,
/// ..., fallback]`, `["%", a, b]`, `["get", name]` and literals.
///
/// The palette is a `match` on the region's colour number modulo the
/// palette's length, the last colour as the fallback; a palette of one is
/// that colour, since a `match` needs a label. The picks go around it: a
/// `match` on the region's `id`, the palette as the fallback.
fn regions_fill(regions: &ResolvedRegions) -> Value {
    let n = regions.colors.len();
    let palette = match regions.colors.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            let mut expr = vec![json!("match"), json!(["%", ["get", "color"], n])];
            for (number, color) in rest.iter().enumerate() {
                expr.push(json!(number));
                expr.push(json!(color));
            }
            expr.push(json!(last));
            Value::Array(expr)
        }
        Some((only, _)) => json!(only),
        // `Look::resolve` refuses an empty palette before the style is made.
        None => Value::Null,
    };
    if regions.picked.is_empty() {
        return palette;
    }
    let mut expr = vec![json!("match"), json!(["get", "id"])];
    for (id, color) in &regions.picked {
        expr.push(json!(id));
        expr.push(json!(color));
    }
    expr.push(palette);
    Value::Array(expr)
}

/// Landuse kinds drawn in the green colour.
pub const GREEN_KINDS: [&str; 19] = [
    "park", "forest", "wood", "grass", "meadow", "nature_reserve", "national_park", "protected_area",
    "garden", "golf_course", "cemetery", "scrub", "orchard", "farmland", "farmyard", "recreation_ground",
    "pitch", "playground", "dog_park",
];

/// Landuse kinds drawn as a hint of the building colour.
pub const BUILT_KINDS: [&str; 12] = [
    "hospital", "school", "university", "college", "kindergarten", "industrial", "commercial",
    "residential", "military", "aerodrome", "stadium", "zoo",
];

/// The POI kinds the sprite has an icon for (`icons/`), by that name.
pub const ICON_KINDS: [&str; 12] = [
    "station", "aerodrome", "hospital", "school", "university", "cafe", "park", "peak", "viewpoint",
    "supermarket", "library", "townhall",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn layer_ids(style: &Value) -> Vec<String> {
        style["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn the_style_names_no_host_but_maps() {
        let style = style_for(&Look::default(), "https://maps.example/").unwrap();
        assert_eq!(style["glyphs"], "https://maps.example/fonts/{fontstack}/{range}.pbf");
        assert_eq!(style["sprite"], "https://maps.example/icons/sprite");
        assert_eq!(style["sources"][SOURCE]["tiles"], json!([TILE_URL]));
        assert_eq!(style["sources"][SOURCE]["attribution"], ATTRIBUTION);
        assert_eq!(style["sources"][SOURCE]["maxzoom"], 14);
        let text = style.to_string();
        let urls: Vec<&str> = text.match_indices("://").map(|(i, _)| &text[i.saturating_sub(10)..(i + 20).min(text.len())]).collect();
        for url in urls {
            assert!(url.contains("maps.example") || url.contains(TILE_SCHEME), "{url}");
        }
        assert_eq!(style["sources"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn another_tile_template_is_the_only_difference() {
        let a = style_for(&Look::default(), "https://maps.example").unwrap();
        let mut b = style_with_tiles(&Look::default(), "https://maps.example", "pmtiles://x/{z}/{x}/{y}").unwrap();
        assert_eq!(b["sources"][SOURCE]["tiles"], json!(["pmtiles://x/{z}/{x}/{y}"]));
        b["sources"][SOURCE]["tiles"] = json!([TILE_URL]);
        assert_eq!(a, b);
    }

    #[test]
    fn a_border_switch_leaves_its_layer_out() {
        let ids = layer_ids(&style_for(&Look::default(), "https://m").unwrap());
        assert!(ids.contains(&"boundaries-country".to_owned()));
        assert!(ids.contains(&"boundaries-region".to_owned()));
        assert!(!ids.contains(&"boundaries-county".to_owned()));
        let mut look = Look::default();
        look.borders.country = Some(false);
        look.borders.locality = Some(true);
        let ids = layer_ids(&style_for(&look, "https://m").unwrap());
        assert!(!ids.contains(&"boundaries-country".to_owned()));
        assert!(ids.contains(&"boundaries-locality".to_owned()));
    }

    #[test]
    fn the_border_width_is_the_lines_width() {
        let look = Look { border_width: Some(3.0), ..Look::default() };
        let style = style_for(&look, "https://m").unwrap();
        let country = style["layers"].as_array().unwrap().iter().find(|l| l["id"] == "boundaries-country").unwrap();
        assert_eq!(country["paint"]["line-width"][4], 3.0);
        assert_eq!(country["paint"]["line-width"][6], 6.0);
    }

    #[test]
    fn labels_off_leaves_no_symbol_layer() {
        let look = Look { labels: Some(false), ..Look::default() };
        let style = style_for(&look, "https://m").unwrap();
        assert!(style["layers"].as_array().unwrap().iter().all(|l| l["type"] != "symbol"));
        let style = style_for(&Look::default(), "https://m").unwrap();
        assert!(style["layers"].as_array().unwrap().iter().any(|l| l["type"] == "symbol"));
    }

    #[test]
    fn the_colours_land_where_they_say() {
        let mut look = Look::default();
        look.colors.water = Some("#010203".into());
        look.colors.roads = Some("#040506".into());
        let style = style_for(&look, "https://m").unwrap();
        let layers = style["layers"].as_array().unwrap();
        let find = |id: &str| layers.iter().find(|l| l["id"] == id).unwrap();
        assert_eq!(find("water")["paint"]["fill-color"], "#010203");
        assert_eq!(find("roads-highway")["paint"]["line-color"], "#040506");
        assert_eq!(find("background")["paint"]["background-color"], preset_land());
        assert_eq!(style["metadata"]["basable-maps:look"]["colors"]["water"], "#010203");
    }

    fn preset_land() -> String {
        crate::look::preset("light").unwrap().colors.land.clone()
    }

    fn with_regions(regions: &str) -> Look {
        Look::from_json(&format!(r#"{{"preset":"light","regions":{regions}}}"#)).unwrap()
    }

    #[test]
    fn a_look_with_regions_adds_their_source_and_one_fill_over_the_land() {
        let look = with_regions(r##"{"level":"country","colors":["#111111","#222222","#333333"]}"##);
        let style = style_for(&look, "https://m").unwrap();
        assert_eq!(style["sources"].as_object().unwrap().len(), 2);
        assert_eq!(style["sources"][REGIONS_SOURCE], json!({ "type": "vector", "tiles": [REGIONS_TILE_URL], "minzoom": 0, "maxzoom": 7 }));
        let ids = layer_ids(&style);
        let at = ids.iter().position(|id| id == "regions").unwrap();
        assert_eq!((ids[at - 1].as_str(), ids[at + 1].as_str()), ("earth", "landcover"));
        let layer = &style["layers"][at];
        assert_eq!(layer["type"], "fill");
        assert_eq!(layer["source"], "regions");
        assert_eq!(layer["source-layer"], "regions");
        assert_eq!(layer["filter"], json!(["==", ["get", "level"], "country"]));
        assert_eq!(layer["paint"]["fill-color"], json!(["match", ["%", ["get", "color"], 3], 0, "#111111", 1, "#222222", "#333333"]));
        assert_eq!(layer["paint"]["fill-opacity"], 1.0);
        // Everything else is the look without regions.
        let plain = style_for(&Look::default(), "https://m").unwrap();
        let mut style = style;
        style["layers"].as_array_mut().unwrap().remove(at);
        style["sources"].as_object_mut().unwrap().remove(REGIONS_SOURCE);
        style["metadata"] = plain["metadata"].clone();
        assert_eq!(style, plain);
    }

    #[test]
    fn the_picked_regions_go_around_the_palette() {
        let look = with_regions(r##"{"level":"region","colors":["#111111","#222222"],"opacity":0.5,"picked":{"NL-NH":"#ff6600","NL-FR":"#0000ff"}}"##);
        let style = style_for(&look, "https://m").unwrap();
        let layer = style["layers"].as_array().unwrap().iter().find(|l| l["id"] == "regions").unwrap();
        assert_eq!(layer["filter"], json!(["==", ["get", "level"], "region"]));
        assert_eq!(
            layer["paint"]["fill-color"],
            json!(["match", ["get", "id"], "NL-FR", "#0000ff", "NL-NH", "#ff6600", ["match", ["%", ["get", "color"], 2], 0, "#111111", "#222222"]])
        );
        assert_eq!(layer["paint"]["fill-opacity"], 0.5);
    }

    #[test]
    fn a_palette_of_one_is_that_colour() {
        let style = style_for(&with_regions(r##"{"level":"country","colors":["#abcdef"]}"##), "https://m").unwrap();
        let layer = style["layers"].as_array().unwrap().iter().find(|l| l["id"] == "regions").unwrap();
        assert_eq!(layer["paint"]["fill-color"], "#abcdef");
        let style = style_for(&with_regions(r##"{"level":"country","colors":["#abcdef"],"picked":{"NL":"#ff6600"}}"##), "https://m").unwrap();
        let layer = style["layers"].as_array().unwrap().iter().find(|l| l["id"] == "regions").unwrap();
        assert_eq!(layer["paint"]["fill-color"], json!(["match", ["get", "id"], "NL", "#ff6600", "#abcdef"]));
    }

    #[test]
    fn the_regions_template_is_the_callers_too() {
        let look = with_regions(r##"{"level":"country","colors":["#111111"]}"##);
        let style = style_with_urls(&look, "https://m", "a://{z}/{x}/{y}", "b://{z}/{x}/{y}").unwrap();
        assert_eq!(style["sources"][SOURCE]["tiles"], json!(["a://{z}/{x}/{y}"]));
        assert_eq!(style["sources"][REGIONS_SOURCE]["tiles"], json!(["b://{z}/{x}/{y}"]));
        let style = style_with_tiles(&look, "https://m", "a://{z}/{x}/{y}").unwrap();
        assert_eq!(style["sources"][REGIONS_SOURCE]["tiles"], json!([REGIONS_TILE_URL]));
    }

    #[test]
    fn every_layer_names_a_v4_source_layer_and_a_font_the_bucket_has() {
        let style = style_for(&Look::default(), "https://m").unwrap();
        for layer in style["layers"].as_array().unwrap() {
            if layer["type"] == "background" {
                continue;
            }
            let source_layer = layer["source-layer"].as_str().unwrap();
            assert!(["earth", "landcover", "landuse", "water", "buildings", "roads", "boundaries", "places", "pois"].contains(&source_layer), "{source_layer}");
            if let Some(fonts) = layer["layout"]["text-font"].as_array() {
                for font in fonts {
                    assert!(["Noto Sans Regular", "Noto Sans Medium", "Noto Sans Italic"].contains(&font.as_str().unwrap()));
                }
            }
        }
    }
}
