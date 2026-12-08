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
    let input = match &args.input {
        Some(path) => {
            let text =
                std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            serde_json::from_str::<RunAgentInput>(&text).context("parsing RunAgentInput")?
        }
        None => RunAgentInput::new(
            format!("tail-{}", uuid::Uuid::new_v4()),
            format!("run-{}", uuid::Uuid::new_v4()),
            vec![Message::user(format!("user-{}", uuid::Uuid::new_v4()), args.message.clone())],
        ),
    };

    let transport = Transport::new()?;
    let mut thread = Thread::new(input.thread_id.clone());
    if args.input.is_none() {
        thread.add_user_message("user", args.message.clone());
    }
    eprintln!("→ {} (thread {}, run {})", endpoint.describe(), input.thread_id, input.run_id);
    let run = transport.run(&endpoint, input);
    let stdout = std::io::stdout();
    let mut failed = None;
    while let Ok(update) = run.updates.recv_blocking() {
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
            RunUpdate::Failed(e) => {
                failed = Some(e);
                break;
            }
            RunUpdate::Done => break,
        }
    }
    if args.transcript {
        println!("\n{}", thread.transcript());
    }
    for issue in &thread.issues {
        eprintln!("protocol issue #{} {}: {}", issue.seq, issue.event_type, issue.message);
    }
    match failed {
        Some(e) => bail!("{e}"),
        None => Ok(()),
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
