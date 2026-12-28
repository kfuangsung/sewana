//! Chats as files: one JSON object per line, for sharing a run or looking at it later.
//!
//! The first line says what the file is. Every other line is a log entry with the time it
//! arrived. Reading also takes plain AG-UI events, one per line, as `sewana tail` prints them.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sewana_core::Event;

use crate::persist::LogEntry;

const VERSION: u64 = 1;

/// A log entry and when it arrived, in Unix milliseconds.
pub type TimedEntry = (LogEntry, Option<u64>);

#[derive(Debug, thiserror::Error)]
pub enum RecordingError {
    #[error("line {line} is not a recorded event: {message}")]
    Line { line: usize, message: String },
    #[error("it was made by a newer version of Sewana")]
    TooNew,
    #[error("there are no events in it")]
    Empty,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recording {
    pub title: Option<String>,
    pub entries: Vec<TimedEntry>,
}

#[derive(Serialize, Deserialize)]
struct Line {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at_ms: Option<u64>,
    #[serde(flatten)]
    entry: LogEntry,
}

impl Recording {
    pub fn to_jsonl(&self) -> Result<String, serde_json::Error> {
        let mut out = json!({"sewana": "recording", "version": VERSION, "title": self.title}).to_string();
        out.push('\n');
        for (entry, at_ms) in &self.entries {
            out.push_str(&serde_json::to_string(&Line { at_ms: *at_ms, entry: entry.clone() })?);
            out.push('\n');
        }
        Ok(out)
    }

    pub fn parse(text: &str) -> Result<Self, RecordingError> {
        let mut recording = Recording::default();
        for (ix, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let bad = |message: String| RecordingError::Line { line: ix + 1, message };
            let value: Value = serde_json::from_str(line).map_err(|e| bad(e.to_string()))?;
            if value.get("sewana").is_some() {
                if value["version"].as_u64().is_none_or(|v| v > VERSION) {
                    return Err(RecordingError::TooNew);
                }
                recording.title = value["title"].as_str().map(str::to_string);
            } else if value.get("kind").is_some() {
                let line: Line = serde_json::from_value(value).map_err(|e| bad(e.to_string()))?;
                recording.entries.push((line.entry, line.at_ms));
            } else if value.get("type").is_some() {
                let event = Event::from_json(line).map_err(|e| bad(e.to_string()))?;
                recording.entries.push((LogEntry::Event { event }, None));
            } else {
                return Err(bad("it has no \"type\"".into()));
            }
        }
        if recording.entries.is_empty() { Err(RecordingError::Empty) } else { Ok(recording) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = r#"{"type":"RUN_STARTED","threadId":"t","runId":"r"}"#;

    #[test]
    fn a_recording_reads_back_as_it_was() {
        let recording = Recording {
            title: Some("Canals \"and\" more\n".into()),
            entries: vec![
                (LogEntry::User { id: "u".into(), text: "hi\nthere".into() }, Some(5)),
                (LogEntry::Event { event: Event::from_json(EVENT).expect("event") }, Some(7)),
                (
                    LogEntry::Event {
                        event: Event::from_json(r#"{"type":"SOMETHING_NEW","n":12345678901}"#)
                            .expect("event"),
                    },
                    None,
                ),
            ],
        };
        let text = recording.to_jsonl().expect("write");
        assert_eq!(text.lines().count(), 4);
        assert_eq!(Recording::parse(&text).expect("read"), recording);
        assert_eq!(Recording::parse(&text.replace('\n', "\r\n")).expect("Windows line ends"), recording);
    }

    #[test]
    fn plain_events_are_a_recording_too() {
        let recording = Recording::parse(&format!("{EVENT}\n\n{EVENT}\n")).expect("read");
        assert_eq!((recording.title, recording.entries.len()), (None, 2));
    }

    #[test]
    fn other_files_are_refused_with_the_reason() {
        let error = |text: &str| Recording::parse(text).expect_err("refused").to_string();
        assert!(error(&format!("{EVENT}\nnot json")).starts_with("line 2 is not a recorded event"));
        assert!(error(r#"{"name":"package"}"#).contains("no \"type\""));
        assert!(error(r#"{"kind":"user"}"#).starts_with("line 1"));
        assert!(error("").contains("no events"));
        assert!(error(r#"{"sewana":"recording","version":2}"#).contains("newer version"));
    }
}
