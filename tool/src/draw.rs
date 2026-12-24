//! `draw`: one picture from the command line, for a person who wants a
//! print without the API or who is changing the renderer and wants to see
//! what it does to a real place. The tiles come from an archive read by
//! range (a planet build over HTTP, or the mirrored copy), the fonts and
//! icons from directories, and the PNG goes to a file.

use std::path::Path as FsPath;
use std::sync::Arc;

use basable_maps::Look;
use basable_maps_render::{Attribution, Color, Fonts, Icons, Job, Marker, Report, Style, TileData, TileId, View, render, wanted};
use futures_util::{StreamExt, TryStreamExt, stream};

use crate::BoxError;
use crate::archive::{Archive, decompress};

/// The font stacks the crate's styles name, as files `<stack>.ttf`.
pub const STACKS: [&str; 3] = ["Noto Sans Regular", "Noto Sans Medium", "Noto Sans Italic"];

/// The tiles a view wants from an archive that holds every zoom. A tile
/// the archive lacks is answered by its nearest ancestor, which the
/// renderer enlarges in its place.
pub async fn fetch(archive: Arc<Archive>, source: &str, tiles: Vec<TileId>) -> Result<Vec<TileData>, BoxError> {
    let compression = archive.header.tile_compression;
    let found: Vec<Option<TileData>> = stream::iter(tiles.into_iter().filter(|t| t.source == source).map(|wanted| {
        let archive = Arc::clone(&archive);
        async move {
            let (mut z, mut x, mut y) = (wanted.z, wanted.x, wanted.y);
            loop {
                if let Some(bytes) = archive.tile(z, x, y).await? {
                    return Ok::<_, BoxError>(Some(TileData { wanted, found: (z, x, y), bytes: decompress(compression, &bytes)? }));
                }
                if z == 0 {
                    return Ok(None);
                }
                (z, x, y) = (z - 1, x / 2, y / 2);
            }
        }
    }))
    .buffer_unordered(16)
    .try_collect()
    .await?;
    Ok(found.into_iter().flatten().collect())
}

/// The faces under a directory, by stack name.
pub fn read_fonts(dir: &FsPath) -> Result<Vec<(String, Vec<u8>)>, BoxError> {
    STACKS
        .iter()
        .map(|stack| {
            let path = dir.join(format!("{stack}.ttf"));
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(((*stack).to_owned(), bytes))
        })
        .collect()
}

/// Every `<name>.svg` under a directory, as the icon `<name>`.
pub fn read_icons(dir: &FsPath) -> Result<Icons, BoxError> {
    let mut icons = Icons::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "svg")
            && let Some(name) = path.file_stem().and_then(|s| s.to_str())
        {
            icons.add(name, &std::fs::read_to_string(&path)?)?;
        }
    }
    Ok(icons)
}

/// `lon,lat[,#colour[,icon[,label]]]`, several separated by `;`.
pub fn parse_markers(text: &str) -> Result<Vec<Marker>, BoxError> {
    text.split(';')
        .filter(|m| !m.trim().is_empty())
        .map(|m| {
            let parts: Vec<&str> = m.splitn(5, ',').map(str::trim).collect();
            let number = |i: usize| -> Result<f64, BoxError> { parts.get(i).ok_or("a marker is lon,lat[,#colour[,icon[,label]]]")?.parse().map_err(|e| format!("marker {m:?}: {e}").into()) };
            let color = match parts.get(2).filter(|c| !c.is_empty()) {
                Some(c) => Color::parse(c).ok_or_else(|| format!("marker {m:?}: {c} is not a colour"))?,
                None => Color::parse("#d43d3d").expect("a colour"),
            };
            Ok(Marker {
                lon: number(0)?,
                lat: number(1)?,
                color,
                icon: parts.get(3).filter(|i| !i.is_empty()).map(|i| (*i).to_owned()),
                label: parts.get(4).filter(|l| !l.is_empty()).map(|l| (*l).to_owned()),
                scale: 1.0,
            })
        })
        .collect()
}

/// What to draw, beside the tiles.
pub struct Drawing<'a> {
    pub look: &'a Look,
    pub view: View,
    pub markers: &'a [Marker],
    pub dpi: Option<f64>,
    pub threads: usize,
}

/// Draws a view of an archive into `out`. `regions` is the regions
/// archive, for a look that fills regions; without it such a look draws
/// with no fill.
pub async fn draw(
    archive: Arc<Archive>,
    regions: Option<Arc<Archive>>,
    drawing: &Drawing<'_>,
    fonts: &[(String, Vec<u8>)],
    icons: &Icons,
    out: &mut dyn std::io::Write,
) -> Result<Report, BoxError> {
    // The style's addresses are never fetched here: the faces and icons
    // come from files, so any address serves.
    let document = basable_maps::style_for(drawing.look, "https://maps.invalid")?;
    let style = Style::compile(&document)?;
    let asked = wanted(&style, &drawing.view);
    let mut tiles = fetch(archive, basable_maps::style::SOURCE, asked.clone()).await?;
    if let Some(regions) = regions {
        // A regions tile that is not there holds no land: only exact tiles.
        let exact: Vec<TileData> = fetch(regions, basable_maps::style::REGIONS_SOURCE, asked).await?.into_iter().filter(|t| t.found == (t.wanted.z, t.wanted.x, t.wanted.y)).collect();
        tiles.extend(exact);
    }
    let mut faces = Fonts::new();
    for (stack, bytes) in fonts {
        faces.add(stack, bytes)?;
    }
    let resolved = drawing.look.resolve()?;
    let mut job = Job::new(&style, drawing.view, &tiles, &faces, icons);
    job.markers = drawing.markers;
    job.marker_font = "Noto Sans Medium".to_owned();
    job.attribution_font = "Noto Sans Regular".to_owned();
    job.attribution = Some(Attribution {
        text: basable_maps::ATTRIBUTION.to_owned(),
        color: Color::parse(&resolved.colors.labels).unwrap_or(Color::BLACK),
        halo: Color::parse(&resolved.colors.land).unwrap_or(Color::WHITE),
    });
    job.dpi = drawing.dpi;
    job.threads = drawing.threads;
    Ok(render(&job, out)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_parse() {
        let markers = parse_markers("4.9,52.37;4.89,52.36,#0066cc,cafe,Koffie, met melk;").unwrap();
        assert_eq!(markers.len(), 2);
        assert_eq!((markers[0].lon, markers[0].lat), (4.9, 52.37));
        assert!(markers[0].icon.is_none() && markers[0].label.is_none());
        assert_eq!(markers[1].icon.as_deref(), Some("cafe"));
        assert_eq!(markers[1].label.as_deref(), Some("Koffie, met melk"));
        assert_eq!(markers[1].color.key(), [0x00, 0x66, 0xcc, 0xff]);
        assert!(parse_markers("4.9").is_err());
        assert!(parse_markers("4.9,52.37,blue").is_err());
    }
}
