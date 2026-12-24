//! The scene: the tiles of a view turned into what is drawn, once, before
//! any pixel. For every style layer, the features that pass its filter
//! are moved into the picture's pixels and gathered by how they are
//! painted; the labels are placed over the whole picture.
//!
//! Everything painted alike in a layer is one path, filled or stroked in
//! one go. That is what makes tiles seamless here: a polygon cut by a tile
//! edge arrives as two pieces that overlap in the tiles' buffers, and one
//! fill of both is their union, with no edge between them and no second
//! coat where they overlap, which a translucent colour would show.

use std::collections::HashMap;

use tiny_skia::{Path, PathBuilder};

use crate::expr::Scope;
use crate::mvt::{self, Kind};
use crate::overlay::{self, Stamp};
use crate::style::{Color, Layer, LayerKind};
use crate::symbols::{self, Anchor, Candidate, IconSpec, Label, Lettering, LineCandidate, PointCandidate, Shape};
use crate::{Error, Job};

/// Shapes in the picture's pixels: points, the parts they form, and the
/// features the parts belong to with their vertical reach, so a band asks
/// only for what crosses it.
#[derive(Default)]
pub(crate) struct Geometry {
    points: Vec<(f32, f32)>,
    parts: Vec<Part>,
    items: Vec<Item>,
}

struct Part {
    start: u32,
    len: u32,
    closed: bool,
}

struct Item {
    top: f32,
    bottom: f32,
    first: u32,
    count: u32,
}

impl Geometry {
    /// The path of everything that reaches into the rows `top..bottom`.
    pub(crate) fn path(&self, top: f32, bottom: f32) -> Option<Path> {
        let mut builder = PathBuilder::new();
        for item in &self.items {
            if item.bottom < top || item.top > bottom {
                continue;
            }
            for part in &self.parts[item.first as usize..(item.first + item.count) as usize] {
                let points = &self.points[part.start as usize..(part.start + part.len) as usize];
                builder.move_to(points[0].0, points[0].1);
                for p in &points[1..] {
                    builder.line_to(p.0, p.1);
                }
                if part.closed {
                    builder.close();
                }
            }
        }
        builder.finish()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub(crate) struct FillGroup {
    pub color: Color,
    pub clip: Option<usize>,
    pub geometry: Geometry,
}

pub(crate) struct LineGroup {
    pub color: Color,
    pub width: f32,
    pub round_cap: bool,
    pub square_cap: bool,
    pub round_join: bool,
    pub bevel_join: bool,
    /// The dash pattern in pixels, already scaled by the width.
    pub dash: Option<Vec<f32>>,
    pub clip: Option<usize>,
    pub geometry: Geometry,
}

pub(crate) enum Drawn {
    Background(Color),
    Fills(Vec<FillGroup>),
    Lines(Vec<LineGroup>),
    /// The labels of one style layer: a range of [`Scene::labels`].
    Symbols(std::ops::Range<usize>),
}

pub(crate) struct Scene {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<Drawn>,
    /// The rectangles an enlarged ancestor tile may draw in: where the
    /// tiles that were asked for are missing.
    pub clips: Vec<Vec<[f32; 4]>>,
    pub labels: Vec<Label>,
    /// Markers and the attribution, over everything.
    pub stamps: Vec<Stamp>,
    pub features: u64,
}

/// One tile's place in the picture.
struct Placement<'a> {
    tile: &'a mvt::Tile,
    /// The tile's rectangle, pixels: left, top, right, bottom.
    rect: [f64; 4],
    clip: Option<usize>,
}

pub(crate) fn build(job: &Job) -> Result<Scene, Error> {
    let view = &job.view;
    let (width, height) = view.pixels();
    let (w, h) = (width as f32, height as f32);
    let zoom = view.zoom;
    let ratio = view.ratio;
    let visible: Vec<(usize, &Layer)> = job.style.visible(zoom).collect();

    // Decode each tile once, keeping the layers some visible style layer reads.
    let mut decoded: HashMap<(&str, u8, u32, u32), mvt::Tile> = HashMap::new();
    for data in job.tiles {
        let key = (data.wanted.source.as_str(), data.found.0, data.found.1, data.found.2);
        if decoded.contains_key(&key) {
            continue;
        }
        let Some(source) = job.style.sources.iter().position(|s| s.name == data.wanted.source) else { continue };
        let wanted = |name: &str| visible.iter().any(|(_, l)| l.source == Some(source) && l.source_layer == name);
        let tile = mvt::decode(&data.bytes, wanted).map_err(|reason| Error::Tile {
            source: data.wanted.source.clone(),
            z: data.found.0,
            x: data.found.1,
            y: data.found.2,
            reason,
        })?;
        decoded.insert(key, tile);
    }
    let by_wanted: HashMap<(&str, u8, u32, u32), &crate::TileData> =
        job.tiles.iter().map(|d| ((d.wanted.source.as_str(), d.wanted.z, d.wanted.x, d.wanted.y), d)).collect();

    // Where each source's tiles sit. A tile that was asked for and came
    // back as an ancestor is drawn enlarged, inside the asked tile's
    // rectangle only.
    let mut clips: Vec<Vec<[f32; 4]>> = Vec::new();
    let mut placements: Vec<Vec<Placement>> = Vec::new();
    for (index, source) in job.style.sources.iter().enumerate() {
        let mut placed = Vec::new();
        if visible.iter().any(|(_, l)| l.source == Some(index)) {
            let z = view.tile_zoom(source.minzoom, source.maxzoom);
            let n = 1i64 << z;
            let mut enlarged: HashMap<(u8, i64, u32), usize> = HashMap::new();
            for (col, row) in view.covering(z) {
                let x = col.rem_euclid(n) as u32;
                let Some(data) = by_wanted.get(&(source.name.as_str(), z, x, row)) else { continue };
                let (fz, fx, fy) = data.found;
                let Some(tile) = decoded.get(&(source.name.as_str(), fz, fx, fy)) else { continue };
                if fz == z && fx == x && fy == row {
                    placed.push(Placement { tile, rect: view.tile_rect(z, col, row), clip: None });
                    continue;
                }
                let up = z.checked_sub(fz).filter(|up| x >> up == fx && row >> up == fy).ok_or_else(|| Error::Tile {
                    source: source.name.clone(),
                    z: fz,
                    x: fx,
                    y: fy,
                    reason: format!("it does not hold {z}/{x}/{row}, which it was given for"),
                })?;
                let (anc_col, anc_row) = (col.div_euclid(1i64 << up), row >> up);
                let r = view.tile_rect(z, col, row);
                let rect = [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32];
                match enlarged.get(&(fz, anc_col, anc_row)) {
                    Some(clip) => clips[*clip].push(rect),
                    None => {
                        clips.push(vec![rect]);
                        enlarged.insert((fz, anc_col, anc_row), clips.len() - 1);
                        placed.push(Placement { tile, rect: view.tile_rect(fz, anc_col, anc_row), clip: Some(clips.len() - 1) });
                    }
                }
            }
        }
        placements.push(placed);
    }

    let mut layers = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut symbol_layers: Vec<(usize, usize)> = Vec::new();
    let mut features = 0u64;
    for (index, layer) in &visible {
        match layer.kind {
            LayerKind::Background => {
                let scope = Scope::zoom_only(zoom);
                let color = layer.color("background-color", &scope, Color::BLACK)?.faded(layer.number("background-opacity", &scope, 1.0));
                layers.push(Drawn::Background(color));
            }
            LayerKind::Fill => {
                let mut groups: Vec<FillGroup> = Vec::new();
                let mut index_of: HashMap<([u8; 4], Option<usize>), usize> = HashMap::new();
                for placement in &placements[layer.source.expect("a fill layer has a source")] {
                    let Some(tile_layer) = placement.tile.layer(&layer.source_layer) else { continue };
                    let to = Transform::new(placement.rect, tile_layer.extent);
                    for feature in tile_layer.features.iter().filter(|f| f.kind == Kind::Polygon) {
                        let scope = Scope { zoom, feature: Some((tile_layer, feature)) };
                        if !layer.admits(&scope) {
                            continue;
                        }
                        let color = layer.color("fill-color", &scope, Color::BLACK)?.faded(layer.number("fill-opacity", &scope, 1.0));
                        if color.a <= 0.0 {
                            continue;
                        }
                        let group = *index_of.entry((color.key(), placement.clip)).or_insert_with(|| {
                            groups.push(FillGroup { color, clip: placement.clip, geometry: Geometry::default() });
                            groups.len() - 1
                        });
                        if add(&mut groups[group].geometry, feature, &to, true, 1.0, w, h) {
                            features += 1;
                        }
                    }
                }
                groups.retain(|g| !g.geometry.is_empty());
                layers.push(Drawn::Fills(groups));
            }
            LayerKind::Line => {
                let mut groups: Vec<LineGroup> = Vec::new();
                let mut index_of: HashMap<LineKey, usize> = HashMap::new();
                for placement in &placements[layer.source.expect("a line layer has a source")] {
                    let Some(tile_layer) = placement.tile.layer(&layer.source_layer) else { continue };
                    let to = Transform::new(placement.rect, tile_layer.extent);
                    for feature in tile_layer.features.iter().filter(|f| f.kind != Kind::Point) {
                        let scope = Scope { zoom, feature: Some((tile_layer, feature)) };
                        if !layer.admits(&scope) {
                            continue;
                        }
                        let width = (layer.number("line-width", &scope, 1.0) * ratio) as f32;
                        let color = layer.color("line-color", &scope, Color::BLACK)?.faded(layer.number("line-opacity", &scope, 1.0));
                        if color.a <= 0.0 || width < 0.02 {
                            continue;
                        }
                        let cap = layer.keyword("line-cap", &scope, "butt");
                        let join = layer.keyword("line-join", &scope, "miter");
                        let dash: Option<Vec<f32>> = layer.numbers("line-dasharray", &scope).filter(|d| d.len() >= 2 && d.iter().all(|v| *v > 0.0)).map(|d| {
                            // A pattern of odd length repeats itself to an even one.
                            let d = if d.len() % 2 == 1 { [d.clone(), d].concat() } else { d };
                            d.iter().map(|v| *v as f32 * width).collect()
                        });
                        let key = LineKey {
                            color: color.key(),
                            width: (width * 16.0).round() as u32,
                            cap: cap.clone(),
                            join: join.clone(),
                            dash: dash.as_ref().map(|d| d.iter().map(|v| (v * 16.0).round() as u32).collect()),
                            clip: placement.clip,
                        };
                        let group = *index_of.entry(key).or_insert_with(|| {
                            groups.push(LineGroup {
                                color,
                                width,
                                round_cap: cap == "round",
                                square_cap: cap == "square",
                                round_join: join == "round",
                                bevel_join: join == "bevel",
                                dash: dash.clone(),
                                clip: placement.clip,
                                geometry: Geometry::default(),
                            });
                            groups.len() - 1
                        });
                        if add(&mut groups[group].geometry, feature, &to, feature.kind == Kind::Polygon, width / 2.0 + 2.0, w, h) {
                            features += 1;
                        }
                    }
                }
                groups.retain(|g| !g.geometry.is_empty());
                layers.push(Drawn::Lines(groups));
            }
            LayerKind::Symbol => {
                let source = layer.source.expect("a symbol layer has a source");
                for (order, placement) in placements[source].iter().enumerate() {
                    let Some(tile_layer) = placement.tile.layer(&layer.source_layer) else { continue };
                    let to = Transform::new(placement.rect, tile_layer.extent);
                    // Where this tile's labels may stand: itself, or for an
                    // enlarged ancestor the tiles it stands in for.
                    let owner: Vec<[f32; 4]> = match placement.clip {
                        Some(clip) => clips[clip].clone(),
                        None => vec![[placement.rect[0] as f32, placement.rect[1] as f32, placement.rect[2] as f32, placement.rect[3] as f32]],
                    };
                    for (number, feature) in tile_layer.features.iter().enumerate() {
                        let scope = Scope { zoom, feature: Some((tile_layer, feature)) };
                        if !layer.admits(&scope) {
                            continue;
                        }
                        let sequence = ((order as u64) << 32) | number as u64;
                        symbol(job, *index, layer, &scope, feature, tile_layer.extent, &to, &owner, sequence, w, h, &mut candidates)?;
                    }
                }
                symbol_layers.push((*index, layers.len()));
                layers.push(Drawn::Symbols(0..0));
            }
        }
    }

    // The markers stand where they are told to; the map's labels keep clear of them.
    let mut stamps = Vec::new();
    let mut reserved = Vec::new();
    for marker in job.markers {
        let stamp = overlay::marker(job, marker);
        if stamp.bbox[2] > 0.0 && stamp.bbox[3] > 0.0 && stamp.bbox[0] < w && stamp.bbox[1] < h {
            reserved.push(stamp.bbox);
            stamps.push(stamp);
        }
    }
    if let Some(stamp) = job.attribution.as_ref().and_then(|a| overlay::attribution(job, a, w, h)) {
        reserved.push(stamp.bbox);
        stamps.push(stamp);
    }

    let mut labels = symbols::place(candidates, job.fonts, job.icons, w, h, &reserved);
    labels.sort_by_key(|l| l.layer);
    for (style_index, drawn_index) in symbol_layers {
        let start = labels.partition_point(|l| l.layer < style_index);
        let end = labels.partition_point(|l| l.layer <= style_index);
        layers[drawn_index] = Drawn::Symbols(start..end);
    }

    Ok(Scene { width, height, layers, clips, labels, stamps, features })
}

#[derive(PartialEq, Eq, Hash)]
struct LineKey {
    color: [u8; 4],
    width: u32,
    cap: String,
    join: String,
    dash: Option<Vec<u32>>,
    clip: Option<usize>,
}

/// From a tile's units to the picture's pixels.
struct Transform {
    left: f64,
    top: f64,
    scale: f64,
}

impl Transform {
    fn new(rect: [f64; 4], extent: u32) -> Transform {
        Transform { left: rect[0], top: rect[1], scale: (rect[2] - rect[0]) / extent as f64 }
    }

    fn apply(&self, p: (i32, i32)) -> (f32, f32) {
        ((self.left + p.0 as f64 * self.scale) as f32, (self.top + p.1 as f64 * self.scale) as f32)
    }
}

/// Adds a feature's parts to a geometry unless it lies wholly outside the
/// picture (grown by `margin`, a line's half width). Says whether it did.
fn add(geometry: &mut Geometry, feature: &mvt::Feature, to: &Transform, closed: bool, margin: f32, w: f32, h: f32) -> bool {
    let first = geometry.parts.len() as u32;
    let points_before = geometry.points.len();
    let mut bbox = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    feature.parts(|part| {
        if part.len() < 2 {
            return;
        }
        let start = geometry.points.len() as u32;
        for p in part {
            let (x, y) = to.apply(*p);
            bbox = [bbox[0].min(x), bbox[1].min(y), bbox[2].max(x), bbox[3].max(y)];
            geometry.points.push((x, y));
        }
        geometry.parts.push(Part { start, len: part.len() as u32, closed });
    });
    let count = geometry.parts.len() as u32 - first;
    let outside = bbox[2] < -margin || bbox[3] < -margin || bbox[0] > w + margin || bbox[1] > h + margin;
    if count == 0 || outside {
        geometry.parts.truncate(first as usize);
        geometry.points.truncate(points_before);
        return false;
    }
    geometry.items.push(Item { top: bbox[1] - margin, bottom: bbox[3] + margin, first, count });
    true
}

#[allow(clippy::too_many_arguments)]
fn symbol(
    job: &Job,
    index: usize,
    layer: &Layer,
    scope: &Scope,
    feature: &mvt::Feature,
    extent: u32,
    to: &Transform,
    owner: &[[f32; 4]],
    sequence: u64,
    w: f32,
    h: f32,
    out: &mut Vec<Candidate>,
) -> Result<(), Error> {
    let ratio = job.view.ratio;
    let along = layer.keyword("symbol-placement", scope, "point") != "point";
    let text = crate::text::transform(layer.value("text-field", scope).to_text(), &layer.keyword("text-transform", scope, "none"));
    let lettering = if text.trim().is_empty() {
        None
    } else {
        let face = job.fonts.find(&layer.fonts).ok_or_else(|| Error::Font(layer.fonts.join(", ")))?;
        let size = (layer.number("text-size", scope, 16.0) * ratio) as f32;
        Some(Lettering {
            text,
            face,
            size,
            spacing: layer.number("text-letter-spacing", scope, 0.0) as f32 * size,
            color: layer.color("text-color", scope, Color::BLACK)?.faded(layer.number("text-opacity", scope, 1.0)),
            halo_color: layer.color("text-halo-color", scope, Color::CLEAR)?.faded(layer.number("text-opacity", scope, 1.0)),
            halo_width: (layer.number("text-halo-width", scope, 0.0) * ratio) as f32,
            padding: (layer.number("text-padding", scope, 2.0) * ratio) as f32,
        })
    };
    let sort_key = layer.number("symbol-sort-key", scope, 0.0);
    if along {
        let (Some(lettering), true) = (lettering, feature.kind == Kind::Line) else { return Ok(()) };
        let spacing = (layer.number("symbol-spacing", scope, 250.0) * ratio) as f32;
        let max_angle = (layer.number("text-max-angle", scope, 45.0) as f32).to_radians();
        feature.parts(|part| {
            let line: Vec<(f32, f32)> = part.iter().map(|p| to.apply(*p)).collect();
            let reach = line.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
            if line.len() < 2 || reach[2] < 0.0 || reach[3] < 0.0 || reach[0] > w || reach[1] > h {
                return;
            }
            out.push(Candidate {
                layer: index,
                sort_key,
                sequence,
                shape: Shape::Line(LineCandidate { line, owner: owner.to_vec(), lettering: lettering.clone(), spacing, max_angle }),
            });
        });
        return Ok(());
    }
    if feature.kind != Kind::Point {
        return Ok(());
    }
    let icon_name = layer.value("icon-image", scope).to_text();
    let icon = if icon_name.is_empty() {
        None
    } else {
        Some((
            icon_name,
            (layer.number("icon-size", scope, 1.0) * ratio) as f32,
            layer.color("icon-color", scope, Color::BLACK)?.faded(layer.number("icon-opacity", scope, 1.0)),
            (layer.number("icon-padding", scope, 2.0) * ratio) as f32,
        ))
    };
    if lettering.is_none() && icon.is_none() {
        return Ok(());
    }
    let size = lettering.as_ref().map(|l| l.size).unwrap_or(0.0);
    let offset = layer.numbers("text-offset", scope).filter(|o| o.len() == 2).map(|o| (o[0] as f32 * size, o[1] as f32 * size)).unwrap_or((0.0, 0.0));
    let max_width = layer.number("text-max-width", scope, 10.0) as f32 * size;
    let anchor = Anchor::parse(&layer.keyword("text-anchor", scope, "center"));
    let text_optional = layer.flag("text-optional", scope, false);
    let icon_optional = layer.flag("icon-optional", scope, false);
    let margin = 32.0 * ratio as f32;
    feature.parts(|part| {
        for p in part {
            // A point in the tile's buffer is its neighbour's to label.
            if p.0 < 0 || p.1 < 0 || p.0 >= extent as i32 || p.1 >= extent as i32 {
                continue;
            }
            let (x, y) = to.apply(*p);
            if x < -margin || y < -margin || x > w + margin || y > h + margin {
                continue;
            }
            if !owner.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]) {
                continue;
            }
            out.push(Candidate {
                layer: index,
                sort_key,
                sequence,
                shape: Shape::Point(PointCandidate {
                    x,
                    y,
                    lettering: lettering.clone(),
                    max_width,
                    offset,
                    anchor,
                    text_optional,
                    icon: icon.as_ref().map(|(name, scale, color, padding)| IconSpec { name: name.clone(), scale: *scale, color: *color, padding: *padding }),
                    icon_optional,
                }),
            });
        }
    });
    Ok(())
}
