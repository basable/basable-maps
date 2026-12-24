//! Labels and icons: every candidate of the view placed once, over the
//! whole picture, before a pixel is drawn. A GPU renderer places per
//! screen, which is why a poster stitched from screens has names cut at
//! every seam; here the picture is one, however large.
//!
//! The rules are MapLibre's in the cases the crate's styles use: layers
//! on top place first, a label that would overlap a placed one is left
//! out, a point's text and icon stand or fall together unless one is
//! optional, and a line's label runs along it, repeated at intervals,
//! refused where the line bends too sharply.

use std::collections::HashMap;

use tiny_skia::{Path, PathBuilder, Transform};

use crate::Error;
use crate::style::Color;
use crate::text::{Fonts, wrap};

/// The icons, by the name the style's `icon-image` gives: each the
/// outline of an SVG, drawn in one colour as the live map's sprite is.
#[derive(Default)]
pub struct Icons {
    icons: HashMap<String, Icon>,
}

pub(crate) struct Icon {
    path: Path,
    pub width: f32,
    pub height: f32,
}

impl Icons {
    pub fn new() -> Icons {
        Icons::default()
    }

    /// Adds an icon from its SVG text. Only its filled shapes are kept:
    /// an icon is a silhouette.
    pub fn add(&mut self, name: &str, svg: &str) -> Result<(), Error> {
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).map_err(|e| Error::Icon(format!("{name}: {e}")))?;
        let mut builder = PathBuilder::new();
        collect(tree.root(), &mut builder);
        let path = builder.finish().ok_or_else(|| Error::Icon(format!("{name}: no filled shape")))?;
        self.icons.insert(name.to_owned(), Icon { path, width: tree.size().width(), height: tree.size().height() });
        Ok(())
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Icon> {
        self.icons.get(name)
    }
}

fn collect(group: &usvg::Group, builder: &mut PathBuilder) {
    for node in group.children() {
        match node {
            usvg::Node::Group(inner) => collect(inner, builder),
            usvg::Node::Path(path) if path.fill().is_some() => {
                if let Some(placed) = path.data().clone().transform(path.abs_transform()) {
                    builder.push_path(&placed);
                }
            }
            _ => {}
        }
    }
}

impl Icon {
    /// The icon's outline centred on a point, `scale` pixels per unit.
    pub(crate) fn at(&self, x: f32, y: f32, scale: f32) -> Option<Path> {
        let ts = Transform::from_scale(scale, scale).post_translate(x - self.width * scale / 2.0, y - self.height * scale / 2.0);
        self.path.clone().transform(ts)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Anchor {
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

impl Anchor {
    pub(crate) fn parse(name: &str) -> Anchor {
        match name {
            "top" => Anchor::Top,
            "bottom" => Anchor::Bottom,
            "left" => Anchor::Left,
            "right" => Anchor::Right,
            _ => Anchor::Center,
        }
    }
}

/// What a label looks like, whatever it is placed on.
#[derive(Clone, Debug)]
pub(crate) struct Lettering {
    pub text: String,
    pub face: usize,
    /// Pixels, as everything below.
    pub size: f32,
    pub spacing: f32,
    pub color: Color,
    pub halo_color: Color,
    pub halo_width: f32,
    pub padding: f32,
}

pub(crate) struct PointCandidate {
    pub x: f32,
    pub y: f32,
    pub lettering: Option<Lettering>,
    pub max_width: f32,
    pub offset: (f32, f32),
    pub anchor: Anchor,
    pub text_optional: bool,
    pub icon: Option<IconSpec>,
    pub icon_optional: bool,
}

pub(crate) struct IconSpec {
    pub name: String,
    /// Pixels per unit of the icon.
    pub scale: f32,
    pub color: Color,
    pub padding: f32,
}

pub(crate) struct LineCandidate {
    pub line: Vec<(f32, f32)>,
    /// Where a label's middle may be: the line's own tile, so a road that
    /// crosses tiles is not labelled by each of them at the seam.
    pub owner: Vec<[f32; 4]>,
    pub lettering: Lettering,
    /// How far apart repeats are along the line.
    pub spacing: f32,
    /// The most the line may turn under the label, radians.
    pub max_angle: f32,
}

pub(crate) enum Shape {
    Point(PointCandidate),
    Line(LineCandidate),
}

pub(crate) struct Candidate {
    /// The style layer, which decides who places first and who draws on top.
    pub layer: usize,
    /// `symbol-sort-key`: lower places first within the layer.
    pub sort_key: f64,
    /// The order the tiles gave, to break ties the same way every time.
    pub sequence: u64,
    pub shape: Shape,
}

/// A label that made it: paths ready to draw.
pub(crate) struct Label {
    pub layer: usize,
    /// Everything it draws, halo included, for culling a band.
    pub bbox: [f32; 4],
    pub text: Option<Path>,
    pub text_color: Color,
    pub halo_color: Color,
    pub halo_width: f32,
    pub icon: Option<Path>,
    pub icon_color: Color,
}

/// Places the candidates on a picture of `width` by `height` pixels.
/// `reserved` are boxes nothing may be placed over: the markers.
pub(crate) fn place(mut candidates: Vec<Candidate>, fonts: &Fonts, icons: &Icons, width: f32, height: f32, reserved: &[[f32; 4]]) -> Vec<Label> {
    // Top layers first; within a layer by sort key, then the tiles' order.
    candidates.sort_by(|a, b| b.layer.cmp(&a.layer).then(a.sort_key.total_cmp(&b.sort_key)).then(a.sequence.cmp(&b.sequence)));
    let mut grid = Grid::new(width, height);
    for r in reserved {
        grid.insert(*r);
    }
    let mut labels = Vec::new();
    // Where each line label's text already stands, to keep repeats apart.
    let mut along: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
    for candidate in candidates {
        match candidate.shape {
            Shape::Point(point) => {
                if let Some(label) = place_point(candidate.layer, point, fonts, icons, &mut grid, width, height) {
                    labels.push(label);
                }
            }
            Shape::Line(line) => place_line(candidate.layer, line, fonts, &mut grid, &mut along, width, height, &mut labels),
        }
    }
    labels
}

fn place_point(layer: usize, c: PointCandidate, fonts: &Fonts, icons: &Icons, grid: &mut Grid, width: f32, height: f32) -> Option<Label> {
    // The text block, if the face has every character of it.
    let mut text = None;
    if let Some(l) = &c.lettering {
        let block = wrap(fonts.shape(l.face, &l.text, l.size, l.spacing), l.size, c.max_width);
        if !block.missing && !block.lines.is_empty() {
            let (ax, ay) = (c.x + c.offset.0, c.y + c.offset.1);
            let (left, top) = match c.anchor {
                Anchor::Center => (ax - block.width / 2.0, ay - block.height / 2.0),
                Anchor::Top => (ax - block.width / 2.0, ay),
                Anchor::Bottom => (ax - block.width / 2.0, ay - block.height),
                Anchor::Left => (ax, ay - block.height / 2.0),
                Anchor::Right => (ax - block.width, ay - block.height / 2.0),
            };
            let bbox = [left, top, left + block.width, top + block.height];
            // A name cut by the picture's edge is left out: on a print the
            // edge is the paper's.
            if bbox[0] >= 0.0 && bbox[1] >= 0.0 && bbox[2] <= width && bbox[3] <= height {
                text = Some((block, left, top, bbox));
            }
        }
    }
    let mut icon = None;
    if let Some(spec) = &c.icon
        && let Some(shape) = icons.get(&spec.name)
    {
        let (w, h) = (shape.width * spec.scale, shape.height * spec.scale);
        let bbox = [c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0];
        if bbox[2] > 0.0 && bbox[3] > 0.0 && bbox[0] < width && bbox[1] < height {
            icon = shape.at(c.x, c.y, spec.scale).map(|path| (path, bbox));
        }
    }
    let wants_icon = c.icon.is_some();
    let wants_text = c.lettering.is_some();
    let text_padding = c.lettering.as_ref().map(|l| l.padding).unwrap_or(0.0);
    let icon_padding = c.icon.as_ref().map(|i| i.padding).unwrap_or(0.0);
    let text_fits = text.as_ref().is_some_and(|t| !grid.hits(inflate(t.3, text_padding)));
    let icon_fits = icon.as_ref().is_some_and(|i| !grid.hits(inflate(i.1, icon_padding)));
    let (show_text, show_icon) = match (wants_text, wants_icon) {
        (true, true) => match (text_fits, icon_fits) {
            (true, true) => (true, true),
            (false, true) if c.text_optional => (false, true),
            (true, false) if c.icon_optional => (true, false),
            _ => (false, false),
        },
        (true, false) => (text_fits, false),
        (false, true) => (false, icon_fits),
        (false, false) => (false, false),
    };
    if !show_text && !show_icon {
        return None;
    }
    let mut label = Label {
        layer,
        bbox: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        text: None,
        text_color: Color::BLACK,
        halo_color: Color::CLEAR,
        halo_width: 0.0,
        icon: None,
        icon_color: Color::BLACK,
    };
    if show_text && let (Some((block, left, top, bbox)), Some(l)) = (text, &c.lettering) {
        let mut builder = PathBuilder::new();
        let shift = fonts.baseline_shift(l.face, l.size);
        for (i, line) in block.lines.iter().enumerate() {
            let x = left + (block.width - line.width) / 2.0;
            let baseline = top + (i as f32 + 0.5) * block.line_height + shift;
            for g in line.glyphs.iter().filter(|g| !g.space) {
                fonts.outline(l.face, g.id, l.size, (x + g.x, baseline - g.y), 0.0, &mut builder);
            }
        }
        grid.insert(inflate(bbox, l.padding));
        label.bbox = union(label.bbox, inflate(bbox, l.halo_width + 1.0));
        label.text = builder.finish();
        label.text_color = l.color;
        label.halo_color = l.halo_color;
        label.halo_width = l.halo_width;
    }
    if show_icon && let (Some((path, bbox)), Some(spec)) = (icon, &c.icon) {
        grid.insert(inflate(bbox, spec.padding));
        label.bbox = union(label.bbox, bbox);
        label.icon = Some(path);
        label.icon_color = spec.color;
    }
    Some(label)
}

#[allow(clippy::too_many_arguments)]
fn place_line(layer: usize, c: LineCandidate, fonts: &Fonts, grid: &mut Grid, along: &mut HashMap<String, Vec<(f32, f32)>>, width: f32, height: f32, labels: &mut Vec<Label>) {
    let l = &c.lettering;
    let run = fonts.shape(l.face, &l.text, l.size, l.spacing);
    if run.missing || run.glyphs.is_empty() {
        return;
    }
    let forward = Polyline::new(&c.line);
    if forward.length < run.width {
        return;
    }
    let mut backward: Option<Polyline> = None;
    let repeats = ((forward.length / c.spacing.max(1.0)).floor() as usize).max(1);
    let shift = fonts.baseline_shift(l.face, l.size);
    let half = l.size / 2.0 + l.padding;
    'anchors: for i in 0..repeats {
        let middle = (i as f32 + 0.5) * forward.length / repeats as f32;
        let (mx, my, _) = forward.at(middle);
        if !c.owner.iter().any(|r| mx >= r[0] && mx < r[2] && my >= r[1] && my < r[3]) {
            continue;
        }
        // The same name too near along the same road, from this line or
        // from its continuation in the next tile.
        let near = c.spacing * 0.6;
        if along.get(&l.text).is_some_and(|placed| placed.iter().any(|p| (p.0 - mx).hypot(p.1 - my) < near)) {
            continue;
        }
        // Text reads left to right: a line that runs the other way is
        // walked backwards.
        let (sx, _, _) = forward.at(middle - run.width / 2.0);
        let (ex, _, _) = forward.at(middle + run.width / 2.0);
        let (line, middle) = if ex < sx {
            (&*backward.get_or_insert_with(|| Polyline::new(&c.line.iter().rev().copied().collect::<Vec<_>>())), forward.length - middle)
        } else {
            (&forward, middle)
        };
        let start = middle - run.width / 2.0;
        if start < 0.0 || start + run.width > line.length || line.bends(start, start + run.width, l.size * 0.6) > c.max_angle {
            continue;
        }
        let mut boxes = Vec::with_capacity(run.glyphs.len());
        let mut builder = PathBuilder::new();
        for g in &run.glyphs {
            let advance = g.advance - run.spacing;
            let (px, py, angle) = line.at(start + g.x + advance / 2.0);
            // A label that leaves the picture is left out whole.
            if px < half || py < half || px > width - half || py > height - half {
                continue 'anchors;
            }
            boxes.push([px - half, py - half, px + half, py + half]);
            if g.space {
                continue;
            }
            let (sin, cos) = angle.sin_cos();
            // Back to the glyph's origin along the line, and down across it to the baseline.
            let x = px - cos * advance / 2.0 - sin * (shift - g.y);
            let y = py - sin * advance / 2.0 + cos * (shift - g.y);
            fonts.outline(l.face, g.id, l.size, (x, y), angle, &mut builder);
        }
        if boxes.iter().any(|b| grid.hits(*b)) {
            continue;
        }
        let mut bbox = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for b in boxes {
            grid.insert(b);
            bbox = union(bbox, inflate(b, l.halo_width + 1.0));
        }
        along.entry(l.text.clone()).or_default().push((mx, my));
        labels.push(Label {
            layer,
            bbox,
            text: builder.finish(),
            text_color: l.color,
            halo_color: l.halo_color,
            halo_width: l.halo_width,
            icon: None,
            icon_color: Color::BLACK,
        });
    }
}

/// A line with its length measured, to walk by distance.
struct Polyline {
    points: Vec<(f32, f32)>,
    /// The distance from the start to each point.
    reach: Vec<f32>,
    length: f32,
}

impl Polyline {
    fn new(points: &[(f32, f32)]) -> Polyline {
        let mut reach = Vec::with_capacity(points.len());
        let mut length = 0.0;
        let mut kept: Vec<(f32, f32)> = Vec::with_capacity(points.len());
        for p in points {
            if let Some(last) = kept.last() {
                let step = (p.0 - last.0).hypot(p.1 - last.1);
                // A repeated point has no direction.
                if step == 0.0 {
                    continue;
                }
                length += step;
            }
            kept.push(*p);
            reach.push(length);
        }
        Polyline { points: kept, reach, length }
    }

    /// The point at a distance along the line, and the line's angle there.
    fn at(&self, distance: f32) -> (f32, f32, f32) {
        if self.points.len() < 2 {
            let p = self.points.first().copied().unwrap_or((0.0, 0.0));
            return (p.0, p.1, 0.0);
        }
        let d = distance.clamp(0.0, self.length);
        // The segment that holds the distance: the last point at or before it.
        let i = self.reach.partition_point(|r| *r <= d).clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let span = self.reach[i] - self.reach[i - 1];
        let t = if span > 0.0 { (d - self.reach[i - 1]) / span } else { 0.0 };
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, (b.1 - a.1).atan2(b.0 - a.0))
    }

    /// The sharpest turn the line makes between two distances, summed
    /// over any stretch of `window`: a hairpin of many small bends is as
    /// unreadable as one sharp corner.
    fn bends(&self, from: f32, to: f32, window: f32) -> f32 {
        let mut turns: Vec<(f32, f32)> = Vec::new();
        for i in 1..self.points.len().saturating_sub(1) {
            if self.reach[i] <= from || self.reach[i] >= to {
                continue;
            }
            let (a, b, c) = (self.points[i - 1], self.points[i], self.points[i + 1]);
            let mut turn = (c.1 - b.1).atan2(c.0 - b.0) - (b.1 - a.1).atan2(b.0 - a.0);
            while turn > std::f32::consts::PI {
                turn -= 2.0 * std::f32::consts::PI;
            }
            while turn < -std::f32::consts::PI {
                turn += 2.0 * std::f32::consts::PI;
            }
            turns.push((self.reach[i], turn));
        }
        let mut worst = 0.0f32;
        for (i, (at, _)) in turns.iter().enumerate() {
            let sum: f32 = turns[i..].iter().take_while(|(d, _)| d - at <= window).map(|(_, t)| t).sum();
            worst = worst.max(sum.abs());
        }
        worst
    }
}

fn inflate(b: [f32; 4], by: f32) -> [f32; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The boxes already taken, in a grid of cells so that a poster's tens of
/// thousands of labels do not each ask every other.
struct Grid {
    cell: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
    boxes: Vec<[f32; 4]>,
}

impl Grid {
    fn new(width: f32, height: f32) -> Grid {
        // About 128 cells along the longer side, never smaller than a label is tall.
        let cell = (width.max(height) / 128.0).max(24.0);
        let cols = (width / cell).ceil().max(1.0) as usize;
        let rows = (height / cell).ceil().max(1.0) as usize;
        Grid { cell, cols, rows, cells: vec![Vec::new(); cols * rows], boxes: Vec::new() }
    }

    fn span(&self, b: [f32; 4]) -> (usize, usize, usize, usize) {
        let col = |x: f32| ((x / self.cell).floor().max(0.0) as usize).min(self.cols - 1);
        let row = |y: f32| ((y / self.cell).floor().max(0.0) as usize).min(self.rows - 1);
        (col(b[0]), row(b[1]), col(b[2]), row(b[3]))
    }

    fn hits(&self, b: [f32; 4]) -> bool {
        let (c0, r0, c1, r1) = self.span(b);
        for r in r0..=r1 {
            for c in c0..=c1 {
                for index in &self.cells[r * self.cols + c] {
                    let o = self.boxes[*index as usize];
                    if b[0] < o[2] && b[2] > o[0] && b[1] < o[3] && b[3] > o[1] {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn insert(&mut self, b: [f32; 4]) {
        let index = self.boxes.len() as u32;
        self.boxes.push(b);
        let (c0, r0, c1, r1) = self.span(b);
        for r in r0..=r1 {
            for c in c0..=c1 {
                self.cells[r * self.cols + c].push(index);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_knows_what_is_taken() {
        let mut grid = Grid::new(1000.0, 600.0);
        assert!(!grid.hits([10.0, 10.0, 50.0, 30.0]));
        grid.insert([10.0, 10.0, 50.0, 30.0]);
        assert!(grid.hits([40.0, 20.0, 90.0, 40.0]));
        assert!(!grid.hits([50.0, 10.0, 90.0, 30.0]), "touching is not overlapping");
        assert!(!grid.hits([500.0, 500.0, 520.0, 520.0]));
        // A box off the picture is clamped into the edge cells, not lost.
        grid.insert([-100.0, -100.0, -50.0, -50.0]);
        grid.insert([990.0, 590.0, 2000.0, 2000.0]);
        assert!(grid.hits([995.0, 595.0, 999.0, 599.0]));
    }

    #[test]
    fn a_line_is_walked_by_distance() {
        let line = Polyline::new(&[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 50.0)]);
        assert_eq!(line.length, 150.0);
        let (x, y, angle) = line.at(40.0);
        assert_eq!((x, y), (40.0, 0.0));
        assert_eq!(angle, 0.0);
        let (x, y, angle) = line.at(125.0);
        assert_eq!((x, y), (100.0, 25.0));
        assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        // The corner is a right angle; a stretch that misses it is straight.
        assert!((line.bends(50.0, 140.0, 10.0) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(line.bends(0.0, 90.0, 10.0), 0.0);
        // Two gentle bends close together add up; far apart they do not.
        let gentle = Polyline::new(&[(0.0, 0.0), (100.0, 0.0), (120.0, 8.0), (140.0, 24.0), (300.0, 152.0), (320.0, 160.0)]);
        let close = gentle.bends(0.0, 320.0, 30.0);
        let apart = gentle.bends(0.0, 320.0, 5.0);
        assert!(close > apart && apart > 0.0);
    }
}
