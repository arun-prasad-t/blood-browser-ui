//! Hosts that fast mode never contacts.

use std::collections::HashSet;

const BUILT_IN: &str = include_str!("../data/blocklist.txt");

pub struct Blocklist {
    hosts: HashSet<&'static str>,
}

impl Default for Blocklist {
    fn default() -> Self {
        let hosts = BUILT_IN.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        Self { hosts }
    }
}

impl Blocklist {
    pub fn blocks_host(&self, host: &str) -> bool {
        let mut rest = host;
        loop {
            if self.hosts.contains(rest) {
                return true;
            }
            match rest.split_once('.') {
                Some((_, parent)) => rest = parent,
                None => return false,
            }
        }
    }

    /// The same in the form that WebKit compiles, for WebKitGTK and macOS.
    pub fn webkit_rules(&self) -> String {
        let mut hosts: Vec<_> = self.hosts.iter().collect();
        hosts.sort();
        let rule = |h: &&&str| {
            let host = h.replace('.', "\\\\.");
            // A page the person opens on purpose still loads: only what other sites pull in is blocked.
            format!(r#"{{"trigger":{{"url-filter":"^https?://([^/]+\\.)?{host}[:/]","load-type":["third-party"]}},"action":{{"type":"block"}}}}"#)
        };
        format!("[{}]", hosts.iter().map(rule).collect::<Vec<_>>().join(","))
    }

    /// Patterns for engines that take wildcard URL lists.
    pub fn url_patterns(&self) -> Vec<String> {
        let mut patterns: Vec<_> =
            self.hosts.iter().flat_map(|h| [format!("*://{h}/*"), format!("*://*.{h}/*")]).collect();
        patterns.sort();
        patterns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkit_rules_are_json_with_escaped_dots() {
        let rules: serde_json::Value = serde_json::from_str(&Blocklist::default().webkit_rules()).unwrap();
        let filters: Vec<_> = rules.as_array().unwrap().iter().map(|r| r["trigger"]["url-filter"].as_str().unwrap()).collect();
        assert!(filters.contains(&r"^https?://([^/]+\.)?doubleclick\.net[:/]"));
    }

    #[test]
    fn blocks_hosts_and_subdomains_only() {
        let list = Blocklist::default();
        assert!(list.blocks_host("doubleclick.net"));
        assert!(list.blocks_host("ad.x.doubleclick.net"));
        assert!(!list.blocks_host("notdoubleclick.net"));
        assert!(!list.blocks_host("example.com"));
    }
}
