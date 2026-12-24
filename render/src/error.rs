//! What can go wrong, as a caller decides on it: a request it can fix (a
//! style this renderer does not read, a size out of bounds, a font the
//! style names and nobody brought) or bytes that are not what they claim.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// The style document is not one: a missing field, a wrong type.
    Style(String),
    /// The style uses something this renderer does not draw. The crate's
    /// own styles never do (a test holds them to it); a hand-written one may.
    Unsupported(String),
    /// A tile's bytes are not a vector tile.
    Tile { source: String, z: u8, x: u32, y: u32, reason: String },
    /// The style names a font stack the caller did not bring.
    Font(String),
    /// An icon's SVG could not be read.
    Icon(String),
    /// The view or the output is out of bounds: no pixels, or too many.
    Size(String),
    /// Writing the image failed.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Style(what) => write!(f, "not a style: {what}"),
            Error::Unsupported(what) => write!(f, "the renderer does not draw {what}"),
            Error::Tile { source, z, x, y, reason } => write!(f, "tile {source} {z}/{x}/{y} is not a vector tile: {reason}"),
            Error::Font(stack) => write!(f, "no font face for the stack {stack:?}"),
            Error::Icon(what) => write!(f, "not an icon: {what}"),
            Error::Size(what) => write!(f, "{what}"),
            Error::Io(e) => write!(f, "writing the image: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}
