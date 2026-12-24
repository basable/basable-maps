//! What is drawn over the map: the caller's markers and the attribution.
//! Neither comes from the tiles, so neither is part of the style.

use tiny_skia::{Path, PathBuilder};

use crate::style::Color;
use crate::text::wrap;
use crate::{Attribution, Job, Marker};

/// One step of a stamp: a filled shape, or a stroked outline.
pub(crate) enum Step {
    Fill(Path, Color),
    Stroke(Path, Color, f32),
}

/// A small drawing over the map, with its reach for culling a band.
pub(crate) struct Stamp {
    pub bbox: [f32; 4],
    pub steps: Vec<Step>,
}

/// A marker: a pin whose tip is on the place, in the marker's colour, with
/// a white dot or an icon in its head, and its label under the tip.
pub(crate) fn marker(job: &Job, marker: &Marker) -> Stamp {
    let (x, y) = job.view.project(marker.lon, marker.lat);
    let (x, y) = (x as f32, y as f32);
    let s = (job.view.ratio * marker.scale.clamp(0.25, 8.0)) as f32;
    let white = Color::WHITE;
    let mut steps = Vec::new();
    let head = (x, y - 20.0 * s);
    let radius = 9.0 * s;
    let circle = PathBuilder::from_circle(head.0, head.1, radius);
    let mut tail = PathBuilder::new();
    tail.move_to(x - 7.0 * s, y - 14.3 * s);
    tail.line_to(x + 7.0 * s, y - 14.3 * s);
    tail.line_to(x, y);
    tail.close();
    let tail = tail.finish();
    // The outline first, under both shapes, so their overlap shows none of it.
    for shape in [&circle, &tail].into_iter().flatten() {
        steps.push(Step::Stroke(shape.clone(), white, 3.0 * s));
    }
    for shape in [&circle, &tail].into_iter().flatten() {
        steps.push(Step::Fill(shape.clone(), marker.color));
    }
    let icon = marker.icon.as_deref().and_then(|name| job.icons.get(name));
    match icon {
        Some(icon) => {
            // The icon fits the head with a little air around it.
            let scale = 11.0 * s / icon.width.max(icon.height);
            if let Some(path) = icon.at(head.0, head.1, scale) {
                steps.push(Step::Fill(path, white));
            }
        }
        None => {
            if let Some(dot) = PathBuilder::from_circle(head.0, head.1, 3.2 * s) {
                steps.push(Step::Fill(dot, white));
            }
        }
    }
    let mut bbox = [x - radius - 2.0 * s, head.1 - radius - 2.0 * s, x + radius + 2.0 * s, y + 2.0 * s];
    if let (Some(label), Some(face)) = (marker.label.as_deref().filter(|l| !l.trim().is_empty()), job.fonts.named(&job.marker_font)) {
        let size = 12.0 * s;
        let block = wrap(job.fonts.shape(face, label, size, 0.0), size, size * 10.0);
        if !block.missing && !block.lines.is_empty() {
            let (left, top) = (x - block.width / 2.0, y + 3.0 * s);
            let mut builder = PathBuilder::new();
            let shift = job.fonts.baseline_shift(face, size);
            for (i, line) in block.lines.iter().enumerate() {
                let line_left = left + (block.width - line.width) / 2.0;
                let baseline = top + (i as f32 + 0.5) * block.line_height + shift;
                for g in line.glyphs.iter().filter(|g| !g.space) {
                    job.fonts.outline(face, g.id, size, (line_left + g.x, baseline - g.y), 0.0, &mut builder);
                }
            }
            if let Some(path) = builder.finish() {
                steps.push(Step::Stroke(path.clone(), job.marker_halo, 3.0 * s));
                steps.push(Step::Fill(path, job.marker_text));
            }
            bbox = [bbox[0].min(left - 2.0 * s), bbox[1], bbox[2].max(left + block.width + 2.0 * s), top + block.height + 2.0 * s];
        }
    }
    Stamp { bbox, steps }
}

/// The attribution, small in the bottom right corner, over a halo so it
/// reads on any map.
pub(crate) fn attribution(job: &Job, attribution: &Attribution, w: f32, h: f32) -> Option<Stamp> {
    let face = job.fonts.named(&job.attribution_font)?;
    let ratio = job.view.ratio as f32;
    let size = 10.0 * ratio;
    let run = job.fonts.shape(face, &attribution.text, size, 0.0);
    if run.missing || run.glyphs.is_empty() {
        return None;
    }
    let margin = 5.0 * ratio;
    let left = w - margin - run.width;
    let baseline = h - margin - size * 0.25;
    let mut builder = PathBuilder::new();
    for g in run.glyphs.iter().filter(|g| !g.space) {
        job.fonts.outline(face, g.id, size, (left + g.x, baseline - g.y), 0.0, &mut builder);
    }
    let path = builder.finish()?;
    let bbox = [left - 2.0 * ratio, baseline - size - 2.0 * ratio, w, h];
    Some(Stamp { bbox, steps: vec![Step::Stroke(path.clone(), attribution.halo, 3.0 * ratio), Step::Fill(path, attribution.color)] })
}
