//! `light-browser --smoke` checks that the engines work on this computer: it loads a page of its
//! own in each mode, looks for a word in it, and ends with exit code 0 or 1.

use crate::{
    app::{App, Do},
    tab::Notice,
};
use browser_core::EngineKind;
use eframe::egui;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

const PAGE: &str = "<!doctype html><title>Loading</title><style>body{font:18px sans-serif;margin:40px}</style>\
    <h1>Smoke test</h1><p>One tide, two tides, and a third tide.</p><p id=a></p>\
    <script>document.title='Smoke test';document.getElementById('a').textContent=navigator.userAgent</script>";

pub struct Smoke {
    url: String,
    stage: Stage,
    since: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Start,
    Load(EngineKind),
    Find(EngineKind),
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
                    let _ = stream.read(&mut [0; 4096]);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                        PAGE.len()
                    );
                });
            }
        });
        Ok(Self { url, stage: Stage::Start, since: Instant::now() })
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
                if engine == EngineKind::Full && app.fast_available() {
                    app.close_find();
                    app.todo.push(Do::Mode { engine: EngineKind::Fast, remember: false, notice: Notice::Changed { remembered: false } });
                    return Stage::Load(EngineKind::Fast);
                }
                app.quit();
                std::process::exit(0);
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
