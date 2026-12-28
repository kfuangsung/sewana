//! Edits, retries and branches: threads that share the start of a chat.

use sewana_core::Event;
use sewana_store::{LogEntry, Store, Variants};

fn turn(store: &mut Store, thread: &str, text: &str, now: u64) {
    let run = format!("{thread}-{text}");
    let mut entries = vec![LogEntry::User { id: format!("u-{run}"), text: text.into() }];
    for line in [
        format!(r#"{{"type":"RUN_STARTED","threadId":"{thread}","runId":"{run}"}}"#),
        format!(r#"{{"type":"STATE_SNAPSHOT","snapshot":{{"last":"{text}"}}}}"#),
        format!(r#"{{"type":"TEXT_MESSAGE_START","messageId":"a-{run}","role":"assistant"}}"#),
        format!(r#"{{"type":"TEXT_MESSAGE_CONTENT","messageId":"a-{run}","delta":"re: {text}"}}"#),
        format!(r#"{{"type":"TEXT_MESSAGE_END","messageId":"a-{run}"}}"#),
        format!(r#"{{"type":"RUN_FINISHED","threadId":"{thread}","runId":"{run}"}}"#),
    ] {
        entries.push(LogEntry::Event { event: Event::from_json(&line).expect("event") });
    }
    let entries: Vec<_> = entries.into_iter().map(|e| (e, Some(now))).collect();
    store.append(thread, &entries).expect("append");
}

/// `main` with the turns one, two, three.
fn chat() -> Store {
    let mut store = Store::open_in_memory().expect("db");
    store.create_thread("main", Some("Chat"), "agent", 1).expect("create");
    for (i, text) in ["one", "two", "three"].iter().enumerate() {
        turn(&mut store, "main", text, 2 + i as u64);
    }
    store
}

fn texts(store: &Store, id: &str) -> Vec<String> {
    let thread = store.load_thread(id).expect("load");
    assert_eq!(thread.id, id, "copied events must not rename the thread");
    assert!(thread.issues.is_empty(), "{:?}", thread.issues);
    thread.main_messages().map(|m| m.content.clone()).collect()
}

fn variants(user_message: usize, threads: &[&str], selected: usize) -> Variants {
    Variants { user_message, threads: threads.iter().map(|t| t.to_string()).collect(), selected }
}

#[test]
fn a_variant_keeps_what_came_before_and_leaves_the_original_alone() {
    let mut store = chat();
    store.add_variant("main", "v1", 1, 10).expect("variant");
    assert_eq!(texts(&store, "v1"), ["one", "re: one"]);
    assert_eq!(store.load_thread("v1").expect("load").state["last"], "one", "the state goes back too");
    turn(&mut store, "v1", "two again", 11);
    assert_eq!(texts(&store, "v1"), ["one", "re: one", "two again", "re: two again"]);
    assert_eq!(texts(&store, "main").len(), 6);

    // One chat in the list: the version used last.
    let list = store.list_threads(Some("agent")).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id.as_str(), list[0].root.as_str()), ("v1", "main"));

    assert_eq!(store.variants("main").expect("variants"), [variants(1, &["main", "v1"], 0)]);
    assert_eq!(store.variants("v1").expect("variants"), [variants(1, &["main", "v1"], 1)]);

    store.delete_thread("v1").expect("delete");
    assert!(store.load_thread("main").is_err(), "deleting a chat deletes all its versions");
    assert!(store.log("main").expect("log").is_empty());
}

#[test]
fn versions_of_the_same_message_sit_side_by_side() {
    let mut store = chat();
    store.add_variant("main", "v1", 1, 10).expect("variant");
    turn(&mut store, "v1", "two b", 11);
    // Edited again, from the edited version.
    store.add_variant("v1", "v2", 1, 12).expect("variant");
    turn(&mut store, "v2", "two c", 13);
    assert_eq!(store.variants("v2").expect("variants"), [variants(1, &["main", "v1", "v2"], 2)]);

    // The first message, edited from there, belongs to the original.
    store.add_variant("v2", "w1", 0, 14).expect("variant");
    turn(&mut store, "w1", "one b", 15);
    assert_eq!(texts(&store, "w1"), ["one b", "re: one b"]);
    // It has no second message, so only the first can be switched there. Going back to the first
    // version opens the one used last.
    assert_eq!(store.variants("w1").expect("variants"), [variants(0, &["v2", "w1"], 1)]);
    assert_eq!(
        store.variants("v1").expect("variants"),
        [variants(0, &["v2", "w1"], 0), variants(1, &["main", "v1", "v2"], 1)]
    );

    // A later message in one version leaves the others out of it.
    turn(&mut store, "v1", "four", 16);
    store.add_variant("v1", "x1", 2, 17).expect("variant");
    let at_two = |store: &Store, id: &str| {
        store.variants(id).expect("variants").into_iter().find(|v| v.user_message == 2)
    };
    assert_eq!(at_two(&store, "x1"), Some(variants(2, &["v1", "x1"], 1)));
    assert_eq!(at_two(&store, "main"), None);
}

#[test]
fn a_copy_is_a_chat_of_its_own() {
    let mut store = chat();
    store.copy_thread("main", "copy", Some(2), 10).expect("copy");
    store.copy_thread("main", "whole", None, 11).expect("copy");
    assert_eq!(texts(&store, "copy").len(), 4);
    assert_eq!(texts(&store, "whole"), texts(&store, "main"));
    assert_eq!(store.list_threads(None).expect("list").len(), 3);
    assert!(store.variants("copy").expect("variants").is_empty());
    store.delete_thread("main").expect("delete");
    assert_eq!(store.list_threads(None).expect("list").len(), 2);
    assert!(store.copy_thread("gone", "x", None, 1).is_err());
}

#[test]
fn a_database_from_an_older_version_still_opens() {
    let path = std::env::temp_dir().join(format!("sewana-old-{}.sqlite3", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let old = rusqlite::Connection::open(&path).expect("open");
        old.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, title TEXT, connection TEXT NOT NULL,
                 created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL);
             INSERT INTO threads VALUES ('old', 'Old chat', 'agent', 1, 1);",
        )
        .expect("old schema");
    }
    for _ in 0..2 {
        let mut store = Store::open(&path).expect("opens, and again once migrated");
        let list = store.list_threads(None).expect("list");
        assert_eq!((list[0].id.as_str(), list[0].root.as_str()), ("old", "old"));
        turn(&mut store, "old", "hi", 2);
    }
    let mut store = Store::open(&path).expect("open");
    store.add_variant("old", "new", 1, 5).expect("variant");
    assert_eq!(store.variants("new").expect("variants"), [variants(1, &["old", "new"], 1)]);
    drop(store);
    std::fs::remove_file(&path).expect("clean up");
}
