"""Transports carry AG-UI events between an agent and the Sewana client.

Both transports share :func:`guarded_run`, which guarantees that every run ends
with exactly one terminal event (RUN_FINISHED or RUN_ERROR), even when the
framework raises.
"""

from __future__ import annotations

import logging
from collections.abc import AsyncIterator
from typing import Any

from ag_ui.core import BaseEvent, EventType, RunAgentInput, RunErrorEvent

from sewana.adapters import AgentAdapter
from sewana.branding import branding_of

log = logging.getLogger("sewana")

PROTOCOL_VERSION = "1.0"
_TERMINAL = {EventType.RUN_FINISHED, EventType.RUN_ERROR}


def encode_json(event: BaseEvent) -> str:
    """One event as compact camelCase JSON, the same shape the SSE encoder uses."""
    return event.model_dump_json(by_alias=True, exclude_none=True)


async def guarded_run(adapter: AgentAdapter, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
    """Run ``adapter`` and convert a crash into a RUN_ERROR instead of a dropped stream."""
    finished = False
    try:
        async for event in adapter.run(run_input):
            if finished:
                log.warning("dropping %s after the run already ended", event.type)
                continue
            yield event
            if event.type in _TERMINAL:
                finished = True
    except Exception as exc:
        log.exception("agent run %s failed", run_input.run_id)
        if not finished:
            finished = True
            yield RunErrorEvent(message=f"{type(exc).__name__}: {exc}", code="agent_exception")
    if not finished:
        yield RunErrorEvent(
            message="the agent stream ended without RUN_FINISHED", code="incomplete_stream"
        )


def agent_info(adapter: AgentAdapter) -> dict[str, Any]:
    """Who the agent is, and how it wants to look (``branding``, only if it has any)."""
    from sewana import __version__

    branding = branding_of(adapter).to_dict()
    return {
        "name": adapter.name,
        "framework": adapter.framework,
        "protocolVersion": PROTOCOL_VERSION,
        "sewana": __version__,
        **({"branding": branding} if branding else {}),
    }
