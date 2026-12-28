//! # sewana-transport
//!
//! Talking to AG-UI agents: HTTP + Server-Sent Events, and stdio for agents the app
//! launches itself. All I/O runs on a private Tokio runtime ([`Transport`]); callers get
//! [`RunUpdate`]s over an `async_channel`, so a GPUI app (or any executor) can consume them
//! without Tokio. No GPUI dependency.
//!
//! ```no_run
//! use sewana_core::{Message, RunAgentInput};
//! use sewana_transport::{AgentEndpoint, RunUpdate, Transport};
//!
//! let transport = Transport::new().unwrap();
//! let input = RunAgentInput::new("thread-1", "run-1", vec![Message::user("u1", "Hello")]);
//! let run = transport.run(&AgentEndpoint::http("http://127.0.0.1:8000/"), input);
//! while let Ok(update) = run.updates.recv_blocking() {
//!     match update {
//!         RunUpdate::Ready(agent) => println!("this is {}", agent.name),
//!         RunUpdate::Event(event) => println!("{}", event.to_json()),
//!         RunUpdate::Warning(w) => eprintln!("warning: {w}"),
//!         RunUpdate::Failed(e) => { eprintln!("failed: {e}"); break }
//!         RunUpdate::Done => break,
//!     }
//! }
//! ```

use std::time::Duration;

use serde::{Deserialize, Serialize};
use sewana_core::Event;

pub mod runtime;
pub mod sse;
pub mod stdio;

pub use runtime::{AgentEndpoint, RunHandle, Transport};
pub use sse::{HttpEndpoint, HttpOptions, SseParser};
pub use stdio::StdioCommand;

/// What a run reports, in order: events and warnings, then exactly one `Done` or `Failed`.
#[derive(Debug)]
pub enum RunUpdate {
    /// Who the agent is: the first update of a run by an agent this app launched.
    Ready(Box<AgentInfo>),
    Event(Event),
    /// Something went wrong but the run continues (e.g. one unparseable event).
    Warning(TransportError),
    /// The transport failed; no more events will come.
    Failed(TransportError),
    /// The stream ended after a terminal event.
    Done,
}

pub(crate) type Sender = async_channel::Sender<RunUpdate>;

/// Who an agent says it is (`GET /info`, or the stdio ready event).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub framework: String,
    #[serde(default)]
    pub protocol_version: String,
    #[serde(default)]
    pub sewana: String,
    /// How the agent wants to look. Anything unusable in it is left out.
    #[serde(default, skip_serializing_if = "Branding::is_empty")]
    pub branding: Branding,
}

/// A logo, an accent colour and a welcome text. An agent's own come over the network: check
/// them before use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Branding {
    /// A picture as a `data:` URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// `#rrggbb`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// What an empty chat says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub welcome: Option<String>,
}

impl Branding {
    pub fn is_empty(&self) -> bool {
        *self == Branding::default()
    }
}

impl<'de> Deserialize<'de> for Branding {
    /// Never fails: looks are no reason to refuse an agent.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
        Ok(Branding { logo: text("logo"), accent: text("accent"), welcome: text("welcome") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_branding_does_not_hide_the_agent() {
        for (branding, accent) in
            [(r##"{"accent": "#0F766E", "logo": 5}"##, Some("#0F766E")), ("null", None), ("[1]", None)]
        {
            let info = format!(r#"{{"name": "orders", "branding": {branding}}}"#);
            let info: AgentInfo = serde_json::from_str(&info).expect("info");
            assert_eq!(info.name, "orders");
            assert_eq!(info.branding, Branding { accent: accent.map(Into::into), ..Branding::default() });
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("could not reach the agent: {0}")]
    Connect(String),
    #[error("the agent rejected the credentials (401/403); check the connection's token")]
    Unauthorized,
    #[error("the agent answered HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("no data from the agent for {0:?}")]
    Timeout(Duration),
    #[error("the stream ended before RUN_FINISHED or RUN_ERROR")]
    IncompleteStream,
    #[error("could not start the agent: {0}")]
    Spawn(String),
    #[error("{0}")]
    AgentExited(String),
    #[error("cancelled")]
    Cancelled,
    #[error("the receiver went away")]
    Closed,
}
