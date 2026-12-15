//! The shared core of the reader.
//!
//! It opens a book file, reads its package (title, reading order, contents) and serves the
//! book's files to the platform's web view, one request at a time, straight from the archive.
//! Pages are made by the shared reader script (`reader-js/`), which the core serves too, so
//! every platform shows a book the same way.
//!
//! The core starts no threads or timers of its own: it only works when a platform app calls it.

pub mod annotations;
mod archive;
mod epub;
pub mod dict;
pub mod ffi;
pub mod ffi_sync;
#[cfg(feature = "jni")]
mod jni;
pub mod json;
pub mod pace;
pub mod shelf;
pub mod make_epub;
pub mod reading;
pub mod style;
pub mod sync;
pub mod search;
pub mod series;
pub mod update;
mod paths;
mod rewrite;
mod settings;

pub use epub::{Book, Metadata, SpineItem, TocEntry};
pub use settings::{Font, Settings, Theme};

use std::fmt;

/// Why a book could not be opened or a file not served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The file can't be read.
    Io(String),
    /// Not an EPUB, or a damaged one.
    Invalid(String),
    /// The book is protected (DRM). It is never decrypted.
    Protected,
    /// The book has no file at this path.
    NotFound(String),
    /// A file in the book is larger than the reader accepts.
    TooLarge(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "The file can't be read: {e}"),
            Error::Invalid(e) => write!(f, "This isn't a readable EPUB: {e}"),
            Error::Protected => write!(f, "This book is protected by DRM and can't be opened here."),
            Error::NotFound(p) => write!(f, "The book has no file {p}"),
            Error::TooLarge(p) => write!(f, "A file in this book is too large: {p}"),
        }
    }
}

impl std::error::Error for Error {}

/// The version of the core, for the About screen and bug reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
