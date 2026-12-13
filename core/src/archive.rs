//! The book's ZIP container. Only the central directory is read when a book opens; each file
//! is decompressed when it is asked for, so memory doesn't grow with the size of the book.

use crate::Error;
use std::io::{Read, Seek};
use std::sync::Mutex;
use zip::ZipArchive;

/// The largest single file served from a book (a picture, a chapter, a font).
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// More entries than this is not a book.
const MAX_ENTRIES: usize = 50_000;

pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

pub struct Archive {
    zip: Mutex<ZipArchive<Box<dyn Source>>>,
}

impl Archive {
    pub fn new(source: Box<dyn Source>) -> Result<Archive, Error> {
        let zip = ZipArchive::new(source).map_err(|e| Error::Invalid(format!("not a ZIP container ({e})")))?;
        if zip.len() > MAX_ENTRIES {
            return Err(Error::Invalid("too many files".into()));
        }
        Ok(Archive { zip: Mutex::new(zip) })
    }

    /// The uncompressed size of a file, without reading it.
    pub fn size(&self, path: &str) -> Option<u64> {
        let mut zip = self.zip.lock().unwrap_or_else(|p| p.into_inner());
        zip.by_name(path).ok().map(|f| f.size())
    }

    pub fn contains(&self, path: &str) -> bool {
        let zip = self.zip.lock().unwrap_or_else(|p| p.into_inner());
        zip.index_for_name(path).is_some()
    }

    /// Read a whole file, refusing anything above `limit` bytes. The declared size is not
    /// trusted: reading stops at the limit whatever the header says (ZIP bombs).
    pub fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let mut zip = self.zip.lock().unwrap_or_else(|p| p.into_inner());
        let file = zip.by_name(path).map_err(|_| Error::NotFound(path.to_string()))?;
        if file.size() > limit {
            return Err(Error::TooLarge(path.to_string()));
        }
        let mut out = Vec::with_capacity(file.size() as usize);
        let read = file
            .take(limit + 1)
            .read_to_end(&mut out)
            .map_err(|e| Error::Invalid(format!("{path}: {e}")))?;
        if read as u64 > limit {
            return Err(Error::TooLarge(path.to_string()));
        }
        Ok(out)
    }

    pub fn read_text(&self, path: &str, limit: u64) -> Result<String, Error> {
        let bytes = self.read(path, limit)?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Invalid(format!("{path} is not UTF-8")))
    }
}
