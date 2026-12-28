use super::{Hear, Plan, Said};
use block2::{DynBlock, RcBlock};
use extensions::{Kind, Rules};
use objc2::{define_class, msg_send, rc::Retained, runtime::{AnyObject, ProtocolObject}, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKScriptMessage, WKScriptMessageHandlerWithReply, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime,
};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc};
use wry::{WebView, WebViewExtMacOS};

pub const SEND: Option<&str> = Some("(text, addon) => webkit.messageHandlers['addon-' + addon].postMessage(text)");

type Answer = DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>;

struct Listener {
    addon: String,
    kind: Kind,
    tab: Option<u64>,
    hear: Hear,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Listener]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKScriptMessageHandlerWithReply for Handler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:replyHandler:))]
        fn receive(&self, _: &WKUserContentController, message: &WKScriptMessage, answer: &Answer) {
            // SAFETY: messages are read on the main thread.
            let body = unsafe { message.body() };
            let text = body.downcast_ref::<NSString>().map(|s| s.to_string()).unwrap_or_default();
            let Listener { addon, kind, tab, hear } = self.ivars();
            let answer = answer.copy();
            let respond = Box::new(move |text: &str| {
                let text = NSString::from_str(text);
                answer.call((Retained::as_ptr(&text) as *mut AnyObject, std::ptr::null_mut()));
            });
            hear(Said { addon: addon.clone(), kind: *kind, tab: *tab, text, context: None, respond });
        }
    }
);

fn world_named(name: &str, main: MainThreadMarker) -> Retained<WKContentWorld> {
    // SAFETY: called on the main thread.
    unsafe { WKContentWorld::worldWithName(&NSString::from_str(name), main) }
}

pub fn start(plan: Plan, view: &WebView, url: &str) {
    let Plan { tab, own, worlds, scripts, hear, .. } = plan;
    let Some(main) = MainThreadMarker::new() else { return };
    let manager = view.manager();
    let listen = |addon: &str, kind, world: &WKContentWorld| {
        let handler = Handler::alloc(main).set_ivars(Listener { addon: addon.into(), kind, tab, hear: Rc::clone(&hear) });
        // SAFETY: the plain initialiser of NSObject.
        let handler: Retained<Handler> = unsafe { msg_send![super(handler), init] };
        let name = NSString::from_str(&format!("addon-{addon}"));
        // SAFETY: each name is added once per view.
        unsafe { manager.addScriptMessageHandlerWithReply_contentWorld_name(ProtocolObject::from_ref(&*handler), world, &name) };
    };
    // SAFETY: all of this runs on the main thread, before the view loads anything.
    unsafe {
        let page_world = WKContentWorld::pageWorld(main);
        if let Some((addon, kind)) = &own {
            listen(addon, *kind, &page_world);
        }
        for (addon, world) in &worlds {
            listen(addon, Kind::Content, &world_named(world, main));
        }
        for s in &scripts {
            let world = s.world.as_ref().map_or_else(|| page_world.clone(), |w| world_named(w, main));
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(main),
                &NSString::from_str(&s.source),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
                &world,
            );
            manager.addUserScript(&script);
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
    let Some(main) = MainThreadMarker::new() else { return };
    // SAFETY: called on the main thread.
    unsafe {
        let world = world.map_or_else(|| WKContentWorld::pageWorld(main), |w| world_named(w, main));
        view.webview().evaluateJavaScript_inFrame_inContentWorld_completionHandler(&NSString::from_str(script), None, &world, None);
    }
}

/// Rules that keep pages from loading ads and trackers. Compiled once, then shared by all pages.
pub struct Blocker {
    folder: PathBuf,
    lists: Vec<List>,
}

struct List {
    addon: String,
    private: bool,
    text: String,
    state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
    ready: Option<Retained<WKContentRuleList>>,
    /// Views that were opened while the rules were still being compiled.
    waiting: Vec<Retained<WKUserContentController>>,
}

impl Blocker {
    pub fn new(folder: &Path) -> Self {
        let _ = std::fs::create_dir_all(folder);
        Self { folder: folder.into(), lists: Vec::new() }
    }

    /// Takes new rules. Open views keep the old ones until [`Blocker::apply`].
    pub fn set(&mut self, rules: &[Rules]) {
        let mut old = std::mem::take(&mut self.lists);
        for r in rules {
            let text = extensions::webkit(&r.list);
            if let Some(i) = old.iter().position(|l| l.addon == r.addon && l.text == text) {
                self.lists.push(List { private: r.private, ..old.swap_remove(i) });
                continue;
            }
            let state = Rc::default();
            self.compile(&r.addon, &text, &state);
            self.lists.push(List { addon: r.addon.clone(), private: r.private, text, state });
        }
        for l in old {
            // Nobody wants these any more, not even when they are ready.
            l.state.borrow_mut().waiting.clear();
        }
    }

    fn compile(&self, name: &str, text: &str, state: &Rc<RefCell<State>>) {
        let Some(main) = MainThreadMarker::new() else { return };
        let place = NSURL::fileURLWithPath(&NSString::from_str(&self.folder.to_string_lossy()));
        let slot = Rc::clone(state);
        let done = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
            // SAFETY: WebKit passes valid objects or null.
            unsafe {
                if let Some(e) = error.as_ref() {
                    eprintln!("An extension's blocking rules don't work: {e}");
                }
                let mut state = slot.borrow_mut();
                state.ready = Retained::retain(list);
                let waiting = std::mem::take(&mut state.waiting);
                if let Some(list) = &state.ready {
                    waiting.iter().for_each(|m| m.addContentRuleList(list));
                }
            }
        });
        // SAFETY: called on the main thread, where the answer comes too.
        unsafe {
            if let Some(store) = WKContentRuleListStore::storeWithURL(Some(&place), main) {
                store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                    Some(&NSString::from_str(name)),
                    Some(&NSString::from_str(text)),
                    Some(&done),
                );
            }
        }
    }

    /// Makes a view follow the rules. The page's address makes no difference here.
    pub fn apply(&self, view: &WebView, private: bool, _: &str) {
        let manager = view.manager();
        // SAFETY: called on the main thread.
        unsafe {
            manager.removeAllContentRuleLists();
            for l in self.lists.iter().filter(|l| l.private || !private) {
                let mut state = l.state.borrow_mut();
                match &state.ready {
                    Some(list) => manager.addContentRuleList(list),
                    None => state.waiting.push(manager.clone()),
                }
            }
        }
    }
}
