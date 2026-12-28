//! Drives the real program. Set `BLOOD_BROWSER_BIN` to its path; without it these tests do nothing.
#![cfg(unix)]

use blood_engine::{Engine, Event, Modifiers, MouseButton, Need, Options, Setup};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

const PAGE: &str = "<!doctype html><title>First</title><style>body{margin:0;background:#fff}#b{position:absolute;left:0;top:0;width:100px;height:100px;background:#f00}</style>\
    <div id=b onclick=\"this.style.background='#0000ff';document.title='Clicked'\"></div>\
    <a style='position:absolute;top:120px;left:0' href=/second>second</a><a style='position:absolute;top:150px;left:0' target=_blank href=/popup>popup</a>\
    <input id=i style='position:absolute;top:180px;left:0' oninput=\"document.title='typed '+value\">\
    <select style='position:absolute;top:220px;left:0' onchange=\"document.title='chose '+value\"><option>one<option>two</select>\
    <a style='position:absolute;top:260px;left:0' href=/file>file</a>\
    <div style='height:4000px'></div><p>needle</p><p>Needle again</p>";

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut head = [0; 4096];
                let n = stream.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..n]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                let (extra, body) = match path.as_str() {
                    "/" => ("Content-Type: text/html", PAGE.to_string()),
                    "/login" => ("Content-Type: text/html", "<title>Login</title><input type=password>".into()),
                    "/video" => ("Content-Type: text/html", "<title>Video</title><video controls width=300 height=200></video>".into()),
                    "/file" => ("Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"a.bin\"", "x".repeat(1000)),
                    _ => ("Content-Type: text/html\r\nSet-Cookie: a=b; Max-Age=9999", format!("<title>{path} {}</title>", if head.contains("a=b") { "known" } else { "new" })),
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n{extra}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    base
}

struct Live {
    engine: Engine,
    events: Receiver<Event>,
    dir: PathBuf,
}

impl Live {
    fn start(name: &str) -> Option<Self> {
        let program = std::env::var_os("BLOOD_BROWSER_BIN")?.into();
        let dir = std::env::temp_dir().join(format!("blood-engine-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("downloads")).unwrap();
        let options = Options { program, profile: dir.join("profile"), downloads: dir.join("downloads") };
        let (engine, events) = Engine::start(options, || {}).unwrap();
        Some(Self { engine, events, dir })
    }

    fn wait<T>(&self, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while let Ok(event) = self.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
            seen.push(format!("{event:?}"));
            if let Some(found) = pick(event) {
                return found;
            }
        }
        panic!("no {what} in {seen:#?}");
    }

    fn title(&self, wanted: &str) {
        self.wait(wanted, |e| matches!(e, Event::Title { title, .. } if title == wanted).then_some(()));
    }

    fn click(&self, page: u64, x: f64, y: f64) {
        for down in [true, false] {
            self.engine.mouse_button(page, x, y, MouseButton::Left, down, 1, Modifiers::default());
        }
    }
}

#[test]
fn a_page_works_from_start_to_finish() {
    let Some(live) = Live::start("page") else { return };
    let base = serve();
    let page = live.engine.open(setup(&base, false, 2.0));
    live.title("First");
    let pixel = |x: usize, y: usize, color: [u8; 3]| {
        live.wait("picture", |e| match e {
            Event::Frame { frame, .. } if (frame.width, frame.height) == (800, 600) => {
                let i = (y * frame.width + x) * 3;
                (frame.rgb[i..i + 3] == color).then_some(())
            }
            _ => None,
        })
    };
    pixel(50, 50, [255, 0, 0]);
    live.click(page, 30.0, 30.0);
    live.title("Clicked");
    pixel(50, 50, [0, 0, 255]);

    live.engine.mouse_move(page, 10.0, 128.0, None, Modifiers::default());
    live.wait("link", |e| matches!(e, Event::Pointer { link: Some(l), cursor, .. } if l.ends_with("/second") && cursor == "pointer").then_some(()));

    live.click(page, 20.0, 190.0);
    live.engine.key(page, "h", "KeyH", 72, Some("h"), Modifiers::default());
    live.title("typed h");
    live.engine.insert_text(page, "é!");
    live.title("typed hé!");
    live.engine.key(page, "Backspace", "Backspace", 8, None, Modifiers::default());
    live.title("typed hé");

    live.click(page, 10.0, 230.0);
    let options = live.wait("list", |e| if let Event::Select { options, selected: 0, .. } = e { Some(options) } else { None });
    assert_eq!(options, ["one", "two"]);
    live.engine.choose_option(page, 1);
    live.title("chose two");

    live.engine.find(page, "needle", false, true);
    live.wait("match", |e| (e == Event::Found { page, current: 1, total: 2 }).then_some(()));
    let y = live.wait("scroll", |e| if let Event::Scrolled { y, .. } = e { Some(y) } else { None });
    assert!(y > 1000.0);
    live.engine.copy(page, false);
    live.wait("copy", |e| (e == Event::Copied { text: "needle".into() }).then_some(()));

    live.engine.scroll_to(page, 0.0);
    live.engine.wheel(page, 200.0, 200.0, 0.0, 60.0);
    live.engine.wheel(page, 200.0, 200.0, 0.0, 60.0);
    live.wait("wheel", |e| matches!(e, Event::Scrolled { y, .. } if y == 120.0).then_some(()));
    live.engine.scroll_to(page, 0.0);
    live.wait("top", |e| matches!(e, Event::Scrolled { y, .. } if y == 0.0).then_some(()));

    live.click(page, 10.0, 158.0);
    let url = live.wait("popup", |e| if let Event::NewPage { url, .. } = e { Some(url) } else { None });
    assert!(url.ends_with("/popup"));

    live.click(page, 10.0, 268.0);
    let path = live.wait("download", |e| match e {
        Event::NewPage { .. } => panic!("the popup was handed over twice"),
        Event::Download(d) if d.finished.is_some() => {
            assert_eq!((d.finished, d.received), (Some(true), 1000));
            Some(d.path)
        }
        _ => None,
    });
    assert_eq!(path, live.dir.join("downloads/a.bin"));
    assert_eq!(std::fs::read(path).unwrap().len(), 1000);

    live.click(page, 10.0, 128.0);
    live.title("/second known");
    live.engine.go(page, -1);
    live.wait("back", |e| matches!(e, Event::Url { url, .. } if !url.contains("second")).then_some(()));
}

#[test]
fn passwords_media_and_failures_are_reported() {
    let Some(live) = Live::start("needs") else { return };
    let base = serve();
    let login = live.engine.open(setup(&format!("{base}/login"), false, 1.0));
    live.wait("password", |e| (e == Event::Needs { page: login, need: Need::Password }).then_some(()));
    let video = live.engine.open(setup(&format!("{base}/video"), false, 1.0));
    live.wait("media", |e| (e == Event::Needs { page: video, need: Need::Media }).then_some(()));
    live.engine.navigate(video, &format!("{base}/one"));
    live.title("/one new");
    let cookies = live.engine.cookies("127.0.0.1", false);
    assert_eq!(cookies.iter().map(|c| (c.name.as_str(), c.value.as_str())).collect::<Vec<_>>(), [("a", "b")]);
    assert!(live.engine.cookies("other.example", false).is_empty());
    let bad = live.engine.open(setup("http://127.0.0.1:1/", false, 1.0));
    live.wait("failure", |e| matches!(e, Event::LoadFailed { page, .. } if page == bad).then_some(()));
}

#[test]
fn private_pages_share_nothing_with_normal_ones() {
    let Some(live) = Live::start("private") else { return };
    let base = serve();
    let normal = live.engine.open(setup(&format!("{base}/one"), false, 1.0));
    live.title("/one new");
    live.engine.navigate(normal, &format!("{base}/two"));
    live.title("/two known");
    let private = live.engine.open(setup(&format!("{base}/three"), true, 1.0));
    live.title("/three new");
    live.engine.navigate(private, &format!("{base}/four"));
    live.title("/four known");
    live.engine.close(private);
    live.engine.open(setup(&format!("{base}/five"), true, 1.0));
    live.title("/five new");
}

fn setup(url: &str, private: bool, scale: f64) -> Setup {
    Setup { url: url.into(), private, size: (400, 300, scale), blocked: vec!["*://*/blocked*".into()], ..Default::default() }
}

#[test]
fn guest_scripts_have_a_world_and_an_answer() {
    let Some(live) = Live::start("guests") else { return };
    let source = "globalThis.done = (t) => { document.title = t + typeof tell + typeof secret; }; globalThis.secret = 1; tell('hi');";
    let bindings = vec![("tell".into(), "guest".into())];
    let scripts = vec![(Some("guest".into()), source.into()), (None, "globalThis.plain = typeof tell + typeof secret".into())];
    let page = live.engine.open(Setup { bindings, scripts, ..setup(&format!("{}/one", serve()), false, 1.0) });
    let context = live.wait("call", |e| match e {
        Event::Said { page: p, binding, context, text } if p == page && binding == "tell" && text == "hi" => Some(context),
        _ => None,
    });
    // It speaks before the page is read, whose own title would replace the ones below.
    live.title("/one new");
    live.engine.remote().run_in(page, context, "done('ran ')");
    live.title("ran functionnumber");
    live.engine.run(page, Some("guest"), "done('again ')");
    live.title("again functionnumber");
    live.engine.run(page, None, "document.title = plain + typeof done");
    live.title("undefinedundefinedundefined");
    live.engine.run(page, Some("new"), "document.title = 'new ' + typeof tell");
    live.title("new undefined");
}
