//! Shared file metadata, settings and connection profiles.
mod entry;
mod profile;
mod settings;

pub(crate) use entry::Conflict;
pub use entry::{Entry, Kind, validate_name};
pub use profile::{Keys, Profile, Protocol, ServerSettings, server_folder};
pub use settings::{Bookmark, Settings};
