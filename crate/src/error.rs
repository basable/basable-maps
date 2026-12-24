use std::fmt;

/// What can go wrong in this crate. A caller decides on these, so each is a
/// variant with its cause spelled out; nothing is boxed away.
#[derive(Debug)]
pub enum Error {
    /// A tile coordinate outside its zoom, or a zoom this grid has no name for.
    Coordinate { z: u8, x: u32, y: u32 },
    /// A cell coordinate outside the zoom-9 grid.
    Cell { x: u32, y: u32 },
    /// An archive could not be read or is not a PMTiles archive.
    Archive(pmtiles::PmtError),
    /// A kept archive could not be opened.
    Io(std::io::Error),
    /// A manifest, shard, look or style document that is not the JSON expected.
    Json(serde_json::Error),
    /// A look names a preset the crate does not carry.
    UnknownPreset(String),
    /// A look's colour is not `#rrggbb` or `#rrggbbaa`.
    Color(String),
    /// A look fills regions from a palette with no colour in it.
    Palette,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Coordinate { z, x, y } => write!(f, "no tile {z}/{x}/{y} in this grid"),
            Error::Cell { x, y } => write!(f, "no zoom-{} cell {x},{y}", crate::CELL_ZOOM),
            Error::Archive(e) => write!(f, "archive: {e}"),
            Error::Io(e) => write!(f, "file: {e}"),
            Error::Json(e) => write!(f, "document: {e}"),
            Error::UnknownPreset(name) => write!(f, "no preset named {name:?}"),
            Error::Color(value) => write!(f, "{value:?} is not a #rrggbb or #rrggbbaa colour"),
            Error::Palette => write!(f, "regions need at least one colour to be filled from"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Archive(e) => Some(e),
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<pmtiles::PmtError> for Error {
    fn from(e: pmtiles::PmtError) -> Self {
        Error::Archive(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
