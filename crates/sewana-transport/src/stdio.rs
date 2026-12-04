//! stdio transport: the app launches the agent (`sewana serve app.py:agent -t stdio`) and
//! talks newline-delimited JSON over its stdin/stdout. See the Python
//! `sewana.transports.stdio` module for the protocol.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sewana_core::{Event, RunAgentInput};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_util::sync::CancellationToken;

use crate::sse::forward;
use crate::{AgentInfo, Sender, TransportError};

const STDERR_TAIL: usize = 80;
pub const READY_EVENT: &str = "sewana.ready";

/// How to start a local agent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StdioCommand {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

impl StdioCommand {
    pub fn new(program: impl Into<String>, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        StdioCommand {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            cwd: None,
            env: Vec::new(),
        }
    }

    /// `<python> -m sewana serve <target> -t stdio` with a chosen interpreter.
    pub fn python(python: impl Into<String>, target: impl Into<String>) -> Self {
        Self::new(
            python,
            ["-m".to_string(), "sewana".into(), "serve".into(), target.into(), "-t".into(), "stdio".into()],
        )
    }

    /// `uv run --project <dir> sewana serve <target> -t stdio`: the project's own environment.
    pub fn uv(project: impl Into<PathBuf>, target: impl Into<String>) -> Self {
        let project = project.into();
        let mut cmd = Self::new(
            "uv",
            [
                "run".to_string(),
                "--project".into(),
                project.display().to_string(),
                "sewana".into(),
                "serve".into(),
                target.into(),
                "-t".into(),
                "stdio".into(),
            ],
        );
        cmd.cwd = Some(project);
        cmd
    }

    pub fn display(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A running agent process.
pub(crate) struct StdioProcess {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    pub(crate) info: AgentInfo,
}

impl StdioProcess {
    pub(crate) async fn spawn(
        command: &StdioCommand,
        ready_timeout: Duration,
    ) -> Result<Self, TransportError> {
        let mut cmd = Command::new(&command.program);
        cmd.args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("PYTHONUNBUFFERED", "1");
        if let Some(cwd) = &command.cwd {
            cmd.current_dir(cwd);
        }
        for (k, v) in &command.env {
            cmd.env(k, v);
        }
        let mut child =
            cmd.spawn().map_err(|e| TransportError::Spawn(format!("{}: {e}", command.display())))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(TransportError::Spawn("could not open the agent's stdio pipes".into()));
        };

        let tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL)));
        let sink = tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!(target: "sewana::agent", "{line}");
                if let Ok(mut t) = sink.lock() {
                    if t.len() == STDERR_TAIL {
                        t.pop_front();
                    }
                    t.push_back(line);
                }
            }
        });

        let mut process = StdioProcess {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            stderr: tail,
            info: AgentInfo::default(),
        };
        let ready = tokio::time::timeout(ready_timeout, process.wait_ready()).await;
        match ready {
            Ok(Ok(info)) => {
                process.info = info;
                Ok(process)
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(TransportError::Spawn(format!(
                "the agent did not start within {}s{}",
                ready_timeout.as_secs(),
                process.stderr_excerpt()
            ))),
        }
    }

    async fn wait_ready(&mut self) -> Result<AgentInfo, TransportError> {
        loop {
            let Some(line) = self.next_line().await? else {
                return Err(self.exited().await);
            };
            match Event::from_json(&line) {
                Ok(Event::Custom(c)) if c.name == READY_EVENT => {
                    return serde_json::from_value(c.value)
                        .map_err(|e| TransportError::Protocol(e.to_string()));
                }
                _ => tracing::warn!("ignoring agent output before ready: {line}"),
            }
        }
    }

    async fn next_line(&mut self) -> Result<Option<String>, TransportError> {
        self.lines.next_line().await.map_err(|e| TransportError::Connect(e.to_string()))
    }

    pub(crate) fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stderr_excerpt(&self) -> String {
        let tail =
            self.stderr.lock().map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default();
        if tail.trim().is_empty() { String::new() } else { format!("\n--- agent stderr ---\n{tail}") }
    }

    async fn exited(&mut self) -> TransportError {
        let status = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
        // Let the stderr reader catch up before quoting it.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let code = match status {
            Ok(Ok(s)) => s.code().map_or_else(|| "a signal".into(), |c| format!("code {c}")),
            _ => "an unknown status".into(),
        };
        TransportError::AgentExited(format!("the agent process exited with {code}{}", self.stderr_excerpt()))
    }

    async fn write_line(&mut self, line: &str) -> Result<(), TransportError> {
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\n');
        self.stdin.write_all(&bytes).await.map_err(|e| TransportError::Connect(e.to_string()))?;
        self.stdin.flush().await.map_err(|e| TransportError::Connect(e.to_string()))
    }

    pub(crate) async fn run(
        &mut self,
        input: &RunAgentInput,
        tx: &Sender,
        cancel: &CancellationToken,
    ) -> Result<(), TransportError> {
        let json = serde_json::to_string(input).map_err(|e| TransportError::Protocol(e.to_string()))?;
        self.write_line(&json).await?;
        let mut cancelling = false;
        loop {
            let line = if cancelling {
                // The agent answers CANCEL with RUN_ERROR; give it a moment, then stop waiting.
                match tokio::time::timeout(Duration::from_secs(5), self.next_line()).await {
                    Ok(line) => line?,
                    Err(_) => {
                        let _ = self.child.start_kill();
                        return Err(TransportError::Cancelled);
                    }
                }
            } else {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        cancelling = true;
                        self.write_line(r#"{"type":"CANCEL"}"#).await?;
                        continue;
                    }
                    line = self.next_line() => line?,
                }
            };
            let Some(line) = line else {
                return Err(self.exited().await);
            };
            if forward(&line, tx).await? {
                return if cancelling { Err(TransportError::Cancelled) } else { Ok(()) };
            }
        }
    }

    pub(crate) async fn shutdown(mut self) {
        drop(self.stdin); // EOF: the agent finishes and exits
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }
}
