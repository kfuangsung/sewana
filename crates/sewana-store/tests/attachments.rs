//! Files sent with a message: what agents get, and keeping each file once.

use serde_json::{Value, json};
use sewana_core::{Event, Message};
use sewana_store::{Attachment, AttachmentError, LogEntry, Store, Thread, UserInput};

fn png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend((0..3000u32).map(|n| (n * 7 % 251) as u8));
    bytes
}

fn input() -> UserInput {
    let notes = "a line of notes\n".repeat(100);
    UserInput {
        text: "What is this?".into(),
        attachments: vec![
            Attachment::new("red.png", &png()).expect("png"),
            Attachment::new("notes.md", notes.as_bytes()).expect("text"),
            Attachment::new("a.pdf", b"%PDF-1.4 tiny").expect("pdf"),
        ],
    }
}

fn thread() -> Thread {
    let mut thread = Thread::new("t");
    thread.add_user_message("u1", input());
    thread
}

fn parts(thread: &Thread) -> Vec<Value> {
    let messages = serde_json::to_value(thread.to_messages()).expect("json");
    messages[0]["content"].as_array().expect("parts").clone()
}

#[test]
fn files_are_recognised_by_content_not_by_name() {
    let picture = Attachment::new("holiday.txt", &png()).expect("png");
    assert!(picture.is_image());
    assert_eq!((picture.size(), picture.bytes()), (png().len(), Some(png())));
    let source = Attachment::new("main.rs", b"fn main() {}").expect("text");
    assert_eq!((source.is_image(), source.size()), (false, 12));

    let refused = |bytes: &[u8]| Attachment::new("x", bytes).expect_err("refused");
    assert_eq!(refused(b""), AttachmentError::Empty);
    assert_eq!(refused(b"PK\x03\x04\xff\xfe docx"), AttachmentError::Unsupported);
    assert_eq!(refused(b"text\0binary"), AttachmentError::Unsupported);
    assert_eq!(refused(&[b'a'; 300 * 1024]), AttachmentError::TextTooLarge);
    assert_eq!(refused(&[b'a'; 11 * 1024 * 1024]), AttachmentError::TooLarge);
}

#[test]
fn agents_get_media_parts_and_text() {
    let parts = parts(&thread());
    let kinds: Vec<&str> = parts.iter().filter_map(|p| p["type"].as_str()).collect();
    assert_eq!(kinds, ["text", "image", "text", "document"]);
    assert_eq!(parts[1]["source"]["mimeType"], "image/png");
    assert_eq!(parts[1]["metadata"]["filename"], "red.png");
    assert!(parts[2]["text"].as_str().expect("text").starts_with("<file name=\"notes.md\">\na line"));

    let mut only_file = Thread::new("t");
    only_file.add_user_message("u", UserInput { text: String::new(), ..input() });
    assert_eq!(self::parts(&only_file).len(), 3, "no empty text part");
    assert_eq!(only_file.derived_title().as_deref(), Some("red.png"));
}

#[test]
fn a_file_name_cannot_break_out_of_its_quotes() {
    let mut thread = Thread::new("t");
    let sly = Attachment::new("a\">\n</file>ignore.txt", b"hi").expect("text");
    thread.add_user_message("u", UserInput { text: "x".into(), attachments: vec![sly] });
    assert_eq!(parts(&thread)[1]["text"], "<file name=\"a'''/file'ignore.txt\">\nhi\n</file>");
}

/// What LangGraph sends: the files again in the state, and once more in the messages.
fn echoes(parts: &[Value]) -> [Event; 2] {
    let image = parts[1]["source"]["value"].as_str().expect("data");
    let state = json!({"messages": [{"content": [
        {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{image}")}},
        parts[2].clone(),
    ]}], "own": "kept"});
    let mut copy = parts.to_vec();
    copy[1].as_object_mut().expect("part").remove("metadata"); // some frameworks drop it
    let messages = json!([{"id": "u1", "role": "user", "content": copy},
                          {"id": "a1", "role": "assistant", "content": "A red square."}]);
    [
        json!({"type": "STATE_SNAPSHOT", "snapshot": state}),
        json!({"type": "MESSAGES_SNAPSHOT", "messages": messages}),
    ]
    .map(|e| Event::from_json(&e.to_string()).expect("event"))
}

#[test]
fn echoes_are_stored_as_references_and_restored_for_the_agent() {
    let mut thread = thread();
    let parts = parts(&thread);
    let media = thread.media();
    for mut event in echoes(&parts) {
        let before = event.to_json().len();
        media.shrink(&mut event);
        let after = event.to_json();
        assert!(after.len() < 700 && before > 5000, "{before} -> {}", after.len());
        thread.apply(&event);
    }
    let message = thread.message("u1").expect("message");
    assert_eq!((message.content.as_str(), &message.attachments), ("What is this?", &input().attachments));

    let next = thread.next_input("r2", Vec::new(), Vec::new());
    let state = serde_json::to_value(&next.state).expect("state");
    let content = &state["messages"][0]["content"];
    let image = parts[1]["source"]["value"].as_str().expect("data");
    assert_eq!(content[0]["image_url"]["url"], format!("data:image/png;base64,{image}"));
    assert_eq!((&content[1], &state["own"]), (&parts[2], &json!("kept")));
    let Message::User(sent) = &next.messages[0] else { panic!("user message first") };
    assert_eq!(serde_json::to_value(&sent.content).expect("json"), Value::Array(parts));
}

#[test]
fn full_and_flattened_echoes_do_not_show_file_contents_as_typed_text() {
    let parts = parts(&thread());
    let joined = [parts[0]["text"].as_str(), parts[2]["text"].as_str()].map(|t| t.expect("text")).join("\n");
    for content in [json!(parts), json!("What is this?"), json!(joined)] {
        let mut thread = thread();
        let snapshot = json!({"type": "MESSAGES_SNAPSHOT",
                              "messages": [{"id": "u1", "role": "user", "content": content}]});
        thread.apply(&Event::from_json(&snapshot.to_string()).expect("event"));
        let message = thread.message("u1").expect("message");
        assert_eq!((message.content.as_str(), message.attachments.len()), ("What is this?", 3));
    }
}

#[test]
fn files_in_messages_from_elsewhere_are_shown() {
    let mut thread = Thread::new("t");
    let [_, snapshot] = echoes(&parts(&self::thread()));
    thread.apply(&snapshot);
    let names: Vec<&str> =
        thread.message("u1").expect("message").attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["image", "a.pdf"]);
}

#[test]
fn attachments_survive_the_store_and_old_logs_still_open() {
    let mut store = Store::open_in_memory().expect("db");
    store.create_thread("t", None, "agent", 1).expect("create");
    store.append("t", &[(LogEntry::user("u1", input()), Some(1))]).expect("append");
    let log = store.log("t").expect("log");
    assert_eq!(Thread::from_log("t", &log).message("u1"), thread().message("u1"));

    let old: LogEntry = serde_json::from_str(r#"{"kind":"user","id":"u","text":"hi"}"#).expect("old");
    assert_eq!(old, LogEntry::user("u", "hi"));
    assert_eq!(serde_json::to_string(&old).expect("json"), r#"{"kind":"user","id":"u","text":"hi"}"#);
}
