//! Requests that the app itself makes, for add-ons and for the add-on catalogue.

use base64::prelude::*;
use serde_json::{json, Value};
use std::{sync::OnceLock, time::Duration};
use ureq::{http::Request, tls::{RootCerts, TlsConfig}, Agent};

pub struct Ask {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Bytes the answer may have.
    pub limit: u64,
}

impl Default for Ask {
    fn default() -> Self {
        Self { url: String::new(), method: "GET".into(), headers: Vec::new(), body: None, limit: 64_000_000 }
    }
}

pub struct Answer {
    pub status: u16,
    pub reason: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn to_json(self) -> Value {
        json!({ "status": self.status, "statusText": self.reason, "url": self.url, "headers": self.headers, "body": BASE64_STANDARD.encode(self.body) })
    }
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        Agent::config_builder().tls_config(tls).http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).build().into()
    })
}

pub fn load(ask: Ask) -> Result<Answer, String> {
    use ureq::ResponseExt;
    let mut request = Request::builder().method(ask.method.as_str()).uri(&ask.url);
    // The body arrives unpacked, so the client has to ask for what it can unpack.
    for (name, value) in ask.headers.iter().filter(|(n, _)| !["accept-encoding", "host", "content-length"].contains(&n.to_lowercase().as_str())) {
        request = request.header(name, value);
    }
    let request = request.body(ask.body.unwrap_or_default()).map_err(|e| e.to_string())?;
    let mut response = agent().run(request).map_err(|e| e.to_string())?;
    let gone = ["content-encoding", "content-length", "transfer-encoding", "set-cookie"];
    let headers = response.headers().iter().filter(|(n, _)| !gone.contains(&n.as_str()));
    Ok(Answer {
        status: response.status().as_u16(),
        reason: response.status().canonical_reason().unwrap_or("").into(),
        url: response.get_uri().to_string(),
        headers: headers.map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect(),
        body: response.body_mut().with_config().limit(ask.limit).read_to_vec().map_err(|e| e.to_string())?,
    })
}

pub fn json(url: &str) -> Result<Value, String> {
    let answer = load(Ask { url: url.into(), ..Default::default() })?;
    if answer.status != 200 {
        return Err(format!("The site answered with error {}", answer.status));
    }
    serde_json::from_slice(&answer.body).map_err(|e| e.to_string())
}

pub fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
