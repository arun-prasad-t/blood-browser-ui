use super::{Plan, Said};
use extensions::Rules;
use gtk::{
    gio,
    glib::{self, translate::{from_glib_none, IntoGlib, ToGlibPtr}},
};
use javascriptcore_rs_sys::JSCValue;
use javascriptcore::{Context, Value, ValueExt};
use std::{cell::RefCell, ffi::CString, path::Path, ptr, rc::Rc};
use webkit2gtk::{
    ffi,
    UserContentInjectedFrames, UserContentManager, UserContentManagerExt, UserScript, UserScriptInjectionTime, SettingsExt, WebViewExt,
};
use wry::{WebView, WebViewExtUnix};

pub const SEND: Option<&str> = Some("(text, addon) => webkit.messageHandlers['addon-' + addon].postMessage(text)");

struct Responder {
    reply: *mut ffi::WebKitScriptMessageReply,
    context: Context,
}

impl Responder {
    fn respond(self, text: &str) {
        let value = Value::new_string(&self.context, Some(text));
        // SAFETY: we hold a reference to `reply` until we are dropped.
        unsafe { ffi::webkit_script_message_reply_return_value(self.reply, value.to_glib_none().0) };
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        // SAFETY: matches the reference taken in `on_message`.
        unsafe { ffi::webkit_script_message_reply_unref(self.reply) };
    }
}

type Handler = Box<dyn Fn(String, Responder)>;

unsafe extern "C" fn on_message(
    _: *mut ffi::WebKitUserContentManager,
    value: *mut JSCValue,
    reply: *mut ffi::WebKitScriptMessageReply,
    handler: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // SAFETY: WebKit passes valid objects, and `handler` lives as long as the connection.
    unsafe {
        let value: Value = from_glib_none(value);
        let Some(context) = value.context() else { return false.into_glib() };
        ffi::webkit_script_message_reply_ref(reply);
        let handler = &*(handler as *const Handler);
        handler(value.to_string(), Responder { reply, context });
    }
    true.into_glib()
}

fn listen(manager: &UserContentManager, addon: &str, world: Option<&str>, handler: Handler) {
    let name = format!("addon-{addon}");
    let signal = CString::new(format!("script-message-with-reply-received::{name}")).expect("no zero in a name");
    // SAFETY: the signal has the signature of `on_message`, and `connect_raw` frees the handler.
    unsafe {
        let run = on_message as unsafe extern "C" fn(_, _, _, _) -> _;
        let object: *mut ffi::WebKitUserContentManager = manager.to_glib_none().0;
        #[allow(clippy::missing_transmute_annotations)]
        glib::signal::connect_raw(object.cast(), signal.as_ptr(), Some(std::mem::transmute(run as *const ())), Box::into_raw(Box::new(handler)));
    }
    manager.register_script_message_handler_with_reply(&name, world);
}

pub fn start(plan: Plan, view: &WebView, url: &str) {
    let Plan { tab, own, worlds, scripts, hear, .. } = plan;
    if std::env::var_os("ADDON_LOG").is_some() {
        if let Some(settings) = WebViewExt::settings(&view.webview()) {
            settings.set_enable_write_console_messages_to_stdout(true);
        }
    }
    if let Some(manager) = view.webview().user_content_manager() {
        let speak = |addon: &str, kind| -> Handler {
            let (addon, hear) = (addon.to_string(), Rc::clone(&hear));
            Box::new(move |text, respond| hear(Said { addon: addon.clone(), kind, tab, text, context: None, respond: Box::new(move |t| respond.respond(t)) }))
        };
        if let Some((addon, kind)) = &own {
            listen(&manager, addon, None, speak(addon, *kind));
        }
        for (addon, world) in &worlds {
            listen(&manager, addon, Some(world), speak(addon, extensions::Kind::Content));
        }
        for s in &scripts {
            let (frames, time) = (UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start);
            let script = match &s.world {
                Some(world) => UserScript::for_world(&s.source, frames, time, world, &[], &[]),
                None => UserScript::new(&s.source, frames, time, &[], &[]),
            };
            manager.add_script(&script);
        }
    }
    let _ = view.load_url(url);
}

/// This engine isn't behind DevTools.
pub fn door(_: &WebView) -> Option<Box<dyn Fn(&str, serde_json::Value)>> {
    None
}

/// Runs a script in the main frame of the current page.
pub fn run(view: &WebView, world: Option<&str>, script: &str) {
    view.webview().evaluate_javascript(script, world, None, gio::Cancellable::NONE, |result| {
        if let Err(e) = result {
            // A function or promise as the last value can't be handed over, which is fine.
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("script: {e}");
            }
        }
    });
}

/// Rules that keep pages from loading ads and trackers. Compiled once, then shared by all pages.
pub struct Blocker {
    store: Option<*mut ffi::WebKitUserContentFilterStore>,
    lists: Vec<List>,
}

struct List {
    addon: String,
    private: bool,
    text: String,
    state: Rc<RefCell<State>>,
}

enum State {
    /// Still being compiled. Holds the views that wait for them.
    Waiting(Vec<UserContentManager>),
    Ready(*mut ffi::WebKitUserContentFilter),
}

impl Drop for State {
    fn drop(&mut self) {
        if let Self::Ready(filter) = self {
            // SAFETY: matches the reference from `saved`. Views hold their own.
            unsafe { ffi::webkit_user_content_filter_unref(*filter) };
        }
    }
}

fn add(manager: &UserContentManager, filter: *mut ffi::WebKitUserContentFilter) {
    // SAFETY: the filter lives as long as its `State`.
    unsafe { ffi::webkit_user_content_manager_add_filter(manager.to_glib_none().0, filter) };
}

impl Blocker {
    pub fn new(folder: &Path) -> Self {
        let folder = CString::new(folder.to_string_lossy().as_bytes()).ok();
        // SAFETY: makes a new object, which lives as long as the app.
        let store = folder.map(|f| unsafe { ffi::webkit_user_content_filter_store_new(f.as_ptr()) });
        Self { store, lists: Vec::new() }
    }

    /// Takes new rules. Open views keep the old ones until [`Blocker::apply`].
    pub fn set(&mut self, rules: &[Rules]) {
        let Some(store) = self.store else { return };
        let mut old = std::mem::take(&mut self.lists);
        for r in rules {
            let text = extensions::webkit(&r.list);
            if let Some(i) = old.iter().position(|l| l.addon == r.addon && l.text == text) {
                self.lists.push(List { private: r.private, ..old.swap_remove(i) });
                continue;
            }
            let state = Rc::new(RefCell::new(State::Waiting(Vec::new())));
            let done = Box::into_raw(Box::new(Rc::clone(&state)));
            let bytes = glib::Bytes::from(text.as_bytes());
            let Ok(name) = CString::new(r.addon.as_str()) else { continue };
            // SAFETY: the store outlives the call, WebKit keeps what else it needs, and `saved` takes `done` back.
            unsafe { ffi::webkit_user_content_filter_store_save(store, name.as_ptr(), bytes.to_glib_none().0, ptr::null_mut(), Some(saved), done.cast()) };
            self.lists.push(List { addon: r.addon.clone(), private: r.private, text, state });
        }
        for l in old {
            // Nobody wants these any more, not even when they are ready.
            if let State::Waiting(managers) = &mut *l.state.borrow_mut() {
                managers.clear();
            }
        }
    }

    /// Makes a view follow the rules. The page's address makes no difference here.
    pub fn apply(&self, view: &WebView, private: bool, _: &str) {
        let Some(manager) = view.webview().user_content_manager() else { return };
        // SAFETY: called with a live object.
        unsafe { ffi::webkit_user_content_manager_remove_all_filters(manager.to_glib_none().0) };
        for l in self.lists.iter().filter(|l| l.private || !private) {
            match &mut *l.state.borrow_mut() {
                State::Waiting(managers) => managers.push(manager.clone()),
                State::Ready(filter) => add(&manager, *filter),
            }
        }
    }
}

unsafe extern "C" fn saved(store: *mut glib::gobject_ffi::GObject, result: *mut gio::ffi::GAsyncResult, done: glib::ffi::gpointer) {
    // SAFETY: called once, with the pointer from `Blocker::set`.
    unsafe {
        let done = Box::from_raw(done as *mut Rc<RefCell<State>>);
        let mut error = ptr::null_mut();
        let filter = ffi::webkit_user_content_filter_store_save_finish(store.cast(), result, &mut error);
        if error.is_null() {
            let old = done.replace(State::Ready(filter));
            if let State::Waiting(managers) = &old {
                managers.iter().for_each(|m| add(m, filter));
            }
        } else {
            eprintln!("An extension's blocking rules don't work: {}", glib::translate::from_glib_full::<_, glib::Error>(error));
        }
    }
}
