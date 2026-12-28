"""PydanticAI, via its built-in ``AGUIAdapter`` (``Agent.to_ag_ui()`` is deprecated)."""

from __future__ import annotations

import os
from collections.abc import AsyncIterator, Callable
from typing import Any

# The startup banner is printed to stdout, which is the protocol channel for stdio.
os.environ.setdefault("PYDANTIC_AI_NO_BANNER", "1")

from ag_ui.core import BaseEvent, RunAgentInput
from pydantic_ai.agent import AbstractAgent
from pydantic_ai.ui.ag_ui import AGUIAdapter

FRAMEWORK = "pydantic_ai"


class PydanticAIAdapter:
    framework = FRAMEWORK

    def __init__(
        self,
        agent: AbstractAgent[Any, Any],
        *,
        name: str | None = None,
        deps: Any = None,
        deps_factory: Callable[[], Any] | None = None,
        include_usage: bool = True,
        **run_options: Any,
    ) -> None:
        self.agent = agent
        self.name = name or agent.name or "agent"
        self.deps = deps
        # Per-run deps, e.g. ``lambda: StateDeps(MyState())``: the adapter fills in the
        # client's state, so sharing one deps object across runs would leak state.
        self.deps_factory = deps_factory
        # Token counts, with the provider and model they came from. PydanticAI leaves them out
        # unless asked, because they tell the client which model the server uses.
        self.include_usage = include_usage
        self.run_options = run_options

    async def run(self, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
        adapter = AGUIAdapter(agent=self.agent, run_input=run_input)
        if hasattr(adapter, "include_usage"):  # newer than our oldest supported version
            adapter.include_usage = self.include_usage
        deps = self.deps_factory() if self.deps_factory is not None else self.deps
        async for event in adapter.run_stream(deps=deps, **self.run_options):
            yield event


def create_adapter(agent: Any, *, name: str | None = None, **options: Any) -> PydanticAIAdapter:
    return PydanticAIAdapter(agent, name=name, **options)
