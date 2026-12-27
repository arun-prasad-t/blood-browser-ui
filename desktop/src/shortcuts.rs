//! Keyboard shortcuts, for our own window and for pages in full mode, which see keys first.

use eframe::egui::{Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    NewPrivateTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    Tab(usize),
    LastTab,
    Address,
    Reload,
    Back,
    Forward,
    Find,
    Reader,
    Bookmark,
    Bookmarks,
    History,
    Downloads,
    Settings,
    Addons,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleMode,
}

const MAC: bool = cfg!(target_os = "macos");

pub struct Shortcut {
    pub modifiers: Modifiers,
    pub key: Key,
    pub action: Action,
}

pub fn all() -> Vec<Shortcut> {
    use Action::*;
    let main = Modifiers::COMMAND;
    let shift = Modifiers::COMMAND | Modifiers::SHIFT;
    let mut list = vec![
        (main, Key::T, NewTab),
        (shift, Key::N, NewPrivateTab),
        (main, Key::W, CloseTab),
        (shift, Key::T, ReopenTab),
        (Modifiers::CTRL, Key::Tab, NextTab),
        (Modifiers::CTRL | Modifiers::SHIFT, Key::Tab, PreviousTab),
        (main, Key::L, Address),
        (main, Key::R, Reload),
        (Modifiers::NONE, Key::F5, Reload),
        (main, Key::F, Find),
        (main, Key::D, Bookmark),
        (main | Modifiers::ALT, Key::R, Reader),
        (shift, Key::O, Bookmarks),
        (if MAC { main } else { Modifiers::CTRL }, if MAC { Key::Y } else { Key::H }, History),
        (if MAC { shift } else { main }, Key::J, Downloads),
        (main, Key::Comma, Settings),
        (shift, Key::A, Addons),
        (main, Key::Plus, ZoomIn),
        (main, Key::Equals, ZoomIn),
        (main, Key::Minus, ZoomOut),
        (main, Key::Num0, ZoomReset),
        (shift, Key::M, ToggleMode),
        (main, Key::Num9, LastTab),
    ];
    if MAC {
        list.extend([(main, Key::OpenBracket, Back), (main, Key::CloseBracket, Forward)]);
    } else {
        list.extend([(Modifiers::ALT, Key::ArrowLeft, Back), (Modifiers::ALT, Key::ArrowRight, Forward)]);
    }
    for (i, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8].into_iter().enumerate() {
        list.push((main, key, Tab(i)));
    }
    list.into_iter().map(|(modifiers, key, action)| Shortcut { modifiers, key, action }).collect()
}

impl Shortcut {
    pub fn matches(&self, key: Key, modifiers: Modifiers) -> bool {
        // Many keyboards need Shift to type a plus.
        let shift = modifiers.shift == self.modifiers.shift || key == Key::Plus;
        key == self.key && shift && modifiers.matches_logically(self.modifiers)
    }

    /// The form the script in full-mode pages compares keys with, such as `ctrl+shift+KeyT`.
    pub fn page_name(&self) -> String {
        let mut name = String::new();
        let main = self.modifiers.command;
        if (main && !MAC) || (self.modifiers.ctrl && !(main && MAC)) {
            name += "ctrl+";
        }
        if self.modifiers.alt {
            name += "alt+";
        }
        if self.modifiers.shift {
            name += "shift+";
        }
        if main && MAC {
            name += "meta+";
        }
        let key = self.key.name();
        name + &match self.key {
            Key::Comma => "Comma".to_string(),
            Key::Plus => "NumpadAdd".into(),
            Key::Equals => "Equal".into(),
            Key::Minus => "Minus".into(),
            Key::OpenBracket => "BracketLeft".into(),
            Key::CloseBracket => "BracketRight".into(),
            Key::ArrowLeft => "ArrowLeft".into(),
            Key::ArrowRight => "ArrowRight".into(),
            Key::Tab | Key::F5 => key.into(),
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => format!("Digit{key}"),
            _ => format!("Key{key}"),
        }
    }
}

/// Finds the action for a name made by a full-mode page.
pub fn by_page_name(name: &str) -> Option<Action> {
    all().into_iter().find(|s| s.page_name() == name).map(|s| s.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names_are_unique_and_round_trip() {
        let mut names: Vec<_> = all().iter().map(Shortcut::page_name).collect();
        for s in all() {
            assert_eq!(by_page_name(&s.page_name()), Some(s.action));
        }
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn extra_shift_is_another_shortcut() {
        let find = |key, m| all().into_iter().find(|s| s.matches(key, m)).map(|s| s.action);
        assert_eq!(find(Key::T, Modifiers::COMMAND), Some(Action::NewTab));
        assert_eq!(find(Key::T, Modifiers::COMMAND | Modifiers::SHIFT), Some(Action::ReopenTab));
        assert_eq!(find(Key::Plus, Modifiers::COMMAND | Modifiers::SHIFT), Some(Action::ZoomIn));
        assert_eq!(find(Key::T, Modifiers::NONE), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn names_match_what_pages_send() {
        assert_eq!(by_page_name("ctrl+KeyT"), Some(Action::NewTab));
        assert_eq!(by_page_name("ctrl+shift+KeyT"), Some(Action::ReopenTab));
        assert_eq!(by_page_name("ctrl+Digit1"), Some(Action::Tab(0)));
        assert_eq!(by_page_name("alt+ArrowLeft"), Some(Action::Back));
        assert_eq!(by_page_name("ctrl+Tab"), Some(Action::NextTab));
    }
}
