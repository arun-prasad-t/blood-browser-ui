//! Talking to extension scripts over the DevTools protocol, which has one-way calls only. Used for
//! Blood and for WebView2.

use crate::Rules;
use serde_json::json;

/// What comes before an add-on's name in the name of its function.
pub const BINDING: &str = "addonSend-";

pub const SEND: &str = "(text, addon) => new Promise((done) => {
    const w = (globalThis.__addonWaits ??= { n: 0, all: new Map() });
    w.all.set(++w.n, done);
    globalThis['addonSend-' + addon](w.n + ':' + text);
})";

/// A function that picks [`SEND`] in pages of an engine behind DevTools, and `other` elsewhere.
pub fn send_or(other: &str) -> String {
    format!("(text, addon) => (typeof globalThis['{BINDING}' + addon] === 'function' ? ({SEND}) : ({other}))(text, addon)")
}

/// Takes a call apart into the add-on, the call's number and its text.
pub fn read<'a>(binding: &'a str, payload: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    let addon = binding.strip_prefix(BINDING)?;
    let (number, text) = payload.split_once(':')?;
    // It becomes part of a script, and a page could try to imitate us.
    let safe = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    safe.then_some((addon, number, text))
}

/// A script that hands the answer over, for the context that the call came from.
pub fn answer(number: &str, text: &str) -> String {
    format!("{{ const w = globalThis.__addonWaits; const done = w?.all.get({number}); w?.all.delete({number}); done?.({}); }}", json!(text))
}

/// Addresses that a page of `host` must not load.
pub fn blocked(rules: &[Rules], private: bool, host: &str) -> Vec<String> {
    rules.iter().filter(|r| r.private || !private).flat_map(|r| crate::patterns(&r.list, host)).collect()
}
