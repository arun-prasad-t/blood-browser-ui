//! Bloodkite for Linux, macOS and Windows.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod addons;
mod app;
mod bridge;
mod fast;
mod full;
mod http;
mod memory;
mod shortcuts;
mod smoke;
mod tab;
mod theme;
mod ui;

use app::App;
use bloodkite_core::Store;
use smoke::Smoke;
use eframe::egui::{self, vec2, ViewportBuilder};
use std::{
    fs::{self, File, TryLockError},
    path::PathBuf,
};

const NAME: &str = "Bloodkite";

struct Window {
    app: App,
    smoke: Option<Smoke>,
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.app.logic(ctx);
        if let Some(smoke) = &mut self.smoke {
            smoke.step(&mut self.app, ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.draw(ui);
        self.app.settle(ui.ctx(), frame);
    }

    #[cfg(not(windows))]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.app.quit();
    }

    #[cfg(windows)]
    fn on_exit(&mut self) {
        self.app.quit();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        self.app.colors.frame.to_normalized_gamma_f32()
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| ".".into())
}

/// The folder for everything the browser keeps. It has the name of the first test builds, so that
/// their tabs and bookmarks are still found.
fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BLOODKITE_DATA") {
        return dir.into();
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        Some(home().join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
    };
    base.unwrap_or_else(|| home().join(".local/share")).join("light-browser")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut addresses: Vec<String> = std::env::args().skip(1).collect();
    let smoke = if addresses.first().is_some_and(|a| a == "--smoke") {
        addresses.clear();
        Some(Smoke::new()?)
    } else {
        None
    };
    // `--try-addons PAGE FILE...` adds the files without asking, in a new profile, for tests.
    let trying = addresses.first().is_some_and(|a| a == "--try-addons");
    let addons = if trying { addresses.split_off(addresses.len().min(2)) } else { Vec::new() };
    if trying {
        addresses.remove(0);
    }
    let folder = match smoke.is_some() || trying {
        true => std::env::temp_dir().join(format!("bloodkite-smoke-{}", std::process::id())),
        false => data_dir(),
    };
    let mut store = Store::open(folder)?;
    if trying {
        // Ours would hide what theirs do.
        store.settings.block_ads = false;
    }
    if trying && std::env::var_os("TRY_FAST").is_some() {
        store.settings.default_engine = bloodkite_core::EngineKind::Fast;
    }
    let lock = File::create(store.dir().join("lock"))?;
    if let Err(TryLockError::WouldBlock) = lock.try_lock() {
        // Already running. That window picks this file up.
        fs::write(store.dir().join("open"), addresses.join("\n"))?;
        return Ok(());
    }
    let _ = fs::remove_file(store.dir().join("open"));
    let downloads = home().join("Downloads");
    fs::create_dir_all(&downloads)?;

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(NAME)
            .with_app_id("bloodkite")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))?)
            .with_inner_size(vec2(1280.0, 800.0))
            .with_min_inner_size(vec2(640.0, 420.0)),
        #[cfg(not(windows))]
        renderer: eframe::Renderer::Glow,
        #[cfg(windows)]
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let create: eframe::AppCreator = Box::new(move |cc| {
        let mut app = App::new(&cc.egui_ctx, store, downloads, addresses)?;
        for file in addons {
            app.addons.offer_file(file.as_ref());
            app.addons.answer(true);
        }
        Ok(Box::new(Window { app, smoke }))
    });
    run(options, create)?;
    drop(lock);
    Ok(())
}

/// GTK, which WebKitGTK needs, and our window each have an event loop, so they take turns.
#[cfg(target_os = "linux")]
fn run(options: eframe::NativeOptions, create: eframe::AppCreator) -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use winit::platform::x11::{register_xlib_error_hook, EventLoopBuilderExtX11};
    // Pages can only be placed inside our window under X11, which every Wayland desktop also offers.
    std::env::set_var("GDK_BACKEND", "x11");
    gtk::init()?;
    let mut events = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().with_x11().build()?;
    // winit receives the X errors of the whole process and panics on its next call after one.
    // WebKit causes harmless ones, for example while a page's window goes away.
    register_xlib_error_hook(Box::new(|_, _| true));
    let mut app = eframe::create_native(NAME, options, create, &events);
    let mut busy = Instant::now();
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
            busy = Instant::now();
        }
        // Our own window's events end the wait early, but those of a page in full mode don't.
        let wait = match full::OPEN_VIEWS.load(std::sync::atomic::Ordering::Relaxed) {
            0 => 200,
            _ if busy.elapsed() < Duration::from_secs(1) => 6,
            _ => 24,
        };
        if let eframe::EframePumpStatus::Exit(code) = app.pump_eframe_app(&mut events, Some(Duration::from_millis(wait))) {
            // Let WebKit write its cookies before the process ends.
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            return if code == 0 { Ok(()) } else { Err(format!("The window closed with code {code}").into()) };
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn run(options: eframe::NativeOptions, create: eframe::AppCreator) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    let create: eframe::AppCreator = Box::new(move |cc| {
        edit_menu()?;
        create(cc)
    });
    Ok(eframe::run_native(NAME, options, create)?)
}

/// On macOS, copy and paste in web pages come from the menu bar.
#[cfg(target_os = "macos")]
fn edit_menu() -> Result<(), muda::Error> {
    use muda::{Menu, PredefinedMenuItem as Item, Submenu};
    let app = Submenu::with_items(NAME, true, &[&Item::hide(None), &Item::separator(), &Item::quit(None)])?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[&Item::undo(None), &Item::redo(None), &Item::separator(), &Item::cut(None), &Item::copy(None), &Item::paste(None), &Item::select_all(None)],
    )?;
    let menu = Menu::with_items(&[&app, &edit])?;
    menu.init_for_nsapp();
    std::mem::forget(menu);
    Ok(())
}
