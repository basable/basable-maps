//! The pixels: the scene drawn in horizontal bands, each a small canvas,
//! and written to the PNG as it is finished. The memory a picture costs
//! is its scene and a few bands, whatever its height, and the bands are
//! independent, so they are drawn on as many threads as the caller gives.

use std::collections::HashMap;
use std::io::Write;

use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, Rect, Stroke, StrokeDash, Transform};

use crate::Error;
use crate::overlay::Step;
use crate::scene::{Drawn, Scene};
use crate::style::Color;

/// About how many pixels a band holds: 16 MiB of canvas.
const BAND_PIXELS: u32 = 4 << 20;

pub(crate) fn write(scene: &Scene, dpi: Option<f64>, threads: usize, out: &mut dyn Write) -> Result<(), Error> {
    let (width, height) = (scene.width, scene.height);
    let mut encoder = png::Encoder::new(out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    // A map is flat colour: the fast setting already shrinks it well, and
    // a poster's encoding time is otherwise as long as its drawing.
    encoder.set_compression(png::Compression::Fast);
    if let Some(dpi) = dpi.filter(|d| d.is_finite() && *d > 0.0) {
        // So that whatever opens the file knows how large it prints.
        let per_metre = (dpi / 0.0254).round() as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions { xppu: per_metre, yppu: per_metre, unit: png::Unit::Meter }));
    }
    let mut writer = encoder.write_header().map_err(png_error)?;
    let mut stream = writer.stream_writer().map_err(png_error)?;

    let rows = (BAND_PIXELS / width.max(1)).clamp(16, 1024).min(height);
    let bands: Vec<(u32, u32)> = (0..height).step_by(rows as usize).map(|top| (top, rows.min(height - top))).collect();
    for batch in bands.chunks(threads.max(1)) {
        let drawn: Vec<Result<Vec<u8>, Error>> = if batch.len() == 1 {
            vec![band(scene, batch[0].0, batch[0].1)]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = batch.iter().map(|(top, rows)| scope.spawn(move || band(scene, *top, *rows))).collect();
                handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(Error::Size("a band could not be drawn".into())))).collect()
            })
        };
        for rgb in drawn {
            stream.write_all(&rgb?)?;
        }
    }
    stream.finish().map_err(png_error)?;
    Ok(())
}

fn png_error(e: png::EncodingError) -> Error {
    match e {
        png::EncodingError::IoError(io) => Error::Io(io),
        other => Error::Io(std::io::Error::other(other.to_string())),
    }
}

/// One band: rows `top..top + rows` of the picture, as RGB bytes.
fn band(scene: &Scene, top: u32, rows: u32) -> Result<Vec<u8>, Error> {
    let mut pixmap = Pixmap::new(scene.width, rows).ok_or_else(|| Error::Size(format!("a band of {} by {rows} pixels", scene.width)))?;
    // Paper under everything, so the picture is opaque whatever the style holds.
    pixmap.fill(tiny_skia::Color::WHITE);
    let shift = Transform::from_translate(0.0, -(top as f32));
    let (y0, y1) = (top as f32, (top + rows) as f32);
    let mut masks: HashMap<usize, Mask> = HashMap::new();
    for drawn in &scene.layers {
        match drawn {
            Drawn::Background(color) => {
                if let Some(rect) = Rect::from_xywh(0.0, 0.0, scene.width as f32, rows as f32) {
                    pixmap.fill_rect(rect, &paint(*color), Transform::identity(), None);
                }
            }
            Drawn::Fills(groups) => {
                for group in groups {
                    let Some(path) = group.geometry.path(y0, y1) else { continue };
                    let mask = mask_for(group.clip, scene, &mut masks, rows, shift);
                    pixmap.fill_path(&path, &paint(group.color), FillRule::Winding, shift, mask);
                }
            }
            Drawn::Lines(groups) => {
                for group in groups {
                    let Some(path) = group.geometry.path(y0, y1) else { continue };
                    let stroke = Stroke {
                        width: group.width,
                        line_cap: if group.round_cap {
                            LineCap::Round
                        } else if group.square_cap {
                            LineCap::Square
                        } else {
                            LineCap::Butt
                        },
                        line_join: if group.round_join {
                            LineJoin::Round
                        } else if group.bevel_join {
                            LineJoin::Bevel
                        } else {
                            LineJoin::Miter
                        },
                        dash: group.dash.as_ref().and_then(|d| StrokeDash::new(d.clone(), 0.0)),
                        ..Stroke::default()
                    };
                    let mask = mask_for(group.clip, scene, &mut masks, rows, shift);
                    pixmap.stroke_path(&path, &paint(group.color), &stroke, shift, mask);
                }
            }
            Drawn::Symbols(range) => {
                let labels: Vec<_> = scene.labels[range.clone()].iter().filter(|l| l.bbox[3] >= y0 && l.bbox[1] <= y1).collect();
                // Icons, then every halo, then every letter: a halo never covers a neighbour's letters.
                for label in &labels {
                    if let Some(icon) = &label.icon {
                        pixmap.fill_path(icon, &paint(label.icon_color), FillRule::Winding, shift, None);
                    }
                }
                for label in &labels {
                    if let (Some(text), true) = (&label.text, label.halo_width > 0.0 && label.halo_color.a > 0.0) {
                        let stroke = Stroke { width: label.halo_width * 2.0, line_join: LineJoin::Round, ..Stroke::default() };
                        pixmap.stroke_path(text, &paint(label.halo_color), &stroke, shift, None);
                    }
                }
                for label in &labels {
                    if let Some(text) = &label.text {
                        pixmap.fill_path(text, &paint(label.text_color), FillRule::Winding, shift, None);
                    }
                }
            }
        }
    }
    for stamp in scene.stamps.iter().filter(|s| s.bbox[3] >= y0 && s.bbox[1] <= y1) {
        for step in &stamp.steps {
            match step {
                Step::Fill(path, color) => pixmap.fill_path(path, &paint(*color), FillRule::Winding, shift, None),
                Step::Stroke(path, color, width) => {
                    let stroke = Stroke { width: *width, line_join: LineJoin::Round, ..Stroke::default() };
                    pixmap.stroke_path(path, &paint(*color), &stroke, shift, None);
                }
            }
        }
    }
    // The canvas is opaque, so its premultiplied colours are the colours.
    let mut rgb = Vec::with_capacity((scene.width * rows * 3) as usize);
    for pixel in pixmap.data().as_chunks::<4>().0 {
        rgb.extend_from_slice(&pixel[..3]);
    }
    Ok(rgb)
}

fn paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(tiny_skia::Color::from_rgba(color.r, color.g, color.b, color.a).unwrap_or(tiny_skia::Color::BLACK));
    paint.anti_alias = true;
    paint
}

/// The band's mask for an enlarged tile: its rectangles, made on first use.
fn mask_for<'m>(clip: Option<usize>, scene: &Scene, masks: &'m mut HashMap<usize, Mask>, rows: u32, shift: Transform) -> Option<&'m Mask> {
    let clip = clip?;
    if let std::collections::hash_map::Entry::Vacant(slot) = masks.entry(clip) {
        let mut mask = Mask::new(scene.width, rows)?;
        let mut builder = PathBuilder::new();
        for r in &scene.clips[clip] {
            if let Some(rect) = Rect::from_ltrb(r[0], r[1], r[2], r[3]) {
                builder.push_rect(rect);
            }
        }
        if let Some(path) = builder.finish() {
            mask.fill_path(&path, FillRule::Winding, false, shift);
        }
        slot.insert(mask);
    }
    masks.get(&clip)
}
