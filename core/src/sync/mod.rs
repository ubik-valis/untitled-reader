//! Sync between a reader's own devices, through storage the reader already has: a folder that
//! iCloud Drive, OneDrive, Dropbox, Nextcloud or Syncthing keeps in sync, or a WebDAV server.
//! There is no server of ours.
//!
//! The design avoids everything that makes file sync go wrong:
//!
//! - **Each device writes only its own files**, under `devices/<device>/`, and never changes a
//!   file once written. Two devices never write the same file, so a cloud never has to resolve a
//!   conflict and can't lose an edit by picking the wrong copy.
//! - A file holds **changes to single values** ("the position in this book", "the theme"), each
//!   stamped with a [hybrid logical clock](hlc::Hlc), so a device with a wrong clock can't reorder
//!   edits. The newest stamp wins, the same on every device, in any order the files arrive, and
//!   reading a file twice does no harm.
//! - A file that is cut short, still downloading or not there yet is simply read again on the next
//!   sync. A write whose outcome is unknown is repeated under a new name; copies are harmless.
//! - A device may replace its own old files by one summary file ([`Replica::compact`]).
//! - Once a device has written, its folder must stay there. If it's gone, the app points at a
//!   different library or the folder was emptied, and sync pauses instead of mixing libraries.
//!
//! The core does no input or output of its own here: a [`Store`](store::Store) does, and the
//! platform calls [`Replica::sync`] when it wants (on opening, on closing a book, on a timer while
//! the app is visible).

pub mod folder;
pub mod hlc;
mod replica;
pub mod segment;
pub mod session;
pub mod setup;
pub mod store;
pub mod webdav;
#[cfg(test)]
mod sim;

pub use replica::{Replica, Report, SyncError};
