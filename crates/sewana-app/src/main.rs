//! `sewana`: the desktop client, plus headless helper commands.

// Shared with the GUI; the headless build only uses part of them.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
mod connections;
mod forward;
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
mod settings;
mod tail;

#[cfg(feature = "gui")]
mod app;
#[cfg(feature = "gui")]
mod appearance;
#[cfg(feature = "gui")]
mod branding;
#[cfg(feature = "gui")]
mod demo;
#[cfg(feature = "gui")]
mod launcher;
#[cfg(feature = "gui")]
mod look_form;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "sewana",
    version,
    about = "A native desktop client for AG-UI agents",
    after_help = "Serving an agent (`sewana serve app.py:agent`, `sewana info`) comes from the Python \
                  package (pip install sewana); this command hands those to it."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run an agent once and print its live AG-UI event stream.
    Tail(tail::TailArgs),
    /// Open the desktop app (the default).
    #[cfg(feature = "gui")]
    Open(app::OpenArgs),
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        // GPUI warns once per weight when the macOS-style ".SystemUIFont" is missing on
        // Linux, then falls back to an installed font; that is noise for users.
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SEWANA_LOG")
                .unwrap_or_else(|_| "warn,gpui::text_system=error".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = forward::python_command(&args) {
        std::process::exit(code);
    }
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Tail(args)) => tail::run(args),
        #[cfg(feature = "gui")]
        Some(Command::Open(args)) => app::run(args),
        #[cfg(feature = "gui")]
        None => app::run(app::OpenArgs::default()),
        #[cfg(not(feature = "gui"))]
        None => {
            eprintln!(
                "this build of sewana has no GUI (built without the `gui` feature); try `sewana tail --help`"
            );
            std::process::exit(2);
        }
    }
}
