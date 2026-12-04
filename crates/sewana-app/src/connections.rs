//! Saved agent connections: a URL to an HTTP agent, or a command that launches a local one.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sewana_transport::{AgentEndpoint, HttpEndpoint, StdioCommand};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionKind {
    /// An agent already running behind HTTP/SSE.
    Http {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// The app launches `sewana serve <target> -t stdio` itself.
    Launch {
        /// `module:attr` or `path/to/file.py:attr`.
        target: String,
        /// Run inside this uv project (`uv run --project`); takes precedence over `python`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uv_project: Option<PathBuf>,
        /// Interpreter to use when there is no uv project (default `python3`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        python: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// Stable key, used to group threads.
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: ConnectionKind,
}

impl Connection {
    pub fn http(name: impl Into<String>, url: impl Into<String>) -> Self {
        let url = url.into();
        Connection { id: url.clone(), name: name.into(), kind: ConnectionKind::Http { url, token: None } }
    }

    pub fn endpoint(&self) -> AgentEndpoint {
        match &self.kind {
            ConnectionKind::Http { url, token } => {
                AgentEndpoint::Http(HttpEndpoint { url: url.clone(), token: token.clone() })
            }
            ConnectionKind::Launch { target, uv_project, python, cwd } => {
                let mut cmd = match uv_project {
                    Some(project) => StdioCommand::uv(project.clone(), target.clone()),
                    None => StdioCommand::python(
                        python.clone().unwrap_or_else(|| "python3".into()),
                        target.clone(),
                    ),
                };
                if let Some(cwd) = cwd {
                    cmd.cwd = Some(cwd.clone());
                }
                AgentEndpoint::Stdio(cmd)
            }
        }
    }

    pub fn describe(&self) -> String {
        match &self.kind {
            ConnectionKind::Http { url, .. } => url.clone(),
            ConnectionKind::Launch { target, .. } => format!("launch {target}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let c = Connection {
            id: "research".into(),
            name: "Research".into(),
            kind: ConnectionKind::Launch {
                target: "agent.py:graph".into(),
                uv_project: Some("/work/agent".into()),
                python: None,
                cwd: None,
            },
        };
        let json = serde_json::to_value(&c).expect("json");
        assert_eq!(json["kind"], "launch");
        assert_eq!(json["uv_project"], "/work/agent");
        let back: Connection = serde_json::from_value(json).expect("round trip");
        assert_eq!(back, c);
        let AgentEndpoint::Stdio(cmd) = back.endpoint() else { panic!("stdio") };
        assert_eq!(cmd.display(), "uv run --project /work/agent sewana serve agent.py:graph -t stdio");
    }
}
