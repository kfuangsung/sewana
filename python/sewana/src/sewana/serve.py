"""``serve(agent)``: the one call that puts any supported agent on the wire."""

from __future__ import annotations

import ipaddress
import os
from typing import Any, Literal

from sewana.branding import Logo
from sewana.detect import adapt

Transport = Literal["http", "stdio"]


DEFAULT_PORT = 8000


def is_loopback(host: str) -> bool:
    """Whether only this computer can reach ``host``."""
    if host.lower() == "localhost":
        return True
    try:
        return ipaddress.ip_address(host.strip("[]")).is_loopback
    except ValueError:
        return False  # "" binds every interface; any other name may be public


def resolve_port(port: int | None) -> int:
    """``port``, else ``$PORT`` (which hosting platforms set), else 8000."""
    if port is not None:
        return port
    value = os.environ.get("PORT")
    if not value:
        return DEFAULT_PORT
    try:
        return int(value)
    except ValueError:
        raise ValueError(f"PORT must be a number, got {value!r}") from None


def resolve_token(token: str | None, *, host: str, allow_unauthenticated: bool) -> str | None:
    """``token``, else ``$SEWANA_TOKEN``. Refuses to serve a network without one."""
    token = token or os.environ.get("SEWANA_TOKEN") or None
    if token is None and not allow_unauthenticated and not is_loopback(host):
        raise ValueError(
            f"serving on {host!r} lets anyone who can reach this machine run the agent. "
            "Set a token (--token or SEWANA_TOKEN), or pass --allow-unauthenticated "
            "(allow_unauthenticated=True in Python) if something else controls access."
        )
    return token


def serve(
    agent: Any,
    *,
    transport: Transport = "http",
    name: str | None = None,
    host: str = "127.0.0.1",
    port: int | None = None,
    path: str = "/",
    token: str | None = None,
    allow_unauthenticated: bool = False,
    logo: Logo | None = None,
    accent: str | None = None,
    welcome: str | None = None,
    **options: Any,
) -> None:
    """Serve ``agent`` over AG-UI until interrupted.

    Args:
        agent: a LangGraph ``CompiledStateGraph`` (also what ``create_agent()`` and
            ``create_deep_agent()`` return), a PydanticAI ``Agent``, a CrewAI ``Crew`` or
            ``Flow``, a LlamaIndex ``Workflow``, or any :class:`sewana.AgentAdapter`.
        transport: ``"http"`` (SSE) or ``"stdio"`` (newline-delimited JSON).
        name: display name; defaults to the agent's own name.
        host, port, path: where the HTTP transport listens. ``port`` defaults to the ``PORT``
            environment variable, else 8000.
        token: require ``Authorization: Bearer <token>`` on HTTP requests. Defaults to the
            ``SEWANA_TOKEN`` environment variable when set.
        allow_unauthenticated: serve without a token on a ``host`` other machines can reach.
            Without it that combination is a ``ValueError``.
        logo: a PNG, JPEG, WebP or GIF file (or its bytes) of at most 256 KB, shown next to
            the agent's name in the app.
        accent: a colour such as ``"#0F766E"`` for the app's buttons and links while this
            agent is selected. A theme or accent colour the user picked wins.
        welcome: what an empty chat says, at most 500 characters.
        options: passed to the framework adapter (e.g. ``deps_factory`` for PydanticAI).
    """
    adapter = adapt(agent, name=name, logo=logo, accent=accent, welcome=welcome, **options)
    if transport == "stdio":
        from sewana.transports.stdio import run_stdio

        run_stdio(adapter)
    elif transport == "http":
        from sewana.transports.http import run_http

        run_http(
            adapter,
            host=host,
            port=resolve_port(port),
            path=path,
            token=resolve_token(token, host=host, allow_unauthenticated=allow_unauthenticated),
        )
    else:
        raise ValueError(f"unknown transport {transport!r}; expected 'http' or 'stdio'")
