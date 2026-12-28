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
