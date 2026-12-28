//! Which engine opens a page, and why a page moves to the other one.

use serde::{Deserialize, Serialize};

/// `Fast` is the Blood engine. `Full` is the web engine that ships with the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    #[default]
    Fast,
    Full,
}

/// Why a fast page moves to full mode. It always does so by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwitchReason {
    /// Passwords and card numbers must not go through the unaudited engine.
    Password,
    Media,
    /// Large 3D graphics, which Blood draws without the graphics card.
    Graphics,
    /// The site turned Blood away, or checks for bots.
    Check,
    /// Nothing showed up on the page.
    Blank,
    /// The page kept its process busy for too long.
    Slow,
    /// The page didn't open at all.
    Failed,
    Crash,
}

impl SwitchReason {
    /// What the toast says.
    pub fn told(self) -> &'static str {
        match self {
            Self::Password => "Switched to full mode to keep your sign-in safe",
            Self::Media => "Switched to full mode to play video and sound",
            Self::Graphics => "Switched to full mode for 3D graphics",
            Self::Check => "Switched to full mode because this site turns fast mode away",
            Self::Slow => "Switched to full mode because this page is demanding",
            Self::Blank | Self::Failed | Self::Crash => "Switched to full mode because fast mode couldn't show this page",
        }
    }

    /// After how many switches a site opens in full mode right away. Someone who signed in did so in
    /// full mode, so there once is enough. `None`: the site may just have been down.
    pub fn learned_after(self) -> Option<u32> {
        match self {
            Self::Password => Some(1),
            Self::Failed => None,
            _ => Some(2),
        }
    }

    /// Blood gets better quickly, so other sites get a new chance now and then.
    pub fn is_forgotten(self) -> bool {
        self != Self::Password
    }
}
