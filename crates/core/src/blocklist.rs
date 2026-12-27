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
    fn blocks_hosts_and_subdomains_only() {
        let list = Blocklist::default();
        assert!(list.blocks_host("doubleclick.net"));
        assert!(list.blocks_host("ad.x.doubleclick.net"));
        assert!(!list.blocks_host("notdoubleclick.net"));
        assert!(!list.blocks_host("example.com"));
    }
}
