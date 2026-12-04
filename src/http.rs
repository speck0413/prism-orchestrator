//! In-process HTTP client (ureq + rustls) replacing the `curl` child process.
//!
//! Trust rules match what `curl` did: the operating system's certificate store decides who is
//! trusted (so a Tailnet or corporate CA installed there works), nothing is skipped (no `-k`),
//! and proxy settings come from the environment. Bearer tokens are only ever placed in the
//! `Authorization` header; nothing here logs a header or a request body.

use std::time::Duration;

/// One HTTP response: the status line's code and the body as text.
#[derive(Debug, Clone)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
}

/// Options of one request.
#[derive(Debug, Clone, Default)]
pub struct HttpOptions<'a> {
    pub connect_timeout_secs: u64,
    /// Wall-clock limit for the whole request.
    pub max_time_secs: u64,
    pub bearer_token: Option<&'a str>,
    pub user_agent: Option<&'a str>,
    /// Follow redirects (curl `-L`); off by default, as the model probes never followed them.
    pub follow_redirects: bool,
}

fn agent(opts: &HttpOptions<'_>) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    let mut builder = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(opts.connect_timeout_secs.max(1))))
        .timeout_global(Some(Duration::from_secs(opts.max_time_secs.max(1))))
        // Report 4xx/5xx as a status, not an error: callers decide what a status means.
        .http_status_as_error(false)
        .max_redirects(if opts.follow_redirects { 10 } else { 0 })
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        );
    if let Some(ua) = opts.user_agent {
        builder = builder.user_agent(ua);
    }
    builder.build().into()
}

/// GET (`json_body` is `None`) or POST of a JSON body. Returns the reply for any HTTP status;
/// `Err` is a transport failure (DNS, connect, TLS, timeout) as one short line.
pub fn request(
    url: &str,
    json_body: Option<&str>,
    opts: &HttpOptions<'_>,
) -> Result<HttpReply, String> {
    let agent = agent(opts);
    let token = opts.bearer_token.map(str::trim).filter(|t| !t.is_empty());
    let result = if let Some(body) = json_body {
        let mut req = agent.post(url).header("Content-Type", "application/json");
        if let Some(t) = token {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        req.send(body.as_bytes())
    } else {
        let mut req = agent.get(url);
        if let Some(t) = token {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        req.call()
    };
    let mut response = result.map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .lossy_utf8(true)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok(HttpReply { status, body })
}

/// GET of a binary file (an archive) with redirects followed. `Err` is a transport failure, a
/// status other than 200 or a body over `max_bytes`, as one short line.
pub fn download(url: &str, opts: &HttpOptions<'_>, max_bytes: u64) -> Result<Vec<u8>, String> {
    let opts = HttpOptions {
        follow_redirects: true,
        ..opts.clone()
    };
    let mut response = agent(&opts).get(url).call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("the server answered HTTP {status}"));
    }
    response
        .body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()
        .map_err(|e| e.to_string())
}
