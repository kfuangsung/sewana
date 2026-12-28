"""HTTP transport: AG-UI over Server-Sent Events, served by FastAPI.

Routes (``path`` defaults to ``/``):

* ``POST {path}``        body ``RunAgentInput``, response ``text/event-stream``
* ``GET  {path}``        what this endpoint is (HTML for browsers, JSON otherwise)
* ``GET  {path}/health`` liveness probe; never needs the token
* ``GET  {path}/info``   agent name, framework and protocol version
"""

from __future__ import annotations

import hmac
import html
import sys
from collections.abc import Callable
from typing import Any

from ag_ui.core import RunAgentInput
from fastapi import APIRouter, Depends, FastAPI, Header, HTTPException, Request
from fastapi.responses import HTMLResponse, StreamingResponse

from sewana.adapters import AgentAdapter
from sewana.transports import agent_info, guarded_run
from sewana.transports.runs import LiveRun


class _EventStream(StreamingResponse):
    """An SSE response that calls ``on_close`` however it ends, disconnects included."""

    def __init__(self, content: Any, *, on_close: Callable[[], None]) -> None:
        super().__init__(
            content,
            media_type="text/event-stream",
            headers={"Cache-Control": "no-cache", "X-Accel-Buffering": "no"},
        )
        self._on_close = on_close

    async def __call__(self, scope: Any, receive: Any, send: Any) -> None:
        try:
            await super().__call__(scope, receive, send)
        finally:
            self._on_close()


def _auth_dependency(token: str | None):
    async def check(authorization: str | None = Header(default=None)) -> None:
        if token is None:
            return
        expected = f"Bearer {token}".encode()
        # Compare bytes: compare_digest refuses str with non-ASCII characters.
        if authorization is None or not hmac.compare_digest(authorization.encode(), expected):
            raise HTTPException(status_code=401, detail="missing or invalid bearer token")

    return check


def create_router(adapter: AgentAdapter, *, path: str = "/", token: str | None = None) -> APIRouter:
    """Routes at ``path`` (the run endpoint), ``{path}/health`` and ``{path}/info``."""
    base = "/" + path.strip("/") if path.strip("/") else ""
    router = APIRouter()
    auth = [Depends(_auth_dependency(token))]

    @router.post(base or "/", dependencies=auth)
    async def run(run_input: RunAgentInput) -> StreamingResponse:
        live = LiveRun(guarded_run(adapter, run_input))

        async def frames():
            async for event in live.follow():
                yield ": keep-alive\n\n" if event is None else f"data: {event}\n\n"

        # Hanging up is how a client cancels.
        return _EventStream(frames(), on_close=live.cancel)

    @router.get(base or "/", response_model=None, dependencies=auth)
    async def about(request: Request) -> dict[str, Any] | HTMLResponse:
        # A browser opening the URL would otherwise get a bare 405 from the POST route.
        info = agent_info(adapter)
        about = {
            "agent": info,
            "run": {"method": "POST", "path": base or "/", "accept": "text/event-stream"},
            "hint": "This is an AG-UI endpoint: connect to this URL from the Sewana app.",
        }
        if "text/html" not in request.headers.get("accept", ""):
            return about
        return HTMLResponse(_about_page(info, str(request.url), base))

    @router.get(f"{base}/health")
    async def health() -> dict[str, str]:
        # Hosting platforms probe this without credentials, so it says nothing else.
        return {"status": "ok"}

    @router.get(f"{base}/info", dependencies=auth)
    async def info() -> dict[str, str]:
        return agent_info(adapter)

    return router


def _about_page(info: dict[str, str], url: str, base: str) -> str:
    name = html.escape(info.get("name", "agent"))
    framework = html.escape(info.get("framework", ""))
    url = html.escape(url)
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>{name} · sewana</title>
<style>body{{font:16px/1.5 system-ui,sans-serif;max-width:40rem;margin:4rem auto;padding:0 1rem;color:#1f2937}}
code{{background:#f3f4f6;padding:.1rem .3rem;border-radius:4px}}</style></head>
<body><h1>{name}</h1>
<p>A <b>{framework}</b> agent served by sewana over AG-UI. It is running.</p>
<p>This URL is for the Sewana app, not a browser: in Sewana, add an agent and paste
<code>{url}</code>. Runs are <code>POST</code> requests that stream
<code>text/event-stream</code>.</p>
<p>To watch a run from a terminal: <code>sewana tail {url} -m "Hello"</code></p>
<p><a href="{base}/info">info</a> · <a href="{base}/health">health</a></p>
</body></html>
"""


def banner(adapter: AgentAdapter, *, host: str, port: int, path: str, token: str | None) -> str:
    """The line printed at startup: what is served where, and how to reach it."""
    shown = "127.0.0.1" if host in ("0.0.0.0", "::") else host
    if ":" in shown:
        shown = f"[{shown}]"
    url = f"http://{shown}:{port}" + ("/" + path.strip("/") if path.strip("/") else "/")
    info = agent_info(adapter)
    lines = [
        f"sewana: serving {info['name']} ({info['framework']}) at {url}",
        f'  connect from the Sewana app, or try: sewana tail {url} -m "Hello"',
    ]
    if token:
        lines.append("  requires a bearer token (Authorization: Bearer <token>)")
    return "\n".join(lines)


def create_app(adapter: AgentAdapter, *, path: str = "/", token: str | None = None) -> FastAPI:
    app = FastAPI(title=f"sewana: {adapter.name}", docs_url=None, redoc_url=None)
    app.include_router(create_router(adapter, path=path, token=token))
    return app


def run_http(
    adapter: AgentAdapter,
    *,
    host: str = "127.0.0.1",
    port: int = 8000,
    path: str = "/",
    token: str | None = None,
    log_level: str = "info",
) -> None:
    import uvicorn

    print(
        banner(adapter, host=host, port=port, path=path, token=token), file=sys.stderr, flush=True
    )
    uvicorn.run(
        create_app(adapter, path=path, token=token), host=host, port=port, log_level=log_level
    )
