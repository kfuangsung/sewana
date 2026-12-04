"""Run an AG-UI FastAPI endpoint in-process and stream its events back.

Some frameworks (CrewAI, LlamaIndex) ship their AG-UI integration only as a FastAPI
route. This bridge calls that route directly through ASGI, with no socket and no
buffering, and parses the SSE it writes back into AG-UI event objects. The official
integration is used unchanged, and it gets the same :class:`AgentAdapter` interface as
every other framework, so stdio, the recorder and tests work the same for all of them.
"""

from __future__ import annotations

import asyncio
import codecs
import contextlib
import json
from collections.abc import AsyncIterator
from typing import Any

from ag_ui.core import BaseEvent, Event, RunAgentInput, RunErrorEvent
from pydantic import TypeAdapter

_EVENT = TypeAdapter(Event)


def parse_event(payload: str) -> BaseEvent:
    return _EVENT.validate_python(json.loads(payload))


class SSEDecoder:
    """Incremental SSE decoder: bytes in, ``data`` payloads out."""

    def __init__(self) -> None:
        self._buffer = ""
        self._data: list[str] = []
        self._utf8 = codecs.getincrementaldecoder("utf-8")()  # a chunk may split a character

    def feed(self, chunk: bytes) -> list[str]:
        self._buffer += self._utf8.decode(chunk)
        out: list[str] = []
        while True:
            newline = self._buffer.find("\n")
            if newline < 0:
                return out
            line, self._buffer = self._buffer[:newline].rstrip("\r"), self._buffer[newline + 1 :]
            if not line:
                if self._data:
                    out.append("\n".join(self._data))
                    self._data = []
            elif line.startswith("data:"):
                self._data.append(line[5:].removeprefix(" "))

    def finish(self) -> list[str]:
        out = self.feed(b"\n\n") if self._buffer or self._data else []
        return out


async def stream_endpoint(
    app: Any, path: str, run_input: RunAgentInput
) -> AsyncIterator[BaseEvent]:
    """POST ``run_input`` to ``path`` on the ASGI ``app`` and yield the events it streams."""
    body = run_input.model_dump_json(by_alias=True, exclude_none=True).encode()
    queue: asyncio.Queue[tuple[str, Any]] = asyncio.Queue()
    request_sent = False
    disconnected = asyncio.Event()

    async def receive() -> dict[str, Any]:
        nonlocal request_sent
        if not request_sent:
            request_sent = True
            return {"type": "http.request", "body": body, "more_body": False}
        await disconnected.wait()
        return {"type": "http.disconnect"}

    async def send(message: dict[str, Any]) -> None:
        if message["type"] == "http.response.start":
            await queue.put(("status", message["status"]))
        elif message["type"] == "http.response.body":
            await queue.put(("body", message.get("body", b"")))
            if not message.get("more_body", False):
                await queue.put(("end", None))

    scope = {
        "type": "http",
        "asgi": {"version": "3.0"},
        "http_version": "1.1",
        "method": "POST",
        "scheme": "http",
        "path": path,
        "raw_path": path.encode(),
        "root_path": "",
        "query_string": b"",
        "headers": [
            (b"content-type", b"application/json"),
            (b"accept", b"text/event-stream"),
            (b"content-length", str(len(body)).encode()),
        ],
        "client": ("127.0.0.1", 0),
        "server": ("sewana.local", 80),
    }

    async def run_app() -> None:
        try:
            await app(scope, receive, send)
        finally:
            await queue.put(("end", None))

    task = asyncio.create_task(run_app())
    decoder = SSEDecoder()
    status = 200
    error_body = b""
    try:
        while True:
            kind, value = await queue.get()
            if kind == "status":
                status = value
            elif kind == "body":
                if status >= 400:
                    error_body += value
                    continue
                for payload in decoder.feed(value):
                    if payload.strip():
                        yield parse_event(payload)
            else:
                break
        for payload in decoder.finish():
            if payload.strip():
                yield parse_event(payload)
        if status >= 400:
            text = error_body.decode("utf-8", "replace")[:2000]
            yield RunErrorEvent(
                message=f"agent endpoint answered HTTP {status}: {text}", code="http_error"
            )
        await task  # surface exceptions from the endpoint
    finally:
        disconnected.set()
        if not task.done():
            task.cancel()
            with contextlib.suppress(asyncio.CancelledError, Exception):
                await task
