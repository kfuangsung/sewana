//! The transport runtime: a Tokio runtime on its own threads.
//!
//! GPUI has its own executor, so the UI never touches Tokio. It calls [`Transport::run`]
//! and reads [`RunUpdate`]s from an `async_channel::Receiver`, which works on any executor.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use sewana_core::RunAgentInput;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::sse::{HttpEndpoint, HttpOptions, client, fetch_info, run_http};
use crate::stdio::{StdioCommand, StdioProcess};
use crate::{AgentInfo, RunUpdate, TransportError};

/// Where an agent lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEndpoint {
    Http(HttpEndpoint),
    Stdio(StdioCommand),
}

impl AgentEndpoint {
    pub fn http(url: impl Into<String>) -> Self {
        AgentEndpoint::Http(HttpEndpoint::new(url))
    }

    pub fn describe(&self) -> String {
        match self {
            AgentEndpoint::Http(h) => h.url.clone(),
            AgentEndpoint::Stdio(c) => c.display(),
        }
    }
}

/// A run in flight. Drop it, or call [`RunHandle::cancel`], to stop the run.
pub struct RunHandle {
    pub run_id: String,
    pub updates: async_channel::Receiver<RunUpdate>,
    cancel: CancellationToken,
}

impl RunHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Says whether the run was cancelled, for a [`RunHandle::detached`] run's own task.
    pub fn cancel_flag(&self) -> impl Fn() -> bool + Send + 'static {
        let token = self.cancel.clone();
        move || token.is_cancelled()
    }

    /// A handle for tests, replays and in-process agents: updates come from your own sender.
    pub fn detached(run_id: impl Into<String>, updates: async_channel::Receiver<RunUpdate>) -> Self {
        RunHandle { run_id: run_id.into(), updates, cancel: CancellationToken::new() }
    }
}

impl Drop for RunHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

type StdioSlot = Arc<tokio::sync::Mutex<Option<StdioProcess>>>;

pub struct Transport {
    runtime: Runtime,
    http: reqwest::Client,
    options: HttpOptions,
    ready_timeout: Duration,
    stdio: std::sync::Mutex<HashMap<StdioCommand, StdioSlot>>,
    /// Parent of every run's cancel token.
    closing: CancellationToken,
    /// HTTP runs, and the requests that tell a server to stop one.
    http_tasks: TaskTracker,
}

/// How long quitting may wait for remote agents to hear that their runs are cancelled.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

impl Transport {
    pub fn new() -> Result<Self, TransportError> {
        Self::with_options(HttpOptions::default())
    }

    pub fn with_options(options: HttpOptions) -> Result<Self, TransportError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sewana-transport")
            .enable_all()
            .build()
            .map_err(|e| TransportError::Spawn(e.to_string()))?;
        let http = {
            let _guard = runtime.enter();
            client(&options)?
        };
        Ok(Transport {
            runtime,
            http,
            options,
            ready_timeout: Duration::from_secs(60),
            stdio: std::sync::Mutex::new(HashMap::new()),
            closing: CancellationToken::new(),
            http_tasks: TaskTracker::new(),
        })
    }

    /// How long a launched agent may take to print `sewana.ready` (imports can be slow).
    pub fn set_ready_timeout(&mut self, timeout: Duration) {
        self.ready_timeout = timeout;
    }

    /// Run the Tokio side of a future to completion from a non-async context (CLI use).
    pub fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// Start a run. Updates arrive on the handle's channel, ending with [`RunUpdate::Done`].
    pub fn run(&self, endpoint: &AgentEndpoint, input: RunAgentInput) -> RunHandle {
        let (tx, rx) = async_channel::bounded(1024);
        let cancel = self.closing.child_token();
        let token = cancel.clone();
        let run_id = input.run_id.clone();
        match endpoint.clone() {
            AgentEndpoint::Http(endpoint) => {
                let http = self.http.clone();
                let options = self.options.clone();
                let tasks = self.http_tasks.clone();
                let run = async move {
                    let result = run_http(&http, &endpoint, &options, &input, &tx, &token, &tasks).await;
                    finish(&tx, result).await;
                };
                self.http_tasks.spawn_on(run, self.runtime.handle());
            }
            AgentEndpoint::Stdio(command) => {
                let slot = self.stdio_slot(&command);
                let ready_timeout = self.ready_timeout;
                self.runtime.spawn(async move {
                    let result = async {
                        let mut guard = slot.lock().await;
                        if !guard.as_mut().is_some_and(StdioProcess::is_alive) {
                            *guard = Some(StdioProcess::spawn(&command, ready_timeout).await?);
                        }
                        let process = guard.as_mut().ok_or(TransportError::Closed)?;
                        let info = Box::new(process.info.clone());
                        let _ = tx.send(RunUpdate::Ready(info)).await;
                        let result = process.run(&input, &tx, &token).await;
                        if matches!(result, Err(TransportError::AgentExited(_))) {
                            *guard = None;
                        }
                        result
                    }
                    .await;
                    finish(&tx, result).await;
                });
            }
        }
        RunHandle { run_id, updates: rx, cancel }
    }

    /// Ask an agent who it is. HTTP agents not served by `sewana` may not say (`Ok(None)`);
    /// stdio agents are started if needed.
    pub fn info(
        &self,
        endpoint: &AgentEndpoint,
    ) -> async_channel::Receiver<Result<Option<AgentInfo>, TransportError>> {
        let (tx, rx) = async_channel::bounded(1);
        match endpoint.clone() {
            AgentEndpoint::Http(endpoint) => {
                let http = self.http.clone();
                self.runtime.spawn(async move {
                    let _ = tx.send(fetch_info(&http, &endpoint).await).await;
                });
            }
            AgentEndpoint::Stdio(command) => {
                let slot = self.stdio_slot(&command);
                let ready_timeout = self.ready_timeout;
                self.runtime.spawn(async move {
                    let mut guard = slot.lock().await;
                    let result = async {
                        if !guard.as_mut().is_some_and(StdioProcess::is_alive) {
                            *guard = Some(StdioProcess::spawn(&command, ready_timeout).await?);
                        }
                        Ok(guard.as_ref().map(|p| p.info.clone()))
                    }
                    .await;
                    let _ = tx.send(result).await;
                });
            }
        }
        rx
    }

    /// Stop a launched agent process (it restarts on the next run).
    pub fn stop_agent(&self, command: &StdioCommand) {
        let slot = self.stdio.lock().ok().and_then(|mut map| map.remove(command));
        if let Some(slot) = slot {
            self.runtime.spawn(async move {
                if let Some(process) = slot.lock().await.take() {
                    process.shutdown().await;
                }
            });
        }
    }

    fn stdio_slot(&self, command: &StdioCommand) -> StdioSlot {
        let mut map = match self.stdio.lock() {
            Ok(map) => map,
            Err(poisoned) => poisoned.into_inner(),
        };
        map.entry(command.clone()).or_default().clone()
    }
}

impl Transport {
    /// Cancel every run and stop every agent this transport launched, waiting (up to a few
    /// seconds each) for them to exit. Call it before the process exits; dropping the
    /// transport does too. Runs started afterwards are cancelled at once.
    pub fn shutdown_agents(&self) {
        self.closing.cancel();
        self.http_tasks.close();
        if !self.http_tasks.is_empty() {
            self.runtime.block_on(async {
                let _ = tokio::time::timeout(STOP_TIMEOUT, self.http_tasks.wait()).await;
            });
        }
        let slots: Vec<StdioSlot> = match self.stdio.lock() {
            Ok(mut map) => map.drain().map(|(_, s)| s).collect(),
            Err(_) => Vec::new(),
        };
        if slots.is_empty() {
            return;
        }
        self.runtime.block_on(async {
            for slot in slots {
                if let Some(process) = slot.lock().await.take() {
                    process.shutdown().await;
                }
            }
        });
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.shutdown_agents();
    }
}

async fn finish(tx: &crate::Sender, result: Result<(), TransportError>) {
    let update = match result {
        Ok(()) => RunUpdate::Done,
        Err(TransportError::Closed) => return, // nobody is listening
        Err(e) => RunUpdate::Failed(e),
    };
    let _ = tx.send(update).await;
}
