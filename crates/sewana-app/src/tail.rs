//! `sewana tail <url>`: run an agent once and print its live event stream.
//! Handy for debugging adapters; needs no GUI.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, bail};
use sewana_core::{Message, RunAgentInput};
use sewana_store::Thread;
use sewana_transport::{AgentEndpoint, HttpEndpoint, RunUpdate, StdioCommand, Transport};

#[derive(Debug, clap::Args)]
pub struct TailArgs {
    /// Agent URL (HTTP/SSE). Use --stdio instead to launch a local agent.
    #[arg(required_unless_present = "stdio")]
    pub url: Option<String>,
    /// Launch a local agent over stdio, e.g. "uv run sewana serve app.py:agent -t stdio".
    #[arg(long, conflicts_with = "url")]
    pub stdio: Option<String>,
    /// The user message to send.
    #[arg(short, long, default_value = "Hello!")]
    pub message: String,
    /// Send this RunAgentInput JSON file instead of a message.
    #[arg(long, conflicts_with = "message")]
    pub input: Option<PathBuf>,
    /// Follow-up message, sent as a new run on the same thread once the previous run
    /// finishes, with the history the app would send. Repeat for more turns.
    #[arg(long, value_name = "MESSAGE")]
    pub then: Vec<String>,
    /// Bearer token (default: $SEWANA_TOKEN).
    #[arg(long, env = "SEWANA_TOKEN")]
    pub token: Option<String>,
    /// Print the reduced transcript at the end, as the app would show it.
    #[arg(long)]
    pub transcript: bool,
    /// Print only event types, not whole events.
    #[arg(long)]
    pub brief: bool,
}

pub fn run(args: TailArgs) -> anyhow::Result<()> {
    let endpoint = match (&args.url, &args.stdio) {
        (Some(url), _) => AgentEndpoint::Http(HttpEndpoint { url: url.clone(), token: args.token.clone() }),
        (None, Some(cmd)) => {
            let mut parts = cmd.split_whitespace().map(str::to_string);
            let program = parts.next().context("empty --stdio command")?;
            AgentEndpoint::Stdio(StdioCommand::new(program, parts))
        }
        (None, None) => bail!("give a URL or --stdio"),
    };
    let mut thread;
    let input = match &args.input {
        Some(path) => {
            let text =
                std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let input = serde_json::from_str::<RunAgentInput>(&text).context("parsing RunAgentInput")?;
            thread = Thread::new(input.thread_id.clone());
            input
        }
        None => {
            let user_id = format!("user-{}", uuid::Uuid::new_v4());
            let input = RunAgentInput::new(
                format!("tail-{}", uuid::Uuid::new_v4()),
                format!("run-{}", uuid::Uuid::new_v4()),
                vec![Message::user(user_id.clone(), args.message.clone())],
            );
            thread = Thread::new(input.thread_id.clone());
            thread.add_user_message(user_id, args.message.clone());
            input
        }
    };

    let transport = Transport::new()?;
    let mut result = run_once(&transport, &endpoint, input, &mut thread, &args);
    for message in &args.then {
        if result.is_err() {
            break;
        }
        thread.add_user_message(format!("user-{}", uuid::Uuid::new_v4()), message.clone());
        let input = thread.next_input(format!("run-{}", uuid::Uuid::new_v4()), Vec::new(), Vec::new());
        result = run_once(&transport, &endpoint, input, &mut thread, &args);
    }
    if args.transcript {
        println!("\n{}", thread.transcript());
    }
    for issue in &thread.issues {
        eprintln!("protocol issue #{} {}: {}", issue.seq, issue.event_type, issue.message);
    }
    result
}

/// Runs the agent once, printing events and folding them into `thread`.
fn run_once(
    transport: &Transport,
    endpoint: &AgentEndpoint,
    input: RunAgentInput,
    thread: &mut Thread,
    args: &TailArgs,
) -> anyhow::Result<()> {
    eprintln!("→ {} (thread {}, run {})", endpoint.describe(), input.thread_id, input.run_id);
    let run = transport.run(endpoint, input);
    let stdout = std::io::stdout();
    loop {
        let update = transport.block_on(async {
            tokio::select! {
                update = run.updates.recv() => Some(update),
                _ = tokio::signal::ctrl_c() => None,
            }
        });
        let Some(update) = update else {
            // Dropping the run and the transport tells the agent to stop.
            bail!("interrupted");
        };
        let Ok(update) = update else { break };
        match update {
            RunUpdate::Event(event) => {
                let mut out = stdout.lock();
                if args.brief {
                    writeln!(out, "{}", event.type_name())?;
                } else {
                    writeln!(out, "{}", event.to_json())?;
                }
                out.flush()?;
                thread.apply_at(&event, Some(now_ms()));
            }
            RunUpdate::Warning(w) => eprintln!("warning: {w}"),
            RunUpdate::Failed(e) => bail!("{e}"),
            RunUpdate::Ready(_) => {}
            RunUpdate::Done => break,
        }
    }
    Ok(())
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
