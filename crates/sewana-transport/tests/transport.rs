//! Transport behaviour against a scripted local HTTP server and a scripted stdio agent.

use std::path::Path;
use std::time::Duration;

use sewana_core::{Event, Message, RunAgentInput};
use sewana_transport::{
    AgentEndpoint, HttpEndpoint, HttpOptions, RunUpdate, StdioCommand, Transport, TransportError,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn golden(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden").join(name))
        .expect("golden exists")
}

fn input() -> RunAgentInput {
    RunAgentInput::new("thread-1", "run-1", vec![Message::user("u1", "Hello")])
}

/// What the mock server answers.
#[derive(Clone)]
struct Reply {
    status: &'static str,
    content_type: &'static str,
    chunks: Vec<String>,
    delay: Duration,
}

impl Reply {
    fn sse(body: &str) -> Self {
        // Cut the body into uneven chunks, splitting events mid-line.
        let bytes = body.as_bytes();
        let mut chunks = Vec::new();
        let mut i = 0;
        let mut size = 7;
        while i < bytes.len() {
            let mut end = (i + size).min(bytes.len());
            while !body.is_char_boundary(end) {
                end += 1;
            }
            chunks.push(body[i..end].to_string());
            i = end;
            size = size * 3 % 97 + 5;
        }
        Reply { status: "200 OK", content_type: "text/event-stream", chunks, delay: Duration::ZERO }
    }
}

fn sse_body(jsonl: &str) -> String {
    jsonl.lines().filter(|l| !l.is_empty()).map(|l| format!("data: {l}\n\n")).collect()
}

type Requests = tokio::sync::mpsc::UnboundedReceiver<(String, String)>;

/// Serve `reply` to every connection; returns the URL and a receiver of request heads and bodies.
async fn serve(reply: Reply) -> (String, Requests) {
    serve_in_turn(vec![reply]).await
}

/// Serve the first reply to the first connection and so on; the last one repeats.
async fn serve_in_turn(replies: Vec<Reply>) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}/", listener.local_addr().expect("addr"));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        for turn in 0.. {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let reply = replies[turn.min(replies.len() - 1)].clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let (head, body) = loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(at) = text.find("\r\n\r\n") {
                        let head = text[..at].to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= at + 4 + len {
                            break (head, text[at + 4..at + 4 + len].to_string());
                        }
                    }
                };
                let _ = tx.send((head, body));
                let header = format!(
                    "HTTP/1.1 {}\r\ncontent-type: {}\r\nconnection: close\r\n\r\n",
                    reply.status, reply.content_type
                );
                if sock.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in reply.chunks {
                    if !reply.delay.is_zero() {
                        tokio::time::sleep(reply.delay).await;
                    }
                    if sock.write_all(chunk.as_bytes()).await.is_err() {
                        return;
                    }
                    let _ = sock.flush().await;
                }
            });
        }
    });
    (url, rx)
}

async fn collect(run: &sewana_transport::RunHandle) -> (Vec<Event>, Vec<String>, Option<TransportError>) {
    let (mut events, mut warnings) = (Vec::new(), Vec::new());
    loop {
        match tokio::time::timeout(Duration::from_secs(20), run.updates.recv()).await.expect("no hang") {
            Ok(RunUpdate::Ready(_)) => {}
            Ok(RunUpdate::Event(e)) => events.push(e),
            Ok(RunUpdate::Warning(w)) => warnings.push(w.to_string()),
            Ok(RunUpdate::Failed(e)) => return (events, warnings, Some(e)),
            Ok(RunUpdate::Done) | Err(_) => return (events, warnings, None),
        }
    }
}

// The transport owns its own runtime; tests drive the mock server from another one.
fn with_server<F: std::future::Future<Output = ()>>(f: impl FnOnce(tokio::runtime::Handle) -> F) {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("rt");
    let handle = rt.handle().clone();
    rt.block_on(f(handle));
}

#[test]
fn http_streams_a_golden_run_and_sends_the_input() {
    with_server(|_| async {
        let body = golden("langgraph/tool_call.jsonl");
        let (url, mut requests) = serve(Reply::sse(&sse_body(&body))).await;
        let transport = Transport::new().expect("transport");
        let mut endpoint = HttpEndpoint::new(&url);
        endpoint.token = Some("s3cret".into());
        let run = transport.run(&AgentEndpoint::Http(endpoint), input());
        let (events, warnings, failed) = collect(&run).await;
        assert!(failed.is_none(), "{failed:?}");
        assert!(warnings.is_empty());
        assert_eq!(events.len(), body.lines().count());
        assert!(events.last().is_some_and(Event::is_terminal));
        let (head, sent) = requests.recv().await.expect("request");
        assert!(head.starts_with("POST / HTTP/1.1"));
        assert!(head.to_ascii_lowercase().contains("authorization: bearer s3cret"));
        assert!(head.to_ascii_lowercase().contains("accept: text/event-stream"));
        let sent: serde_json::Value = serde_json::from_str(&sent).expect("json body");
        assert_eq!(sent["threadId"], "thread-1");
        assert_eq!(sent["messages"][0]["content"], "Hello");
        drop(transport_in_blocking(transport));
    });
}

/// Dropping a Transport blocks on its runtime, which is not allowed inside another runtime.
fn transport_in_blocking(t: Transport) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || drop(t))
}

#[test]
fn http_errors_are_reported() {
    with_server(|_| async {
        let transport = Transport::new().expect("transport");

        let (url, _) = serve(Reply {
            status: "401 Unauthorized",
            content_type: "text/plain",
            chunks: vec![],
            delay: Duration::ZERO,
        })
        .await;
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert!(matches!(failed, Some(TransportError::Unauthorized)), "{failed:?}");

        let (url, _) = serve(Reply {
            status: "500 Internal Server Error",
            content_type: "text/plain",
            chunks: vec!["boom".into()],
            delay: Duration::ZERO,
        })
        .await;
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert!(matches!(failed, Some(TransportError::Http { status: 500, .. })), "{failed:?}");

        let (url, _) = serve(Reply {
            status: "200 OK",
            content_type: "application/json",
            chunks: vec!["{}".into()],
            delay: Duration::ZERO,
        })
        .await;
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert!(matches!(failed, Some(TransportError::Protocol(_))), "{failed:?}");

        // Stream cut before RUN_FINISHED, with one garbage event in the middle.
        let partial =
            "data: {\"type\":\"RUN_STARTED\",\"threadId\":\"t\",\"runId\":\"r\"}\n\ndata: {not json}\n\n";
        let (url, _) = serve(Reply::sse(partial)).await;
        let (events, warnings, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert_eq!(events.len(), 1);
        assert_eq!(warnings.len(), 1);
        assert!(matches!(failed, Some(TransportError::IncompleteStream)), "{failed:?}");

        drop(transport_in_blocking(transport));
    });
}

#[test]
fn http_connection_refused_after_retries() {
    with_server(|_| async {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/", listener.local_addr().expect("addr"));
        drop(listener); // nothing listens there now
        let options =
            HttpOptions { retries: 1, retry_backoff: Duration::from_millis(10), ..Default::default() };
        let transport = Transport::with_options(options).expect("transport");
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url.clone()), input())).await;
        let Some(TransportError::Connect(message)) = failed else { panic!("{failed:?}") };
        // Says what happened and where, not reqwest's bare "error sending request".
        assert!(message.contains("nothing is listening at") && message.contains(&url), "{message}");
        let info = transport.info(&AgentEndpoint::http(url)).recv().await.expect("info");
        assert!(
            matches!(&info, Err(TransportError::Connect(m)) if m.contains("nothing is listening")),
            "{info:?}"
        );
        drop(transport_in_blocking(transport));
    });
}

#[test]
fn http_cancel_stops_a_slow_stream() {
    with_server(|_| async {
        let body = sse_body(&golden("pydantic_ai/chat.jsonl"));
        let mut reply = Reply::sse(&body);
        reply.delay = Duration::from_millis(200);
        let (url, _) = serve(reply).await;
        let transport = Transport::new().expect("transport");
        let run = transport.run(&AgentEndpoint::http(url), input());
        let first =
            tokio::time::timeout(Duration::from_secs(10), run.updates.recv()).await.expect("first update");
        assert!(matches!(first, Ok(RunUpdate::Event(_))));
        run.cancel();
        let (_, _, failed) = collect(&run).await;
        assert!(matches!(failed, Some(TransportError::Cancelled)), "{failed:?}");
        drop(transport_in_blocking(transport));
    });
}

#[test]
fn http_idle_timeout() {
    with_server(|_| async {
        let mut reply = Reply::sse("data: {\"type\":\"RUN_STARTED\",\"threadId\":\"t\",\"runId\":\"r\"}\n\n");
        reply.chunks.push(": still thinking\n".into());
        reply.delay = Duration::from_millis(600);
        let (url, _) = serve(reply).await;
        let options = HttpOptions { idle_timeout: Duration::from_millis(300), ..Default::default() };
        let transport = Transport::with_options(options).expect("transport");
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert!(matches!(failed, Some(TransportError::Timeout(_))), "{failed:?}");
        drop(transport_in_blocking(transport));
    });
}

/// Numbered events, as a server that can resume the run sends them.
fn numbered(jsonl: &str, range: std::ops::Range<usize>) -> Reply {
    let events: String = jsonl
        .lines()
        .enumerate()
        .skip(range.start)
        .take(range.len())
        .map(|(n, l)| format!("id: {}\ndata: {l}\n\n", n + 1))
        .collect();
    Reply { status: "200 OK\r\nsewana-run: abc123", ..Reply::sse(&events) }
}

fn failing(status: &'static str) -> Reply {
    Reply { status, content_type: "text/plain", chunks: vec![], delay: Duration::ZERO }
}

fn quick_options() -> HttpOptions {
    HttpOptions { retry_backoff: Duration::from_millis(5), resume_attempts: 3, ..Default::default() }
}

#[test]
fn http_resumes_a_dropped_run_without_losing_or_repeating_events() {
    with_server(|_| async {
        let body = golden("langgraph/tool_call.jsonl");
        let total = body.lines().count();
        let mut cut = numbered(&body, 0..4);
        cut.chunks.push("id: 5\ndata: {\"type\":\"TEXT_MES".into()); // cut mid-event
        let (url, mut requests) = serve_in_turn(vec![
            cut,
            failing("503 Service Unavailable"),
            numbered(&body, 4..9),
            numbered(&body, 9..total),
        ])
        .await;
        let transport = Transport::with_options(quick_options()).expect("transport");
        let mut endpoint = HttpEndpoint::new(&url);
        endpoint.token = Some("s3cret".into());
        let (events, warnings, failed) =
            collect(&transport.run(&AgentEndpoint::Http(endpoint), input())).await;
        assert!(failed.is_none(), "{failed:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
        let expected: Vec<Event> = body.lines().map(|l| Event::from_json(l).expect("event")).collect();
        assert_eq!(events, expected);

        let mut heads = Vec::new();
        for _ in 0..4 {
            heads.push(requests.recv().await.expect("request").0.to_ascii_lowercase());
        }
        assert!(heads[0].starts_with("post / ") && heads[0].contains("sewana-resumable: 1"));
        for (head, last) in heads[1..].iter().zip(["4", "4", "9"]) {
            assert!(head.starts_with("get /runs/abc123 "), "{head}");
            assert!(head.contains(&format!("last-event-id: {last}")), "{head}");
            assert!(head.contains("authorization: bearer s3cret"), "{head}");
        }
        drop(transport_in_blocking(transport));
    });
}

#[test]
fn http_gives_up_resuming_in_the_end() {
    with_server(|_| async {
        let body = golden("langgraph/tool_call.jsonl");
        let transport = Transport::with_options(quick_options()).expect("transport");

        // The server restarted and forgot the run: no point in asking again.
        let (url, mut requests) = serve_in_turn(vec![numbered(&body, 0..4), failing("404 Not Found")]).await;
        let (events, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert_eq!(events.len(), 4);
        let Some(TransportError::Connect(message)) = failed else { panic!("{failed:?}") };
        assert!(message.contains("no longer has the run"), "{message}");
        assert!(requests.recv().await.is_some() && requests.recv().await.is_some());
        assert!(requests.try_recv().is_err());

        // The server stays down.
        let (url, mut requests) =
            serve_in_turn(vec![numbered(&body, 0..4), failing("502 Bad Gateway")]).await;
        let (_, _, failed) = collect(&transport.run(&AgentEndpoint::http(url), input())).await;
        assert!(matches!(&failed, Some(TransportError::Connect(m)) if m.contains("502")), "{failed:?}");
        let mut count = 0;
        while requests.try_recv().is_ok() {
            count += 1;
        }
        assert_eq!(count, 1 + 3);
        drop(transport_in_blocking(transport));
    });
}

#[test]
fn http_cancel_tells_a_resumable_run_to_stop() {
    with_server(|_| async {
        let mut slow = numbered(&golden("pydantic_ai/chat.jsonl"), 0..10);
        slow.delay = Duration::from_millis(200);
        let (url, mut requests) = serve_in_turn(vec![slow, failing("204 No Content")]).await;
        let transport = Transport::new().expect("transport");
        let run = transport.run(&AgentEndpoint::http(url), input());
        let first =
            tokio::time::timeout(Duration::from_secs(10), run.updates.recv()).await.expect("first update");
        assert!(matches!(first, Ok(RunUpdate::Event(_))));
        run.cancel();
        let (_, _, failed) = collect(&run).await;
        assert!(matches!(failed, Some(TransportError::Cancelled)), "{failed:?}");
        let _post = requests.recv().await;
        let stop = tokio::time::timeout(Duration::from_secs(5), requests.recv()).await.expect("no hang");
        assert!(stop.expect("request").0.starts_with("DELETE /runs/abc123 "));
        drop(transport_in_blocking(transport));
    });
}

#[test]
fn quitting_tells_resumable_runs_to_stop() {
    with_server(|_| async {
        let mut slow = numbered(&golden("pydantic_ai/chat.jsonl"), 0..10);
        slow.delay = Duration::from_millis(200);
        let (url, mut requests) = serve_in_turn(vec![slow, failing("204 No Content")]).await;
        let transport = Transport::new().expect("transport");
        let run = transport.run(&AgentEndpoint::http(url), input());
        assert!(matches!(run.updates.recv().await, Ok(RunUpdate::Event(_))));
        transport_in_blocking(transport).join().expect("quits"); // while the run is going
        let _post = requests.recv().await;
        // Already sent: nothing runs after quitting.
        assert!(requests.try_recv().expect("a second request").0.starts_with("DELETE /runs/abc123 "));
        drop(run);
    });
}

fn script_agent(script: &str) -> StdioCommand {
    StdioCommand::new("sh", ["-c".to_string(), script.to_string()])
}

#[test]
fn stdio_runs_sequentially_on_one_process() {
    let golden_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/golden/pydantic_ai/chat.jsonl");
    let script = format!(
        r#"echo 'starting up' >&2
echo '{{"type":"CUSTOM","name":"sewana.ready","value":{{"name":"fake","framework":"custom","protocolVersion":"1.0","sewana":"0.1.0"}}}}'
while read -r line; do cat '{}'; done"#,
        golden_path.display()
    );
    let transport = Transport::new().expect("transport");
    let endpoint = AgentEndpoint::Stdio(script_agent(&script));
    let info = transport.info(&endpoint).recv_blocking().expect("info").expect("ok").expect("some");
    assert_eq!(info.framework, "custom");
    for run_id in ["run-1", "run-2"] {
        let mut i = input();
        i.run_id = run_id.into();
        let run = transport.run(&endpoint, i);
        let first = run.updates.recv_blocking().expect("update");
        assert!(matches!(first, RunUpdate::Ready(agent) if agent.framework == "custom"));
        let mut events = 0;
        loop {
            match run.updates.recv_blocking().expect("update") {
                RunUpdate::Event(_) => events += 1,
                RunUpdate::Done => break,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(events, 16);
    }
}

#[test]
fn stdio_agent_that_crashes_reports_stderr() {
    let transport = Transport::new().expect("transport");
    let endpoint = AgentEndpoint::Stdio(script_agent(
        "echo 'ModuleNotFoundError: No module named langgraph' >&2; exit 3",
    ));
    let run = transport.run(&endpoint, input());
    match run.updates.recv_blocking().expect("update") {
        RunUpdate::Failed(TransportError::AgentExited(msg)) => {
            assert!(msg.contains("code 3"), "{msg}");
            assert!(msg.contains("No module named langgraph"), "{msg}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn stdio_spawn_failure() {
    let transport = Transport::new().expect("transport");
    let endpoint = AgentEndpoint::Stdio(StdioCommand::new("/nonexistent/python", Vec::<String>::new()));
    let run = transport.run(&endpoint, input());
    assert!(matches!(
        run.updates.recv_blocking().expect("update"),
        RunUpdate::Failed(TransportError::Spawn(_))
    ));
}

#[test]
fn stdio_cancel_sends_cancel_and_waits_for_run_error() {
    let script = r#"echo '{"type":"CUSTOM","name":"sewana.ready","value":{}}'
read -r line
echo '{"type":"RUN_STARTED","threadId":"t","runId":"r"}'
read -r cancel
case "$cancel" in *CANCEL*) echo '{"type":"RUN_ERROR","message":"run cancelled","code":"cancelled"}';; esac
sleep 5"#;
    let transport = Transport::new().expect("transport");
    let run = transport.run(&AgentEndpoint::Stdio(script_agent(script)), input());
    assert!(matches!(run.updates.recv_blocking().expect("ready"), RunUpdate::Ready(_)));
    assert!(matches!(run.updates.recv_blocking().expect("started"), RunUpdate::Event(Event::RunStarted(_))));
    run.cancel();
    let mut saw_error = false;
    loop {
        match run.updates.recv_blocking().expect("update") {
            RunUpdate::Event(Event::RunError(e)) => saw_error = e.code.as_deref() == Some("cancelled"),
            RunUpdate::Failed(TransportError::Cancelled) => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(saw_error);
}

#[test]
fn shutdown_agents_stops_launched_processes() {
    let pid_file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("agent-{}.pid", std::process::id()));
    let script = format!(
        r#"echo $$ > '{}'
echo '{{"type":"CUSTOM","name":"sewana.ready","value":{{"name":"idle","framework":"custom","protocolVersion":"1.0","sewana":"0.1.0"}}}}'
while read -r line; do :; done"#,
        pid_file.display()
    );
    let transport = Transport::new().expect("transport");
    let endpoint = AgentEndpoint::Stdio(script_agent(&script));
    transport.info(&endpoint).recv_blocking().expect("info").expect("ok").expect("some");
    let pid = std::fs::read_to_string(&pid_file).expect("pid").trim().to_string();
    let alive =
        |pid: &str| std::process::Command::new("kill").args(["-0", pid]).status().is_ok_and(|s| s.success());
    assert!(alive(&pid), "agent running");
    transport.shutdown_agents();
    assert!(!alive(&pid), "agent stopped");
    let _ = std::fs::remove_file(pid_file);
}
