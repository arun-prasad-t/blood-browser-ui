//! `bloodkite --smoke` checks that the engines work on this computer: it loads a page of its
//! own in each mode, looks for a word in it, and ends with exit code 0 or 1.

use crate::{
    app::{App, Do},
    tab::Notice,
};
use bloodkite_core::EngineKind;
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
                    let text = String::from_utf8_lossy(&request[..size]).to_lowercase();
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

    pub fn step(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(100));
        let tab = app.tab();
        let next = match self.stage {
            Stage::Start => {
                app.todo.push(Do::Go(self.url.clone()));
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
                app.quit();
                std::process::exit(0);
            }),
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
                "Stuck at {:?}: address {}, title {:?}, loading {}, error {:?}, found {}, picture {}",
                self.stage,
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
