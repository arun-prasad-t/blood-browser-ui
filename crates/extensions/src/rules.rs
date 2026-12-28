//! Rules of `declarativeNetRequest`: what pages must not load.
//!
//! The engines check them, not the extension, which is fast and tells the extension nothing about
//! the pages. They take rules in two forms. WebKit compiles [`webkit`]. Others get a list of
//! addresses for each page from [`patterns`], which can't tell a picture from a script. Android's
//! engine asks about each address, and [`Filter`] answers.

use crate::package::texts;
use regex_lite::{Regex, RegexBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Block,
    Allow,
    /// Everything in a page, and in the frames below it.
    AllowPage,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub id: i64,
    priority: i64,
    kind: Kind,
    url: Option<String>,
    exact_case: bool,
    /// Hosts that are asked for something.
    to: Vec<String>,
    /// Sites whose pages ask, or don't.
    on: Vec<String>,
    not_on: Vec<String>,
    types: Vec<String>,
    not_types: Vec<String>,
    /// Only requests from a site to another one, or only those to itself.
    third_party: Option<bool>,
}

impl Rule {
    pub fn read(v: &Value) -> Result<Self, String> {
        let id = v["id"].as_i64().filter(|n| *n > 0).ok_or("A rule needs an id above 0")?;
        let bad = |what: &str| Err(format!("Rule {id}: {what} isn't supported by this browser"));
        let c = &v["condition"];
        for name in ["regexFilter", "excludedRequestDomains", "requestMethods", "excludedRequestMethods", "tabIds", "excludedTabIds", "responseHeaders", "excludedResponseHeaders"] {
            if !c[name].is_null() {
                return bad(name);
            }
        }
        let kind = match v["action"]["type"].as_str() {
            Some("block") => Kind::Block,
            Some("allow") => Kind::Allow,
            Some("allowAllRequests") => Kind::AllowPage,
            Some(other) => return bad(&format!("the action {other}")),
            None => return Err(format!("Rule {id} has no action")),
        };
        let hosts = |names: &[&str]| -> Result<Vec<String>, String> {
            let list: Vec<_> = names.iter().flat_map(|n| texts(&c[*n])).map(|h| h.to_lowercase()).collect();
            match list.iter().find(|h| h.is_empty() || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))) {
                Some(h) => Err(format!("Rule {id}: {h} isn't a domain")),
                None => Ok(list),
            }
        };
        let url = c["urlFilter"].as_str().filter(|u| !u.is_empty() && *u != "*").map(String::from);
        if url.as_ref().is_some_and(|u| !u.bytes().all(|b| (b' '..127).contains(&b))) {
            return Err(format!("Rule {id}: urlFilter may only have ASCII characters"));
        }
        let rule = Self {
            id,
            priority: v["priority"].as_i64().unwrap_or(1),
            kind,
            url,
            exact_case: c["isUrlFilterCaseSensitive"].as_bool().unwrap_or(false),
            to: hosts(&["requestDomains"])?,
            on: hosts(&["initiatorDomains", "domains"])?,
            not_on: hosts(&["excludedInitiatorDomains", "excludedDomains"])?,
            types: texts(&c["resourceTypes"]),
            not_types: texts(&c["excludedResourceTypes"]),
            third_party: c["domainType"].as_str().map(|t| t == "thirdParty"),
        };
        if !rule.on.is_empty() && !rule.not_on.is_empty() {
            return bad("initiatorDomains together with excludedInitiatorDomains");
        }
        if rule.url.is_some() && !rule.to.is_empty() {
            return bad("urlFilter together with requestDomains");
        }
        Ok(rule)
    }

    /// Sites this rule turns blocking off for.
    fn page_hosts(&self) -> Option<&[String]> {
        match self.kind {
            Kind::AllowPage => Some(&self.to),
            Kind::Allow if self.url.is_none() && self.to.is_empty() && self.types.is_empty() && !self.on.is_empty() => Some(&self.on),
            _ => None,
        }
    }
}

/// Reads a list of rules. Those this browser can't follow are left out.
pub fn read_all(v: &Value) -> Vec<Rule> {
    v.as_array().into_iter().flatten().filter_map(|r| Rule::read(r).ok()).collect()
}

fn within(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn any_within(host: &str, domains: &[String]) -> bool {
    domains.iter().any(|d| within(host, d))
}

/// The weakest first. Among equals, what allows comes last, and so wins.
fn in_order(rules: &[Rule]) -> Vec<&Rule> {
    let mut list: Vec<_> = rules.iter().collect();
    list.sort_by_key(|r| (r.priority, r.kind != Kind::Block));
    list
}

/// Rules in the form that WebKit compiles.
pub fn webkit(rules: &[Rule]) -> String {
    let mut out = Vec::new();
    for r in in_order(rules) {
        let action = json!({ "type": if r.kind == Kind::Block { "block" } else { "ignore-previous-rules" } });
        let mut push = |filter: &str, more: Value| {
            let mut trigger = json!({ "url-filter": filter });
            if r.exact_case {
                trigger["url-filter-is-case-sensitive"] = true.into();
            }
            for (k, v) in more.as_object().into_iter().flatten() {
                trigger[k.as_str()] = v.clone();
            }
            out.push(json!({ "trigger": trigger, "action": action }));
        };
        let sites = |list: &[String]| -> Value { list.iter().map(|d| format!("*{d}")).collect() };
        if let Some(hosts) = r.page_hosts() {
            let more = if hosts.is_empty() { json!({}) } else { json!({ "if-domain": sites(hosts) }) };
            push(".*", more);
            continue;
        }
        let mut more = json!({});
        if !r.on.is_empty() {
            more["if-domain"] = sites(&r.on);
        }
        if !r.not_on.is_empty() {
            more["unless-domain"] = sites(&r.not_on);
        }
        let filters: Vec<String> = match &r.url {
            Some(url) => vec![to_regex(url)],
            None if r.to.is_empty() => vec![".*".into()],
            None => r.to.iter().map(|d| format!("^[a-z]+://([^/]+\\.)?{}[:/]", escape(d))).collect(),
        };
        // Without a list of types, a page that the person opens is meant to load all the same.
        let kinds = webkit_types(r);
        for f in &filters {
            match r.third_party {
                Some(third) => {
                    let mut more = more.clone();
                    more["load-type"] = json!([if third { "third-party" } else { "first-party" }]);
                    if !r.types.is_empty() || !r.not_types.is_empty() || !third {
                        more["resource-type"] = kinds.clone();
                    }
                    push(f, more);
                }
                None if r.types.is_empty() && r.not_types.is_empty() => {
                    let mut other = more.clone();
                    other["load-type"] = json!(["third-party"]);
                    push(f, other);
                    // Asking a tracker's host while on the tracker's own site is that site's business.
                    if r.to.is_empty() {
                        let mut own = more.clone();
                        own["load-type"] = json!(["first-party"]);
                        own["resource-type"] = kinds.clone();
                        push(f, own);
                    }
                }
                None => {
                    let mut more = more.clone();
                    more["resource-type"] = kinds.clone();
                    push(f, more);
                }
            }
        }
    }
    Value::Array(out).to_string()
}

fn webkit_types(r: &Rule) -> Value {
    const ALL: [(&str, &str); 12] = [
        ("main_frame", "document"),
        ("sub_frame", "document"),
        ("stylesheet", "style-sheet"),
        ("script", "script"),
        ("image", "image"),
        ("font", "font"),
        ("media", "media"),
        ("object", "media"),
        ("xmlhttprequest", "raw"),
        ("websocket", "raw"),
        ("ping", "raw"),
        ("other", "raw"),
    ];
    let wanted = |name: &str| {
        if !r.types.is_empty() {
            return r.types.iter().any(|t| t == name);
        }
        // `document` is also the page itself.
        !name.ends_with("_frame") && !r.not_types.iter().any(|t| t == name)
    };
    let mut kinds: Vec<_> = ALL.iter().filter(|(n, _)| wanted(n)).map(|(_, k)| *k).collect();
    kinds.dedup();
    json!(kinds)
}

fn escape(text: &str) -> String {
    text.chars().flat_map(|c| (!c.is_ascii_alphanumeric()).then_some('\\').into_iter().chain([c])).collect()
}

/// `||site.test/ads^` as the kind of regular expression WebKit takes, which has no `|`.
fn to_regex(filter: &str) -> String {
    const BREAK: &str = "[^a-zA-Z0-9_.%-]";
    let (mut out, mut rest) = (String::new(), filter);
    if let Some(r) = rest.strip_prefix("||") {
        (out, rest) = ("^[a-z]+://([^/]+\\.)?".into(), r);
    } else if let Some(r) = rest.strip_prefix('|') {
        (out, rest) = ("^".into(), r);
    }
    let (rest, end) = rest.strip_suffix('|').map_or((rest, ""), |r| (r, "$"));
    let count = rest.chars().count();
    for (i, c) in rest.chars().enumerate() {
        match c {
            '*' => out += ".*",
            // The end of the address is a break too.
            '^' if i + 1 == count && end.is_empty() => out += &format!("({BREAK}.*)?$"),
            '^' => out += BREAK,
            c => out += &escape(&c.to_string()),
        }
    }
    out + end
}

/// Addresses with wildcards that a page of `host` must not load, for engines that take such a list.
pub fn patterns(rules: &[Rule], host: &str) -> Vec<String> {
    let rules = in_order(rules);
    let open = |r: &&Rule| r.page_hosts().is_some_and(|l| l.is_empty() || any_within(host, l));
    let free = rules.iter().filter(|r| open(r)).map(|r| r.priority).max();
    let applies = |r: &&&Rule| (r.on.is_empty() || any_within(host, &r.on)) && !any_within(host, &r.not_on);
    let allowed: Vec<_> = rules.iter().filter(|r| r.kind == Kind::Allow && r.url.is_none()).filter(applies).collect();
    let mut out = Vec::new();
    for r in rules.iter().filter(|r| r.kind == Kind::Block && free.is_none_or(|f| r.priority > f)).filter(applies) {
        // These engines don't look at types, and blocking a whole site for its pictures is too much.
        if !r.types.is_empty() || !r.not_types.is_empty() {
            continue;
        }
        if let Some(url) = &r.url {
            if r.third_party.is_none() {
                out.extend(to_wildcards(url));
            }
            continue;
        }
        for d in &r.to {
            let own = within(host, d);
            if own == (r.third_party == Some(false)) && !allowed.iter().any(|a| a.priority >= r.priority && any_within(d, &a.to)) {
                out.extend([format!("*://{d}/*"), format!("*://*.{d}/*")]);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn to_wildcards(filter: &str) -> Vec<String> {
    let (starts, rest): (&[&str], _) = if let Some(r) = filter.strip_prefix("||") {
        (&["*://", "*://*."], r)
    } else if let Some(r) = filter.strip_prefix('|') {
        (&[""], r)
    } else {
        (&["*"], filter)
    };
    let (rest, end) = rest.strip_suffix('|').map_or((rest, "*"), |r| (r, ""));
    let mut all: Vec<String> = starts.iter().map(|s| s.to_string()).collect();
    let count = rest.chars().count();
    for (i, c) in rest.chars().enumerate() {
        if c != '^' {
            all.iter_mut().for_each(|a| a.push(c));
            continue;
        }
        // Too many breaks would make too many lists. Such a rule is rare, and is left out.
        if all.len() > 40 {
            return Vec::new();
        }
        let last = i + 1 == count && end == "*";
        all = all.iter().flat_map(|a| ["/", "?", "&", "=", ":"].map(|b| format!("{a}{b}")).into_iter().chain(last.then(|| format!("{a}\0")))).collect();
    }
    // Zero marks an address that ends there.
    all.iter().map(|a| a.strip_suffix('\0').map_or_else(|| format!("{a}{end}"), String::from)).collect()
}

/// Answers for one address at a time whether a page may load it. Like [`patterns`], it isn't told
/// what the address is for.
#[derive(Default)]
pub struct Filter {
    rules: Vec<Rule>,
    /// Rules that name hosts, by host.
    by_host: HashMap<String, Vec<usize>>,
    /// The others, with a part that the address must have, in lower case, so that few reach the
    /// regular expression.
    by_url: Vec<(usize, String, Regex)>,
    /// Those that hold for any address.
    always: Vec<usize>,
}

impl Filter {
    pub fn new(rules: Vec<Rule>) -> Self {
        let mut f = Self::default();
        for (i, r) in rules.iter().enumerate() {
            // Blocking everything on a site because of its pictures is too much.
            if r.page_hosts().is_some() || (r.kind == Kind::Block && !(r.types.is_empty() && r.not_types.is_empty())) {
                continue;
            }
            match &r.url {
                None if r.to.is_empty() => f.always.push(i),
                None => r.to.iter().for_each(|d| f.by_host.entry(d.clone()).or_default().push(i)),
                Some(url) => {
                    let part = url.split(['*', '^', '|']).max_by_key(|p| p.len()).unwrap_or("").to_lowercase();
                    if let Ok(regex) = RegexBuilder::new(&to_regex(url)).case_insensitive(!r.exact_case).build() {
                        f.by_url.push((i, part, regex));
                    }
                }
            }
        }
        f.rules = rules;
        f
    }

    /// `page` is the host of the page that asks.
    pub fn blocks(&self, url: &str, page: &str) -> bool {
        let Some(host) = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_lowercase)) else { return false };
        // The strongest rule wins, and among equals the one that allows.
        let mut best = (i64::MIN, false);
        let mut take = |r: &Rule| best = best.max((r.priority, r.kind != Kind::Block));
        let here = |r: &Rule| (r.on.is_empty() || any_within(page, &r.on)) && !any_within(page, &r.not_on);
        let own = same_site(&host, page);
        let mut rest = host.as_str();
        loop {
            for r in self.by_host.get(rest).into_iter().flatten().map(|i| &self.rules[*i]) {
                // Asking a tracker's host while on the tracker's own site is that site's business.
                let fits = r.kind != Kind::Block || within(page, rest) == (r.third_party == Some(false));
                if fits && here(r) {
                    take(r);
                }
            }
            match rest.split_once('.') {
                Some((_, r)) => rest = r,
                None => break,
            }
        }
        let small = url.to_lowercase();
        let by_url = self.by_url.iter().filter(|(_, part, regex)| small.contains(part.as_str()) && regex.is_match(url)).map(|(i, ..)| i);
        for r in by_url.chain(&self.always).map(|i| &self.rules[*i]) {
            if r.third_party.is_none_or(|third| third != own) && here(r) {
                take(r);
            }
        }
        if best.0 == i64::MIN || best.1 {
            return false;
        }
        !self.rules.iter().any(|r| r.priority >= best.0 && r.page_hosts().is_some_and(|l| l.is_empty() || any_within(page, l)))
    }
}

/// A guess without the list of public endings: the last two names are the same.
fn same_site(a: &str, b: &str) -> bool {
    let site = |h: &str| h.rsplitn(3, '.').take(2).map(String::from).collect::<Vec<_>>();
    if a.parse::<std::net::Ipv4Addr>().is_ok() || a.contains(':') { a == b } else { site(a) == site(b) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex_lite::Regex;

    fn rule(condition: Value, action: &str, priority: i64) -> Rule {
        Rule::read(&json!({ "id": 1, "priority": priority, "action": { "type": action }, "condition": condition })).unwrap()
    }

    #[test]
    fn filters_become_regular_expressions() {
        let hit = |f: &str, u: &str| Regex::new(&to_regex(f)).unwrap().is_match(u);
        assert!(hit("||ads.test^", "https://x.ads.test/a"));
        assert!(hit("||ads.test^", "https://ads.test"));
        assert!(!hit("||ads.test^", "https://ads.test.org/"));
        assert!(!hit("||ads.test^", "https://badads.test/"));
        assert!(hit("/banner^*.js|", "https://a.test/banner/1.js"));
        assert!(!hit("/banner^*.js|", "https://a.test/banner/1.js?x"));
        assert!(!hit("|http://a", "https://b.test/?http://a"));
    }

    #[test]
    fn filters_become_wildcards() {
        let all = to_wildcards("||ads.test^");
        assert!(all.contains(&"*://*.ads.test/*".to_string()) && all.contains(&"*://ads.test".to_string()));
        assert!(!all.iter().any(|p| p == "*://ads.test*"));
        assert_eq!(to_wildcards("/banner/*.js|"), ["*/banner/*.js"]);
    }

    #[test]
    fn pages_can_be_left_alone() {
        let rules = [
            rule(json!({ "requestDomains": ["ads.test", "ok.ads2.test"] }), "block", 1),
            rule(json!({ "requestDomains": ["ads2.test"] }), "allow", 1),
            rule(json!({ "requestDomains": ["free.test"], "resourceTypes": ["main_frame"] }), "allowAllRequests", 2),
        ];
        assert_eq!(patterns(&rules, "news.test"), ["*://*.ads.test/*", "*://ads.test/*"]);
        assert!(patterns(&rules, "www.free.test").is_empty());
        // The person went to the ad company's own site.
        assert!(patterns(&rules, "www.ads.test").is_empty());
        let compiled: Value = serde_json::from_str(&webkit(&rules)).unwrap();
        let last = compiled.as_array().unwrap().last().unwrap();
        assert_eq!(last, &json!({ "trigger": { "url-filter": ".*", "if-domain": ["*free.test"] }, "action": { "type": "ignore-previous-rules" } }));
        assert_eq!(compiled[0]["trigger"], json!({ "url-filter": "^[a-z]+://([^/]+\\.)?ads\\.test[:/]", "load-type": ["third-party"] }));
    }

    #[test]
    fn single_addresses_are_judged() {
        let f = Filter::new(vec![
            rule(json!({ "requestDomains": ["ads.test", "10.0.0.1"] }), "block", 1),
            rule(json!({ "urlFilter": "/Banner^*.js" }), "block", 1),
            rule(json!({ "urlFilter": "||cdn.test/banner/good" }), "allow", 1),
            rule(json!({ "urlFilter": "||count.test^", "domainType": "thirdParty" }), "block", 1),
            rule(json!({ "urlFilter": "/photo", "resourceTypes": ["image"] }), "block", 1),
            rule(json!({ "requestDomains": ["free.test"], "resourceTypes": ["main_frame"] }), "allowAllRequests", 2),
        ]);
        let hit = |url: &str| f.blocks(url, "www.news.test");
        assert!(hit("https://x.ads.test/a") && hit("http://10.0.0.1:81/ad.js") && !hit("https://badads.test/"));
        assert!(hit("https://a.test/banner/1.js") && !hit("https://a.test/banners/1.js"));
        assert!(!hit("https://cdn.test/banner/good.js") && !hit("https://a.test/photo"));
        assert!(hit("https://count.test/1") && !f.blocks("https://count.test/1", "www.count.test"));
        assert!(!f.blocks("https://ads.test/a", "ads.test") && !f.blocks("https://ads.test/a", "m.free.test"));
        assert!(!hit("data:text/plain,ads.test") && !hit("nonsense"));
    }

    #[test]
    fn says_what_it_cannot_do() {
        let read = |c: Value, a: &str| Rule::read(&json!({ "id": 7, "action": { "type": a }, "condition": c })).unwrap_err();
        assert!(read(json!({ "regexFilter": "a" }), "block").contains("regexFilter"));
        assert!(read(json!({}), "redirect").contains("redirect"));
        assert!(read(json!({ "requestDomains": ["a/b"] }), "block").contains("isn't a domain"));
    }
}
