//! Pages in fast mode: finds and runs the Blood program, and passes it keys and pointer events.

use crate::memory::Meter;
use blood_engine::{Engine, Event, Modifiers, MouseButton, Options, PageId};
use bloodkite_core::Blocklist;
use eframe::egui::{self, CursorIcon, Key};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::Ordering, mpsc::Receiver},
};

pub struct Fast {
    pub engine: Engine,
    pub events: Receiver<Event>,
}

impl Fast {
    pub fn start(program: &Path, profile: PathBuf, downloads: PathBuf, block: bool, meter: &Meter, ctx: &egui::Context) -> std::io::Result<Self> {
        let blocked = if block { Blocklist::default().url_patterns() } else { Vec::new() };
        let ctx = ctx.clone();
        let options = Options { program: program.into(), profile, downloads, blocked };
        let (engine, events) = Engine::start(options, move || ctx.request_repaint())?;
        meter.blood.store(engine.process_id(), Ordering::Relaxed);
        Ok(Self { engine, events })
    }
}

/// Where the Blood program is: named by a variable, or next to our own.
pub fn program() -> Option<PathBuf> {
    if cfg!(windows) {
        // Blood 0.1.7 can't yet give each page its own process on Windows.
        return None;
    }
    if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        // Blood is only built for Apple silicon.
        return None;
    }
    let here = std::env::current_exe().ok()?.canonicalize().ok()?;
    let folder = here.parent()?;
    std::env::var_os("BLOOD_BROWSER_BIN")
        .map(PathBuf::from)
        .into_iter()
        .chain([folder.join("blood-browser"), folder.join("../Resources/blood-browser")])
        .find(|p| p.is_file())
}

pub fn cursor(css: &str) -> CursorIcon {
    match css {
        "pointer" => CursorIcon::PointingHand,
        "text" | "vertical-text" => CursorIcon::Text,
        "wait" => CursorIcon::Wait,
        "progress" => CursorIcon::Progress,
        "help" => CursorIcon::Help,
        "move" | "all-scroll" => CursorIcon::Move,
        "grab" => CursorIcon::Grab,
        "grabbing" => CursorIcon::Grabbing,
        "not-allowed" | "no-drop" => CursorIcon::NotAllowed,
        "crosshair" => CursorIcon::Crosshair,
        "zoom-in" => CursorIcon::ZoomIn,
        "zoom-out" => CursorIcon::ZoomOut,
        "col-resize" | "ew-resize" | "e-resize" | "w-resize" => CursorIcon::ResizeHorizontal,
        "row-resize" | "ns-resize" | "n-resize" | "s-resize" => CursorIcon::ResizeVertical,
        "none" => CursorIcon::None,
        _ => CursorIcon::Default,
    }
}

pub fn modifiers(m: egui::Modifiers) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.ctrl, meta: m.mac_cmd, shift: m.shift }
}

pub fn button(b: egui::PointerButton) -> Option<MouseButton> {
    match b {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// Sends a key that types nothing by itself, or one held with Ctrl, Alt or Command.
pub fn press(engine: &Engine, page: PageId, key: Key, m: egui::Modifiers) {
    let held = m.ctrl || m.alt || m.mac_cmd || m.command;
    let (name, code, number, text) = match key {
        Key::Enter => ("Enter", "Enter".to_string(), 13, Some("\r")),
        Key::Tab => ("Tab", "Tab".into(), 9, None),
        Key::Backspace => ("Backspace", "Backspace".into(), 8, None),
        Key::Delete => ("Delete", "Delete".into(), 46, None),
        Key::Insert => ("Insert", "Insert".into(), 45, None),
        Key::Escape => ("Escape", "Escape".into(), 27, None),
        Key::ArrowLeft => ("ArrowLeft", "ArrowLeft".into(), 37, None),
        Key::ArrowUp => ("ArrowUp", "ArrowUp".into(), 38, None),
        Key::ArrowRight => ("ArrowRight", "ArrowRight".into(), 39, None),
        Key::ArrowDown => ("ArrowDown", "ArrowDown".into(), 40, None),
        Key::Home => ("Home", "Home".into(), 36, None),
        Key::End => ("End", "End".into(), 35, None),
        Key::PageUp => ("PageUp", "PageUp".into(), 33, None),
        Key::PageDown => ("PageDown", "PageDown".into(), 34, None),
        _ if held => {
            let name = key.name();
            if name.len() != 1 {
                return;
            }
            let (code, number) = code_of(name.as_bytes()[0] as char);
            let lower = name.to_lowercase();
            return engine.key(page, &lower, &code, number, None, modifiers(m));
        }
        _ => return,
    };
    engine.key(page, name, &code, number, if held { None } else { text }, modifiers(m));
}

/// Types text. Single characters go as key presses, since pages listen for those.
pub fn type_text(engine: &Engine, page: PageId, text: &str, m: egui::Modifiers) {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let (code, number) = code_of(c);
            let held = Modifiers { shift: m.shift, ..Modifiers::default() };
            engine.key(page, text, &code, number, Some(text), held);
        }
        _ => engine.insert_text(page, text),
    }
}

fn code_of(c: char) -> (String, u32) {
    let upper = c.to_ascii_uppercase();
    match upper {
        'A'..='Z' => (format!("Key{upper}"), upper as u32),
        '0'..='9' => (format!("Digit{upper}"), upper as u32),
        ' ' => ("Space".into(), 32),
        _ => (String::new(), 0),
    }
}
