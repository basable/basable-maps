//! `glyphs <out_dir> <font.ttf>=<stack name> ...`: the glyph ranges of each
//! face, as `<out_dir>/<stack name>/<start>-<end>.pbf`, 256 code points a
//! file, the way MapLibre asks for `{fontstack}/{range}.pbf`. Signed
//! distance fields through pbf_font_tools (FreeType compiled in), at the
//! size, radius and cutoff the Mapbox and MapLibre tools use.
//!
//! The stack name is given, not read from the face: it is the name the
//! style's `text-font` says, and the directory must be exactly that.

use std::fs;
use std::path::{Path, PathBuf};

use pbf_font_tools::freetype::Library;
use pbf_font_tools::prost::Message;
use pbf_font_tools::{Glyphs, glyph_range_for_face};

/// MapLibre's conventions: 24 px glyphs, an 8 px distance field, cut at 0.25.
const SIZE: usize = 24;
const RADIUS: usize = 8;
const CUTOFF: f64 = 0.25;

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("glyphs: {e}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let (out_dir, faces) = args.split_first().ok_or("usage: glyphs <out_dir> <font.ttf>=<stack name> ...")?;
    let out_dir = PathBuf::from(out_dir);
    let library = Library::init()?;
    for spec in faces {
        let (font, stack) = spec.split_once('=').ok_or("a face is <font.ttf>=<stack name>")?;
        let face = library.new_face(font, 0)?;
        let dir = out_dir.join(stack);
        fs::create_dir_all(&dir)?;
        let mut rendered = 0usize;
        for start in (0..65_536u32).step_by(256) {
            let end = start + 255;
            let mut stack_range = glyph_range_for_face(&face, start, end, SIZE, RADIUS, CUTOFF)?;
            stack_range.name = stack.to_owned();
            rendered += stack_range.glyphs.len();
            let glyphs = Glyphs { stacks: vec![stack_range] };
            write(&dir.join(format!("{start}-{end}.pbf")), &glyphs.encode_to_vec())?;
        }
        println!("{stack}: {rendered} glyphs from {font}");
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::write(path, bytes)
}
