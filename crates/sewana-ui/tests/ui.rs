//! Headless UI tests: real views in an invisible test window, driven by clicks and keys.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, WindowOptions, test::TestWindowExt};
use sewana_core::Event;
use sewana_store::Thread;
use sewana_ui::{ChatEvent, ChatView, PanelTab, Row, SidePanel, ThreadModel, ToolRenderers};

fn golden(framework: &str, scenario: &str) -> Vec<Event> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/golden")
        .join(framework)
        .join(format!("{scenario}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| Event::from_json(l).expect("golden event"))
        .collect()
}

/// The events of the first run only (multi-leg goldens hold several).
fn first_leg(events: Vec<Event>) -> Vec<Event> {
    let end = events.iter().position(Event::is_terminal).map_or(events.len(), |i| i + 1);
    events.into_iter().take(end).collect()
}

struct Harness {
    window: AnyWindowHandle,
    chat: Entity<ChatView>,
    model: Entity<ThreadModel>,
    events: Rc<RefCell<Vec<ChatEvent>>>,
}

fn open(cx: &mut TestAppContext, user_text: &str) -> Harness {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut thread = Thread::new("thread-1");
    if !user_text.is_empty() {
        thread.add_user_message("user-1", user_text);
    }
    let model = cx.new(|_| ThreadModel::new(thread));
    let m = model.clone();
    let (window, chat) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| ChatView::new(m, ToolRenderers::with_defaults(), window, cx))
            })
        })
        .expect("window");
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|cx| {
        cx.subscribe(&chat, move |_, event: &ChatEvent, _| sink.borrow_mut().push(event.clone())).detach();
    });
    Harness { window, chat, model, events }
}

fn feed(cx: &mut TestAppContext, h: &Harness, events: &[Event]) {
    let batch: Vec<_> = events.iter().map(|e| (e.clone(), Some(1_000))).collect();
    h.model.update(cx, |model, cx| model.apply_batch(&batch, cx));
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| window.render_frame(cx)).expect("frame");
}

#[gpui_kit::test]
fn streams_a_tool_call_conversation_into_rows(cx: &mut TestAppContext) {
    let h = open(cx, "What's the weather in Bangkok?");
    let events = golden("langgraph", "tool_call");
    // Feed in small batches, the way a live stream arrives.
    for chunk in events.chunks(3) {
        feed(cx, &h, chunk);
    }
    let rows = h.chat.read_with(cx, |chat, _| chat.rows().to_vec());
    // The agent's messages snapshot is authoritative, ids included.
    let first_is_user = h.model.read_with(cx, |m, _| match rows.first() {
        Some(Row::Message(id)) => {
            m.thread.message(id).is_some_and(|msg| msg.role == sewana_store::Role::User)
        }
        _ => false,
    });
    assert!(first_is_user, "{rows:?}");
    assert!(rows.iter().any(|r| matches!(r, Row::ToolCall(_))), "{rows:?}");
    assert!(!rows.contains(&Row::Working), "run finished: {rows:?}");
    let model_running = h.model.read_with(cx, |m, _| m.thread.is_running());
    assert!(!model_running);
}

#[gpui_kit::test]
fn approving_an_interrupt_emits_an_answer(cx: &mut TestAppContext) {
    let h = open(cx, "Delete report.txt please.");
    feed(cx, &h, &first_leg(golden("langgraph", "interrupt")));
    let (call_id, interrupt_id) = h.model.read_with(cx, |m, _| {
        let interrupt = m.thread.pending_interrupts().first().cloned().expect("pending interrupt");
        let call = m.thread.tool_calls.iter().find(|c| c.name == "delete_file").expect("call").id.clone();
        (call, interrupt.id)
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(format!("reject-{call_id}")).is_some(), "reject button shown");
        window.click(format!("approve-{call_id}"), cx);
    })
    .expect("click");
    cx.run_until_parked();
    assert_eq!(*h.events.borrow(), vec![ChatEvent::Answer { interrupt_id, approved: true }]);
    // A second click does nothing: the answer is already given.
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("approve-{call_id}"), cx);
    })
    .expect("click");
    assert_eq!(h.events.borrow().len(), 1);
}

#[gpui_kit::test]
fn typing_and_enter_sends_and_clears(cx: &mut TestAppContext) {
    let h = open(cx, "");
    let chat = h.chat.clone();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        ChatView::focus_composer(&chat, window, cx);
        window.render_frame(cx);
        window.input("hello agent", cx);
        window.press("enter", cx);
    })
    .expect("type");
    cx.run_until_parked();
    assert_eq!(*h.events.borrow(), vec![ChatEvent::Send("hello agent".into())]);
    // Sending is refused while a run is going.
    feed(
        cx,
        &h,
        &[Event::from_json(r#"{"type":"RUN_STARTED","threadId":"thread-1","runId":"r"}"#).expect("event")],
    );
    cx.update_window(h.window, |_, window, cx| {
        window.input("again", cx);
        window.press("enter", cx);
    })
    .expect("type");
    cx.run_until_parked();
    assert_eq!(h.events.borrow().len(), 1);
}

#[gpui_kit::test]
fn deep_agent_run_fills_the_workspace_panels(cx: &mut TestAppContext) {
    let h = open(cx, "Research Thai silk and save notes.");
    let model = h.model.clone();
    let panel = cx.new(|cx| SidePanel::new(model, cx));
    feed(cx, &h, &golden("deepagents", "subagents"));
    let tabs = panel.read_with(cx, |panel, cx| panel.available(cx));
    use PanelTab::{Agents, Events, Files, Plan, Timeline};
    assert_eq!(tabs, vec![Plan, Files, Agents, Timeline, Events]);
    let rows = h.chat.read_with(cx, |chat, _| chat.rows().to_vec());
    assert!(rows.iter().any(|r| matches!(r, Row::Subagent(_))), "subagent block: {rows:?}");
}

#[gpui_kit::test]
fn a_failed_run_shows_a_notice(cx: &mut TestAppContext) {
    let h = open(cx, "hi");
    feed(
        cx,
        &h,
        &[
            Event::from_json(r#"{"type":"RUN_STARTED","threadId":"thread-1","runId":"r1"}"#).expect("event"),
            Event::from_json(r#"{"type":"RUN_ERROR","message":"model overloaded","code":"529"}"#)
                .expect("event"),
        ],
    );
    let rows = h.chat.read_with(cx, |chat, _| chat.rows().to_vec());
    // A failed turn can be tried again, like any finished one.
    let expected =
        vec![Row::Message("user-1".into()), Row::RunNotice("r1".into()), Row::TurnEnd("user-1".into())];
    assert_eq!(rows, expected);
}

#[gpui_kit::test]
fn the_event_log_groups_deltas_and_can_be_searched(cx: &mut TestAppContext) {
    let h = open(cx, "");
    let model = h.model.clone();
    let panel = cx.new(|cx| SidePanel::new(model, cx));
    let view = panel.read_with(cx, |panel, _| panel.events().clone());
    let shown = |cx: &mut TestAppContext| {
        view.update(cx, |view, cx| {
            view.sync(cx);
            view.shown()
        })
    };
    let events = golden("langgraph", "tool_call");
    // In small batches, looked at after each, as when streaming.
    for chunk in events.chunks(2) {
        feed(cx, &h, chunk);
        shown(cx);
    }
    let rows = shown(cx);
    assert_eq!(rows.iter().map(|r| r.1).sum::<usize>(), events.len(), "every event is in one row");
    assert!(rows.iter().any(|r| r.0 == "TEXT_MESSAGE_CONTENT" && r.1 > 1), "{rows:?}");
    let call = rows.iter().find(|r| r.0 == "TOOL_CALL_START").expect("tool call");
    assert_eq!(call.2, "get_weather");

    view.update(cx, |view, cx| view.search("Tool_Call", cx));
    let found = shown(cx);
    assert!(!found.is_empty() && found.len() < rows.len(), "{found:?}");
    view.update(cx, |view, cx| view.search("", cx));
    assert_eq!(shown(cx), rows);

    // Another chat starts from nothing.
    h.model.update(cx, |model, cx| model.replace(Thread::new("other"), cx));
    assert!(shown(cx).is_empty());
}

#[gpui_kit::test]
fn files_can_be_attached_pasted_removed_and_sent(cx: &mut TestAppContext) {
    use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, Image, ImageFormat};

    cx.executor().allow_parking(); // real files
    let h = open(cx, "");
    let folder = std::env::temp_dir().join(format!("sewana-ui-attach-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    let (notes, letter) = (folder.join("notes.md"), folder.join("letter.docx"));
    std::fs::write(&notes, "# Notes").expect("write");
    std::fs::write(&letter, b"PK\x03\x04\xff\xfe").expect("write");
    let names = |cx: &mut TestAppContext| -> Vec<String> {
        h.chat.read_with(cx, |chat, _| chat.attachments().iter().map(|a| a.name.clone()).collect())
    };
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("click");
        cx.run_until_parked();
    };
    // An app that has not asked for it gets no button, and no files.
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("attach").is_none());
    })
    .expect("frame");
    h.chat.update(cx, |chat, cx| chat.attach_files(vec![notes.clone()], cx));
    cx.run_until_parked();
    assert!(names(cx).is_empty());

    h.chat.update(cx, |chat, cx| chat.set_attachable(true, cx));
    click(cx, "attach");
    let chosen = vec![notes, letter];
    cx.simulate_path_prompt_response(move |_| Some(chosen));
    cx.run_until_parked();
    assert_eq!(names(cx), ["notes.md"], "the document is refused, the rest still added");

    // A copied picture is attached; text that comes with a picture is pasted as text.
    let png = Image::from_bytes(ImageFormat::Png, b"\x89PNG\r\n\x1a\n...".to_vec());
    let chat = h.chat.clone();
    let paste = |cx: &mut TestAppContext, entries: Vec<ClipboardEntry>| {
        cx.write_to_clipboard(ClipboardItem { entries });
        let chat = chat.clone();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            ChatView::focus_composer(&chat, window, cx);
            window.render_frame(cx);
            window.press(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" }, cx);
        })
        .expect("paste");
        cx.run_until_parked();
    };
    paste(cx, vec![ClipboardEntry::Image(png.clone())]);
    assert_eq!(names(cx), ["notes.md", "Pasted image.png"]);
    let cell = ClipboardEntry::String(ClipboardString::new("one cell".into()));
    paste(cx, vec![ClipboardEntry::Image(png), cell]);
    assert_eq!(names(cx).len(), 2);

    click(cx, "remove-attachment-0");
    click(cx, "send");
    let events = h.events.borrow().clone();
    let [ChatEvent::Send(input)] = events.as_slice() else { panic!("{events:?}") };
    assert_eq!((input.text.as_str(), input.attachments.len()), ("one cell", 1));
    assert_eq!(input.attachments[0].name, "Pasted image.png");
    assert!(names(cx).is_empty());
    std::fs::remove_dir_all(&folder).expect("clean up");
}
