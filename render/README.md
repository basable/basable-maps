# basable-maps-render

A look's style and the tiles of a view drawn into a PNG, on the CPU, at any
size. The live map is MapLibre's, on a device's GPU; this draws what that
cannot: an image where there is no screen, and one larger than a graphics
card's largest texture.

No network and no GPU. The caller says which view, is told which tiles it
needs, brings them (decompressed vector tiles) with the font faces and the
icons, and gets PNG bytes written band by band:

```rust
use basable_maps_render::{Fonts, Icons, Job, Style, TileData, View, render, wanted};

let style = Style::compile(&basable_maps::style_for(&look, maps)?)?;
let view = View { lon: 4.9, lat: 52.37, zoom: 12.0, width: 600.0, height: 400.0, ratio: 2.0 };
let tiles: Vec<TileData> = fetch(wanted(&style, &view));     // yours: a bucket, files, a test's bytes
render(&Job::new(&style, view, &tiles, &fonts, &icons), &mut png)?;
```

`tool/src/draw.rs` (the `draw` command) and `nanoservices/render` (the
API) are the two callers in this repository.

## The view

MapLibre's numbers, so a view copied from a live map draws the same
picture: the centre, the zoom (the world is `512 * 2^zoom` CSS pixels
wide), the size in CSS pixels, and `ratio`, device pixels per CSS pixel.
The style's widths, text sizes and dashes are CSS pixels and grow with the
ratio. A print is a high ratio: the screen's picture enlarged, not a
different one.

## What it draws

The style document `basable-maps` emits, and only that much of MapLibre's
style language:

- Layers: `background`, `fill`, `line`, `symbol`, over `vector` sources.
- Properties: the colours, opacities, widths, dashes, caps and joins of
  those; for symbols the text field, font, size, letter spacing,
  transform, max width, offset, anchor and halo, an icon with its size
  and colour, placement on a point or along a line, and a sort key.
- Expressions: `get`, `has`, `geometry-type`, `zoom`, `literal`, `==`,
  `!=`, `<` and its kin, `in`, `all`, `any`, `!`, `case`, `match`,
  `coalesce`, `interpolate` (linear and exponential), `step`, the
  arithmetic, `to-string`, `to-number`, `concat`.

Anything else is an error when the style is compiled (`Error::Unsupported`
names it), never a picture that quietly differs from the live map.
`tests/render.rs` holds every preset to this.

## How

- **Tiles are read by hand** (`mvt.rs`): the vector tile format is five
  small messages. A feature keeps its geometry as the tile's own integers
  and replays them when drawn.
- **Everything painted alike in a layer is one path**, filled or stroked
  once (`scene.rs`). A polygon cut by a tile edge arrives as two pieces
  that overlap in the tiles' buffers; one fill of both is their union,
  with no seam and no second coat where a translucent colour would show
  it.
- **A missing tile is its ancestor, enlarged**: the caller may hand in the
  nearest tile above the one that was wanted (`TileData::found`), and it
  is drawn inside the wanted tile's rectangle only.
- **Labels are placed once, over the whole picture** (`symbols.rs`):
  layers on top first, a label that would overlap a placed one left out, a
  point's text and icon standing or falling together unless one is
  optional, a line's label along it and refused where the line bends too
  sharply. A name cut by the picture's edge is left out, and so is one in
  a script the faces lack. Text is drawn as glyph outlines, so it is as
  sharp on a poster as a road is.
- **The picture is drawn in bands** (`raster.rs`), each a canvas of about
  16 MiB, written to the PNG as it is finished, on as many threads as the
  job is given. The memory a poster costs is its shapes and a few bands,
  whatever its height. An A2 at 300 dots per inch (4961 by 7016) of a city
  centre takes about two seconds on a laptop.
- **Markers and the attribution** are the caller's, drawn over the map
  (`overlay.rs`); the map's labels keep clear of them.

## What it does not do

Rotation and pitch; raster, hillshade and 3D layers; patterns; text in
scripts beyond the faces given (the repository builds Noto Sans, which is
Latin, Greek and Cyrillic); a vector output. The picture is a PNG.
