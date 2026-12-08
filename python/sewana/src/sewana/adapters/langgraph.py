"""LangGraph, LangChain and Deep Agents, via ``ag-ui-langgraph``.

``create_agent()`` (LangChain 1.x) and ``create_deep_agent()`` both return a
``CompiledStateGraph``, so one adapter covers all three.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from typing import Any

from ag_ui.core import BaseEvent, RunAgentInput
from ag_ui_langgraph import LangGraphAgent
from langgraph.checkpoint.memory import InMemorySaver
from langgraph.graph.state import CompiledStateGraph

FRAMEWORK = "langgraph"


def ensure_checkpointer(graph: CompiledStateGraph) -> CompiledStateGraph:
    """AG-UI threads, state and interrupts need a checkpointer; add an in-memory one if missing."""
    if graph.checkpointer is None or graph.checkpointer is False:
        return graph.copy(update={"checkpointer": InMemorySaver()})
    return graph


class LangGraphAdapter:
    framework = FRAMEWORK

    def __init__(
        self,
        graph: CompiledStateGraph,
        *,
        name: str | None = None,
        description: str | None = None,
        config: dict[str, Any] | None = None,
        subagent_visibility: str = "attributed",
    ) -> None:
        self.graph = ensure_checkpointer(graph)
        self.name = name or getattr(graph, "name", None) or "agent"
        self._agent = LangGraphAgent(
            name=self.name,
            graph=self.graph,
            description=description,
            config=config,
            # Sewana speaks AG-UI 1.0: structured interrupt outcomes and resume[] on input,
            # SUBAGENT_* events, and no RAW events (they can be megabytes per event).
            emit_raw_events=False,
            emit_interrupt_outcome=True,
            enable_legacy_on_interrupt_event=False,
            subagent_visibility=subagent_visibility,
        )

    async def run(self, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
        agent = self._agent.clone()  # isolated active-run state per request
        async for event in agent.run(run_input):
            if isinstance(event, BaseEvent):
                yield event


def create_adapter(graph: Any, *, name: str | None = None, **options: Any) -> LangGraphAdapter:
    if not isinstance(graph, CompiledStateGraph):
        raise TypeError(
            "the LangGraph adapter serves compiled graphs; call .compile() on your StateGraph "
            "(create_agent() and create_deep_agent() already return one)"
        )
    return LangGraphAdapter(graph, name=name, **options)
