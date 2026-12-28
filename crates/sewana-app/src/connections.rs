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
        /// The token is in the system keychain, not in the settings file.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keychain: bool,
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
    /// The scripted agent built into the app.
    Demo,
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
        Connection {
            id: url.clone(),
            name: name.into(),
            kind: ConnectionKind::Http { url, token: None, keychain: false },
        }
    }

    pub fn demo() -> Self {
        Connection { id: "demo".into(), name: "Demo agent".into(), kind: ConnectionKind::Demo }
    }

    /// A local agent the app launches: `target` is `file.py:name` or `module:name`.
    pub fn launch(target: String, uv_project: Option<PathBuf>, name: Option<String>) -> Self {
        let id = match &uv_project {
            Some(p) => format!("launch:{}:{target}", p.display()),
            None => format!("launch:{target}"),
        };
        let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| {
            // The project folder says more than "agent.py:graph" (e.g. "langgraph_chat").
            uv_project
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| target.clone())
        });
        Connection { id, name, kind: ConnectionKind::Launch { target, uv_project, python: None, cwd: None } }
    }

    /// Where to reach the agent; `None` for the demo, which runs inside the app.
    pub fn endpoint(&self) -> Option<AgentEndpoint> {
        Some(match &self.kind {
            ConnectionKind::Demo => return None,
            ConnectionKind::Http { url, token, .. } => {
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
        })
    }

    pub fn token(&self) -> Option<&str> {
        match &self.kind {
            ConnectionKind::Http { token, .. } => token.as_deref(),
            ConnectionKind::Launch { .. } | ConnectionKind::Demo => None,
        }
    }

    pub fn in_keychain(&self) -> bool {
        matches!(self.kind, ConnectionKind::Http { keychain: true, .. })
    }

    pub fn describe(&self) -> String {
        match &self.kind {
            ConnectionKind::Http { url, .. } => url.clone(),
            ConnectionKind::Launch { target, .. } => format!("launch {target}"),
            ConnectionKind::Demo => "scripted, no AI model".into(),
        }
    }
}

/// Resolve `sewana open --launch` input against the current directory: a `file.py:name`
/// target becomes absolute, and without `--project` the nearest folder above the file
/// with a `pyproject.toml` is used as the uv project (each example has its own).
pub fn resolve_launch(
    target: &str,
    project: Option<PathBuf>,
    cwd: &std::path::Path,
) -> Result<(String, Option<PathBuf>), String> {
    let Some((module, attr)) = target.rsplit_once(':') else {
        return Err(format!("{target:?}: expected file.py:name or module:name"));
    };
    let project = project.map(|p| if p.is_absolute() { p } else { cwd.join(p) });
    if !module.ends_with(".py") {
        return Ok((target.to_string(), project)); // a module name: nothing to resolve
    }
    let file = cwd.join(module);
    let file = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
    let project = project.or_else(|| {
        file.ancestors().skip(1).find(|dir| dir.join("pyproject.toml").is_file()).map(PathBuf::from)
    });
    Ok((format!("{}:{attr}", file.display()), project))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_resolves_the_file_and_its_project() {
        let root = std::env::temp_dir().join(format!("sewana-launch-{}", std::process::id()));
        let example = root.join("examples/chat");
        std::fs::create_dir_all(&example).expect("dirs");
        std::fs::write(example.join("pyproject.toml"), "[project]\nname='x'\n").expect("pyproject");
        std::fs::write(example.join("agent.py"), "graph = None\n").expect("agent");
        let example = example.canonicalize().expect("canonical");

        let (target, project) = resolve_launch("examples/chat/agent.py:graph", None, &root).expect("resolve");
        assert_eq!(target, format!("{}:graph", example.join("agent.py").display()));
        assert_eq!(project.as_deref(), Some(example.as_path()));
        let connection = Connection::launch(target, project, None);
        assert_eq!(connection.name, "chat");
        let Some(AgentEndpoint::Stdio(cmd)) = connection.endpoint() else { panic!("stdio") };
        assert!(cmd.display().starts_with(&format!("uv run --project {}", example.display())));

        // Modules pass through; a missing file is an error that names it.
        assert_eq!(
            resolve_launch("my_pkg.agent:graph", None, &root).expect("module").0,
            "my_pkg.agent:graph"
        );
        assert!(resolve_launch("nope.py:graph", None, &root).expect_err("missing").contains("nope.py"));
        assert!(resolve_launch("agent.py", None, &root).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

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
        let Some(AgentEndpoint::Stdio(cmd)) = back.endpoint() else { panic!("stdio") };
        assert_eq!(cmd.display(), "uv run --project /work/agent sewana serve agent.py:graph -t stdio");
    }
}
