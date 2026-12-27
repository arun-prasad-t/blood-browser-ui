//! Match patterns such as `*://*.example.com/*`, and the globs next to them.
//!
//! A pattern becomes a regular expression that means the same in Rust and in JavaScript, because
//! the page's side checks addresses too.

use regex_lite::{escape, Regex};

/// `None` if the text isn't a pattern this browser knows.
pub fn to_regex(pattern: &str) -> Option<String> {
    if pattern == "<all_urls>" {
        return Some("^(?:https?|file)://".into());
    }
    let (scheme, rest) = pattern.split_once("://")?;
    let scheme = match scheme {
        "*" => "https?",
        "http" | "https" | "file" => scheme,
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find('/')?);
    let host = if scheme == "file" {
        String::new()
    } else if host == "*" {
        "[^/]+".into()
    } else if let Some(parent) = host.strip_prefix("*.") {
        if parent.is_empty() || parent.contains('*') {
            return None;
        }
        format!("(?:[^/]+\\.)?{}(?::\\d+)?", escape(parent))
    } else if host.is_empty() || host.contains('*') {
        return None;
    } else if host.contains(':') {
        escape(host)
    } else {
        format!("{}(?::\\d+)?", escape(host))
    };
    Some(format!("^{scheme}://{host}{}$", glob(path)))
}

/// For `include_globs`, which look at the whole address.
pub fn glob_to_regex(text: &str) -> String {
    format!("^{}$", glob(text))
}

fn glob(text: &str) -> String {
    // Addresses are compared without their fragment, and can't contain line ends.
    text.split('*').map(escape).collect::<Vec<_>>().join(".*")
}

/// Patterns that are checked together.
#[derive(Clone, Debug, Default)]
pub struct Patterns(Vec<Regex>);

impl Patterns {
    pub fn new<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Self {
        Self(patterns.into_iter().filter_map(to_regex).filter_map(|r| Regex::new(&r).ok()).collect())
    }

    pub fn matches(&self, url: &str) -> bool {
        let url = url.split('#').next().unwrap_or(url);
        self.0.iter().any(|r| r.is_match(url))
    }
}

/// Whether text in a permission list is about sites instead of an API.
pub fn is_pattern(text: &str) -> bool {
    text == "<all_urls>" || text.contains("://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_paths_and_schemes() {
        let hit = |p: &str, u: &str| Patterns::new([p]).matches(u);
        assert!(hit("*://*.example.com/*", "https://example.com/"));
        assert!(hit("*://*.example.com/*", "http://a.b.example.com/x?y#z"));
        assert!(!hit("*://*.example.com/*", "https://notexample.com/"));
        assert!(!hit("*://*.example.com/*", "https://evil.test/.example.com/"));
        assert!(!hit("*://*.example.com/*", "ftp://example.com/"));
        assert!(hit("https://example.com/a/*/b", "https://example.com/a/1/2/b"));
        assert!(!hit("https://example.com/a", "https://example.com/ab"));
        assert!(!hit("https://example.com/a.b", "https://example.com/aXb"));
        assert!(hit("*://localhost/*", "http://localhost:8080/"));
        assert!(!hit("http://localhost:81/*", "http://localhost:8080/"));
        assert!(hit("<all_urls>", "https://anything.test/"));
        assert!(!hit("<all_urls>", "moz-extension://abc/"));
        for bad in ["*", "example.com", "https://*foo.com/*", "https://example.com", "about:blank", "*://*./*"] {
            assert_eq!(to_regex(bad), None, "{bad}");
        }
    }
}
