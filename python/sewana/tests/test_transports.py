import asyncio
import io
import json

import httpx
import pytest
from ag_ui.core import RunAgentInput, RunFinishedEvent, RunStartedEvent, TextMessageStartEvent

from sewana.testing.agents import build
from sewana.transports import guarded_run
from sewana.transports.http import create_app
from sewana.transports.stdio import serve_stdio_async

from .conftest import run_input


def sse_events(body: str) -> list[dict]:
    return [json.loads(line[6:]) for line in body.splitlines() if line.startswith("data: ")]


class Boom:
    framework = "custom"
    name = "boom"

    async def run(self, run_input):
        yield RunStartedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
        raise ValueError("kaput")


class NoFinish:
    framework = "custom"
    name = "nofinish"

    async def run(self, run_input):
        yield RunStartedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
        yield TextMessageStartEvent(message_id="m1")


class TwoFinishes:
    framework = "custom"
    name = "two"

    async def run(self, run_input):
        yield RunStartedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
        yield RunFinishedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
        yield RunFinishedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)


async def collect(adapter) -> list[str]:
    return [
        e.type.value async for e in guarded_run(adapter, RunAgentInput.model_validate(run_input()))
    ]


async def test_guarded_run_turns_exception_into_run_error():
    assert await collect(Boom()) == ["RUN_STARTED", "RUN_ERROR"]


async def test_guarded_run_closes_incomplete_stream():
    assert await collect(NoFinish()) == ["RUN_STARTED", "TEXT_MESSAGE_START", "RUN_ERROR"]


async def test_guarded_run_drops_events_after_terminal():
    assert await collect(TwoFinishes()) == ["RUN_STARTED", "RUN_FINISHED"]


@pytest.fixture
def chat_adapter(scenario):
    return build("pydantic_ai", scenario("chat"))


async def test_http_streams_sse(chat_adapter):
    app = create_app(chat_adapter)
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        r = await c.post("/", json=run_input(), headers={"Accept": "text/event-stream"})
        assert r.status_code == 200
        assert r.headers["content-type"].startswith("text/event-stream")
        events = sse_events(r.text)
        assert events[0]["type"] == "RUN_STARTED" and events[-1]["type"] == "RUN_FINISHED"
        text = "".join(e["delta"] for e in events if e["type"] == "TEXT_MESSAGE_CONTENT")
        assert text.startswith("Hello! I'm a scripted test agent.")
        info = (await c.get("/info")).json()
        assert info["framework"] == "pydantic_ai" and info["protocolVersion"] == "1.0"
        assert (await c.get("/health")).json()["status"] == "ok"


async def test_http_bearer_token_and_path(chat_adapter):
    app = create_app(chat_adapter, path="/agent", token="s3cret")
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        assert (await c.post("/agent", json=run_input())).status_code == 401
        bad = await c.post("/agent", json=run_input(), headers={"Authorization": "Bearer nope"})
        assert bad.status_code == 401
        ok = await c.post("/agent", json=run_input(), headers={"Authorization": "Bearer s3cret"})
        assert ok.status_code == 200 and sse_events(ok.text)[-1]["type"] == "RUN_FINISHED"


async def test_http_only_health_is_public(chat_adapter):
    app = create_app(chat_adapter, path="/agent", token="s3cret")
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        health = await c.get("/agent/health")
        assert health.status_code == 200 and health.json() == {"status": "ok"}
        for path in ("/agent", "/agent/info"):
            assert (await c.get(path)).status_code == 401


async def test_http_rejects_invalid_input(chat_adapter):
    app = create_app(chat_adapter)
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        assert (await c.post("/", json={"messages": "nope"})).status_code == 422


async def test_stdio_protocol(chat_adapter):
    lines = [
        "not json",
        json.dumps({"threadId": "t"}),  # invalid RunAgentInput
        json.dumps(run_input()),
    ]
    stdin = io.StringIO("\n".join(lines) + "\n")
    stdout = io.StringIO()
    await asyncio.wait_for(serve_stdio_async(chat_adapter, stdin=stdin, stdout=stdout), 30)
    out = [json.loads(line) for line in stdout.getvalue().splitlines()]
    assert out[0] == {"type": "CUSTOM", "name": "sewana.ready", "value": out[0]["value"]}
    assert out[0]["value"]["framework"] == "pydantic_ai"
    assert out[1]["type"] == "RUN_ERROR" and out[1]["code"] == "bad_input"
    assert out[2]["type"] == "RUN_ERROR" and out[2]["code"] == "bad_input"
    assert out[3]["type"] == "RUN_STARTED" and out[-1]["type"] == "RUN_FINISHED"


class Slow:
    framework = "custom"
    name = "slow"

    async def run(self, run_input):
        yield RunStartedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
        await asyncio.sleep(30)
        yield RunFinishedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)


async def test_stdio_cancel():
    import os

    r, w = os.pipe()
    stdin = os.fdopen(r, "r")
    writer = os.fdopen(w, "w")
    stdout = io.StringIO()
    task = asyncio.create_task(serve_stdio_async(Slow(), stdin=stdin, stdout=stdout))
    writer.write(json.dumps(run_input()) + "\n")
    writer.flush()
    for _ in range(100):
        if "RUN_STARTED" in stdout.getvalue():
            break
        await asyncio.sleep(0.02)
    writer.write(json.dumps(run_input(runId="r-2")) + "\n")  # busy
    writer.write('{"type": "CANCEL"}\n')
    writer.flush()
    writer.close()
    await asyncio.wait_for(task, 10)
    out = [json.loads(line) for line in stdout.getvalue().splitlines()]
    types = [(e["type"], e.get("code")) for e in out[1:]]
    assert types == [("RUN_STARTED", None), ("RUN_ERROR", "busy"), ("RUN_ERROR", "cancelled")]


def test_stdio_cli_keeps_stdout_clean(tmp_path, scenario):
    """Prints from the agent module and its subprocesses go to stderr, never stdout."""
    import subprocess
    import sys

    chat = tmp_path / "chat.json"
    chat.write_text(json.dumps(scenario("chat")))

    agent_file = tmp_path / "noisy_agent.py"
    agent_file.write_text(
        "import json, os\n"
        "print('import-time print')\n"
        "os.system('echo subprocess noise')\n"
        "from sewana.testing.agents import build\n"
        f"agent = build('pydantic_ai', json.load(open({str(chat)!r})))\n"
        "print('after build')\n"
    )
    line = (
        '{"threadId":"t","runId":"r","state":{},"messages":'
        '[{"id":"u","role":"user","content":"hi"}],"tools":[],"context":[],"forwardedProps":{}}\n'
    )
    proc = subprocess.run(
        [sys.executable, "-m", "sewana", "serve", f"{agent_file}:agent", "-t", "stdio"],
        input=line,
        capture_output=True,
        text=True,
        timeout=120,
        check=True,
    )
    lines = proc.stdout.splitlines()
    events = [json.loads(raw) for raw in lines]  # every stdout line must be JSON
    assert events[0]["name"] == "sewana.ready"
    assert events[-1]["type"] == "RUN_FINISHED"
    assert "subprocess noise" in proc.stderr
    assert "import-time print" in proc.stderr


async def test_http_get_root_explains_itself(chat_adapter):
    """Opening the URL in a browser shows what this is instead of 405."""
    app = create_app(chat_adapter)
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        page = await c.get("/", headers={"Accept": "text/html,application/xhtml+xml"})
        assert page.status_code == 200 and page.headers["content-type"].startswith("text/html")
        assert chat_adapter.name in page.text and "POST" in page.text
        data = (await c.get("/")).json()
        assert data["agent"]["framework"] == "pydantic_ai"
        assert data["run"] == {"method": "POST", "path": "/", "accept": "text/event-stream"}


async def test_http_get_root_respects_token_and_path(chat_adapter):
    app = create_app(chat_adapter, path="/agent", token="s3cret")
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        assert (await c.get("/agent")).status_code == 401
        auth = {"Authorization": "Bearer s3cret"}
        ok = await c.get("/agent", headers=auth)
        assert ok.json()["run"]["path"] == "/agent"
        page = await c.get("/agent", headers={**auth, "Accept": "text/html"})
        assert 'href="/agent/info"' in page.text


def test_http_banner_names_the_agent_and_url(chat_adapter):
    from sewana.transports.http import banner

    text = banner(chat_adapter, host="127.0.0.1", port=8000, path="/", token=None)
    assert "http://127.0.0.1:8000/" in text and chat_adapter.name in text
    assert "sewana tail http://127.0.0.1:8000/" in text
    other = banner(chat_adapter, host="0.0.0.0", port=9, path="/agent/", token="x")
    assert "http://127.0.0.1:9/agent " in other and "token" in other
