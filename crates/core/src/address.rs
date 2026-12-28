//! Turns what a person typed in the address bar into a URL.

use serde::{Deserialize, Serialize};
use url::{Host, Url};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    Google,
    Bing,
    Brave,
}

impl SearchEngine {
    pub const ALL: [Self; 4] = [Self::DuckDuckGo, Self::Google, Self::Bing, Self::Brave];

    pub fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
            Self::Brave => "Brave Search",
        }
    }

    pub fn search_url(self, query: &str) -> String {
        let base = match self {
            Self::DuckDuckGo => "https://duckduckgo.com/",
            Self::Google => "https://www.google.com/search",
            Self::Bing => "https://www.bing.com/search",
            Self::Brave => "https://search.brave.com/search",
        };
        Url::parse_with_params(base, [("q", query)]).expect("constant base").into()
    }
}

/// The URL to open for `text`: an address if it looks like one, else a search.
/// Schemes that could run code in the current page (`javascript:`) are searched for, never opened.
pub fn resolve(text: &str, engine: SearchEngine) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some((scheme, _)) = text.split_once(':') {
        let scheme = scheme.to_ascii_lowercase();
        if matches!(scheme.as_str(), "http" | "https" | "file") {
            if let Ok(url) = Url::parse(text) {
                return Some(url.into());
            }
        }
    }
    if looks_like_host(text) {
        let scheme = if is_local(text) { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
            return Some(url.into());
        }
    }
    Some(engine.search_url(text))
}

fn authority(text: &str) -> &str {
    text.split(['/', '?', '#']).next().unwrap_or(text)
}

fn host_without_port(text: &str) -> Option<&str> {
    let authority = authority(text);
    if authority.starts_with('[') {
        return authority.split_inclusive(']').next();
    }
    match authority.split_once(':') {
        Some((host, port)) => port.parse::<u16>().is_ok().then_some(host),
        None => Some(authority),
    }
}

fn is_local(text: &str) -> bool {
    let Some(host) = host_without_port(text) else { return false };
    // `Host::parse` also reads "42" and "3.5" as IPv4 addresses. People who type those are searching.
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || (host.starts_with('[') && Host::parse(host).is_ok())
}

fn looks_like_host(text: &str) -> bool {
    if text.contains(char::is_whitespace) || text.contains('@') {
        return false;
    }
    if is_local(text) {
        return true;
    }
    let Some(host) = host_without_port(text) else { return false };
    let host = host.strip_suffix('.').unwrap_or(host);
    let Some((_, tld)) = host.rsplit_once('.') else { return false };
    tld.chars().count() >= 2
        && tld.chars().all(|c| c.is_alphabetic() || c == '-' || (tld.starts_with("xn--") && c.is_ascii_digit()))
        && host.split('.').all(|label| !label.is_empty())
        && matches!(Host::parse(host), Ok(Host::Domain(_)))
}

/// Host without a leading `www.`; engine choices are remembered under this name.
pub fn site_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_string())
}

const MEDIA: [&str; 13] = ["mp4", "m4v", "webm", "mov", "ogv", "mp3", "m4a", "aac", "oga", "ogg", "opus", "flac", "wav"];

/// Whether the address names a film or a sound itself, not a page about it.
pub fn is_media(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    url.path().rsplit_once('.').is_some_and(|(_, kind)| MEDIA.iter().any(|m| kind.eq_ignore_ascii_case(m)))
}

/// `(host, rest)` for showing an address with the host emphasised.
pub fn display_host(url: &str) -> (String, String) {
    match Url::parse(url) {
        Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => {
            let mut host = parsed.host_str().unwrap_or_default().to_string();
            if let Some(port) = parsed.port() {
                host.push_str(&format!(":{port}"));
            }
            let start = url.find("://").map_or(0, |i| i + 3);
            let rest = url[start..].find(['/', '?', '#']).map_or("", |i| &url[start + i..]);
            (host, if rest == "/" { String::new() } else { rest.to_string() })
        }
        _ => (url.to_string(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> String {
        resolve(text, SearchEngine::DuckDuckGo).unwrap()
    }

    #[test]
    fn addresses_open() {
        assert_eq!(open("example.com"), "https://example.com/");
        assert_eq!(open(" example.com/a?b=c "), "https://example.com/a?b=c");
        assert_eq!(open("http://example.com"), "http://example.com/");
        assert_eq!(open("localhost:8080/x"), "http://localhost:8080/x");
        assert_eq!(open("192.168.1.1"), "http://192.168.1.1/");
        assert_eq!(open("[::1]:3000"), "http://[::1]:3000/");
        assert_eq!(open("example.com:8443"), "https://example.com:8443/");
    }

    #[test]
    fn everything_else_is_searched() {
        for text in ["rust", "what is 3.5", "3.5", "42", "a@b.com", "node.js tutorial", "foo:bar", "e.g"] {
            assert!(open(text).starts_with("https://duckduckgo.com/?q="), "{text} -> {}", open(text));
        }
        assert_eq!(resolve("  ", SearchEngine::Google), None);
    }

    #[test]
    fn script_addresses_never_run() {
        for text in ["javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,x", "vbscript:x"] {
            assert!(open(text).starts_with("https://duckduckgo.com/"), "{text}");
        }
    }

    #[test]
    fn search_text_is_escaped() {
        assert_eq!(SearchEngine::Google.search_url("a&b c"), "https://www.google.com/search?q=a%26b+c");
    }

    #[test]
    fn hosts() {
        assert_eq!(site_of("https://www.example.com/x").as_deref(), Some("example.com"));
        assert_eq!(site_of("about:blank"), None);
        assert_eq!(display_host("https://example.com/a/b"), ("example.com".into(), "/a/b".into()));
        assert_eq!(display_host("http://localhost:81/"), ("localhost:81".into(), String::new()));
    }
}
