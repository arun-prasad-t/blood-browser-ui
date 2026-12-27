//! Which engine opens a page, and why a page moves to the other one.

use serde::{Deserialize, Serialize};

/// `Fast` is the Blood engine. `Full` is the web engine that ships with the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    Fast,
    #[default]
    Full,
}

/// Why a fast page should be opened in full mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchReason {
    Password,
    Media,
    Crash,
}

impl SwitchReason {
    /// Passwords must not go through the unaudited engine, and a crashed page can't go on, so
    /// both move at once. For media the person decides.
    pub fn is_automatic(self) -> bool {
        !matches!(self, Self::Media)
    }
}
