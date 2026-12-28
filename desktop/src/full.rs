//! Pages in full mode: a view of the system's own web engine, placed over our window.

use crate::{
    addons::{Addons, ORIGIN},
    shortcuts,
    theme::Palette,
};
use blood_engine::{free_path, safe_name, Cookie};
use eframe::egui;
use std::{
    hash::{BuildHasher, RandomState},
    path::{Path, PathBuf},
    sync::{atomic::AtomicUsize, mpsc::Sender},
};
use wry::{
    dpi::{PhysicalPosition, PhysicalSize},
    raw_window_handle::HasWindowHandle,
    NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder,
};

pub type TabId = u64;

/// How many pages are awake in full mode.
pub static OPEN_VIEWS: AtomicUsize = AtomicUsize::new(0);

pub enum FullEvent {
    Loading { tab: TabId, on: bool },
    Title { tab: TabId, title: String },
    NewTab { tab: TabId, url: String },
    Shortcut(shortcuts::Action),
    Scrolled { tab: TabId, y: f64 },
    Pressed,
    /// The address changed without a load.
    Moved { tab: TabId },
    Typed { tab: TabId },
    Playing { tab: TabId, on: bool },
    Found { tab: TabId, current: u32, total: u32 },
    DownloadStarted { tab: TabId, url: String, path: PathBuf, private: bool },
    DownloadDone { url: String, ok: bool },
    /// Reader view came or went. `None` if the page has no article.
    Reader { tab: TabId, on: Option<bool> },
}

#[derive(Clone)]
pub struct Events {
    pub sender: Sender<FullEvent>,
    pub ctx: egui::Context,
}

impl Events {
    fn send(&self, event: FullEvent) {
        let _ = self.sender.send(event);
        self.ctx.request_repaint();
    }
}

const SCRIPT: &str = include_str!("full.js");

/// A secret that page scripts can't see, so that they can't imitate our own messages.
fn token() -> String {
    (0..2).map(|_| format!("{:016x}", RandomState::new().hash_one(0))).collect()
}

/// `r` in device pixels.
pub fn rect(r: egui::Rect, pixels_per_point: f32) -> Rect {
    let r = r * pixels_per_point;
    Rect {
        position: PhysicalPosition::new(r.min.x.round() as i32, r.min.y.round() as i32).into(),
        size: PhysicalSize::new(r.width().round().max(1.0) as u32, r.height().round().max(1.0) as u32).into(),
    }
}

pub struct Setup<'a> {
    pub tab: TabId,
    pub url: &'a str,
    pub private: bool,
    pub bounds: Rect,
    pub scroll: f64,
    pub downloads: &'a Path,
    pub addons: &'a Addons,
    /// The add-on whose own page this is.
    pub own: Option<String>,
    /// From the fast page that this one takes the place of.
    pub cookies: &'a [Cookie],
}

pub fn open(window: &impl HasWindowHandle, context: &mut WebContext, events: &Events, setup: Setup) -> wry::Result<WebView> {
    let Setup { tab, private, .. } = setup;
    let token = token();
    let keys: Vec<_> = shortcuts::all().iter().map(shortcuts::Shortcut::page_name).collect();
    let script = SCRIPT
        .replace("$TOKEN", &serde_json::to_string(&token).expect("text"))
        .replace("$KEYS", &serde_json::to_string(&keys).expect("text"))
        .replace("$URL", &serde_json::to_string(setup.url).expect("text"))
        .replace("$SCROLL", &format!("{:.0}", setup.scroll));
    let folder = setup.downloads.to_path_buf();
    let on = |make: fn(TabId, String) -> FullEvent| {
        let events = events.clone();
        move |text: String| events.send(make(tab, text))
    };
    let title = on(|tab, title| FullEvent::Title { tab, title });
    let popup = events.clone();
    let load = events.clone();
    let message = events.clone();
    let started = events.clone();
    let done = events.clone();
    // On Linux a scheme belongs to the context, and each private view has a new one.
    let scheme_known = cfg!(target_os = "linux") && !private && context.is_custom_protocol_registered(extensions::SCHEME);
    let id = setup.own.as_ref().map_or("tab".to_string(), |addon| format!("page {addon}"));
    let mut builder = if cfg!(target_os = "linux") && private { WebViewBuilder::new() } else { WebViewBuilder::new_with_web_context(context) };
    if !scheme_known {
        builder = setup.addons.serve(builder);
    }
    if let Some(addon) = &setup.own {
        // This view gives its page the add-on's rights, so nothing else may load in it.
        let (base, events) = (format!("{ORIGIN}{addon}/"), events.clone());
        builder = builder.with_navigation_handler(move |url| {
            let own = url.starts_with(&base) || url == "about:blank";
            if !own && url.starts_with("http") {
                events.send(FullEvent::NewTab { tab, url });
            }
            own
        });
    }
    #[allow(unused_mut)]
    let mut builder = builder
        .with_id(&id)
        .with_bounds(setup.bounds)
        .with_incognito(private)
        .with_clipboard(true)
        .with_accept_first_mouse(true)
        .with_back_forward_navigation_gestures(true)
        .with_initialization_script_for_main_only(script, true)
        .with_document_title_changed_handler(title)
        .with_on_page_load_handler(move |event, _| load.send(FullEvent::Loading { tab, on: matches!(event, PageLoadEvent::Started) }))
        .with_new_window_req_handler(move |url, features| {
            // Small sign-in windows talk to the page that opened them, so they must stay real windows.
            if features.size.is_some() {
                return NewWindowResponse::Allow;
            }
            popup.send(FullEvent::NewTab { tab, url });
            NewWindowResponse::Deny
        })
        .with_ipc_handler(move |request| {
            let Some(rest) = request.body().strip_prefix(token.as_str()) else { return };
            let mut parts = rest.splitn(2, ':');
            let (kind, data) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            match kind {
                "key" => {
                    if let Some(action) = shortcuts::by_page_name(data) {
                        message.send(FullEvent::Shortcut(action));
                    }
                }
                "scroll" => {
                    if let Ok(y) = data.parse() {
                        message.send(FullEvent::Scrolled { tab, y });
                    }
                }
                "press" => message.send(FullEvent::Pressed),
                "moved" => message.send(FullEvent::Moved { tab }),
                "typed" => message.send(FullEvent::Typed { tab }),
                "playing" => message.send(FullEvent::Playing { tab, on: data == "1" }),
                "found" => {
                    if let Some((current, total)) = data.split_once('/') {
                        let (current, total) = (current.parse().unwrap_or(0), total.parse().unwrap_or(0));
                        message.send(FullEvent::Found { tab, current, total });
                    }
                }
                _ => {}
            }
        })
        .with_download_started_handler(move |url, path| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            *path = free_path(&folder.join(safe_name(&name)));
            started.send(FullEvent::DownloadStarted { tab, url, path: path.clone(), private });
            true
        })
        .with_download_completed_handler(move |url, _, ok| done.send(FullEvent::DownloadDone { url, ok }));
    #[cfg(target_os = "macos")]
    {
        // Without Safari's name in it, some sites say that the browser is too old.
        builder = builder.with_user_agent(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Safari/605.1.15",
        );
    }
    let view = builder.build_as_child(window)?;
    setup.addons.block(&view, private, setup.url);
    if !setup.cookies.is_empty() {
        carry(&view, setup.url, setup.cookies);
    }
    setup.addons.plan(&view, tab, setup.own, private).start(&view, setup.url);
    Ok(view)
}

/// Gives the view a fast page's cookies, so that a basket or a session outlives the switch. A site that
/// full mode already knows keeps its own: those may hold a sign-in.
fn carry(view: &WebView, url: &str, cookies: &[Cookie]) {
    use wry::cookie::{time::OffsetDateTime, SameSite};
    // On a Mac the library compares whole host names, so it would miss a sign-in kept for all of a domain.
    let known = if cfg!(target_os = "macos") {
        let host = crate::addons::host_of(url);
        view.cookies().map(|all| all.iter().any(|c| c.domain().is_some_and(|d| covers(d, &host))))
    } else {
        view.cookies_for_url(url).map(|known| !known.is_empty())
    };
    if known.unwrap_or(true) {
        return;
    }
    // A Mac refuses a cookie without these, and the library then ends the whole app.
    for c in cookies.iter().filter(|c| !c.name.is_empty() && !c.domain.is_empty() && c.path.starts_with('/')) {
        // The library takes one leading dot away, and without any the cookie wouldn't reach subdomains.
        let domain = if c.domain.starts_with('.') { format!(".{}", c.domain) } else { c.domain.clone() };
        let mut cookie = wry::cookie::Cookie::build((c.name.clone(), c.value.clone())).domain(domain).path(c.path.clone());
        // Left out when they are off: a Mac may take the mere presence of these for a yes.
        if c.http_only {
            cookie = cookie.http_only(true);
        }
        if c.secure {
            cookie = cookie.secure(true);
        }
        if let Some(at) = c.expires.and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok()) {
            cookie = cookie.expires(at);
        }
        cookie = match c.same_site.as_deref() {
            Some("Strict") => cookie.same_site(SameSite::Strict),
            Some("None") => cookie.same_site(SameSite::None),
            _ => cookie.same_site(SameSite::Lax),
        };
        // On a Mac each may wait for up to a second, so one that gets no answer is the last.
        if view.set_cookie(&cookie.build()).is_err() && cfg!(target_os = "macos") {
            return;
        }
    }
}

/// Whether a cookie for `domain` may go to `host`.
fn covers(domain: &str, host: &str) -> bool {
    let domain = domain.trim_start_matches('.');
    host == domain || host.strip_suffix(domain).is_some_and(|rest| !domain.is_empty() && rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cookie_covers_its_domain_and_what_is_below() {
        assert!(super::covers(".shop.example", "shop.example"));
        assert!(super::covers("shop.example", "www.shop.example"));
        assert!(!super::covers("shop.example", "myshop.example"));
        assert!(!super::covers("www.shop.example", "shop.example"));
        assert!(!super::covers("", "shop.example"));
    }
}

/// Selects a match in the page. The count comes back as [`FullEvent::Found`].
pub fn find(view: &WebView, text: &str, backwards: bool, restart: bool) {
    let text = serde_json::to_string(text).expect("text");
    let _ = view.evaluate_script(&format!(
        "dispatchEvent(new CustomEvent('bloodkite-find', {{ detail: [{text}, {backwards}, {restart}] }}))"
    ));
}

/// Shows or leaves reader view. What happened comes back as [`FullEvent::Reader`].
pub fn reader(view: &WebView, tab: TabId, events: &Events, c: &Palette) {
    let css = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let colors = serde_json::json!({ "surface": css(c.surface), "text": css(c.text), "quiet": css(c.quiet), "line": css(c.line), "accent": css(c.accent) });
    let script = include_str!("reader.js")
        .replace("$COLORS", &colors.to_string())
        .replace("$READABILITY", include_str!("../assets/firefox/Readability.js"));
    let events = events.clone();
    let _ = view.evaluate_script_with_callback(&script, move |answer| {
        let on = match answer.trim_matches('"') {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        events.send(FullEvent::Reader { tab, on });
    });
}

/// Moves the keyboard from the page to our own window.
pub fn focus_window(window: &impl HasWindowHandle, view: &WebView) {
    let _ = view.focus_parent();
    // GTK only knows the page's own window, so X11 has to be told about ours.
    #[cfg(target_os = "linux")]
    if let Ok(wry::raw_window_handle::RawWindowHandle::Xlib(handle)) = window.window_handle().map(|h| h.as_raw()) {
        use gtk::{gdk, glib::{object::Cast, translate::ToGlibPtr}};
        use x11_dl::xlib::{CurrentTime, RevertToParent, Xlib};
        let display = gdk::Display::default().and_then(|d| d.downcast::<gdkx11::X11Display>().ok());
        if let (Some(display), Ok(xlib)) = (display, Xlib::open()) {
            unsafe {
                let raw = gdkx11::ffi::gdk_x11_display_get_xdisplay(display.to_glib_none().0);
                (xlib.XSetInputFocus)(raw.cast(), handle.window, RevertToParent, CurrentTime);
                (xlib.XFlush)(raw.cast());
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = window;
}
