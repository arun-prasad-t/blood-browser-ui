//! `bloodkite --smoke` checks that the engines work on this computer: it loads a page of its
//! own in each mode, looks for a word in it, and ends with exit code 0 or 1.

use crate::{
    app::{App, Do},
    tab::Notice,
};
use bloodkite_core::{EngineKind, SwitchReason};
use eframe::egui;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

const PAGE: &str = "<!doctype html><title>Loading</title><style>body{font:18px sans-serif;margin:40px}</style>\
    <h1>Smoke test</h1><p>One tide, two tides, and a third tide.</p><p id=a></p>\
    <script>document.title='Smoke test';window.fromPage=1;document.body.dataset.sees=typeof browser;
    if(top===window&&location.pathname==='/addon'){const f=document.createElement('iframe');f.src='http://127.0.0.1:'+location.port+'/addon-frame';document.body.append(f)}document.getElementById('a').textContent=navigator.userAgent</script>";

/// A page with something for each of our own extensions to do. It then writes down what happened.
const OURS: &str = r#"<!doctype html><title>Loading</title><style>body{background:#fff;color:#000}</style>
    <script>window.loaded=[]</script><script src="/banner_ads/x.js"></script><script src="/plain.js"></script>
    <p class="ad-banner">Buy</p><p id="shown">Text</p><a href="/next?a=1&fbclid=2">Next</a>
    <div id="cookie-box"><button onclick="window.said='no'">Reject all</button><button onclick="window.said='yes'">Accept all</button></div>
    <script>setTimeout(() => {
      const link = document.querySelector('a'), css = (e) => getComputedStyle(e);
      link.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, composed: true }));
      document.title = ['Ours', loaded.join(), css(document.querySelector('.ad-banner')).display, css(document.querySelector('#shown')).display, window.said,
        link.search, location.search, css(document.documentElement).filter.slice(0, 6)].join(' ');
    }, 1500)</script>"#;
/// Pages that fast mode must leave by itself, and why. The address says what each is.
const MOVES: [(&str, SwitchReason, &str); 10] = [
    ("password", SwitchReason::Password, "<input type=password>"),
    ("video", SwitchReason::Media, "<video controls width=300 height=200></video>"),
    // Players that a look at the page's own elements doesn't find.
    ("component", SwitchReason::Media, "<h1>Film</h1><div id=d></div><script>onload=()=>setTimeout(()=>{d.attachShadow({mode:'open'}).innerHTML='<p><video controls width=300 height=200>'},900)</script>"),
    ("closed", SwitchReason::Media, "<h1>Film</h1><div id=d></div><script>let s=d.attachShadow({mode:'closed'});s.innerHTML='<video width=300 height=200>';setTimeout(()=>s.firstChild.play().catch(()=>{}),900)</script>"),
    ("embed", SwitchReason::Media, "<h1>Film</h1><iframe allow='autoplay; encrypted-media' width=300 height=200 src=/data></iframe>"),
    ("hidden-check", SwitchReason::Check, "<h1>One moment</h1><div style='height:65px'><input type=hidden name=cf-turnstile-response></div>"),
    ("check", SwitchReason::Check, "<h1>Are you a robot?</h1>"),
    ("graphics", SwitchReason::Graphics, "<canvas id=c width=400 height=300></canvas><script>c.getContext('webgl')</script>"),
    ("blank", SwitchReason::Blank, "<div></div>"),
    ("busy", SwitchReason::Slow, "<h1>Busy</h1><script>if(/blood/i.test(navigator.userAgent))setTimeout(()=>{for(;;);},500)</script>"),
];

/// The answer to a request for one of [`MOVES`]. The title tells which cookie came with it, and only
/// fast pages are given one.
fn moving(request: &str) -> Option<String> {
    let path = request.split(' ').nth(1)?.strip_prefix("/move-")?;
    let (name, _, body) = MOVES.iter().find(|(name, ..)| *name == path)?;
    let blood = request.to_lowercase().split("user-agent:").nth(1).and_then(|r| r.lines().next()).is_some_and(|agent| agent.contains("blood"));
    let status = if blood && *name == "check" { "403 Forbidden" } else { "200 OK" };
    let cookie = if blood { "Set-Cookie: basket=full; HttpOnly; Path=/; Max-Age=999\r\n" } else { "" };
    let sent = if request.contains("basket=full") { " with basket" } else { "" };
    let page = format!("<!doctype html><title>{name}{sent}</title>{body}");
    Some(format!("HTTP/1.1 {status}\r\nContent-Type: text/html\r\n{cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()))
}

const OURS_WORK: &str = "Ours plain none block no ?a=1 ?keep=1 invert";

/// What the test add-on puts in the page's title when all of it works.
const EXPECTED: &str = "Add-on works Smoke add-on install 20 data echo! 2 $FRAME rgb(1, 2, 3) undefined undefined $WEB";

fn expected(engine: EngineKind) -> String {
    // The engines of Mac and Linux don't let anyone look at requests.
    let (frame, web) = match engine == EngineKind::Fast || cfg!(windows) {
        true => ("stopped", "stopped data $CSS headerback"),
        false => ("open", "open open open open"),
    };
    let css = include_str!("../smoke-addon/popup.css").get(..6).expect("long enough").trim();
    EXPECTED.replace("$FRAME", frame).replace("$WEB", web).replace("$CSS", css)
}

fn addon() -> Vec<u8> {
    macro_rules! files {
        ($($name:literal),*) => { [$(($name, include_str!(concat!("../smoke-addon/", $name)))),*] };
    }
    extensions::pack(&files!("manifest.json", "background.js", "content.js", "content.css", "popup.html", "popup.css", "popup.js", "_locales/en/messages.json"))
}

pub struct Smoke {
    url: String,
    stage: Stage,
    since: Instant,
    addon_done: Vec<EngineKind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Start,
    Load(EngineKind),
    Find(EngineKind),
    /// An add-on with a script in the page, a background page, and then its pop-up.
    Adding(EngineKind),
    Addon(EngineKind),
    Popup(EngineKind),
    /// Our own extensions.
    Ours(EngineKind),
    /// A page of [`MOVES`], by its place there.
    Move(usize),
    /// A link to another site: from the page of [`MOVES`], back in fast mode, or not while signing in.
    Leave(usize),
    /// Time for a screenshot from outside.
    Hold(EngineKind),
}

impl Smoke {
    pub fn new() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://localhost:{}/", listener.local_addr()?.port());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                std::thread::spawn(move || {
                    let mut request = [0; 4096];
                    let size = stream.read(&mut request).unwrap_or(0);
                    let text = String::from_utf8_lossy(&request[..size]);
                    if let Some(answer) = moving(&text) {
                        let _ = stream.write_all(answer.as_bytes());
                        return;
                    }
                    let text = text.to_lowercase();
                    let body = match &request {
                        r if r.starts_with(b"GET /data") => "data",
                        r if r.starts_with(b"GET /ours") => OURS,
                        r if r.starts_with(b"GET /web-") => if text.contains("x-smoke: yes") { "header" } else { "open" },
                        r if r.starts_with(b"GET /banner_ads/") => "loaded.push('ad')",
                        r if r.starts_with(b"GET /plain.js") => "loaded.push('plain')",
                        _ => PAGE,
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Ok(Self { url, stage: Stage::Start, since: Instant::now(), addon_done: Vec::new() })
    }

    /// Opens a page of [`MOVES`] under another host name than the other pages, as if for the first time.
    fn start_move(&self, app: &mut App, i: usize) {
        let _ = app.store.forget_engine("127.0.0.1");
        let _ = app.store.forget_engine("localhost");
        app.tab_mut().only_here = None;
        app.todo.push(Do::Go(format!("{}move-{}", self.url.replace("localhost", "127.0.0.1"), MOVES[i].0)));
    }

    pub fn step(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(100));
        let tab = app.tab();
        let next = match self.stage {
            Stage::Start => {
                app.todo.push(Do::Go(self.url.clone()));
                app.todo.push(Do::Mode { engine: EngineKind::Full, remember: false, notice: Notice::Changed { remembered: false } });
                Some(Stage::Load(EngineKind::Full))
            }
            Stage::Load(engine) => {
                let shown = tab.engine == engine && tab.title == "Smoke test" && !tab.loading && tab.error.is_none();
                (shown && (engine == EngineKind::Full || tab.picture.is_some())).then(|| {
                    let find = &mut app.tab_mut().find;
                    (find.open, find.text) = (true, "tide".into());
                    app.find(false, true);
                    Stage::Find(engine)
                })
            }
            Stage::Find(engine) => (tab.find.total == 3).then_some(Stage::Hold(engine)),
            Stage::Hold(engine) => (self.since.elapsed() > Duration::from_secs(5)).then(|| {
                let (all, mb) = (&app.sample, 1_000_000);
                println!(
                    "{engine:?} mode works, {} MB in all: window {}, Blood {}, its pages {}, system engine {}",
                    all.total() / mb,
                    all.app / mb,
                    all.blood / mb,
                    all.pages.values().sum::<u64>() / mb,
                    all.full / mb
                );
                if !self.addon_done.contains(&engine) {
                    app.close_find();
                    if engine == EngineKind::Full {
                        app.addons.offer(&addon());
                        app.todo.push(Do::AnswerAddon(true));
                    }
                    return Stage::Adding(engine);
                }
                if engine == EngineKind::Full && app.fast_available() {
                    app.close_find();
                    app.todo.push(Do::Go(self.url.clone()));
                    app.todo.push(Do::Mode { engine: EngineKind::Fast, remember: false, notice: Notice::Changed { remembered: false } });
                    return Stage::Load(EngineKind::Fast);
                }
                if engine == EngineKind::Fast {
                    self.start_move(app, 0);
                    return Stage::Move(0);
                }
                app.quit();
                std::process::exit(0);
            }),
            Stage::Move(i) => {
                let (name, reason, _) = MOVES[i];
                // The cookie must come along the first time. After that full mode knows the site.
                let title = if i == 0 { format!("{name} with basket") } else { name.to_string() };
                (tab.engine == EngineKind::Full && tab.notice == Some(Notice::Moved(reason)) && tab.title.starts_with(&title) && !tab.loading).then(|| {
                    println!("A page moves to full mode by itself: {name}");
                    // Too soon after the switch it would look like a redirect of the same site.
                    app.tab_mut().noticed -= Duration::from_secs(20);
                    if let Some(view) = app.tab().full() {
                        let _ = view.evaluate_script(&format!("location.href = {:?}", self.url));
                    }
                    Stage::Leave(i)
                })
            }
            Stage::Leave(i) => {
                let engine = if MOVES[i].1 == SwitchReason::Password { EngineKind::Full } else { EngineKind::Fast };
                (tab.title == "Smoke test" && !tab.loading && tab.engine == engine).then(|| {
                    if i + 1 == MOVES.len() {
                        println!("Links to other sites go back to fast mode");
                        app.quit();
                        std::process::exit(0);
                    }
                    self.start_move(app, i + 1);
                    Stage::Move(i + 1)
                })
            }
            Stage::Adding(engine) => (app.addons.scripts_age > 0).then(|| {
                app.todo.push(Do::Go(format!("{}addon", self.url)));
                Stage::Addon(engine)
            }),
            // The first time, the add-on has just been installed.
            Stage::Addon(engine) => (tab.engine == engine && tab.title == expected(engine)).then(|| {
                let addon = app.addons.list.iter().find(|a| !a.ours).expect("added");
                assert_eq!(addon.badge, "ok");
                app.todo.push(Do::PressAddon(addon.uuid.clone()));
                Stage::Popup(engine)
            }),
            Stage::Popup(engine) => (tab.title == "Popup works 300px").then(|| {
                println!("{engine:?} mode runs an add-on");
                let ours: Vec<_> = app.addons.list.iter().filter(|a| a.ours).map(|a| a.uuid.clone()).collect();
                app.addons.close_popup();
                app.addons.with(|h| ours.iter().for_each(|a| h.enable(a, true)));
                // Scripts of extensions turned on just now come with the next frame.
                Stage::Ours(engine)
            }),
            Stage::Ours(_) if !tab.url.contains("/ours") && !tab.loading => {
                if self.since.elapsed() > Duration::from_millis(500) {
                    app.todo.push(Do::Go(format!("{}ours?keep=1&utm_source=smoke", self.url)));
                }
                None
            }
            Stage::Ours(engine) => (tab.title == OURS_WORK).then(|| {
                println!("{engine:?} mode runs our own extensions");
                self.addon_done.push(engine);
                Stage::Hold(engine)
            }),
        };
        if let Some(next) = next {
            self.stage = next;
            self.since = Instant::now();
        } else if self.since.elapsed() > Duration::from_secs(45) {
            let tab = app.tab();
            println!(
                "Stuck at {:?} in {:?} mode: address {}, title {:?}, loading {}, error {:?}, found {}, picture {}",
                self.stage,
                tab.engine,
                tab.url,
                tab.title,
                tab.loading,
                tab.error,
                tab.find.total,
                tab.picture.is_some()
            );
            std::process::exit(1);
        }
    }
}
