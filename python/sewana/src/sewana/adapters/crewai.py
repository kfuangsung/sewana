"""CrewAI, via the official ``ag-ui-crewai`` integration.

Serves a ``Flow`` (the AG-UI-native shape: ``CopilotKitState`` + ``copilotkit_stream``)
or a crew. ``ag-ui-crewai`` ships FastAPI routes only, so the adapter mounts them on a
private app and runs them in-process through :mod:`sewana.adapters._asgi`.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from typing import Any

from ag_ui.core import BaseEvent, RunAgentInput
from ag_ui_crewai import add_crewai_crew_fastapi_endpoint, add_crewai_flow_fastapi_endpoint
from crewai import Crew
from crewai.flow.flow import Flow
from fastapi import FastAPI

from sewana.adapters._asgi import stream_endpoint

FRAMEWORK = "crewai"
_PATH = "/run"


class _CrewWrapper:
    """``add_crewai_crew_fastapi_endpoint`` wants a ``@CrewBase``-style object with ``crew()``."""

    def __init__(self, crew: Crew, name: str) -> None:
        self._crew = crew
        self.name = name

    def crew(self) -> Crew:
        return self._crew


class CrewAIAdapter:
    framework = FRAMEWORK

    def __init__(self, agent: Any, *, name: str | None = None, **endpoint_options: Any) -> None:
        self.agent = agent
        self.app = FastAPI()
        if isinstance(agent, Flow):
            self.name = name or getattr(agent, "name", None) or type(agent).__name__
            options = {
                "emit_interrupt_outcome": True,
                "emission_shape": "triples",
                **endpoint_options,
            }
            add_crewai_flow_fastapi_endpoint(self.app, agent, _PATH, **options)
        else:
            crew = agent if isinstance(agent, Crew) else None
            self.name = name or getattr(agent, "name", None) or "crew"
            wrapper = _CrewWrapper(crew, self.name) if crew is not None else agent
            options = {"emission_shape": "triples", **endpoint_options}
            add_crewai_crew_fastapi_endpoint(self.app, wrapper, _PATH, **options)

    async def run(self, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
        async for event in stream_endpoint(self.app, _PATH, run_input):
            yield event


def create_adapter(agent: Any, *, name: str | None = None, **options: Any) -> CrewAIAdapter:
    if not (isinstance(agent, (Flow, Crew)) or callable(getattr(agent, "crew", None))):
        raise TypeError("the CrewAI adapter serves a Flow, a Crew, or a @CrewBase instance")
    return CrewAIAdapter(agent, name=name, **options)
