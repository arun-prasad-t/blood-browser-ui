//! The JavaScript that goes into pages.

use crate::package::{file_in, ContentScript};
use serde::Serialize;
use serde_json::{json, Value};
use std::{fs, path::Path};

const API: &str = include_str!("js/api.js");
const CONTENT: &str = include_str!("js/content.js");
/// Where a content script's world keeps our own helpers.
const HELPERS: &str = "__addonHelpers";

/// A script for every web page, to run before the page's own.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Script {
    pub addon: String,
    /// `None` runs with the page's own scripts.
    pub world: Option<String>,
    pub source: String,
}

pub fn world_of(addon: &str) -> String {
    format!("addon-{addon}")
}

fn text_of(root: &Path, path: &str) -> String {
    // Without this, one missing file would stop the others.
    let bytes = file_in(root, path).and_then(|f| fs::read(f).ok()).unwrap_or_default();
    String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()
}

/// Wraps the files of `entries` for one world.
fn wrap(root: &Path, base: &str, entries: &[&ContentScript], config: &Value, send: &str, main: bool) -> String {
    let mut list = Vec::new();
    let mut run = String::from("{\n");
    for (i, e) in entries.iter().enumerate() {
        let mut v = serde_json::to_value(e).expect("plain");
        v["i"] = i.into();
        // Files in a style are relative to the add-on, not to the page.
        let style: Vec<_> = e.css.iter().map(|f| text_of(root, f).replace("moz-extension://__MSG_@@extension_id__", base)).collect();
        v["style"] = style.join("\n").into();
        for key in ["js", "css"] {
            v.as_object_mut().expect("map").remove(key);
        }
        list.push(v);
        if !e.js.is_empty() {
            run += &format!("{i}: function () {{\n");
            for f in &e.js {
                run += &text_of(root, f);
                run += "\n;\n";
            }
            run += "},\n";
        }
    }
    run += "}";
    let api = if main { "() => ({ browser: undefined })" } else { API };
    fill(
        CONTENT,
        &[
            ("$CONFIG", &config.to_string()),
            ("$ENTRIES", &Value::Array(list).to_string()),
            ("$RUN", &run),
            ("$API", api),
            ("$SEND", if main { "null" } else { send }),
            ("$HELPERS", HELPERS),
        ],
    )
}

/// Fills all places in one pass, so that text put in is never searched.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((at, name, value)) = values.iter().filter_map(|(n, v)| Some((rest.find(n)?, n, v))).min_by_key(|(at, ..)| *at) {
        out += &rest[..at];
        out += value;
        rest = &rest[at + name.len()..];
    }
    out + rest
}

pub fn content(addon: &str, root: &Path, base: &str, entries: &[ContentScript], config: &Value, send: &str) -> Vec<Script> {
    let (main, own): (Vec<_>, Vec<_>) = entries.iter().partition(|e| e.main_world);
    let mut out = Vec::new();
    if !own.is_empty() {
        out.push(Script { addon: addon.into(), world: Some(world_of(addon)), source: wrap(root, base, &own, config, send, false) });
    }
    if !main.is_empty() {
        let source = wrap(root, base, &main, config, send, true)
            .replace("globalThis.browser = globalThis.chrome = browser;", "")
            .replace(&format!("globalThis.{HELPERS} = {{ call, sheets: new Map() }};"), "");
        out.push(Script { addon: addon.into(), world: None, source });
    }
    out
}

/// The script at the top of an add-on's own pages. In any other page it does nothing.
pub fn page(base: &str, config: &Value, send: &str) -> String {
    format!(
        "if (location.href.startsWith({} + '/')) {{\nconst {{ browser }} = ({API})({config}, {send});\nglobalThis.browser = globalThis.chrome = browser;\n}}",
        json!(base)
    )
}

/// Runs `code` in an add-on's world of a page, which may not have the API yet.
/// The result comes back as the call `executed`.
pub fn execute(config: &Value, send: &str, id: u64, code: &str) -> String {
    format!(
        "(() => {{
  if (!globalThis.browser?.runtime?.id) {{
    const {{ browser, call }} = ({API})({config}, {send});
    globalThis.browser = globalThis.chrome = browser;
    globalThis.{HELPERS} = {{ call, sheets: new Map() }};
  }}
  const {{ call }} = globalThis.{HELPERS};
  (async () => (0, function () {{ return ({code}\n); }})())().then(
    (value) => call('executed', {id}, true, value),
    (error) => call('executed', {id}, false, String(error?.message ?? error)));
}})()"
    )
}

/// Files can't be wrapped as an expression, so their result is left out.
pub fn statements(files: &[String], root: &Path) -> String {
    let all: Vec<_> = files.iter().map(|f| text_of(root, f)).collect();
    as_block(&all.join("\n;\n"))
}

pub fn as_block(code: &str) -> String {
    format!("(() => {{\n{code}\n}})()")
}

pub fn add_style(css: &str) -> String {
    let css = json!(css);
    format!(
        "(() => {{ const {{ sheets }} = globalThis.{HELPERS}; if (sheets.has({css})) return; const s = new CSSStyleSheet(); s.replaceSync({css}); \
         sheets.set({css}, s); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; }})()"
    )
}

pub fn remove_style(css: &str) -> String {
    let css = json!(css);
    format!(
        "(() => {{ const {{ sheets }} = globalThis.{HELPERS}; const s = sheets.get({css}); sheets.delete({css}); \
         document.adoptedStyleSheets = document.adoptedStyleSheets.filter((x) => x !== s); }})()"
    )
}

pub fn styles(files: &[String], root: &Path) -> String {
    files.iter().map(|f| text_of(root, f)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_put_in_is_not_searched() {
        assert_eq!(fill("a $X b $Y c", &[("$X", "$Y"), ("$Y", "$X")]), "a $Y b $X c");
    }
}
