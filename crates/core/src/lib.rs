//! Browser rules and storage shared by every app. No UI and no platform code.

pub mod address;
pub mod blocklist;
pub mod policy;
pub mod store;

pub use address::{display_host, resolve, site_of, SearchEngine};
pub use blocklist::Blocklist;
pub use policy::{EngineKind, SwitchReason};
pub use store::{now, Bookmark, Download, DownloadState, SavedTab, Settings, Store, Suggestion, Theme, Visit};
