"""stdio transport: newline-delimited JSON, for agents the desktop app launches itself.

Protocol (one JSON object per line, UTF-8):

* stdout, first line: ``{"type":"CUSTOM","name":"sewana.ready","value":{...agent info...}}``
* stdin: a ``RunAgentInput`` starts a run; ``{"type":"CANCEL"}`` cancels the current run.
* stdout: the run's AG-UI events, one per line, ending with RUN_FINISHED or RUN_ERROR.
* EOF on stdin: the active run (if any) finishes, then the agent exits.

Runs are sequential: a new input while a run is active is answered with RUN_ERROR.
stdout belongs to the protocol, so anything else the agent prints goes to stderr.
"""

from __future__ import annotations

import asyncio
import contextlib
import io
import json
import logging
import os
import sys
import threading
from typing import IO

from ag_ui.core import CustomEvent, RunAgentInput, RunErrorEvent
from pydantic import ValidationError

from sewana.adapters import AgentAdapter
from sewana.transports import agent_info, encode_json, guarded_run

log = logging.getLogger("sewana.stdio")

READY_EVENT = "sewana.ready"


class _Writer:
    def __init__(self, out: IO[str]) -> None:
        self._out = out
        self._lock = asyncio.Lock()

    async def line(self, text: str) -> None:
        async with self._lock:
            self._out.write(text + "\n")
            self._out.flush()


def _start_reader(stream: IO[str], queue: asyncio.Queue[str | None]) -> None:
    """Read stdin on a daemon thread, so a blocked readline never holds up shutdown."""
    loop = asyncio.get_running_loop()

    def pump() -> None:
        try:
            for line in iter(stream.readline, ""):
                if line.strip():
                    loop.call_soon_threadsafe(queue.put_nowait, line)
            loop.call_soon_threadsafe(queue.put_nowait, None)
        except RuntimeError:  # the event loop closed first: the transport is shutting down
            pass

    threading.Thread(target=pump, name="sewana-stdin", daemon=True).start()


async def serve_stdio_async(
    adapter: AgentAdapter, *, stdin: IO[str] | None = None, stdout: IO[str] | None = None
) -> None:
    stdin = stdin or sys.stdin
    out = _Writer(stdout or sys.stdout)
    await out.line(encode_json(CustomEvent(name=READY_EVENT, value=agent_info(adapter))))

    queue: asyncio.Queue[str | None] = asyncio.Queue()
    _start_reader(stdin, queue)
    current: asyncio.Task[None] | None = None

    async def run_one(run_input: RunAgentInput) -> None:
        try:
            async for event in guarded_run(adapter, run_input):
                await out.line(encode_json(event))
        except asyncio.CancelledError:
            await out.line(encode_json(RunErrorEvent(message="run cancelled", code="cancelled")))
            raise

    try:
        while True:
            line = await queue.get()
            if line is None:
                break
            try:
                message = json.loads(line)
            except json.JSONDecodeError as exc:
                await out.line(
                    encode_json(RunErrorEvent(message=f"invalid JSON: {exc}", code="bad_input"))
                )
                continue
            if isinstance(message, dict) and message.get("type") == "CANCEL":
                if current is not None and not current.done():
                    current.cancel()
                    with contextlib.suppress(asyncio.CancelledError):
                        await current
                continue
            if current is not None and not current.done():
                await out.line(
                    encode_json(RunErrorEvent(message="a run is already active", code="busy"))
                )
                continue
            try:
                run_input = RunAgentInput.model_validate(message)
            except ValidationError as exc:
                await out.line(encode_json(RunErrorEvent(message=str(exc), code="bad_input")))
                continue
            current = asyncio.create_task(run_one(run_input))
        # EOF: let the active run finish (``echo input | sewana serve -t stdio`` must work);
        # a client that wants to stop early sends CANCEL or kills the process.
        if current is not None:
            with contextlib.suppress(asyncio.CancelledError):
                await current
    finally:
        if current is not None and not current.done():
            current.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await current


_protocol_stream: IO[str] | None = None


def claim_stdout() -> IO[str]:
    """Reserve the real stdout for the protocol and send everything else to stderr.

    Works at the file-descriptor level, so prints from C extensions, subprocesses and
    libraries that captured ``sys.stdout`` early (rich consoles, CrewAI's panels) cannot
    corrupt the stream. Idempotent; returns the protocol stream.
    """
    global _protocol_stream
    if _protocol_stream is not None:
        return _protocol_stream
    sys.stdout.flush()
    try:
        protocol_fd = os.dup(sys.stdout.fileno())
        os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
        _protocol_stream = os.fdopen(protocol_fd, "w", encoding="utf-8", buffering=1)
    except (OSError, ValueError, io.UnsupportedOperation):
        # No real file descriptors (embedded interpreters, some test runners).
        _protocol_stream = sys.stdout
    sys.stdout = sys.stderr
    return _protocol_stream


def run_stdio(adapter: AgentAdapter) -> None:
    """Serve over the process's stdin/stdout until stdin closes."""
    protocol_out = claim_stdout()
    logging.basicConfig(stream=sys.stderr, level=logging.INFO)
    asyncio.run(serve_stdio_async(adapter, stdin=sys.stdin, stdout=protocol_out))
