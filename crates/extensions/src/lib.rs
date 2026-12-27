//! Runs Firefox add-ons in browsers built on a system web engine.
//!
//! The engines this browser uses either have no extension support or differ in what they have, so
//! this crate brings its own: it reads the add-on, writes the scripts that go into pages, answers
//! the calls that the add-on makes, and says through [`Action`]s what the app has to do. It never
//! touches a window or the network, so every app can use it.

mod host;
mod package;
mod pattern;
mod scripts;

pub use host::{Action, Host, Info, Kind, MenuItem, Offer, Platform, Resource, Tab, SCHEME};
pub use package::{explain, Manifest};
pub use pattern::Patterns;
pub use scripts::Script;
