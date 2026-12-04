#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use sewana_core::Event;

pub fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden")
}

/// `(framework/scenario, path)` for every golden stream, sorted.
pub fn goldens() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for dir in fs::read_dir(golden_root()).expect("golden dir").flatten() {
        if !dir.path().is_dir() {
            continue;
        }
        let framework = dir.file_name().to_string_lossy().to_string();
        for file in fs::read_dir(dir.path()).expect("framework dir").flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                let scenario = path.file_stem().expect("stem").to_string_lossy().to_string();
                out.push((format!("{framework}/{scenario}"), path));
            }
        }
    }
    out.sort();
    out
}

pub fn events(path: &Path) -> Vec<Event> {
    fs::read_to_string(path)
        .expect("readable")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| Event::from_json(l).expect("golden events parse"))
        .collect()
}

pub fn ev(json: &str) -> Event {
    Event::from_json(json).expect("test event parses")
}

/// A thread seeded like a real client: the scenario's first user message added locally.
pub fn seeded_thread(name: &str) -> sewana_store::Thread {
    let scenario = name.split('/').nth(1).expect("framework/scenario");
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../conformance/scenarios/{scenario}.json"));
    let spec: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).expect("scenario file")).expect("scenario JSON");
    let mut thread = sewana_store::Thread::new("thread-1");
    for m in spec["legs"][0]["input"]["messages"].as_array().into_iter().flatten() {
        if m["role"] == "user" {
            thread.add_user_message(
                m["id"].as_str().expect("id").to_string(),
                m["content"].as_str().expect("content").to_string(),
            );
        }
    }
    thread
}
