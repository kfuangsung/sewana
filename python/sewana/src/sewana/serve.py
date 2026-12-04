"""``serve(agent)``: the one call that puts any supported agent on the wire."""

from __future__ import annotations

import os
from typing import Any, Literal

from sewana.detect import adapt

Transport = Literal["http", "stdio"]


def serve(
    agent: Any,
    *,
    transport: Transport = "http",
    name: str | None = None,
    host: str = "127.0.0.1",
    port: int = 8000,
    path: str = "/",
    token: str | None = None,
    **options: Any,
) -> None:
    """Serve ``agent`` over AG-UI until interrupted.

    Args:
        agent: a LangGraph ``CompiledStateGraph`` (also what ``create_agent()`` and
            ``create_deep_agent()`` return), a PydanticAI ``Agent``, a CrewAI ``Crew`` or
            ``Flow``, a LlamaIndex ``Workflow``, or any :class:`sewana.AgentAdapter`.
        transport: ``"http"`` (SSE) or ``"stdio"`` (newline-delimited JSON).
        name: display name; defaults to the agent's own name.
        host, port, path: where the HTTP transport listens.
        token: require ``Authorization: Bearer <token>`` on HTTP requests. Defaults to the
            ``SEWANA_TOKEN`` environment variable when set.
        options: passed to the framework adapter (e.g. ``deps_factory`` for PydanticAI).
    """
    adapter = adapt(agent, name=name, **options)
    if transport == "stdio":
        from sewana.transports.stdio import run_stdio

        run_stdio(adapter)
    elif transport == "http":
        from sewana.transports.http import run_http

        run_http(
            adapter, host=host, port=port, path=path, token=token or os.environ.get("SEWANA_TOKEN")
        )
    else:
        raise ValueError(f"unknown transport {transport!r}; expected 'http' or 'stdio'")
