//! Where sync files are kept. Paths use `/` and are relative to the library's folder.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// No file at this path (yet).
    NotFound,
    /// A create-only write found a file already there.
    AlreadyExists,
    /// The file exists but isn't downloaded yet (for example an iCloud placeholder).
    NotReady,
    /// Anything else. The outcome of a write that fails this way is unknown.
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NotFound => write!(f, "not found"),
            StoreError::AlreadyExists => write!(f, "already exists"),
            StoreError::NotReady => write!(f, "not downloaded yet"),
            StoreError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// The storage operations sync needs. Listings and reads may be out of date (cloud folders
/// catch up later); sync is built for that.
pub trait Store {
    /// Names of the files and folders directly inside `dir` (empty if it doesn't exist).
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError>;
    fn read(&self, path: &str) -> Result<Vec<u8>, StoreError>;
    /// Write a new file, never replacing one: [`StoreError::AlreadyExists`] if it's there.
    /// Creates missing folders.
    fn create(&self, path: &str, bytes: &[u8]) -> Result<(), StoreError>;
    fn delete(&self, path: &str) -> Result<(), StoreError>;
}
