//! Workspace tests: headless windows (no desktop), plus opt-in offscreen screenshots.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::{AppContext, TestAppContext, WindowOptions, test::TestWindowExt};
use serde_json::json;
use sewana_core::{Event, RunAgentInput};
use sewana_store::{Attachment, Store, UserInput};
use sewana_transport::{AgentEndpoint, AgentInfo, Branding, RunHandle, RunUpdate, TransportError};
use sewana_ui::ChatView;

use super::{AgentClient, Parts, Workspace, tokens::TokenStore};
use crate::{
    connections::{Connection, ConnectionKind},
    settings::Settings,
};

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

fn first_leg(events: Vec<Event>) -> Vec<Event> {
    let end = events.iter().position(Event::is_terminal).map_or(events.len(), |i| i + 1);
    events.into_iter().take(end).collect()
}

fn test_settings() -> Settings {
    // Port 9 (discard) never answers, so nothing reaches a real agent.
    let agent = Connection::http("Test agent", "http://127.0.0.1:9/");
    Settings { last_connection: Some(agent.id.clone()), connections: vec![agent], ..Settings::default() }
}

/// Records each run's input and hands the test the sender for its updates.
#[derive(Default)]
struct FakeClient {
    runs: RefCell<Vec<(RunAgentInput, async_channel::Sender<RunUpdate>)>>,
    /// Where each run went.
    endpoints: RefCell<Vec<AgentEndpoint>>,
    /// Answers for successive `info` calls; when empty the client cannot ask.
    info: RefCell<std::collections::VecDeque<Result<Option<AgentInfo>, TransportError>>>,
}

/// Tokens by connection id; `broken` fails every call, as without a Secret Service.
#[derive(Default)]
struct FakeKeychain {
    tokens: RefCell<std::collections::HashMap<String, String>>,
    broken: bool,
}

impl FakeKeychain {
    fn answer<T: 'static>(&self, value: T) -> gpui_kit::Task<anyhow::Result<T>> {
        gpui_kit::Task::ready(if self.broken { Err(anyhow::anyhow!("no keychain")) } else { Ok(value) })
    }
}

impl TokenStore for FakeKeychain {
    fn read(&self, id: &str, _: &gpui_kit::App) -> gpui_kit::Task<anyhow::Result<Option<String>>> {
        self.answer(self.tokens.borrow().get(id).cloned())
    }

    fn write(&self, id: &str, token: &str, _: &gpui_kit::App) -> gpui_kit::Task<anyhow::Result<()>> {
        if !self.broken {
            self.tokens.borrow_mut().insert(id.into(), token.into());
        }
        self.answer(())
    }

    fn delete(&self, id: &str, _: &gpui_kit::App) -> gpui_kit::Task<anyhow::Result<()>> {
        self.tokens.borrow_mut().remove(id);
        self.answer(())
    }
}

impl AgentClient for FakeClient {
    fn run(&self, endpoint: &AgentEndpoint, input: RunAgentInput) -> RunHandle {
        let (tx, rx) = async_channel::unbounded();
        let run_id = input.run_id.clone();
        self.endpoints.borrow_mut().push(endpoint.clone());
        self.runs.borrow_mut().push((input, tx));
        RunHandle::detached(run_id, rx)
    }

    fn info(
        &self,
        _: &AgentEndpoint,
    ) -> Option<async_channel::Receiver<Result<Option<AgentInfo>, TransportError>>> {
        let reply = self.info.borrow_mut().pop_front()?;
        let (tx, rx) = async_channel::bounded(1);
        tx.try_send(reply).expect("info reply");
        Some(rx)
    }
}

fn workspace_with(
    client: Rc<FakeClient>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<Workspace>,
) -> Workspace {
    let store = Store::open_in_memory().expect("store");
    let parts = Parts {
        settings: test_settings(),
        store: Some(store),
        store_error: None,
        client,
        tokens: Rc::new(FakeKeychain::default()),
        persist_settings: false,
    };
    Workspace::with_parts(parts, window, cx)
}

fn workspace(window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Workspace>) -> Workspace {
    workspace_with(Rc::new(FakeClient::default()), window, cx)
}

/// Push a run's events (and the end of the stream) as the transport would.
fn stream(client: &FakeClient, run: usize, events: &[Event]) {
    push(client, run, events, true);
}

/// Push a run's events; `done` also ends the stream (leave it open to show a live run).
fn push(client: &FakeClient, run: usize, events: &[Event], done: bool) {
    let runs = client.runs.borrow();
    let tx = &runs[run].1;
    for event in events {
        tx.try_send(RunUpdate::Event(event.clone())).expect("send");
    }
    if done {
        tx.try_send(RunUpdate::Done).expect("done");
    }
}

#[gpui_kit::test]
fn title_bar_controls_only_when_the_app_draws_decorations(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let (window, _ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| workspace(window, cx))
            })
        })
        .expect("window");

    // GNOME on Wayland: no server decorations, so we draw the bar and min/max/close.
    // (macOS draws its own traffic lights inside our bar; Windows uses our buttons.)
    cx.simulate_window_decorations_change(
        window,
        gpui_kit::Decorations::Client { tiling: Default::default() },
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("title-bar").is_some(), "title bar drawn");
        for control in ["minimize", "maximize", "close"] {
            let ours = !cfg!(target_os = "macos");
            assert_eq!(window.try_find(control).is_some(), ours, "{control} button");
        }
    })
    .expect("client");

    // Linux desktops that draw their own (KDE): no second title bar. macOS and Windows
    // always use ours, merged with the system's.
    cx.simulate_window_decorations_change(window, gpui_kit::Decorations::Server);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let drawn = window.try_find("title-bar").is_some();
        assert_eq!(drawn, !cfg!(target_os = "linux"), "title bar under server decorations");
    })
    .expect("server");
}

#[gpui_kit::test]
fn new_chat_and_add_agent_form(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| workspace(window, cx))
            })
        })
        .expect("window");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("connect-save").is_none());
        window.click("add-agent", cx);
        window.render_frame(cx);
        assert!(window.try_find("connect-save").is_some(), "the add-agent form opens");
        window.click("connect-cancel", cx);
    })
    .expect("ui");
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("connect-save").is_none(), "cancel closes it");
    })
    .expect("ui");
    let (threads, current) =
        ws.read_with(cx, |ws, _| (ws.threads().len(), ws.current_thread_id().map(str::to_string)));
    assert_eq!((threads, current), (0, None));
}

#[gpui_kit::test]
fn a_run_streams_persists_and_resumes_after_approval(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");

    // Send: a thread is created, titled and saved; a run starts with the user message.
    ws.update(cx, |ws, cx| ws.send("Delete report.txt please.".into(), cx));
    let (threads, running, title) = ws.read_with(cx, |ws, _| {
        (ws.threads().len(), ws.is_running(), ws.threads().first().and_then(|t| t.title.clone()))
    });
    assert_eq!((threads, running), (1, true));
    assert_eq!(title.as_deref(), Some("Delete report.txt please."));
    let thread_id = ws.read_with(cx, |ws, _| ws.current_thread_id().map(str::to_string)).expect("thread id");
    {
        let runs = client.runs.borrow();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].0.thread_id, thread_id);
        assert!(runs[0].0.resume.is_none());
    }

    // The agent pauses for approval.
    let leg1: Vec<Event> = first_leg(golden("langgraph", "interrupt"))
        .into_iter()
        .map(|e| retarget(e, &thread_id, &client.runs.borrow()[0].0.run_id))
        .collect();
    stream(&client, 0, &leg1);
    cx.run_until_parked();
    let call_id = ws.read_with(cx, |ws, cx| {
        let thread = &ws.model().read(cx).thread;
        assert_eq!(thread.pending_interrupts().len(), 1, "paused for approval");
        thread.tool_calls.iter().find(|c| c.name == "delete_file").expect("call").id.clone()
    });
    assert!(!ws.read_with(cx, |ws, _| ws.is_running()), "the run ended");

    // Approve in the UI: the workspace resumes the same thread with the answer.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("approve-{call_id}"), cx);
    })
    .expect("click");
    cx.run_until_parked();
    {
        let runs = client.runs.borrow();
        assert_eq!(runs.len(), 2, "resumed");
        let resume = runs[1].0.resume.clone().expect("resume entries");
        assert_eq!(resume.len(), 1);
        assert_eq!(resume[0].payload, Some(serde_json::json!({"approved": true})));
        assert_eq!(runs[1].0.thread_id, thread_id);
    }

    // Everything was logged: reopening the thread from SQLite gives the same conversation.
    let (live, reloaded) = ws.update(cx, |ws, cx| {
        let live = ws.model().read(cx).thread.transcript();
        ws.open_thread(&thread_id, cx);
        (live, ws.model().read(cx).thread.transcript())
    });
    assert_eq!(live, reloaded);
}

#[gpui_kit::test]
fn an_unreachable_agent_is_reported_before_sending_and_cleared_when_it_answers(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    client.info.borrow_mut().push_back(Err(TransportError::Connect(
        "nothing is listening at http://127.0.0.1:9/; is the agent running?".into(),
    )));
    let c = client.clone();
    let (_window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    cx.run_until_parked();
    let notice = ws.read_with(cx, |ws, _| ws.notice().map(str::to_string)).expect("notice");
    assert!(
        notice.starts_with("Can't reach Test agent: could not reach the agent: nothing is listening"),
        "{notice}"
    );

    // The agent comes up; sending asks again, and the notice goes away.
    let info = AgentInfo {
        name: "weather-chat".into(),
        framework: "langgraph".into(),
        protocol_version: "1.0".into(),
        sewana: "0.1.0".into(),
        ..AgentInfo::default()
    };
    client.info.borrow_mut().push_back(Ok(Some(info)));
    ws.update(cx, |ws, cx| ws.send("hi".into(), cx));
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |ws, _| ws.notice().map(str::to_string)), None);
}

const AGENT: &str = "http://127.0.0.1:9/";

/// Move the pointer to where `id` is, even if it only shows once the pointer is there.
fn point_at(id: &str, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    let target = window.try_find(gpui_kit::SharedString::from(id.to_string())).expect("target");
    let moved = gpui_kit::MouseMoveEvent { position: target.bounds().center(), ..Default::default() };
    window.dispatch_event(gpui_kit::PlatformInput::MouseMove(moved), cx);
}

/// Answer run `run` with `text`, as an agent would.
fn answer(cx: &mut TestAppContext, client: &FakeClient, run: usize, text: &str) {
    let (thread, id) = {
        let runs = client.runs.borrow();
        (runs[run].0.thread_id.clone(), runs[run].0.run_id.clone())
    };
    let events: Vec<Event> = [
        json!({"type": "RUN_STARTED", "threadId": thread, "runId": id}),
        json!({"type": "TEXT_MESSAGE_START", "messageId": format!("a-{id}"), "role": "assistant"}),
        json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": format!("a-{id}"), "delta": text}),
        json!({"type": "TEXT_MESSAGE_END", "messageId": format!("a-{id}")}),
        json!({"type": "RUN_FINISHED", "threadId": thread, "runId": id}),
    ]
    .into_iter()
    .map(ev)
    .collect();
    stream(client, run, &events);
    // The run task pauses between bursts.
    cx.executor().advance_clock(std::time::Duration::from_millis(20));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn edit_retry_and_branch_keep_every_version(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    let click = |cx: &mut TestAppContext, id: String| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(gpui_kit::SharedString::from(id), cx);
        })
        .expect("click");
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| -> Vec<(String, String)> {
        ws.read_with(cx, |ws, cx| {
            let thread = &ws.model().read(cx).thread;
            thread.main_messages().map(|m| (m.id.clone(), m.content.clone())).collect()
        })
    };
    let texts = |cx: &mut TestAppContext| shown(cx).into_iter().map(|m| m.1).collect::<Vec<_>>();

    ws.update(cx, |ws, cx| ws.send("one".into(), cx));
    answer(cx, &client, 0, "first");
    ws.update(cx, |ws, cx| ws.send("two".into(), cx));
    answer(cx, &client, 1, "second");
    let original = ws.read_with(cx, |ws, _| ws.current_thread_id().map(str::to_string)).expect("thread");
    let two = shown(cx)[2].0.clone();

    // Retry: the same question on a new thread, with only what came before it.
    click(cx, format!("retry-{two}"));
    {
        let runs = client.runs.borrow();
        assert_eq!(runs.len(), 3);
        assert_ne!(runs[2].0.thread_id, original, "the agent starts from a clean slate");
        assert_eq!(runs[2].0.messages.len(), 3);
    }
    answer(cx, &client, 2, "second, better");
    assert_eq!(texts(cx), ["one", "first", "two", "second, better"]);
    assert_eq!(ws.read_with(cx, |ws, _| ws.threads().len()), 1, "still one chat in the list");

    // Edit in place: Escape keeps things as they are, Enter sends a third version.
    let two = shown(cx)[2].0.clone();
    for keys in ["escape", "enter"] {
        // The pencil shows while the pointer is on the message.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            point_at(&format!("edit-{two}"), window, cx);
        })
        .expect("hover");
        click(cx, format!("edit-{two}"));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.input(" and a half", cx);
            window.press(keys, cx);
        })
        .expect("type");
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("edit-send").is_none(), "{keys} closes the editor");
        })
        .expect("frame");
        assert_eq!(client.runs.borrow().len(), if keys == "enter" { 4 } else { 3 });
    }
    answer(cx, &client, 3, "2.5");
    assert_eq!(texts(cx), ["one", "first", "two and a half", "2.5"]);

    // Step back through the versions, all the way to the original.
    let id = shown(cx)[2].0.clone();
    click(cx, format!("previous-version-{id}"));
    assert_eq!(texts(cx)[3], "second, better");
    let id = shown(cx)[2].0.clone();
    click(cx, format!("previous-version-{id}"));
    assert_eq!(texts(cx)[3], "second");
    assert_eq!(ws.read_with(cx, |ws, _| ws.current_thread_id().map(str::to_string)), Some(original));

    // Branch from the first answer: another chat, and nothing is sent.
    let one = shown(cx)[0].0.clone();
    click(cx, format!("branch-{one}"));
    assert_eq!(texts(cx), ["one", "first"]);
    assert_eq!(client.runs.borrow().len(), 4);
    let titles: Vec<_> =
        ws.read_with(cx, |ws, _| ws.threads().iter().map(|t| t.title.clone().unwrap_or_default()).collect());
    assert_eq!(titles, ["one (branch)", "one"]);

    // Deleting the first chat removes its versions and leaves the branch.
    let root = ws.read_with(cx, |ws, _| ws.threads()[1].id.clone());
    ws.update(cx, |ws, cx| ws.delete_thread(&root, cx));
    assert_eq!(ws.read_with(cx, |ws, _| ws.threads().len()), 1);
    assert_eq!(texts(cx), ["one", "first"], "the branch stays open");
}

#[gpui_kit::test]
fn a_chat_can_be_exported_opened_and_replayed(cx: &mut TestAppContext) {
    cx.executor().allow_parking(); // real files
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    let transcript =
        |cx: &mut TestAppContext| ws.read_with(cx, |ws, cx| ws.model().read(cx).thread.transcript());
    ws.update(cx, |ws, cx| ws.send("one".into(), cx));
    answer(cx, &client, 0, "first");
    let live = transcript(cx);

    // Export from the Events tab.
    let path = std::env::temp_dir().join(format!("sewana-export-{}.jsonl", std::process::id()));
    ws.update(cx, |ws, cx| ws.panel.update(cx, |p, cx| p.select(sewana_ui::PanelTab::Events, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("export-chat", cx);
    })
    .expect("click");
    cx.run_until_parked();
    let suggested = path.clone();
    cx.simulate_new_path_selection(move |_| Some(suggested));
    cx.run_until_parked();
    let notice = ws.read_with(cx, |ws, _| ws.notice().map(str::to_string)).unwrap_or_default();
    assert!(notice.starts_with("Exported to"), "{notice}");
    let text = std::fs::read_to_string(&path).expect("exported");
    assert!(!text.contains("127.0.0.1"), "the agent's address stays out of it");

    // Open it: another chat, the same conversation.
    let original = ws.read_with(cx, |ws, _| ws.current_thread_id().map(str::to_string));
    ws.update(cx, |ws, cx| ws.open_recording(path.clone(), cx));
    cx.run_until_parked();
    let opened = ws.read_with(cx, |ws, _| (ws.threads().len(), ws.current_thread_id().map(str::to_string)));
    assert_eq!(opened.0, 2);
    assert_ne!(opened.1, original);
    assert_eq!(transcript(cx), live);

    // A file that is no recording changes nothing and says why.
    std::fs::write(&path, "hello").expect("write");
    ws.update(cx, |ws, cx| ws.open_recording(path.clone(), cx));
    cx.run_until_parked();
    let notice = ws.read_with(cx, |ws, _| ws.notice().map(str::to_string)).unwrap_or_default();
    assert!(notice.contains("line 1 is not a recorded event"), "{notice}");
    assert_eq!(ws.read_with(cx, |ws, _| ws.threads().len()), 2);
    std::fs::remove_file(&path).expect("clean up");

    // Replay a run that took its time: it fills in again, and the agent is not asked.
    let slow: Vec<_> = ws.read_with(cx, |ws, cx| {
        let log = ws.model().read(cx).log().to_vec();
        log.into_iter().enumerate().map(|(i, (e, _))| (e, Some(1_000 + i as u64 * 500))).collect()
    });
    let id = opened.1.expect("thread");
    ws.update(cx, |ws, cx| ws.model().update(cx, |m, cx| m.load(&id, slow, cx)));
    for stop in [false, true] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("replay-chat", cx);
        })
        .expect("click");
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(1_100));
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, cx| ws.model().read(cx).thread.is_running()), "part way");
        assert_ne!(transcript(cx), live);
        if stop {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click("stop", cx);
            })
            .expect("click");
            cx.run_until_parked();
        } else {
            for _ in 0..20 {
                cx.executor().advance_clock(std::time::Duration::from_millis(500));
                cx.run_until_parked();
            }
        }
        assert_eq!(transcript(cx), live, "whole again");
        assert!(ws.read_with(cx, |ws, _| ws.replay.is_none()));
    }
    assert_eq!(client.runs.borrow().len(), 1, "the agent ran once");
}

/// Let the demo agent's pauses pass.
/// Two agents side by side in a window. The left one is "Test agent".
fn open_comparison(
    cx: &mut TestAppContext,
) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<Workspace>, gpui_kit::Entity<Workspace>, Rc<FakeClient>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut ws = workspace_with(c, window, cx);
                    ws.settings.connections.push(Connection::http("Rival", "http://127.0.0.1:10/"));
                    ws
                })
            })
        })
        .expect("window");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let id = "compare-agent-http://127.0.0.1:10/";
        point_at(id, window, cx);
        window.render_frame(cx);
        window.click(id, cx);
        window.render_frame(cx);
    })
    .expect("click");
    let other = ws.read_with(cx, |ws, _| ws.comparison.as_ref().expect("comparison").other.clone());
    (window, ws, other, client)
}

fn transcript(cx: &mut TestAppContext, ws: &gpui_kit::Entity<Workspace>) -> String {
    ws.read_with(cx, |ws, cx| ws.model().read(cx).thread.transcript())
}

/// Do what the buttons and the message box of a side do.
fn act(cx: &mut TestAppContext, ws: &gpui_kit::Entity<Workspace>, event: sewana_ui::ChatEvent) {
    ws.update(cx, |ws, cx| ws.chat.update(cx, |_, cx| cx.emit(event)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn two_agents_answer_the_same_message_side_by_side(cx: &mut TestAppContext) {
    use sewana_ui::ChatEvent;

    let (window, ws, other, client) = open_comparison(cx);
    // Typed once, sent to both, each on its own thread.
    cx.update_window(window, |_, window, cx| {
        let chat = ws.read(cx).chat.clone();
        ChatView::set_draft(&chat, "Which is faster?", window, cx);
        window.render_frame(cx);
        window.click("send", cx);
    })
    .expect("send");
    cx.run_until_parked();
    {
        let runs = client.runs.borrow();
        assert_eq!(runs.len(), 2);
        assert_ne!(runs[0].0.thread_id, runs[1].0.thread_id);
        let asked = |n: usize| serde_json::to_value(&runs[n].0.messages[0]).expect("json")["content"].clone();
        assert_eq!((asked(0), asked(1)), (json!("Which is faster?"), json!("Which is faster?")));
        let urls: Vec<String> = client.endpoints.borrow().iter().map(|e| format!("{e:?}")).collect();
        assert!(urls[0].contains(":10/") && urls[1].contains(":9/"), "{urls:?}");
    }

    // One is done, the other is not: the next message waits for both.
    answer(cx, &client, 1, "Me.");
    act(cx, &ws, ChatEvent::Send("And now?".into()));
    assert_eq!(client.runs.borrow().len(), 2);
    assert!(ws.read_with(cx, |ws, _| ws.notice().is_some_and(|n| n.contains("both agents"))));
    answer(cx, &client, 0, "No, me.");
    act(cx, &ws, ChatEvent::Send("And now?".into()));
    assert_eq!(client.runs.borrow().len(), 4);
    assert!(transcript(cx, &ws).contains("Me.") && transcript(cx, &other).contains("No, me."));

    // Stop stops both, and both chats say so.
    for run in [2, 3] {
        let (thread, id) = {
            let runs = client.runs.borrow();
            (runs[run].0.thread_id.clone(), runs[run].0.run_id.clone())
        };
        push(&client, run, &[ev(json!({"type": "RUN_STARTED", "threadId": thread, "runId": id}))], false);
    }
    cx.run_until_parked();
    act(cx, &ws, ChatEvent::Cancel);
    for side in [&ws, &other] {
        assert!(side.read_with(cx, |ws, _| ws.active.as_ref().expect("run").handle.is_cancelled()));
    }
    for run in [2, 3] {
        let tx = client.runs.borrow()[run].1.clone();
        tx.try_send(RunUpdate::Failed(TransportError::Cancelled)).expect("send");
    }
    cx.executor().advance_clock(std::time::Duration::from_millis(20));
    cx.run_until_parked();

    // Closing the left side keeps the right one, which is an ordinary chat in its agent's history.
    let kept = transcript(cx, &other);
    act(cx, &ws, ChatEvent::Close);
    assert_eq!(transcript(cx, &ws), kept);
    ws.read_with(cx, |ws, _| {
        assert!(ws.comparison.is_none());
        assert_eq!(ws.connection.as_ref().map(|c| c.name.as_str()), Some("Rival"));
        assert_eq!(ws.threads().len(), 1);
    });
    ws.update(cx, |ws, cx| {
        let left = ws.settings.connections[0].clone();
        ws.select_connection(Some(left), cx);
        assert_eq!(ws.threads().len(), 1, "the left side was saved too");
    });
}

#[gpui_kit::test]
fn the_second_side_answers_for_itself_and_ends_cleanly(cx: &mut TestAppContext) {
    use sewana_ui::ChatEvent;

    let (window, ws, other, client) = open_comparison(cx);
    act(cx, &ws, ChatEvent::Send("Delete report.txt please.".into()));
    answer(cx, &client, 1, "I can't.");
    // Only the right agent asks for approval; its button resumes only its run.
    let (thread, run) = {
        let runs = client.runs.borrow();
        (runs[0].0.thread_id.clone(), runs[0].0.run_id.clone())
    };
    let leg: Vec<Event> = first_leg(golden("langgraph", "interrupt"))
        .into_iter()
        .map(|event| retarget(event, &thread, &run))
        .collect();
    stream(&client, 0, &leg);
    cx.executor().advance_clock(std::time::Duration::from_millis(20));
    cx.run_until_parked();
    let call = other.read_with(cx, |ws, cx| {
        let thread = &ws.model().read(cx).thread;
        thread.tool_calls.iter().find(|c| c.name == "delete_file").expect("call").id.clone()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("approve-{call}"), cx);
    })
    .expect("click");
    cx.run_until_parked();
    assert_eq!(client.runs.borrow().len(), 3);
    assert_eq!(client.runs.borrow()[2].0.thread_id, thread);
    assert!(client.runs.borrow()[2].0.resume.is_some());

    // Opening another chat ends the comparison while the right side still runs: that run is
    // stopped, and its history says so.
    let left = ws.read_with(cx, |ws, _| ws.current_thread_id().map(str::to_string)).expect("thread");
    ws.update(cx, |ws, cx| ws.open_thread(&left, cx));
    assert!(ws.read_with(cx, |ws, _| ws.comparison.is_none()));
    assert!(other.read_with(cx, |ws, _| ws.active.as_ref().expect("run").handle.is_cancelled()));
    drop(other);
    client.runs.borrow()[2]
        .1
        .try_send(RunUpdate::Failed(TransportError::Cancelled))
        .expect("still listening");
    cx.executor().advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    let log = ws.read_with(cx, |ws, _| ws.with_store(|store| store.log(&thread)));
    let log = log.expect("store").expect("log");
    assert!(!sewana_store::Thread::from_log(&thread, &log).is_running());
    let last = serde_json::to_string(&log.last().expect("entry").0).expect("json");
    assert!(last.contains("RUN_ERROR") && last.contains("cancelled"), "{last}");
    // The composer is back to one agent.
    act(cx, &ws, ChatEvent::Send("Still there?".into()));
    assert_eq!(client.runs.borrow().len(), 4);
}

#[gpui_kit::test]
fn themes_accent_and_text_size_apply_at_once_and_stay(cx: &mut TestAppContext) {
    use crate::{appearance, settings::ThemeChoice};
    use gpui_kit::component::{ActiveTheme, Colorize, ThemeMode, color_picker::ColorPickerEvent};

    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| workspace(window, cx))
            })
        })
        .expect("window");
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("click");
        cx.run_until_parked();
    };
    let look = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let theme = cx.theme();
            (theme.background.to_hex(), theme.primary.to_hex(), f32::from(theme.font_size))
        })
    };
    let hex = |text: &str| text.to_lowercase();
    let before = look(cx);
    click(cx, "appearance-open");
    click(cx, "theme-Paper");
    click(cx, "mode-Dark");
    click(cx, "text-Large");
    let (background, primary, size) = look(cx);
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).expect("frame");
    ws.read_with(cx, |ws, cx| {
        let shown = ws.appearance.as_ref().expect("panel").accent.read(cx).value();
        assert_eq!(shown, Some(cx.theme().primary), "the picker shows the theme's own colour");
        assert_eq!(ws.settings.accent, None);
    });
    assert_eq!((hex(&background), hex(&primary), size), ("#1f1b16".into(), "#e0a165".into(), 18.));

    // The user's accent colour goes on top, and survives a change of theme and mode.
    let accent = gpui_kit::component::try_parse_color("#0F766E").expect("colour");
    ws.update(cx, |ws, cx| {
        let picker = ws.appearance.as_ref().expect("panel").accent.clone();
        picker.update(cx, |_, cx| cx.emit(ColorPickerEvent::Change(Some(accent))));
    });
    cx.run_until_parked();
    click(cx, "theme-Ocean");
    click(cx, "mode-Light");
    let (background, primary, _) = look(cx);
    assert_eq!((hex(&background), hex(&primary)), ("#f7fafc".into(), "#0f766e".into()));

    // What is saved gives the same look after a restart.
    let saved = ws.read_with(cx, |ws, _| serde_json::to_string(&ws.settings).expect("json"));
    let saved: Settings = serde_json::from_str(&saved).expect("settings");
    assert_eq!((saved.theme, saved.theme_name.as_deref()), (ThemeChoice::Light, Some("Ocean")));
    let now = look(cx);
    cx.update(|cx| {
        let plain = Settings { theme: ThemeChoice::Light, ..Settings::default() };
        appearance::apply(&plain, None, ThemeMode::Light, cx);
        assert_eq!(cx.theme().font_size, gpui_kit::px(16.), "nothing is left of the last theme");
        let accent = saved.accent_for(None).and_then(|a| gpui_kit::component::try_parse_color(&a).ok());
        appearance::apply(&saved, accent, ThemeMode::Light, cx);
    });
    assert_eq!(look(cx), now);

    // Reading the theme files again (one changed) does not lose the user's choices.
    cx.update(|cx| appearance::reload(std::path::Path::new("/no/such/folder"), cx));
    cx.run_until_parked();
    assert_eq!(look(cx), now);

    click(cx, "accent-reset");
    click(cx, "theme-Sewana");
    click(cx, "text-Normal");
    click(cx, "mode-System");
    click(cx, "appearance-close");
    assert_eq!(look(cx), before);
    ws.read_with(cx, |ws, _| {
        assert!(ws.appearance.is_none());
        let clean = (&ws.settings.theme_name, &ws.settings.accent, ws.settings.font_size);
        assert_eq!(clean, (&None, &None, None));
    });
}

fn orders_look() -> Branding {
    Branding {
        logo: Some(crate::branding::tests::sent_logo(300, 300)),
        accent: Some("#0F766E".into()),
        welcome: Some("Ask me about orders".into()),
    }
}

#[test]
fn whose_colour_wins() {
    let id = Some("orders");
    let mut settings = Settings::default();
    settings.agent_looks.insert("orders".into(), orders_look());
    assert_eq!(settings.accent_for(id).as_deref(), Some("#0F766E"));
    assert_eq!(settings.accent_for(Some("other")), None);
    // The user's own theme or accent wins over the agent's.
    settings.theme_name = Some("Ocean".into());
    assert_eq!(settings.accent_for(id), None);
    settings.accent = Some("#112233".into());
    assert_eq!(settings.accent_for(id).as_deref(), Some("#112233"));
    // What the user set for this very agent wins over both; "none" does not hide the user's own.
    let own = |accent: &str| Branding { accent: Some(accent.into()), ..Branding::default() };
    settings.own_looks.insert("orders".into(), own("#445566"));
    assert_eq!(settings.accent_for(id).as_deref(), Some("#445566"));
    settings.own_looks.insert("orders".into(), own(""));
    assert_eq!(settings.accent_for(id).as_deref(), Some("#112233"));
    (settings.accent, settings.theme_name) = (None, None);
    assert_eq!(settings.accent_for(id), None);
    assert!(settings.look("orders").logo.is_some(), "the rest stays the agent's");
}

#[gpui_kit::test]
fn an_agent_brings_its_look_and_the_user_can_change_it(cx: &mut TestAppContext) {
    use crate::look_form::Source;
    use gpui_kit::component::{ActiveTheme, Colorize};

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let info = AgentInfo { name: "orders".into(), branding: orders_look(), ..AgentInfo::default() };
    client.info.borrow_mut().push_back(Ok(Some(info)));
    let c = client.clone();
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    cx.run_until_parked();
    let shown = |cx: &mut TestAppContext| {
        ws.read_with(cx, |ws, cx| {
            let chat = ws.chat().read(cx);
            (chat.logo().is_some(), cx.theme().primary.to_hex().to_uppercase(), chat.welcome().to_string())
        })
    };
    let theirs = (true, "#0F766E".to_string(), "Ask me about orders".to_string());
    assert_eq!(shown(cx), theirs);

    // Another agent does not inherit it, and it is back at once, before the agent answers again.
    let demo = Connection::demo();
    ws.update(cx, |ws, cx| ws.select_connection(Some(demo.clone()), cx));
    let (logo, primary, _) = shown(cx);
    assert!(!logo && primary != theirs.1, "{primary}");
    ws.update(cx, |ws, cx| ws.connect_url(AGENT, cx));
    assert_eq!(shown(cx), theirs);

    // The form: no logo, my own text, and the agent's colour.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        point_at(&format!("look-agent-{AGENT}"), window, cx);
        window.render_frame(cx);
        window.click(gpui_kit::SharedString::from(format!("look-agent-{AGENT}")), cx);
    })
    .expect("open");
    cx.run_until_parked();
    for id in ["logo-Nothing", "welcome-Own"] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("click");
    }
    cx.update_window(window, |_, window, cx| {
        let form = ws.read(cx).look_form.as_ref().expect("form").0.clone();
        assert_eq!(form.read(cx).accent_from, Source::Agent);
        let input = form.read(cx).welcome.clone();
        assert_eq!(input.read(cx).value(), "Ask me about orders", "starts from the agent's text");
        input.update(cx, |input, cx| input.set_value("Bestellungen?", window, cx));
        window.render_frame(cx);
        window.click("look-save", cx);
    })
    .expect("save");
    cx.run_until_parked();
    assert_eq!(shown(cx), (false, "#0F766E".into(), "Bestellungen?".into()));
    ws.read_with(cx, |ws, _| {
        assert!(ws.look_form.is_none());
        let json = serde_json::to_string(&ws.settings).expect("json");
        assert_eq!(serde_json::from_str::<Settings>(&json).expect("settings"), ws.settings);
    });

    // Removing the agent forgets all of it.
    ws.update(cx, |ws, cx| ws.remove_connection(AGENT, cx));
    ws.read_with(cx, |ws, _| assert!(ws.settings.agent_looks.is_empty() && ws.settings.own_looks.is_empty()));
}

#[gpui_kit::test]
fn a_launched_agent_introduces_itself_on_its_first_run(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (_window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    let launched = Connection::launch("agent.py:graph".into(), None, Some("Orders".into()));
    ws.update(cx, |ws, cx| {
        ws.add_connection(launched.clone(), cx);
        ws.send("hi".into(), cx);
    });
    cx.run_until_parked();
    let info = AgentInfo { framework: "langgraph".into(), branding: orders_look(), ..AgentInfo::default() };
    client.runs.borrow()[0].1.try_send(RunUpdate::Ready(Box::new(info))).expect("sent");
    cx.run_until_parked();
    ws.read_with(cx, |ws, cx| {
        assert_eq!(ws.agent_info[&launched.id].framework, "langgraph");
        assert!(ws.chat().read(cx).logo().is_some());
        // The picture is kept once, not in the history of every chat.
        let id = ws.current_thread_id().expect("chat");
        let log = ws.with_store(|store| store.log(id)).expect("history").expect("log");
        assert_eq!(log.len(), 1, "only the message");
    });
}

/// A picture with some shape to it, as PNG.
fn picture(width: u32, height: u32) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(width, height, |x, y| {
        let (dx, dy) = (x as f32 / width as f32 - 0.7, y as f32 / height as f32 - 0.35);
        let sun = dx * dx + dy * dy < 0.02;
        image::Rgb(if sun { [250, 204, 90] } else { [40, (90 + 90 * y / height) as u8, 170 + (x % 7) as u8] })
    });
    let mut png = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut png, image::ImageFormat::Png).expect("encode");
    png.into_inner()
}

#[gpui_kit::test]
fn attached_files_reach_the_agent_every_time_and_are_stored_once(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (_, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    let sun = Attachment::new("sun.png", &picture(120, 90)).expect("picture");
    let size = sun.size();
    let input = UserInput { text: "What is this?".into(), attachments: vec![sun] };
    ws.update(cx, |ws, cx| ws.send(input.clone(), cx));
    let content = |run: usize| {
        let input = serde_json::to_value(&client.runs.borrow()[run].0).expect("json");
        (input["messages"][0]["content"].clone(), input["state"].clone())
    };
    let sent = content(0).0;
    assert_eq!(sent[1]["type"], "image");

    // The agent sends all of it back, as LangGraph does.
    let (thread, run) = {
        let runs = client.runs.borrow();
        (runs[0].0.thread_id.clone(), runs[0].0.run_id.clone())
    };
    let echo = json!([{"id": "u", "role": "user", "content": sent}]);
    let user = json!({"id": client.runs.borrow()[0].0.messages[0].id(), "role": "user", "content": sent});
    let events: Vec<Event> = [
        json!({"type": "RUN_STARTED", "threadId": thread, "runId": run}),
        json!({"type": "STATE_SNAPSHOT", "snapshot": {"seen": echo}}),
        json!({"type": "MESSAGES_SNAPSHOT", "messages": [user, {"id": "a", "role": "assistant", "content": "The sun."}]}),
        json!({"type": "RUN_FINISHED", "threadId": thread, "runId": run}),
    ]
    .into_iter()
    .map(ev)
    .collect();
    stream(&client, 0, &events);
    cx.executor().advance_clock(std::time::Duration::from_millis(20));
    cx.run_until_parked();

    // Stored once, although it came back twice.
    let stored = ws.read_with(cx, |ws, _| {
        let log = ws.with_store(|store| store.log(&thread)).expect("store").expect("log");
        log.iter().map(|(entry, _)| serde_json::to_string(entry).expect("json").len()).sum::<usize>()
    });
    assert!(size > 1_000 && stored < size * 4 / 3 + 2_500, "{stored} bytes for a file of {size}");

    // After reopening the chat the agent still gets the whole file, in its state too.
    ws.update(cx, |ws, cx| {
        ws.new_chat(cx);
        ws.open_thread(&thread, cx);
        ws.send("And this?".into(), cx);
    });
    let (messages, state) = content(1);
    assert_eq!((&messages, &state["seen"]), (&sent, &echo));
    answer(cx, &client, 1, "Still the sun.");

    // An edited question keeps its files.
    let id = ws.read_with(cx, |ws, cx| ws.model().read(cx).thread.messages[0].id.clone());
    ws.update(cx, |ws, cx| ws.send_again(&id, Some("What colour?".into()), cx));
    let edited = content(2).0;
    assert_eq!((&edited[0]["text"], &edited[1]), (&json!("What colour?"), &sent[1]));
}

fn play_demo(cx: &mut TestAppContext, ws: &gpui_kit::Entity<Workspace>) {
    for _ in 0..2_000 {
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        if !ws.read_with(cx, |ws, _| ws.is_running()) {
            return;
        }
    }
    panic!("the demo run never ended");
}

#[gpui_kit::test]
fn a_first_start_opens_on_a_demo_that_needs_no_server(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let parts = Parts {
        settings: Settings::default(),
        store: Some(Store::open_in_memory().expect("store")),
        store_error: None,
        client: client.clone(),
        tokens: Rc::new(FakeKeychain::default()),
        persist_settings: false,
    };
    let (window, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| Workspace::with_parts(parts, window, cx))
            })
        })
        .expect("window");
    let click = |cx: &mut TestAppContext, id: gpui_kit::ElementId| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("click");
        cx.run_until_parked();
    };

    // One click asks for a deletion, which waits for approval.
    click(cx, ("suggestion", 1usize).into());
    assert!(ws.read_with(cx, |ws, _| ws.is_running()));
    play_demo(cx, &ws);
    let call = ws.read_with(cx, |ws, cx| {
        let thread = &ws.model().read(cx).thread;
        assert_eq!(thread.pending_interrupts().len(), 1);
        assert!(thread.state["files"]["/report.md"].is_object());
        thread.tool_calls[0].id.clone()
    });
    click(cx, gpui_kit::SharedString::from(format!("approve-{call}")).into());
    play_demo(cx, &ws);
    ws.read_with(cx, |ws, cx| {
        let thread = &ws.model().read(cx).thread;
        assert!(thread.pending_interrupts().is_empty());
        assert!(thread.state["files"]["/report.md"].is_null(), "deleted once approved");
        assert!(thread.issues.is_empty(), "{:?}", thread.issues);
    });

    // Stop works mid-run, as with a real agent.
    ws.update(cx, |ws, cx| ws.send(crate::demo::SUGGESTIONS[0].into(), cx));
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.is_running()));
    click(cx, "stop".into());
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |ws, _| ws.is_running()));
    assert!(client.runs.borrow().is_empty(), "nothing left the app");
}

/// `cargo test -p sewana-app demo_screenshots -- --ignored`, written to target/screenshots/.
#[test]
#[ignore = "renders with the GPU; run on demand"]
fn demo_screenshots() {
    use gpui_kit::{HeadlessAppContext, px, size};

    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    std::fs::create_dir_all(&out).expect("screenshot dir");
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        std::sync::Arc::new(sewana_ui::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let shared_client = client.clone();
    let slot = Rc::new(RefCell::new(None));
    let ws_slot = slot.clone();
    let handle = cx
        .open_window(size(px(1280.), px(820.)), move |window, cx| {
            let parts = Parts {
                settings: Settings::default(),
                store: Some(Store::open_in_memory().expect("store")),
                store_error: None,
                client: shared_client,
                tokens: Rc::new(FakeKeychain::default()),
                persist_settings: false,
            };
            let ws = cx.new(|cx| Workspace::with_parts(parts, window, cx));
            *ws_slot.borrow_mut() = Some(ws.clone());
            cx.new(|cx| gpui_kit::base::Root::new(ws, window, cx))
        })
        .expect("headless window");
    let ws = slot.borrow_mut().take().expect("workspace");
    cx.run_until_parked();
    let shot = |cx: &mut HeadlessAppContext, name: &str| {
        cx.capture_screenshot(handle.into()).expect("screenshot").save(out.join(name)).expect("save png");
    };
    shot(&mut cx, "demo_welcome.png");
    cx.update(|cx| ws.update(cx, |ws, cx| ws.send(crate::demo::SUGGESTIONS[0].into(), cx)));
    for _ in 0..2_000 {
        cx.advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        if !cx.update(|cx| ws.read(cx).is_running()) {
            break;
        }
    }
    shot(&mut cx, "demo_research.png");
    cx.update(|cx| {
        ws.update(cx, |ws, cx| ws.panel.update(cx, |p, cx| p.select(sewana_ui::PanelTab::Events, cx)))
    });
    cx.run_until_parked();
    shot(&mut cx, "demo_events_all.png");
    cx.update(|cx| {
        let events = ws.read(cx).panel.read(cx).events().clone();
        events.update(cx, |events, cx| events.select(Some(3), cx));
    });
    shot(&mut cx, "demo_events.png");
    // Files: waiting in the composer, then sent.
    let files = [
        Attachment::new("sunset.png", &picture(1600, 1000)).expect("picture"),
        Attachment::new("Quarterly report with a rather long name (final).pdf", b"%PDF-1.4").expect("pdf"),
        Attachment::new("notes.md", "a line\n".repeat(400).as_bytes()).expect("text"),
    ];
    let folder = std::env::temp_dir().join(format!("sewana-attach-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    let paths: Vec<PathBuf> = files.iter().map(|f| folder.join(&f.name)).collect();
    for (file, path) in files.iter().zip(&paths) {
        std::fs::write(path, file.bytes().expect("bytes")).expect("write");
    }
    std::fs::write(folder.join("letter.docx"), b"PK\x03\x04\xff\xfe").expect("write");
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            ws.new_chat(cx);
            let paths = paths.into_iter().chain([folder.join("letter.docx")]).collect();
            ws.chat.update(cx, |chat, cx| chat.attach_files(paths, cx));
        })
    });
    cx.run_until_parked();
    shot(&mut cx, "attach_first_frame.png"); // asks for the thumbnail
    cx.run_until_parked();
    shot(&mut cx, "attach_waiting.png");
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        let chat = ws.read(cx).chat.clone();
        sewana_ui::ChatView::set_draft(&chat, "What do these have in common?", window, cx);
        window.render_frame(cx);
        window.click("send", cx);
    });
    for _ in 0..200 {
        cx.advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    shot(&mut cx, "attach_first_frame.png");
    cx.run_until_parked();
    shot(&mut cx, "attach_sent.png");
    std::fs::remove_dir_all(&folder).expect("clean up");
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            let first = ws.threads().last().expect("the first chat").id.clone();
            ws.open_thread(&first, cx);
        })
    });
    // An edited message: the version switcher, and the editor open on it.
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            let id = ws.model().read(cx).thread.messages[0].id.clone();
            ws.send_again(&id, Some(crate::demo::SUGGESTIONS[2].into()), cx);
        })
    });
    for _ in 0..2_000 {
        cx.advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        if !cx.update(|cx| ws.read(cx).is_running()) {
            break;
        }
    }
    shot(&mut cx, "demo_versions.png");
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        let id = ws.read(cx).model().read(cx).thread.messages[0].id.clone();
        window.render_frame(cx);
        point_at(&format!("edit-{id}"), window, cx);
        window.render_frame(cx);
        window.click(gpui_kit::SharedString::from(format!("edit-{id}")), cx);
    });
    cx.run_until_parked();
    shot(&mut cx, "demo_editor.png");
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        ws.update(cx, |ws, cx| ws.open_connect_form(window, cx));
    });
    cx.run_until_parked();
    shot(&mut cx, "demo_form.png");
    // Side by side: the demo agent, and a tool call from a recorded LangGraph agent.
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.connect_form = None;
            let local = ws.settings.connections.iter().find(|c| c.kind != ConnectionKind::Demo).cloned();
            ws.compare_with(&local.expect("local agent"), window, cx);
        });
    });
    cx.run_until_parked();
    shot(&mut cx, "compare_empty.png");
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            ws.chat.update(cx, |_, cx| cx.emit(sewana_ui::ChatEvent::Send("Show me a table".into())))
        })
    });
    cx.run_until_parked();
    let (thread, run) = {
        let runs = client.runs.borrow();
        (runs[0].0.thread_id.clone(), runs[0].0.run_id.clone())
    };
    let events: Vec<Event> = first_leg(golden("langgraph", "tool_call"))
        .into_iter()
        .filter(|e| !matches!(e, Event::MessagesSnapshot(_)))
        .map(|e| retarget(e, &thread, &run))
        .collect();
    stream(&client, 0, &events);
    for _ in 0..300 {
        cx.advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    shot(&mut cx, "compare_done.png");
    let look = |cx: &mut HeadlessAppContext, name: &str, set: fn(&mut Settings)| {
        let _ = cx.update_window(handle.into(), |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.end_comparison(cx);
                set(&mut ws.settings);
                ws.show_looks(cx);
                if ws.appearance.is_none() {
                    ws.toggle_appearance(window, cx);
                }
            });
        });
        cx.run_until_parked();
        shot(cx, name);
    };
    look(&mut cx, "theme_default.png", |s| s.theme = crate::settings::ThemeChoice::Light);
    look(&mut cx, "theme_ocean_dark.png", |s| {
        s.theme = crate::settings::ThemeChoice::Dark;
        s.theme_name = Some("Ocean".into());
    });
    look(&mut cx, "theme_paper_large.png", |s| {
        s.theme = crate::settings::ThemeChoice::Light;
        s.theme_name = Some("Paper".into());
        s.accent = Some("#0F766E".into());
        s.font_size = Some(20.);
    });
    // An agent with its own look, then the form to change it.
    let branded = |cx: &mut HeadlessAppContext, name: &str, form: bool| {
        let _ = cx.update_window(handle.into(), |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.appearance = None;
                (ws.settings.theme_name, ws.settings.accent, ws.settings.font_size) = (None, None, None);
                let agent = ws.settings.connections.iter().find(|c| c.id != "demo").cloned().expect("agent");
                ws.settings.agent_looks.insert(agent.id.clone(), crate::branding::checked(orders_look()));
                ws.select_connection(Some(agent.clone()), cx);
                ws.show_looks(cx);
                if form {
                    ws.open_look_form(&agent.id, window, cx);
                    ws.look_form.as_ref().expect("form").0.clone().update(cx, |form, _| {
                        form.accent_from = crate::look_form::Source::Own;
                        form.welcome_from = crate::look_form::Source::Own;
                    });
                }
            });
        });
        cx.run_until_parked();
        shot(cx, name);
    };
    branded(&mut cx, "branded.png", false);
    branded(&mut cx, "branded_form.png", true);
}

fn agent_with_token(token: Option<&str>, keychain: bool) -> Connection {
    let kind = ConnectionKind::Http { url: AGENT.into(), token: token.map(str::to_string), keychain };
    Connection { kind, ..Connection::http("Test agent", AGENT) }
}

/// A workspace whose only agent is `connection`, with `keychain` behind it.
fn open_with_keychain(
    connection: Connection,
    keychain: Rc<FakeKeychain>,
    client: Rc<FakeClient>,
    cx: &mut TestAppContext,
) -> gpui_kit::Entity<Workspace> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            let parts = Parts {
                settings: Settings { connections: vec![connection], ..Settings::default() },
                store: Some(Store::open_in_memory().expect("store")),
                store_error: None,
                client,
                tokens: keychain,
                persist_settings: false,
            };
            cx.new(|cx| Workspace::with_parts(parts, window, cx))
        })
    })
    .expect("window")
    .1
}

fn sent_token(client: &FakeClient) -> Option<String> {
    match client.endpoints.borrow().last() {
        Some(AgentEndpoint::Http(http)) => http.token.clone(),
        other => panic!("no HTTP run: {other:?}"),
    }
}

#[gpui_kit::test]
fn a_token_in_the_keychain_is_there_for_the_first_message(cx: &mut TestAppContext) {
    let (keychain, client) = (Rc::new(FakeKeychain::default()), Rc::new(FakeClient::default()));
    keychain.tokens.borrow_mut().insert(AGENT.into(), "s3cret".into());
    let ws = open_with_keychain(agent_with_token(None, true), keychain, client.clone(), cx);
    // As `sewana open --send` does: before the keychain has answered.
    ws.update(cx, |ws, cx| ws.send("hi".into(), cx));
    assert!(client.runs.borrow().is_empty());
    cx.run_until_parked();
    assert_eq!(client.runs.borrow().len(), 1);
    assert_eq!(sent_token(&client).as_deref(), Some("s3cret"));
}

#[gpui_kit::test]
fn a_missing_token_is_reported(cx: &mut TestAppContext) {
    let (keychain, client) = (Rc::new(FakeKeychain::default()), Rc::new(FakeClient::default()));
    let ws = open_with_keychain(agent_with_token(None, true), keychain, client, cx);
    cx.run_until_parked();
    let notice = ws.read_with(cx, |ws, _| ws.notice().map(str::to_string)).expect("notice");
    assert!(notice.contains("no longer in the system keychain"), "{notice}");
}

#[gpui_kit::test]
fn an_old_plain_token_moves_to_the_keychain(cx: &mut TestAppContext) {
    for broken in [false, true] {
        let keychain = Rc::new(FakeKeychain { broken, ..Default::default() });
        let client = Rc::new(FakeClient::default());
        let ws =
            open_with_keychain(agent_with_token(Some("old"), false), keychain.clone(), client.clone(), cx);
        cx.run_until_parked();
        assert_eq!(keychain.tokens.borrow().contains_key(AGENT), !broken);
        ws.update(cx, |ws, cx| {
            // Without a keychain it stays where it was, and works either way.
            assert_eq!(ws.settings.connections[0].in_keychain(), !broken);
            assert_eq!(ws.notice(), None);
            ws.send("hi".into(), cx);
        });
        assert_eq!(sent_token(&client).as_deref(), Some("old"));
    }
}

#[gpui_kit::test]
fn a_new_token_goes_to_the_keychain_and_leaves_with_its_agent(cx: &mut TestAppContext) {
    let (keychain, client) = (Rc::new(FakeKeychain::default()), Rc::new(FakeClient::default()));
    let ws = open_with_keychain(agent_with_token(None, false), keychain.clone(), client, cx);
    ws.update(cx, |ws, cx| {
        ws.replace_connection(agent_with_token(Some("new"), false), cx);
        assert!(ws.settings.unsaved_tokens.contains(AGENT), "kept out of the file meanwhile");
    });
    cx.run_until_parked();
    assert_eq!(keychain.tokens.borrow().get(AGENT).map(String::as_str), Some("new"));
    ws.update(cx, |ws, cx| {
        assert!(ws.settings.connections[0].in_keychain() && ws.settings.unsaved_tokens.is_empty());
        ws.remove_connection(AGENT, cx);
    });
    cx.run_until_parked();
    assert!(keychain.tokens.borrow().is_empty());
}

#[gpui_kit::test]
fn without_a_keychain_a_new_token_is_saved_and_the_user_told(cx: &mut TestAppContext) {
    let keychain = Rc::new(FakeKeychain { broken: true, ..Default::default() });
    let ws = open_with_keychain(agent_with_token(None, false), keychain, Rc::new(FakeClient::default()), cx);
    ws.update(cx, |ws, cx| ws.replace_connection(agent_with_token(Some("new"), false), cx));
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        assert!(ws.settings.unsaved_tokens.is_empty() && !ws.settings.connections[0].in_keychain());
        assert!(ws.notice().is_some_and(|n| n.contains("unencrypted")), "{:?}", ws.notice());
    });
}

#[gpui_kit::test]
fn a_transport_failure_closes_the_run(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let client = Rc::new(FakeClient::default());
    let c = client.clone();
    let (_, ws) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| workspace_with(c, window, cx))
            })
        })
        .expect("window");
    ws.update(cx, |ws, cx| ws.send("hi".into(), cx));
    {
        let runs = client.runs.borrow();
        let tx = &runs[0].1;
        let started = format!(
            r#"{{"type":"RUN_STARTED","threadId":"{}","runId":"{}"}}"#,
            runs[0].0.thread_id, runs[0].0.run_id
        );
        tx.try_send(RunUpdate::Event(Event::from_json(&started).expect("event"))).expect("send");
        tx.try_send(RunUpdate::Failed(TransportError::Closed)).expect("send");
    }
    cx.run_until_parked();
    ws.read_with(cx, |ws, cx| {
        assert!(!ws.is_running());
        let thread = &ws.model().read(cx).thread;
        assert!(!thread.is_running(), "the thread is not left spinning");
        assert!(matches!(
            thread.runs.last().map(|r| &r.status),
            Some(sewana_store::RunStatus::Failed { .. })
        ));
    });
}

/// Golden ids are placeholders; point thread/run ids at the live ones.
fn retarget(event: Event, thread_id: &str, run_id: &str) -> Event {
    let mut value: serde_json::Value = serde_json::from_str(&event.to_json()).expect("json");
    if let Some(obj) = value.as_object_mut() {
        if obj.contains_key("threadId") {
            obj.insert("threadId".into(), thread_id.into());
        }
        if obj.contains_key("runId") {
            obj.insert("runId".into(), run_id.into());
        }
    }
    Event::from_json(&value.to_string()).expect("event")
}

/// Offscreen screenshots of the real workspace (needs a GPU or software Vulkan):
/// `cargo test -p sewana-app screenshots -- --ignored`, written to target/screenshots/.
#[test]
#[ignore = "renders with the GPU; run on demand"]
fn screenshots() {
    use gpui_kit::{HeadlessAppContext, px, size};

    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    std::fs::create_dir_all(&out).expect("screenshot dir");
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    type Scene = (&'static str, &'static str, Vec<Event>, bool);
    let files_tab = |name: &str| name.ends_with("_files");
    let scenes: Vec<Scene> = vec![
        ("tool_call", "What's the weather in Bangkok?", golden("langgraph", "tool_call"), false),
        ("approval", "Delete report.txt please.", first_leg(golden("langgraph", "interrupt")), false),
        ("deep_agent", "Research Thai silk and save notes.", golden("deepagents", "subagents"), false),
        ("deep_agent_dark", "Research Thai silk and save notes.", golden("deepagents", "subagents"), true),
        ("long_answer", "Write a long answer.", long_answer_events(900), false),
        ("deep_agent_files", "Research Thai silk and save notes.", golden("deepagents", "subagents"), false),
    ];
    for (name, user, events, dark) in scenes {
        let mut cx = HeadlessAppContext::with_platform(
            text_system.clone(),
            std::sync::Arc::new(sewana_ui::Assets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::appearance::init(cx);
            cx.set_reduce_motion(true);
        });
        let client = Rc::new(FakeClient::default());
        let slot = Rc::new(RefCell::new(None));
        let (c, ws_slot) = (client.clone(), slot.clone());
        let handle = cx
            .open_window(size(px(1280.), px(820.)), move |window, cx| {
                let ws = cx.new(|cx| workspace_with(c, window, cx));
                if dark {
                    use gpui_kit::component::ThemeMode;
                    let theme = crate::settings::ThemeChoice::Dark;
                    crate::appearance::apply(
                        &Settings { theme, ..Settings::default() },
                        None,
                        ThemeMode::Light,
                        cx,
                    );
                }
                *ws_slot.borrow_mut() = Some(ws.clone());
                cx.new(|cx| gpui_kit::base::Root::new(ws, window, cx))
            })
            .expect("headless window");
        let ws = slot.borrow_mut().take().expect("workspace");

        // Send for real (thread created, titled, saved), then stream the agent's reply.
        cx.update(|cx| ws.update(cx, |ws, cx| ws.send(user.into(), cx)));
        let (thread_id, run_id) = {
            let runs = client.runs.borrow();
            (runs[0].0.thread_id.clone(), runs[0].0.run_id.clone())
        };
        let events: Vec<Event> = events.into_iter().map(|e| retarget(e, &thread_id, &run_id)).collect();
        let finished = events.iter().any(|e| matches!(e, Event::RunFinished { .. } | Event::RunError { .. }));
        push(&client, 0, &events, finished);
        cx.run_until_parked();
        if files_tab(name) {
            cx.update(|cx| {
                let panel = ws.read(cx).panel.clone();
                panel.update(cx, |panel, cx| panel.select(sewana_ui::PanelTab::Files, cx));
            });
            cx.run_until_parked();
        }
        let image = cx.capture_screenshot(handle.into()).expect("screenshot");
        let path = out.join(format!("{name}.png"));
        image.save(&path).expect("save png");
        eprintln!("wrote {}", path.display());
    }
}

// ------------------------------------------------------------------ performance gates

/// Frame timings: what each frame of layout + paint cost on the UI thread.
struct FrameStats(Vec<std::time::Duration>);

impl FrameStats {
    fn pct(&self, p: f64) -> f64 {
        let mut ms: Vec<f64> = self.0.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        ms.sort_by(|a, b| a.total_cmp(b));
        ms[((ms.len() - 1) as f64 * p).round() as usize]
    }

    fn report(&self, name: &str) -> String {
        format!(
            "{name}: {} frames, p50 {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms",
            self.0.len(),
            self.pct(0.5),
            self.pct(0.95),
            self.pct(0.99),
            self.pct(1.0)
        )
    }
}

/// Drive `frames` through a real-text headless window: apply each frame's events, let
/// background parsing settle, then time one draw (layout, prepaint, paint).
fn run_frames(frames: Vec<Vec<Event>>, user: &str) -> (FrameStats, String) {
    use gpui_kit::{HeadlessAppContext, px, size};

    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx =
        HeadlessAppContext::with_platform(text_system, std::sync::Arc::new(sewana_ui::Assets), || Ok(None));
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut model = None;
    let handle = cx
        .open_window(size(px(1280.), px(820.)), |window, cx| {
            let ws = cx.new(|cx| {
                let ws = workspace(window, cx);
                let m = ws.model().clone();
                m.update(cx, |m, cx| m.add_user_message("user-1".into(), user, None, cx));
                model = Some(m);
                ws
            });
            cx.new(|cx| gpui_kit::base::Root::new(ws, window, cx))
        })
        .expect("headless window");
    let model = model.expect("model");
    let mut stats = Vec::with_capacity(frames.len());
    for (i, events) in frames.into_iter().enumerate() {
        let batch: Vec<_> = events.into_iter().map(|e| (e, Some(i as u64 * 16))).collect();
        cx.update(|cx| model.update(cx, |m, cx| m.apply_batch(&batch, cx)));
        cx.run_until_parked();
        let start = std::time::Instant::now();
        cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx)).expect("draw");
        stats.push(start.elapsed());
    }
    let transcript = cx.update(|cx| model.read(cx).thread.transcript());
    (FrameStats(stats), transcript)
}

fn ev(json: serde_json::Value) -> Event {
    Event::from_json(&json.to_string()).expect("event")
}

/// About 10,000 tokens of mixed markdown, cut into ~4-character tokens.
fn long_answer() -> Vec<String> {
    let mut text = String::new();
    for section in 0..85 {
        text.push_str(&format!("## Section {section}\n\nThe agent explains a point in some detail, with **bold**, *italics* and `inline code`, then moves on to the next idea. "));
        text.push_str(
            "It keeps going for a while so paragraphs wrap across several lines in the chat column.\n\n",
        );
        text.push_str("- first point about the topic\n- second point, a little longer than the first\n- third point\n\n");
        text.push_str(
            "| Name | Value | Note |\n| --- | --- | --- |\n| alpha | 1 | first |\n| beta | 2 | second |\n\n",
        );
        text.push_str("```rust\nfn main() {\n    let total: u32 = (1..=10).sum();\n    println!(\"{total}\");\n}\n```\n\n");
    }
    let chars: Vec<char> = text.chars().collect();
    chars.chunks(4).map(|c| c.iter().collect()).collect()
}

/// The first `tokens` of the long answer, still streaming.
fn long_answer_events(tokens: usize) -> Vec<Event> {
    let text: String = long_answer().into_iter().take(tokens).collect();
    vec![
        ev(json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"})),
        ev(json!({"type": "TEXT_MESSAGE_START", "messageId": "a", "role": "assistant"})),
        ev(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": "a", "delta": text})),
    ]
}

#[test]
#[ignore = "performance gate; run with --release"]
fn perf_streams_10k_tokens() {
    let tokens = long_answer();
    assert!(tokens.len() >= 10_000, "{} tokens", tokens.len());
    let mut frames = vec![vec![
        ev(json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"})),
        ev(json!({"type": "TEXT_MESSAGE_START", "messageId": "a", "role": "assistant"})),
    ]];
    // A fast model: about 10 tokens per 16 ms frame (~600 tokens/s).
    for chunk in tokens.chunks(10) {
        frames.push(
            chunk
                .iter()
                .map(|t| ev(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": "a", "delta": t})))
                .collect(),
        );
    }
    frames.push(vec![
        ev(json!({"type": "TEXT_MESSAGE_END", "messageId": "a"})),
        ev(json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r"})),
    ]);
    let (stats, transcript) = run_frames(frames, "Write a long answer.");
    eprintln!("{}", stats.report("10k-token stream"));
    for (q, part) in stats.0.chunks(stats.0.len() / 4 + 1).enumerate() {
        let mean = part.iter().map(|d| d.as_secs_f64()).sum::<f64>() / part.len() as f64 * 1000.0;
        let max = part.iter().map(|d| d.as_secs_f64() * 1000.0).fold(0.0, f64::max);
        eprintln!("  quarter {}: mean {mean:.2} ms, max {max:.2} ms", q + 1);
    }
    assert!(transcript.contains("Section 84"));
    assert!(stats.pct(0.95) < 16.7, "{}", stats.report("10k-token stream"));
}

#[test]
#[ignore = "performance gate; run with --release"]
fn perf_deep_agent_60_tool_calls() {
    let mut frames = vec![vec![ev(json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"}))]];
    let mut files = serde_json::Map::new();
    let mut todos: Vec<serde_json::Value> = (0..12)
        .map(|i| json!({"content": format!("Step {i} of the research plan"), "status": "pending"}))
        .collect();
    for i in 0..60 {
        let call = format!("call-{i}");
        let (name, args) = match i % 4 {
            0 => {
                todos[(i / 5).min(11)]["status"] = json!("in_progress");
                ("write_todos", json!({"todos": todos}))
            }
            1 => (
                "task",
                json!({"description": format!("Look into topic {i}"), "subagent_type": "general-purpose"}),
            ),
            2 => (
                "write_file",
                json!({"file_path": format!("/notes/{i}.md"), "content": format!("# Notes {i}\n\n- fact one\n- fact two\n")}),
            ),
            _ => ("read_file", json!({"file_path": format!("/notes/{}.md", i - 1)})),
        };
        let mut frame = vec![
            ev(
                json!({"type": "TOOL_CALL_START", "toolCallId": call, "toolCallName": name, "parentMessageId": format!("m-{i}")}),
            ),
            ev(json!({"type": "TOOL_CALL_ARGS", "toolCallId": call, "delta": args.to_string()})),
            ev(json!({"type": "TOOL_CALL_END", "toolCallId": call})),
        ];
        if name == "task" {
            let sub = format!("sub-{i}");
            frame.push(ev(json!({"type": "SUBAGENT_STARTED", "subagentRunId": sub, "name": "general-purpose", "parentToolCallId": call})));
            frame.push(ev(json!({"type": "TEXT_MESSAGE_START", "messageId": format!("s-{i}"), "role": "assistant", "subagentRunId": sub})));
            frame.push(ev(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": format!("s-{i}"), "delta": "Found three useful facts.", "subagentRunId": sub})));
            frame.push(ev(
                json!({"type": "TEXT_MESSAGE_END", "messageId": format!("s-{i}"), "subagentRunId": sub}),
            ));
            frame.push(ev(json!({"type": "SUBAGENT_FINISHED", "subagentRunId": sub, "result": "done"})));
        }
        if name == "write_file" {
            files.insert(
                format!("/notes/{i}.md"),
                json!({"content": format!("# Notes {i}\n\n- fact one\n- fact two\n")}),
            );
        }
        frame.push(ev(json!({"type": "TOOL_CALL_RESULT", "messageId": format!("r-{i}"), "toolCallId": call, "content": "ok"})));
        frame.push(ev(json!({"type": "STATE_SNAPSHOT", "snapshot": {"todos": todos, "files": files}})));
        frames.push(frame);
        // A few idle frames between calls, as when the model is thinking.
        frames.extend((0..3).map(|_| Vec::new()));
    }
    frames.push(vec![ev(json!({"type": "RUN_FINISHED", "threadId": "t", "runId": "r"}))]);
    let (stats, transcript) = run_frames(frames, "Research everything.");
    eprintln!("{}", stats.report("60 tool calls"));
    assert!(transcript.contains("call-59"));
    assert!(stats.pct(0.95) < 16.7, "{}", stats.report("60 tool calls"));
}

// ------------------------------------------------------------------ README demo

/// Frames for the README demo GIF: a recorded Deep Agents run replayed through the real
/// workspace, offscreen. `scripts/demo/make-gif.sh` records the stream, runs this and
/// assembles `docs/assets/demo.gif`.
#[test]
#[ignore = "renders with the GPU; run by scripts/demo/make-gif.sh"]
fn demo_frames() {
    use gpui_kit::{HeadlessAppContext, px, size};
    use sewana_ui::{ChatView, PanelTab};
    use std::{fmt::Write as _, time::Duration};

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/demo");
    let stream = std::fs::read_to_string(root.join("stream.jsonl")).expect("record the stream first");
    let events: Vec<Event> = stream.lines().map(|l| Event::from_json(l).expect("event")).collect();
    let frames_dir = root.join("frames");
    let _ = std::fs::remove_dir_all(&frames_dir);
    std::fs::create_dir_all(&frames_dir).expect("frames dir");

    // An agent with a name and two earlier chats, as after a day of use.
    let agent = Connection::http("Research agent", "http://127.0.0.1:8000/");
    let settings = Settings {
        last_connection: Some(agent.id.clone()),
        connections: vec![agent.clone()],
        ..Settings::default()
    };
    let store = Store::open_in_memory().expect("store");
    for (i, title) in ["Compare Rust web frameworks", "Summarise the Q3 roadmap"].iter().enumerate() {
        store.create_thread(&format!("old-{i}"), Some(title), &agent.id, 1_000 + i as u64).expect("thread");
    }
    let client = Rc::new(FakeClient::default());
    client.info.borrow_mut().push_back(Ok(Some(AgentInfo {
        name: "deep-researcher".into(),
        framework: "langgraph".into(),
        protocol_version: "1.0".into(),
        sewana: "0.1.0".into(),
        ..AgentInfo::default()
    })));

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        std::sync::Arc::new(sewana_ui::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::appearance::init(cx);
        cx.set_reduce_motion(true);
    });
    let slot = Rc::new(RefCell::new(None));
    let (c, ws_slot, store_cell) = (client.clone(), slot.clone(), RefCell::new(Some(store)));
    let handle = cx
        .open_window(size(px(1280.), px(820.)), move |window, cx| {
            let store = store_cell.borrow_mut().take();
            let parts = Parts {
                settings: settings.clone(),
                store,
                store_error: None,
                client: c,
                tokens: Rc::new(FakeKeychain::default()),
                persist_settings: false,
            };
            let ws = cx.new(|cx| Workspace::with_parts(parts, window, cx));
            *ws_slot.borrow_mut() = Some(ws.clone());
            cx.new(|cx| gpui_kit::base::Root::new(ws, window, cx))
        })
        .expect("headless window");
    let ws = slot.borrow_mut().take().expect("workspace");
    let chat = cx.update(|cx| ws.read(cx).chat().clone());

    // Each frame is shown for `ms`; sleeping that long too gives the timeline real durations.
    let mut list = String::new();
    let mut n = 0;
    let mut frame = |cx: &mut HeadlessAppContext, ms: u64| {
        // The run task waits a few ms between drains; headless timers fire only when the
        // clock advances.
        cx.advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        let name = format!("{n:04}.png");
        cx.capture_screenshot(handle.into()).expect("screenshot").save(frames_dir.join(&name)).expect("save");
        writeln!(list, "file '{name}'\nduration {:.3}", ms as f64 / 1000.).expect("list");
        n += 1;
        std::thread::sleep(Duration::from_millis(ms.min(400)));
    };

    frame(&mut cx, 1200);
    let text = "Research Bangkok's canals and write me a short report.";
    let _ = cx.update_window(handle.into(), |_, window, cx| ChatView::focus_composer(&chat, window, cx));
    let chars: Vec<char> = text.chars().collect();
    for end in (2..=chars.len()).step_by(2).chain([chars.len()]) {
        let draft: String = chars[..end].iter().collect();
        let _ =
            cx.update_window(handle.into(), |_, window, cx| ChatView::set_draft(&chat, &draft, window, cx));
        frame(&mut cx, 45);
    }
    frame(&mut cx, 500);
    cx.update(|cx| ws.update(cx, |ws, cx| ws.send(text.into(), cx)));
    let _ = cx.update_window(handle.into(), |_, window, cx| ChatView::set_draft(&chat, "", window, cx));
    frame(&mut cx, 500);

    let (thread_id, run_id) = {
        let runs = client.runs.borrow();
        (runs[0].0.thread_id.clone(), runs[0].0.run_id.clone())
    };
    let mut pending: Vec<Event> = Vec::new();
    let mut deltas = 0;
    for event in events {
        let kind = serde_json::from_str::<serde_json::Value>(&event.to_json()).expect("json")["type"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        pending.push(retarget(event, &thread_id, &run_id));
        let pause = match kind.as_str() {
            "TEXT_MESSAGE_CONTENT" => {
                deltas += 1;
                (deltas % 3 == 0).then_some(70)
            }
            "TOOL_CALL_START" | "MESSAGES_SNAPSHOT" => Some(250),
            "TOOL_CALL_END" | "TOOL_CALL_RESULT" | "STATE_SNAPSHOT" => Some(450),
            "SUBAGENT_STARTED" | "SUBAGENT_FINISHED" | "RUN_FINISHED" => Some(700),
            _ => None,
        };
        if let Some(ms) = pause {
            push(&client, 0, &std::mem::take(&mut pending), false);
            frame(&mut cx, ms);
        }
    }
    push(&client, 0, &pending, true);
    frame(&mut cx, 1500);

    // Tour the workspace panel.
    for (tab, ms) in [(PanelTab::Files, 2600), (PanelTab::Agents, 2000), (PanelTab::Timeline, 2600)] {
        cx.update(|cx| {
            let panel = ws.read(cx).panel.clone();
            panel.update(cx, |panel, cx| panel.select(tab, cx));
        });
        frame(&mut cx, ms);
    }
    // ffmpeg's concat demuxer drops the last entry's duration unless the file is repeated.
    let last = format!("{:04}.png", n - 1);
    writeln!(list, "file '{last}'").expect("list");
    std::fs::write(frames_dir.join("frames.txt"), list).expect("frame list");
    eprintln!("wrote {n} frames to {}", frames_dir.display());
}

/// The real keychain, on whichever system this runs on. It adds an entry and removes it:
/// `cargo test -p sewana-app keychain_round_trip -- --ignored`. On Linux, keep it away from
/// your own keyring with scripts/test-linux-keychain.sh.
#[test]
#[ignore = "uses the system keychain; run on demand"]
fn keychain_round_trip() {
    use super::tokens::Keychain;

    let result = Rc::new(RefCell::new(None));
    let out = result.clone();
    gpui_kit::platform::headless().run(move |cx| {
        cx.spawn(async move |cx| {
            let id = format!("http://sewana-test-{}/", std::process::id());
            let outcome: anyhow::Result<()> = async {
                anyhow::ensure!(cx.update(|cx| Keychain.read(&id, cx)).await?.is_none(), "not empty");
                for token in ["first", "sécond"] {
                    cx.update(|cx| Keychain.write(&id, token, cx)).await?;
                    let back = cx.update(|cx| Keychain.read(&id, cx)).await?;
                    anyhow::ensure!(back.as_deref() == Some(token), "read back {back:?}");
                }
                cx.update(|cx| Keychain.delete(&id, cx)).await?;
                anyhow::ensure!(cx.update(|cx| Keychain.read(&id, cx)).await?.is_none(), "not deleted");
                Ok(())
            }
            .await;
            *out.borrow_mut() = Some(outcome);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let outcome = result.borrow_mut().take().expect("finished");
    outcome.expect("keychain works");
}
