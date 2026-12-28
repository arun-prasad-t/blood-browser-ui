//! Runs extensions, ours and those of other developers, in the format that Firefox and Chrome share.
//!
//! The engines this browser uses either have no extension support or differ in what they have, so
//! this crate brings its own: it reads the extension, writes the scripts that go into pages, answers
//! the calls that it makes, and says through [`Action`]s what the app has to do. It never
//! touches a window or the network, so every app can use it.

pub mod catalogue;
pub mod devtools;
mod host;
mod ours;
mod package;
mod pattern;
mod rules;
mod scripts;

pub use host::{Action, Host, Info, Kind, MenuItem, Offer, Platform, Resource, Rules, Tab, Verdict, SCHEME};
pub use ours::{Ours, OURS};
pub use package::{pack, Requests};
pub use pattern::Patterns;
pub use rules::{patterns, webkit, Filter, Rule};
pub use scripts::Script;
