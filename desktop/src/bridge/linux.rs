use super::{Plan, Said};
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

pub const SEND: &str = "(text, addon) => webkit.messageHandlers['addon-' + addon].postMessage(text)";

pub struct Responder {
    reply: *mut ffi::WebKitScriptMessageReply,
    context: Context,
}

impl Responder {
    pub fn respond(self, text: &str) {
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
    let Plan { tab, own, worlds, scripts, hear } = plan;
    if std::env::var_os("ADDON_LOG").is_some() {
        if let Some(settings) = WebViewExt::settings(&view.webview()) {
            settings.set_enable_write_console_messages_to_stdout(true);
        }
    }
    if let Some(manager) = view.webview().user_content_manager() {
        let speak = |addon: &str, kind| -> Handler {
            let (addon, hear) = (addon.to_string(), Rc::clone(&hear));
            Box::new(move |text, respond| hear(Said { addon: addon.clone(), kind, tab, text, respond }))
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
#[derive(Clone, Default)]
pub struct Blocker(Rc<RefCell<Rules>>);

enum Rules {
    /// Still being compiled. Holds the views that wait for them.
    Waiting(Vec<UserContentManager>),
    Ready(*mut ffi::WebKitUserContentFilter),
}

impl Default for Rules {
    fn default() -> Self {
        Self::Waiting(Vec::new())
    }
}

fn add(manager: &UserContentManager, filter: *mut ffi::WebKitUserContentFilter) {
    // SAFETY: the filter is never freed.
    unsafe { ffi::webkit_user_content_manager_add_filter(manager.to_glib_none().0, filter) };
}

impl Blocker {
    pub fn new(rules: &str, _: Vec<String>, folder: &Path) -> Self {
        let blocker = Self::default();
        let Ok(folder) = CString::new(folder.to_string_lossy().as_bytes()) else { return blocker };
        let bytes = glib::Bytes::from(rules.as_bytes());
        let done = Box::into_raw(Box::new(blocker.0.clone()));
        // SAFETY: the store and the bytes outlive the call, and `saved` takes `done` back.
        unsafe {
            let store = ffi::webkit_user_content_filter_store_new(folder.as_ptr());
            ffi::webkit_user_content_filter_store_save(store, c"block".as_ptr(), bytes.to_glib_none().0, ptr::null_mut(), Some(saved), done.cast());
            glib::gobject_ffi::g_object_unref(store.cast());
        }
        blocker
    }
}

unsafe extern "C" fn saved(store: *mut glib::gobject_ffi::GObject, result: *mut gio::ffi::GAsyncResult, done: glib::ffi::gpointer) {
    // SAFETY: called once, with the pointer from `Blocker::new`.
    unsafe {
        let done = Box::from_raw(done as *mut Rc<RefCell<Rules>>);
        let mut error = ptr::null_mut();
        let filter = ffi::webkit_user_content_filter_store_save_finish(store.cast(), result, &mut error);
        if error.is_null() {
            if let Rules::Waiting(managers) = done.replace(Rules::Ready(filter)) {
                managers.iter().for_each(|m| add(m, filter));
            }
        } else {
            eprintln!("The ad blocker's rules don't work: {}", glib::translate::from_glib_full::<_, glib::Error>(error));
        }
    }
}

pub fn block(view: &WebView, blocker: &Blocker) {
    let Some(manager) = view.webview().user_content_manager() else { return };
    match &mut *blocker.0.borrow_mut() {
        Rules::Waiting(managers) => managers.push(manager),
        Rules::Ready(filter) => add(&manager, *filter),
    }
}
