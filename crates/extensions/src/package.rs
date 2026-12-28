//! Reading an add-on: the archive, its manifest and its translations.

use crate::pattern::{glob_to_regex, is_pattern, to_regex};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Component, Path, PathBuf},
};

const MAX_UNPACKED: u64 = 300_000_000;
const MAX_FILES: usize = 20_000;

/// Unpacks a `.xpi`, `.zip` or `.crx` into `to`, which must not exist yet.
pub fn unpack(bytes: &[u8], to: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(without_crx_header(bytes)?)).map_err(|_| "This file isn't an add-on.")?;
    if archive.len() > MAX_FILES {
        return Err("This add-on has too many files.".into());
    }
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let mut left = MAX_UNPACKED;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("This add-on is damaged: {e}"))?;
        if file.is_dir() {
            continue;
        }
        // Refuses names that lead out of the folder.
        let name = file.enclosed_name().ok_or("This add-on has a file with a forbidden name.")?;
        let path = to.join(name);
        fs::create_dir_all(path.parent().expect("inside a folder")).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&path).map_err(|e| e.to_string())?;
        // The size in the archive can lie, so count what comes out.
        let written = std::io::copy(&mut (&mut file).take(left + 1), &mut out).map_err(|e| format!("This add-on is damaged: {e}"))?;
        left = left.checked_sub(written).ok_or("This add-on is too big.")?;
    }
    Ok(())
}

/// Copies the folder a developer works in. Leaves out hidden files, such as `.git`.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    fn step(from: &Path, to: &Path, files: &mut usize, bytes: &mut u64) -> Result<(), String> {
        fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if name.to_string_lossy().starts_with('.') || name == "node_modules" || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                step(&entry.path(), &to.join(name), files, bytes)?;
                continue;
            }
            *files += 1;
            *bytes += entry.metadata().map_or(0, |m| m.len());
            if *files > MAX_FILES || *bytes > MAX_UNPACKED {
                return Err("This folder is too big for an extension.".into());
            }
            fs::copy(entry.path(), to.join(name)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    if !from.join("manifest.json").is_file() {
        return Err("This folder isn't an extension: it has no manifest.json.".into());
    }
    step(from, to, &mut 0, &mut 0)
}

/// Makes an add-on from texts, for tests.
pub fn pack(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).expect("in memory");
        zip.write_all(text.as_bytes()).expect("in memory");
    }
    zip.finish().expect("in memory").into_inner()
}

fn without_crx_header(bytes: &[u8]) -> Result<&[u8], String> {
    if !bytes.starts_with(b"Cr24") {
        return Ok(bytes);
    }
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four")) as usize);
    let start = match (number(4), number(8), number(12)) {
        (Some(3), Some(header), _) => header.checked_add(12),
        (Some(2), Some(key), Some(signature)) => key.checked_add(signature).and_then(|n| n.checked_add(16)),
        _ => None,
    };
    start.and_then(|s| bytes.get(s..)).ok_or_else(|| "This file is damaged.".into())
}

/// The file an add-on means by `path`, unless that leads out of its folder.
pub fn file_in(root: &Path, path: &str) -> Option<PathBuf> {
    let path = path.split(['?', '#']).next()?.trim_start_matches('/');
    let relative = Path::new(path);
    if path.contains('\\') || !relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let file = root.join(relative);
    file.is_file().then_some(file)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ContentScript {
    /// Regular expressions, for JavaScript.
    pub matches: Vec<String>,
    pub exclude: Vec<String>,
    pub globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    /// `document_start`, `document_end` or `document_idle`.
    pub run_at: String,
    pub all_frames: bool,
    /// Runs with the page's own scripts, without any extension API.
    pub main_world: bool,
}

impl ContentScript {
    /// Reads the form that both the manifest and `scripting.registerContentScripts` use.
    pub fn read(v: &Value) -> Self {
        let patterns = |k: &str| texts(&v[k]).iter().filter_map(|p| to_regex(p)).collect();
        let globs = |k: &str| texts(&v[k]).iter().map(|g| glob_to_regex(g)).collect();
        let flag = |a: &str, b: &str| v[a].as_bool().or(v[b].as_bool()).unwrap_or(false);
        Self {
            matches: patterns("matches"),
            exclude: [patterns("exclude_matches"), patterns("excludeMatches")].concat(),
            globs: globs("include_globs"),
            exclude_globs: globs("exclude_globs"),
            js: texts(&v["js"]),
            css: texts(&v["css"]),
            run_at: v["run_at"].as_str().or(v["runAt"].as_str()).unwrap_or("document_idle").into(),
            all_frames: flag("all_frames", "allFrames"),
            main_world: v["world"] == "MAIN",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Background {
    Page(String),
    Scripts { files: Vec<String>, module: bool },
}

/// What the manifest says, in one form for versions 2 and 3.
#[derive(Clone, Debug)]
pub struct Manifest {
    /// The manifest as the add-on gets to see it, with its texts translated.
    pub raw: Value,
    pub name: String,
    pub description: String,
    pub release: String,
    /// The id the add-on chose for itself.
    pub id: Option<String>,
    pub permissions: Vec<String>,
    pub hosts: Vec<String>,
    pub optional: Vec<String>,
    pub background: Option<Background>,
    /// Never sleeps. Version 2 only.
    pub persistent: bool,
    pub content_scripts: Vec<ContentScript>,
    pub action: Option<Value>,
    pub options_page: Option<String>,
    /// Globs of files that web pages may load.
    pub web_accessible: Vec<String>,
    pub csp: String,
    pub messages: Map<String, Value>,
}

impl Manifest {
    pub fn read(root: &Path, language: &str) -> Result<Self, String> {
        let text = fs::read_to_string(root.join("manifest.json")).map_err(|_| "This file isn't an add-on: it has no manifest.")?;
        let mut raw: Value = serde_json::from_str(&without_comments(&text)).map_err(|e| format!("This add-on's manifest is damaged: {e}"))?;
        let messages = messages(root, raw["default_locale"].as_str(), language);
        translate(&mut raw, &messages);
        let version = raw["manifest_version"].as_u64().unwrap_or(0);
        if !(2..=3).contains(&version) {
            return Err("This add-on is for another kind of browser.".into());
        }
        if raw.get("theme").is_some() || raw.get("langpack_id").is_some() || raw.get("dictionaries").is_some() {
            return Err("Themes, dictionaries and language packs can't be added yet, only extensions.".into());
        }
        let text_at = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
        let name = text_at(&raw["name"]);
        if name.is_empty() {
            return Err("This add-on has no name.".into());
        }
        let mut permissions = texts(&raw["permissions"]);
        let mut hosts = texts(&raw["host_permissions"]);
        hosts.extend(permissions.iter().filter(|p| is_pattern(p)).cloned());
        permissions.retain(|p| !is_pattern(p));
        let optional = ["optional_permissions", "optional_host_permissions"].iter().flat_map(|k| texts(&raw[*k])).collect();
        let b = &raw["background"];
        let module = b["type"] == "module";
        let files = texts(&b["scripts"]);
        let background = if let Some(page) = b["page"].as_str() {
            Some(Background::Page(page.into()))
        } else if !files.is_empty() {
            Some(Background::Scripts { files, module })
        } else {
            b["service_worker"].as_str().map(|f| Background::Scripts { files: vec![f.into()], module })
        };
        let action = ["action", "browser_action", "page_action"].iter().find_map(|k| raw.get(*k)).cloned();
        let content_scripts = raw["content_scripts"].as_array().into_iter().flatten().map(ContentScript::read).collect();
        let web_accessible = raw["web_accessible_resources"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|r| if r.is_string() { vec![text_at(r)] } else { texts(&r["resources"]) })
            .collect();
        let policy = &raw["content_security_policy"];
        let csp = policy.as_str().or(policy["extension_pages"].as_str()).unwrap_or("script-src 'self' 'wasm-unsafe-eval'; object-src 'self'").into();
        let gecko = ["browser_specific_settings", "applications"].iter().find_map(|k| raw[*k]["gecko"]["id"].as_str());
        Ok(Self {

            name,
            description: text_at(&raw["description"]),
            release: text_at(&raw["version"]),
            id: gecko.map(String::from),
            permissions,
            hosts,
            optional,
            background,
            persistent: version == 2 && b["persistent"].as_bool().unwrap_or(true),
            content_scripts,
            action,
            options_page: raw["options_ui"]["page"].as_str().or(raw["options_page"].as_str()).map(String::from),
            web_accessible,
            csp,
            messages,
            raw,
        })
    }

    /// The icon closest above `size` pixels, as a path in the add-on.
    pub fn icon(&self, size: u32) -> Option<String> {
        let from_action = self.action.as_ref().map(|a| &a["default_icon"]);
        [from_action, Some(&self.raw["icons"])].into_iter().flatten().find_map(|icons| best_icon(icons, size))
    }
}

pub fn best_icon(icons: &Value, size: u32) -> Option<String> {
    if let Some(path) = icons.as_str() {
        return Some(path.into());
    }
    let mut all: Vec<(u32, &str)> = icons.as_object()?.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?))).collect();
    all.sort();
    all.iter().find(|(s, _)| *s >= size).or(all.last()).map(|(_, p)| p.to_string())
}

pub fn texts(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(list) => list.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

/// Manifests may contain `//` comments.
fn without_comments(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(text.len());
    let (mut quoted, mut escaped) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
        } else if c == '"' {
            quoted = true;
        } else if c == '/' && chars.peek() == Some(&'/') {
            while chars.peek().is_some_and(|c| *c != '\n') {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Texts for `language`, with gaps filled from the add-on's own default. Names are lowercase.
fn messages(root: &Path, default: Option<&str>, language: &str) -> Map<String, Value> {
    let mut all = Map::new();
    let Some(default) = default else { return all };
    let language = language.replace('-', "_");
    let short = language.split('_').next().unwrap_or("en");
    for locale in [default, short, &language] {
        if locale.contains(['/', '\\', '.']) {
            continue;
        }
        let Ok(text) = fs::read_to_string(root.join("_locales").join(locale).join("messages.json")) else { continue };
        let Ok(Value::Object(found)) = serde_json::from_str::<Value>(&without_comments(&text)) else { continue };
        for (name, entry) in found {
            let mut kept = Map::new();
            kept.insert("m".into(), entry["message"].clone());
            if let Some(Value::Object(places)) = entry.get("placeholders") {
                let places = places.iter().map(|(k, v)| (k.to_lowercase(), v["content"].clone())).collect();
                kept.insert("p".into(), Value::Object(places));
            }
            all.insert(name.to_lowercase(), kept.into());
        }
    }
    all
}

/// Replaces `__MSG_name__`.
pub fn translate_text(text: &str, messages: &Map<String, Value>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("__MSG_") {
        let (before, after) = rest.split_at(start);
        out += before;
        let after = &after[6..];
        let Some(end) = after.find("__") else {
            out += "__MSG_";
            rest = after;
            continue;
        };
        out += messages.get(&after[..end].to_lowercase()).and_then(|m| m["m"].as_str()).unwrap_or("");
        rest = &after[end + 2..];
    }
    out + rest
}

fn translate(v: &mut Value, messages: &Map<String, Value>) {
    match v {
        Value::String(s) if s.contains("__MSG_") => *s = translate_text(s, messages),
        Value::Array(list) => list.iter_mut().for_each(|v| translate(v, messages)),
        Value::Object(map) => map.values_mut().for_each(|v| translate(v, messages)),
        _ => {}
    }
}

/// What the person should know before adding it, in plain words.
pub fn explain<'a>(permissions: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let (mut sites, mut everywhere, mut out) = (Vec::new(), false, Vec::new());
    for p in permissions {
        if is_pattern(p) {
            let host = p.split_once("://").map_or("*", |(_, r)| r.split('/').next().unwrap_or("*"));
            if p == "<all_urls>" || host == "*" {
                everywhere = true;
            } else {
                let host = host.trim_start_matches("*.").to_string();
                if !host.is_empty() && !sites.contains(&host) {
                    sites.push(host);
                }
            }
            continue;
        }
        let text = match p.as_str() {
            "bookmarks" => "Read and change your bookmarks",
            "history" => "Read and change your history",
            "tabs" => "See the address and title of your tabs",
            "webNavigation" => "See which pages you open",
            "webRequest" => "See what pages load",
            "webRequestBlocking" => "Block and change what pages load",
            "declarativeNetRequest" | "declarativeNetRequestWithHostAccess" => "Block what pages load",
            "downloads" => "Download files",
            "notifications" => "Show notices",
            "clipboardRead" => "Read what you copied",
            "clipboardWrite" => "Put text on your clipboard",
            _ => continue,
        };
        out.push(text.to_string());
    }
    if everywhere {
        out.insert(0, "Read and change everything on every site you visit, including what you type".into());
    } else if !sites.is_empty() {
        let more = sites.len().saturating_sub(4);
        sites.truncate(4);
        let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
        out.insert(0, format!("Read and change everything on {}{rest}", sites.join(", ")));
    }
    out
}

/// How far extensions can look into what pages load in the system's own engine. In the Blood engine
/// they can do all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Requests {
    #[default]
    All,
    /// They can stop and redirect requests, but not change what is sent along.
    NoHeaders,
    None,
}

/// What this browser can't do for the add-on. Empty if nothing is known to be missing.
pub fn missing(manifest: &Manifest, can: Requests) -> Vec<String> {
    let mut out = missing_in(&manifest.permissions, can);
    if manifest.raw.get("devtools_page").is_some() && !manifest.permissions.iter().any(|p| p == "devtools") {
        out.push("add developer tools".into());
    }
    if manifest.raw.get("sidebar_action").is_some() {
        out.push("show a sidebar".into());
    }
    out
}

/// The same, from the permissions alone.
pub fn missing_in(permissions: &[String], can: Requests) -> Vec<String> {
    let has = |p: &str| permissions.iter().any(|q| q == p);
    let mut out = Vec::new();
    match can {
        Requests::None if has("webRequest") || has("webRequestBlocking") => out.push("see or block what pages load in full mode".to_string()),
        Requests::NoHeaders if has("webRequestBlocking") => out.push("change what pages send along with requests in full mode".to_string()),
        _ => {}
    }
    for (name, text) in [
        ("cookies", "manage cookies"),
        ("nativeMessaging", "talk to other programs"),
        ("proxy", "set a proxy"),
        ("contextualIdentities", "use container tabs"),
        ("identity", "sign in through the browser"),
        ("devtools", "add developer tools"),
        ("sessions", "restore closed tabs"),
        ("management", "manage other add-ons"),
    ] {
        if has(name) {
            out.push(text.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("extensions-package-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn reads_a_translated_manifest_from_a_crx() {
        let zip = pack(&[
            (
                "manifest.json",
                r#"{ "manifest_version": 2, // comment
                "name": "__MSG_Name__", "version": "1.0", "default_locale": "en", "description": "see https://a.b//c",
                "permissions": ["tabs", "*://*.site.test/*"], "background": {"scripts": ["b.js"], "persistent": false},
                "content_scripts": [{"matches": ["<all_urls>"], "js": ["c.js"], "run_at": "document_start"}],
                "browser_action": {"default_icon": {"16": "s.png", "48": "l.png"}}}"#,
            ),
            ("_locales/en/messages.json", r#"{"name": {"message": "Hello"}, "x": {"message": "$A$", "placeholders": {"A": {"content": "$1"}}}}"#),
            ("_locales/de/messages.json", r#"{"name": {"message": "Hallo"}}"#),
        ]);
        let mut crx = b"Cr24\x03\0\0\0\x05\0\0\0abcde".to_vec();
        crx.extend(zip);
        let dir = temp("read");
        unpack(&crx, &dir).unwrap();
        let m = Manifest::read(&dir, "de-AT").unwrap();
        assert_eq!((m.name.as_str(), m.description.as_str()), ("Hallo", "see https://a.b//c"));
        assert_eq!(m.messages["x"]["p"]["a"], "$1");
        assert_eq!((m.permissions.as_slice(), m.hosts.as_slice()), (&["tabs".to_string()][..], &["*://*.site.test/*".to_string()][..]));
        assert!(!m.persistent && m.content_scripts[0].run_at == "document_start");
        assert_eq!(m.icon(32).as_deref(), Some("l.png"));
        assert_eq!(explain(m.permissions.iter().chain(&m.hosts)), ["Read and change everything on site.test", "See the address and title of your tabs"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_what_is_not_an_extension() {
        let dir = temp("bad");
        assert!(unpack(b"hello", &dir).is_err());
        assert!(unpack(b"Cr24\x03\0\0\0\xff\xff\xff\xff", &dir).is_err());
        assert!(unpack(&pack(&[("../evil", "x")]), &dir).is_err());
        assert!(!dir.parent().unwrap().join("evil").exists());
        let _ = fs::remove_dir_all(&dir);
        unpack(&pack(&[("manifest.json", r#"{"manifest_version": 2, "name": "T", "version": "1", "theme": {}}"#)]), &dir).unwrap();
        assert!(Manifest::read(&dir, "en").unwrap_err().contains("Themes"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_stay_inside_the_folder() {
        let dir = temp("inside");
        fs::create_dir_all(dir.join("root/a")).unwrap();
        fs::write(dir.join("root/a/b.js"), "").unwrap();
        fs::write(dir.join("secret"), "").unwrap();
        let root = dir.join("root");
        assert!(file_in(&root, "/a/b.js?x#y").is_some());
        assert!(file_in(&root, "a/../../secret").is_none());
        assert!(file_in(&root, "//etc/passwd").is_none());
        assert!(file_in(&root, "a").is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
