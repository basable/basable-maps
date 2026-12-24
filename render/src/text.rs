//! Text: the font faces the caller brings, shaping, line breaking, and
//! glyph outlines appended to a path. A label is drawn as outlines, the
//! way a road is, so it is as sharp on a poster as on a thumbnail; the
//! live map's signed-distance-field glyphs are a GPU's shortcut that a
//! print has no use for.

use rustybuzz::ttf_parser::{self, GlyphId};
use tiny_skia::PathBuilder;

use crate::Error;

/// The font faces, by the stack name the style's `text-font` says. They
/// borrow the font files' bytes, which the caller keeps.
#[derive(Default)]
pub struct Fonts<'a> {
    faces: Vec<(String, rustybuzz::Face<'a>)>,
}

impl<'a> Fonts<'a> {
    pub fn new() -> Fonts<'a> {
        Fonts { faces: Vec::new() }
    }

    /// Adds a face (TrueType or OpenType bytes) under a stack name. The
    /// first one added also draws what names no stack: a marker's label,
    /// the attribution.
    pub fn add(&mut self, stack: &str, font: &'a [u8]) -> Result<(), Error> {
        let face = rustybuzz::Face::from_slice(font, 0).ok_or_else(|| Error::Font(format!("{stack}: not a font file")))?;
        self.faces.push((stack.to_owned(), face));
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The face for a layer's stacks: the first of them that is here.
    pub(crate) fn find(&self, stacks: &[String]) -> Option<usize> {
        stacks.iter().find_map(|stack| self.faces.iter().position(|(name, _)| name == stack))
    }

    pub(crate) fn named(&self, stack: &str) -> Option<usize> {
        self.faces.iter().position(|(name, _)| name == stack).or(if self.faces.is_empty() { None } else { Some(0) })
    }

    /// How far below a line's vertical middle its baseline sits, in pixels
    /// at `size`: half the way from the descender to the ascender.
    pub(crate) fn baseline_shift(&self, face: usize, size: f32) -> f32 {
        let f = &self.faces[face].1;
        (f.ascender() as f32 + f.descender() as f32) / 2.0 * size / f.units_per_em() as f32
    }

    /// Shapes one line: the glyphs with their pen positions in pixels at
    /// `size`, with `spacing` pixels added after each.
    pub(crate) fn shape(&self, face: usize, text: &str, size: f32, spacing: f32) -> Run {
        let f = &self.faces[face].1;
        let scale = size / f.units_per_em() as f32;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        let shaped = rustybuzz::shape(f, &[], buffer);
        let mut glyphs = Vec::with_capacity(shaped.len());
        let mut pen = 0.0f32;
        let mut missing = false;
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let advance = position.x_advance as f32 * scale + spacing;
            let cluster = info.cluster as usize;
            let space = text[cluster.min(text.len())..].chars().next().is_some_and(char::is_whitespace);
            // Glyph 0 is the face's "no such character" box.
            if info.glyph_id == 0 && !space {
                missing = true;
            }
            glyphs.push(Glyph {
                id: info.glyph_id as u16,
                x: pen + position.x_offset as f32 * scale,
                y: position.y_offset as f32 * scale,
                advance,
                space,
            });
            pen += advance;
        }
        // The spacing after the last glyph is not part of the line.
        let width = if glyphs.is_empty() { 0.0 } else { pen - spacing };
        Run { glyphs, width, missing, spacing }
    }

    /// Appends a glyph's outline to a path: its origin at `at` on the
    /// baseline, turned by `angle` (radians, clockwise on the screen).
    pub(crate) fn outline(&self, face: usize, glyph: u16, size: f32, at: (f32, f32), angle: f32, path: &mut PathBuilder) {
        let f = &self.faces[face].1;
        let scale = size / f.units_per_em() as f32;
        let (sin, cos) = angle.sin_cos();
        let mut outliner = Outliner { path, x: at.0, y: at.1, xx: cos * scale, xy: sin * scale, yx: sin * scale, yy: -cos * scale };
        f.outline_glyph(GlyphId(glyph), &mut outliner);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    pub id: u16,
    /// The glyph's origin from the line's start, pixels.
    pub x: f32,
    /// Its rise above the baseline (a mark's offset), pixels.
    pub y: f32,
    pub advance: f32,
    pub space: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    pub glyphs: Vec<Glyph>,
    pub width: f32,
    /// The letter spacing added after each glyph, pixels.
    pub spacing: f32,
    /// The face lacks a character of the text: a name in a script it does
    /// not cover. The label is left out whole; half a name is worse than none.
    pub missing: bool,
}

/// A label broken into lines, each centred in the block.
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub lines: Vec<Run>,
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
    pub missing: bool,
}

/// Breaks a shaped line at its spaces into lines of about equal width, no
/// wider than `max_width` where the words allow. MapLibre's rule in
/// spirit: as few lines as fit, balanced, not filled greedily.
pub(crate) fn wrap(run: Run, size: f32, max_width: f32) -> Block {
    let line_height = size * 1.2;
    let missing = run.missing;
    if run.glyphs.is_empty() {
        return Block { missing, line_height, ..Block::default() };
    }
    if run.width <= max_width || max_width <= 0.0 {
        let width = run.width;
        return Block { lines: vec![run], width, height: line_height, line_height, missing };
    }
    // Words: runs of glyphs between spaces, as (first, last + 1).
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, g) in run.glyphs.iter().enumerate() {
        match (g.space, start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                words.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push((s, run.glyphs.len()));
    }
    let end_of = |word: &(usize, usize)| {
        let g = &run.glyphs[word.1 - 1];
        g.x + g.advance
    };
    let target = run.width / (run.width / max_width).ceil();
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut first = 0usize;
    for i in 1..words.len() {
        let line_start = run.glyphs[words[first].0].x;
        let word_width = end_of(&words[i]) - run.glyphs[words[i].0].x;
        // Break before a word that would carry the line more than half of
        // itself past the target.
        if end_of(&words[i]) - line_start > target + word_width / 2.0 {
            lines.push((first, i));
            first = i;
        }
    }
    lines.push((first, words.len()));
    let mut block = Block { line_height, missing, ..Block::default() };
    for (first, last) in lines {
        let (from, to) = (words[first].0, words[last - 1].1);
        let origin = run.glyphs[from].x;
        let glyphs: Vec<Glyph> = run.glyphs[from..to].iter().map(|g| Glyph { x: g.x - origin, ..*g }).collect();
        let last_glyph = glyphs[glyphs.len() - 1];
        // The spacing after a line's last glyph is not part of the line.
        let width = last_glyph.x + last_glyph.advance - run.spacing;
        block.width = block.width.max(width);
        block.lines.push(Run { glyphs, width, missing: false, spacing: run.spacing });
    }
    block.height = block.lines.len() as f32 * line_height;
    block
}

struct Outliner<'p> {
    path: &'p mut PathBuilder,
    x: f32,
    y: f32,
    xx: f32,
    xy: f32,
    yx: f32,
    yy: f32,
}

impl Outliner<'_> {
    // Font units have y up; the screen has y down, which `yy` carries.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.xx + y * self.xy, self.y + x * self.yx + y * self.yy)
    }
}

impl ttf_parser::OutlineBuilder for Outliner<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x, y) = self.at(x, y);
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x2, y2) = self.at(x2, y2);
        let (x, y) = self.at(x, y);
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// Upper case for a `text-transform`, as the style asks.
pub(crate) fn transform(text: String, how: &str) -> String {
    match how {
        "uppercase" => text.to_uppercase(),
        "lowercase" => text.to_lowercase(),
        _ => text,
    }
}
