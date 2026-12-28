import asyncio
import contextlib
import socket

import httpx
import pytest
import uvicorn
from ag_ui.core import RunFinishedEvent, RunStartedEvent, StepStartedEvent

from sewana.transports import runs
from sewana.transports.http import create_app

from .conftest import run_input


class Paced:
    """Emits ``steps`` steps, waiting for ``gate`` before each; records how it ended."""

    framework = "custom"
    name = "paced"

    def __init__(self, steps: int = 3) -> None:
        self.steps = steps
        self.gate = asyncio.Semaphore(0)
        self.outcome = asyncio.get_running_loop().create_future()

    async def run(self, run_input):
        try:
            # A cancel scope held across events: it must be left by the task that entered it.
            async with asyncio.timeout(60):
                yield RunStartedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
                for n in range(self.steps):
                    await self.gate.acquire()
                    yield StepStartedEvent(step_name=f"step-{n}")
                yield RunFinishedEvent(thread_id=run_input.thread_id, run_id=run_input.run_id)
            self.outcome.set_result("finished")
        except BaseException as exc:
            if not self.outcome.done():
                self.outcome.set_result(type(exc).__name__)
            raise


@contextlib.asynccontextmanager
async def served(adapter, **options):
    """A real server: disconnects do not exist over httpx's in-process transport."""
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
        config = uvicorn.Config(create_app(adapter, **options), log_level="warning")
        server = uvicorn.Server(config)
        task = asyncio.create_task(server.serve(sockets=[sock]))
        url = f"http://127.0.0.1:{sock.getsockname()[1]}"
        async with httpx.AsyncClient(base_url=url, timeout=10) as client:
            yield client
        server.should_exit = True
        await asyncio.wait_for(task, 10)


async def read_until(lines, text: str) -> list[str]:
    seen = []
    async for line in lines:
        seen.append(line)
        if text in line:
            return seen
    raise AssertionError(f"{text!r} never came: {seen}")


@pytest.fixture
def quick_keep_alive(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(runs, "KEEP_ALIVE_SECONDS", 0.05)


async def test_quiet_run_is_kept_alive(quick_keep_alive):
    agent = Paced(steps=1)
    async with served(agent) as client, client.stream("POST", "/", json=run_input()) as r:
        lines = r.aiter_lines()
        await read_until(lines, "RUN_STARTED")
        await read_until(lines, ": keep-alive")
        await read_until(lines, ": keep-alive")
        agent.gate.release()
        await read_until(lines, "step-0")
        await read_until(lines, "RUN_FINISHED")
    assert await asyncio.wait_for(agent.outcome, 5) == "finished"


async def test_hanging_up_cancels_a_quiet_run(quick_keep_alive):
    agent = Paced()
    async with served(agent) as client:
        async with client.stream("POST", "/", json=run_input()) as r:
            await read_until(r.aiter_lines(), "RUN_STARTED")
        assert await asyncio.wait_for(agent.outcome, 5) == "CancelledError"


RESUMABLE = {"Sewana-Resumable": "1"}


def ids(lines: list[str]) -> list[int]:
    return [int(line[4:]) for line in lines if line.startswith("id: ")]


async def start_and_drop(client, agent) -> str:
    """Start a resumable run, read its first event and lose the connection."""
    async with client.stream("POST", "/", json=run_input(), headers=RESUMABLE) as r:
        await read_until(r.aiter_lines(), "RUN_STARTED")
        return r.headers["Sewana-Run"]


async def test_dropped_run_resumes_where_it_left_off(quick_keep_alive):
    agent = Paced(steps=3)
    async with served(agent) as client:
        run = await start_and_drop(client, agent)
        for _ in range(3):
            agent.gate.release()  # the agent keeps working while nobody is connected
        assert await asyncio.wait_for(agent.outcome, 5) == "finished"
        async with client.stream("GET", f"/runs/{run}", headers={"Last-Event-ID": "1"}) as r:
            lines = [line async for line in r.aiter_lines()]
        assert ids(lines) == [2, 3, 4, 5]
        assert "step-0" in lines[1] and "RUN_FINISHED" in "".join(lines)
        # The tail may be lost too: it can be fetched again.
        tail = await client.get(f"/runs/{run}", headers={"Last-Event-ID": "4"})
        assert ids(tail.text.splitlines()) == [5]


async def test_delete_cancels_a_resumable_run(quick_keep_alive):
    agent = Paced()
    async with served(agent) as client:
        run = await start_and_drop(client, agent)
        assert not agent.outcome.done()
        assert (await client.delete(f"/runs/{run}")).status_code == 204
        assert await asyncio.wait_for(agent.outcome, 5) == "CancelledError"
        assert (await client.get(f"/runs/{run}")).status_code == 404
        assert (await client.delete(f"/runs/{run}")).status_code == 204  # again: still fine


async def test_abandoned_run_is_stopped(quick_keep_alive, monkeypatch):
    monkeypatch.setattr(runs, "RESUME_WINDOW_SECONDS", 0.3)
    agent = Paced()
    async with served(agent) as client:
        run = await start_and_drop(client, agent)
        # Coming back in time keeps it going past the first deadline.
        async with client.stream("GET", f"/runs/{run}", headers={"Last-Event-ID": "1"}) as r:
            await asyncio.sleep(0.6)
            assert not agent.outcome.done()
            agent.gate.release()
            await read_until(r.aiter_lines(), "step-0")
        assert await asyncio.wait_for(agent.outcome, 5) == "CancelledError"
        assert (await client.get(f"/runs/{run}")).status_code == 404


async def test_resume_rejects_what_it_cannot_replay(quick_keep_alive, monkeypatch):
    monkeypatch.setattr(runs, "MAX_REPLAY_BYTES", 100)
    agent = Paced(steps=5)
    async with served(agent, token="s3cret") as client:
        assert (await client.get("/runs/x")).status_code == 401
        assert (await client.delete("/runs/x")).status_code == 401
        client.headers["Authorization"] = "Bearer s3cret"
        for _ in range(5):
            agent.gate.release()
        r = await client.post("/", json=run_input(), headers=RESUMABLE)
        run = r.headers["Sewana-Run"]
        assert ids(r.text.splitlines()) == [1, 2, 3, 4, 5, 6, 7]
        for last, status in (("0", 410), ("99", 410), ("nope", 400), ("7", 200)):
            got = await client.get(f"/runs/{run}", headers={"Last-Event-ID": last})
            assert got.status_code == status, last


async def test_plain_clients_see_plain_sse():
    agent = Paced(steps=0)
    async with served(agent) as client:
        r = await client.post("/", json=run_input())
        assert "Sewana-Run" not in r.headers and "id:" not in r.text


@pytest.mark.parametrize("headers", [{}, RESUMABLE])
async def test_server_shutdown_lets_the_agent_clean_up(headers, quick_keep_alive):
    agent = Paced()
    app = create_app(agent)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
        config = uvicorn.Config(app, log_level="critical", timeout_graceful_shutdown=1)
        server = uvicorn.Server(config)
        task = asyncio.create_task(server.serve(sockets=[sock]))
        url = f"http://127.0.0.1:{sock.getsockname()[1]}"
        async with (
            httpx.AsyncClient(base_url=url, timeout=10) as client,
            client.stream("POST", "/", json=run_input(), headers=headers) as r,
        ):
            await read_until(r.aiter_lines(), "RUN_STARTED")
            server.should_exit = True
            await asyncio.wait_for(task, 10)
            # Already done when the server is gone: the process may exit right after.
            assert agent.outcome.done() and agent.outcome.result() == "CancelledError"
