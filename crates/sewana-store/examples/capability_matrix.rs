//! Print the capability matrix (docs/capabilities.md) from the golden streams.
//!
//!     cargo run -p sewana-store --example capability_matrix > docs/capabilities.md

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use sewana_core::Event;
use sewana_store::{Capabilities, Thread};

type Row = (&'static str, fn(&Capabilities) -> bool);

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden");
    let mut by_framework: BTreeMap<String, (Capabilities, Vec<String>)> = BTreeMap::new();
    let mut dirs: Vec<_> = fs::read_dir(&root).expect("golden dir").flatten().map(|d| d.path()).collect();
    dirs.sort();
    for dir in dirs.into_iter().filter(|d| d.is_dir()) {
        let framework = dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let mut files: Vec<_> = fs::read_dir(&dir).expect("dir").flatten().map(|f| f.path()).collect();
        files.sort();
        for file in files.into_iter().filter(|f| f.extension().is_some_and(|e| e == "jsonl")) {
            let mut thread = Thread::new("t");
            for line in fs::read_to_string(&file).expect("golden").lines().filter(|l| !l.is_empty()) {
                thread.apply(&Event::from_json(line).expect("golden event"));
            }
            let entry = by_framework.entry(framework.clone()).or_default();
            entry.0.merge(&thread.capabilities);
            entry.1.push(file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        }
    }

    let frameworks: Vec<&String> = by_framework.keys().collect();
    let label = |f: &str| {
        match f {
            "langgraph" => "LangGraph / LangChain",
            "deepagents" => "Deep Agents",
            "pydantic_ai" => "PydanticAI",
            "crewai" => "CrewAI",
            "llamaindex" => "LlamaIndex",
            other => other,
        }
        .to_string()
    };
    let rows: [Row; 11] = [
        ("Text streaming", |c| c.text_streaming),
        ("Tool call events", |c| c.tool_calls),
        ("Tool results", |c| c.tool_results),
        ("State snapshot", |c| c.state_snapshot),
        ("State delta (JSON Patch)", |c| c.state_delta),
        ("Messages snapshot", |c| c.messages_snapshot),
        ("Steps", |c| c.steps),
        ("Human-in-the-loop interrupts", |c| c.interrupts),
        ("Frontend tools", |c| c.frontend_tools),
        ("Subagent events", |c| c.subagents),
        ("Reasoning", |c| c.reasoning),
    ];

    println!("# Capability matrix\n");
    println!(
        "What each framework's AG-UI adapter actually emitted in the conformance scenarios. Generated from \
         `conformance/golden/` by `cargo run -p sewana-store --example capability_matrix`; do not edit by hand.\n"
    );
    println!(
        "\"Seen\" means the golden streams contain it; \"not seen\" means no scenario produced it, which is not \
         proof the framework cannot. Sewana hides panels an agent never feeds, so these gaps degrade gracefully.\n"
    );
    print!("| Capability |");
    for f in &frameworks {
        print!(" {} |", label(f));
    }
    print!("\n| --- |");
    for _ in &frameworks {
        print!(" --- |");
    }
    println!();
    for (name, get) in rows {
        print!("| {name} |");
        for f in &frameworks {
            print!(" {} |", if get(&by_framework[*f].0) { "Seen" } else { "Not seen" });
        }
        println!();
    }
    println!("\n## Scenarios recorded\n");
    for f in &frameworks {
        println!("- **{}**: {}", label(f), by_framework[*f].1.join(", "));
    }
}
