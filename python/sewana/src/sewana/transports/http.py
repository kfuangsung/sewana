"""HTTP transport: AG-UI over Server-Sent Events, served by FastAPI.

Routes (``path`` defaults to ``/``):

* ``POST {path}``        body ``RunAgentInput``, response ``text/event-stream``
* ``GET  {path}/health`` liveness probe
* ``GET  {path}/info``   agent name, framework and protocol version
"""

from __future__ import annotations

import hmac
from typing import Any

from ag_ui.core import RunAgentInput
from fastapi import APIRouter, Depends, FastAPI, Header, HTTPException, Request
from fastapi.responses import StreamingResponse

from sewana.adapters import AgentAdapter
from sewana.transports import agent_info, encode_json, guarded_run


def _auth_dependency(token: str | None):
    async def check(authorization: str | None = Header(default=None)) -> None:
        if token is None:
            return
        expected = f"Bearer {token}"
        if authorization is None or not hmac.compare_digest(authorization, expected):
            raise HTTPException(status_code=401, detail="missing or invalid bearer token")

    return check


def create_router(adapter: AgentAdapter, *, path: str = "/", token: str | None = None) -> APIRouter:
    """Routes at ``path`` (the run endpoint), ``{path}/health`` and ``{path}/info``."""
    base = "/" + path.strip("/") if path.strip("/") else ""
    router = APIRouter(dependencies=[Depends(_auth_dependency(token))])

    @router.post(base or "/")
    async def run(run_input: RunAgentInput, request: Request) -> StreamingResponse:
        async def frames():
            async for event in guarded_run(adapter, run_input):
                if await request.is_disconnected():
                    break  # client cancelled: closing the generator cancels the agent run
                yield f"data: {encode_json(event)}\n\n"

        return StreamingResponse(
            frames(),
            media_type="text/event-stream",
            headers={"Cache-Control": "no-cache", "X-Accel-Buffering": "no"},
        )

    @router.get(f"{base}/health")
    async def health() -> dict[str, Any]:
        return {"status": "ok", "agent": {"name": adapter.name}}

    @router.get(f"{base}/info")
    async def info() -> dict[str, str]:
        return agent_info(adapter)

    return router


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

    uvicorn.run(
        create_app(adapter, path=path, token=token), host=host, port=port, log_level=log_level
    )
