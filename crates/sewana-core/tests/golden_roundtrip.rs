//! Every event in every golden stream parses into a known event type and
//! serializes back to the identical JSON.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sewana_core::Event;

fn golden_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden");
    let mut files = Vec::new();
    for framework in fs::read_dir(&root).expect("conformance/golden exists") {
        let dir = framework.expect("readable dir").path();
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir).expect("readable dir") {
            let path = entry.expect("readable entry").path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn golden_streams_round_trip() {
    let files = golden_files();
    assert!(!files.is_empty(), "no golden streams found; run scripts/record_golden.py");
    let mut count = 0;
    for path in files {
        let text = fs::read_to_string(&path).expect("readable golden");
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let at = format!("{}:{}", path.display(), n + 1);
            let event = Event::from_json(line).unwrap_or_else(|e| panic!("{at}: {e}"));
            assert!(!matches!(event, Event::Unknown(_)), "{at}: unknown event type {}", event.type_name());
            let original: Value = serde_json::from_str(line).expect("valid JSON");
            let reencoded: Value = serde_json::from_str(&event.to_json()).expect("valid JSON");
            assert_eq!(original, reencoded, "{at}: round trip changed the event");
            count += 1;
        }
    }
    assert!(count > 100, "expected a few hundred golden events, saw {count}");
}

#[test]
fn unknown_types_are_preserved() {
    let line = r#"{"type":"THINKING_START","title":"hmm"}"#;
    let event = Event::from_json(line).expect("unknown types still parse");
    assert_eq!(event.type_name(), "THINKING_START");
    assert!(matches!(event, Event::Unknown(_)));
    let back: Value = serde_json::from_str(&event.to_json()).expect("json");
    assert_eq!(back, serde_json::from_str::<Value>(line).expect("json"));
}

#[test]
fn malformed_known_event_is_an_error() {
    assert!(Event::from_json(r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"m"}"#).is_err());
    assert!(Event::from_json(r#"{"delta":"no type"}"#).is_err());
    assert!(Event::from_json("not json").is_err());
}

#[test]
fn unknown_outcome_type_does_not_break_run_finished() {
    let event = Event::from_json(
        r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r","outcome":{"type":"handoff","to":"x"}}"#,
    )
    .expect("forward compatible");
    let Event::RunFinished(finished) = event else { panic!("wrong variant") };
    assert_eq!(finished.outcome, Some(sewana_core::RunOutcome::Other));
}

#[test]
fn optional_fields_are_omitted_and_type_comes_first() {
    let event = Event::from_json(r#"{"type":"TEXT_MESSAGE_START","messageId":"m1","role":"assistant"}"#)
        .expect("valid");
    assert_eq!(event.to_json(), r#"{"type":"TEXT_MESSAGE_START","messageId":"m1","role":"assistant"}"#);
}
