//! Server-Sent Events parsing and the HTTP/SSE AG-UI client.

use std::time::Duration;

use futures::StreamExt;
use sewana_core::{Event, RunAgentInput};
use tokio_util::sync::CancellationToken;

use crate::{AgentInfo, RunUpdate, Sender, TransportError};

/// Incremental SSE parser (WHATWG event-stream format): feed it bytes as they arrive and
/// it returns the `data` payload of every complete event.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
    pending: Vec<u8>,
    data: Option<String>,
    last_was_cr: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed raw bytes; returns completed event payloads in order.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        // Keep incomplete UTF-8 sequences until the rest arrives.
        self.pending.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(s) => s.len(),
            Err(e) => e.valid_up_to(),
        };
        let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
        self.pending.drain(..valid);
        let mut out = Vec::new();
        for ch in text.chars() {
            match ch {
                '\n' if self.last_was_cr => self.last_was_cr = false,
                '\r' | '\n' => {
                    self.last_was_cr = ch == '\r';
                    let line = std::mem::take(&mut self.buffer);
                    if let Some(payload) = self.line(&line) {
                        out.push(payload);
                    }
                }
                _ => {
                    self.last_was_cr = false;
                    self.buffer.push(ch);
                }
            }
        }
        out
    }

    /// End of stream: a final event without its blank line still counts.
    pub fn finish(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.buffer);
        if !line.is_empty() {
            let _ = self.line(&line);
        }
        self.data.take()
    }

    fn line(&mut self, line: &str) -> Option<String> {
        if line.is_empty() {
            return self.data.take();
        }
        if line.starts_with(':') {
            return None; // comment / keep-alive
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        if field == "data" {
            match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_string()),
            }
        }
        // `event`, `id` and `retry` carry nothing AG-UI uses.
        None
    }
}

/// Connection settings for an HTTP agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpEndpoint {
    /// The run URL (`POST` target), e.g. `http://127.0.0.1:8000/`.
    pub url: String,
    /// Sent as `Authorization: Bearer <token>`.
    pub token: Option<String>,
}

impl HttpEndpoint {
    pub fn new(url: impl Into<String>) -> Self {
        HttpEndpoint { url: url.into(), token: None }
    }

    fn sibling(&self, path: &str) -> String {
        format!("{}/{path}", self.url.trim_end_matches('/'))
    }
}

#[derive(Debug, Clone)]
pub struct HttpOptions {
    pub connect_timeout: Duration,
    /// Give up when no bytes arrive for this long during a run.
    pub idle_timeout: Duration,
    /// Retries for failures before any response (connection refused, 502/503/504).
    pub retries: u32,
    pub retry_backoff: Duration,
}

impl Default for HttpOptions {
    fn default() -> Self {
        HttpOptions {
            connect_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(300),
            retries: 2,
            retry_backoff: Duration::from_millis(500),
        }
    }
}

pub(crate) fn client(options: &HttpOptions) -> Result<reqwest::Client, TransportError> {
    reqwest::Client::builder()
        .connect_timeout(options.connect_timeout)
        .user_agent(concat!("sewana/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| TransportError::Connect(e.to_string()))
}

fn request(
    client: &reqwest::Client,
    endpoint: &HttpEndpoint,
    url: &str,
    get: bool,
) -> reqwest::RequestBuilder {
    let builder = if get { client.get(url) } else { client.post(url) };
    match &endpoint.token {
        Some(token) => builder.bearer_auth(token),
        None => builder,
    }
}

/// A reqwest error in words: the root cause and where, instead of the top-level
/// "error sending request for url (...)".
pub(crate) fn describe(error: &reqwest::Error, url: &str) -> String {
    use std::error::Error as _;
    let mut causes: Vec<String> = Vec::new();
    let mut source = error.source();
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>()
            && io.kind() == std::io::ErrorKind::ConnectionRefused
        {
            return format!("nothing is listening at {url}; is the agent running?");
        }
        let text = cause.to_string();
        if !causes.iter().any(|c| c.contains(&text)) {
            causes.push(text);
        }
        source = cause.source();
    }
    if error.is_timeout() {
        return format!("{url} did not answer in time");
    }
    match causes.last() {
        Some(root) => format!("{url}: {root}"),
        None => format!("{url}: {error}"),
    }
}

/// Fetch `GET {url}/info` (served by the `sewana` Python package; other servers may not).
pub(crate) async fn fetch_info(
    client: &reqwest::Client,
    endpoint: &HttpEndpoint,
) -> Result<Option<AgentInfo>, TransportError> {
    let response = request(client, endpoint, &endpoint.sibling("info"), true)
        .send()
        .await
        .map_err(|e| TransportError::Connect(describe(&e, &endpoint.url)))?;
    match response.status().as_u16() {
        200 => response.json().await.map(Some).map_err(|e| TransportError::Protocol(e.to_string())),
        401 | 403 => Err(TransportError::Unauthorized),
        _ => Ok(None),
    }
}

/// Run once over HTTP/SSE, forwarding every event to `tx`.
pub(crate) async fn run_http(
    client: &reqwest::Client,
    endpoint: &HttpEndpoint,
    options: &HttpOptions,
    input: &RunAgentInput,
    tx: &Sender,
    cancel: &CancellationToken,
) -> Result<(), TransportError> {
    let body = serde_json::to_vec(input).map_err(|e| TransportError::Protocol(e.to_string()))?;
    let mut attempt = 0;
    let response = loop {
        let sent = request(client, endpoint, &endpoint.url, false)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.clone())
            .send();
        let result = tokio::select! {
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            r = sent => r,
        };
        let retryable = match &result {
            Err(e) => e.is_connect() || e.is_timeout(),
            Ok(r) => matches!(r.status().as_u16(), 502..=504),
        };
        if retryable && attempt < options.retries {
            attempt += 1;
            let reason = match &result {
                Err(e) => describe(e, &endpoint.url),
                Ok(r) => format!("HTTP {}", r.status()),
            };
            tracing::warn!(attempt, %reason, "agent request failed, retrying");
            tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep(options.retry_backoff * attempt) => {}
            }
            continue;
        }
        break result.map_err(|e| TransportError::Connect(describe(&e, &endpoint.url)))?;
    };

    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(TransportError::Unauthorized);
    }
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(TransportError::Http {
            status: status.as_u16(),
            body: text.chars().take(2000).collect(),
        });
    }
    let content_type =
        response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !content_type.starts_with("text/event-stream") {
        return Err(TransportError::Protocol(format!(
            "expected text/event-stream, got {content_type:?}; is this an AG-UI endpoint?"
        )));
    }

    let mut stream = response.bytes_stream();
    let mut parser = SseParser::new();
    let mut terminal = false;
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            n = tokio::time::timeout(options.idle_timeout, stream.next()) => n,
        };
        let chunk = match next {
            Err(_) => return Err(TransportError::Timeout(options.idle_timeout)),
            Ok(None) => break,
            Ok(Some(Err(e))) => {
                let reason = describe(&e, &endpoint.url);
                return Err(TransportError::Connect(format!("the connection dropped mid-run ({reason})")));
            }
            Ok(Some(Ok(bytes))) => bytes,
        };
        for payload in parser.feed(&chunk) {
            terminal |= forward(&payload, tx).await?;
        }
    }
    if let Some(payload) = parser.finish() {
        terminal |= forward(&payload, tx).await?;
    }
    if terminal { Ok(()) } else { Err(TransportError::IncompleteStream) }
}

/// Parse one payload and send it; returns whether it ended the run.
pub(crate) async fn forward(payload: &str, tx: &Sender) -> Result<bool, TransportError> {
    if payload.trim().is_empty() {
        return Ok(false);
    }
    match Event::from_json(payload) {
        Ok(event) => {
            let terminal = event.is_terminal();
            tx.send(RunUpdate::Event(event)).await.map_err(|_| TransportError::Closed)?;
            Ok(terminal)
        }
        Err(e) => {
            // One bad event should not end the run: report it and keep reading.
            let error = TransportError::Protocol(format!("unparseable event: {e}"));
            tx.send(RunUpdate::Warning(error)).await.map_err(|_| TransportError::Closed)?;
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_split_across_chunks() {
        let mut p = SseParser::new();
        assert!(p.feed(b"data: {\"a\"").is_empty());
        assert_eq!(p.feed(b":1}\n\ndata: x\n"), vec!["{\"a\":1}".to_string()]);
        assert_eq!(p.feed(b"\n"), vec!["x".to_string()]);
    }

    #[test]
    fn handles_crlf_comments_multiline_and_other_fields() {
        let mut p = SseParser::new();
        let out = p.feed(b": keep-alive\r\nevent: message\r\nid: 7\r\ndata: one\r\ndata:two\r\n\r\n");
        assert_eq!(out, vec!["one\ntwo".to_string()]);
    }

    #[test]
    fn keeps_split_utf8() {
        let mut p = SseParser::new();
        let bytes = "data: 32°C\n\n".as_bytes();
        let cut = bytes.iter().position(|&b| b == 0xC2).expect("degree sign") + 1;
        assert!(p.feed(&bytes[..cut]).is_empty());
        assert_eq!(p.feed(&bytes[cut..]), vec!["32°C".to_string()]);
    }

    #[test]
    fn final_event_without_blank_line() {
        let mut p = SseParser::new();
        assert!(p.feed(b"data: last").is_empty());
        assert_eq!(p.finish(), Some("last".to_string()));
    }

    #[test]
    fn sibling_urls() {
        assert_eq!(HttpEndpoint::new("http://h:8000/").sibling("info"), "http://h:8000/info");
        assert_eq!(HttpEndpoint::new("http://h/agent").sibling("info"), "http://h/agent/info");
    }
}
