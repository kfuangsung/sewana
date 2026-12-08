"""LlamaIndex, via ``llama-index-protocols-ag-ui``.

Serves an AG-UI workflow: ``AGUIChatWorkflow(llm=..., backend_tools=[...])`` from that
package, or any ``Workflow`` that takes ``input_data`` and writes the AG-UI workflow
events. The package ships a FastAPI router only, so the adapter mounts it on a private
app and runs it in-process through :mod:`sewana.adapters._asgi`.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from typing import Any

from ag_ui.core import BaseEvent, RunAgentInput
from fastapi import FastAPI
from llama_index.core.workflow import Workflow
from llama_index.protocols.ag_ui.router import get_ag_ui_workflow_router

from sewana.adapters._asgi import stream_endpoint

FRAMEWORK = "llamaindex"


class LlamaIndexAdapter:
    framework = FRAMEWORK

    def __init__(self, workflow: Workflow, *, name: str | None = None) -> None:
        self.workflow = workflow
        self.name = name or type(workflow).__name__

        async def factory() -> Workflow:
            return workflow  # a Workflow is reusable: each run gets its own Context

        self.app = FastAPI()
        self.app.include_router(get_ag_ui_workflow_router(workflow_factory=factory))

    async def run(self, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
        async for event in stream_endpoint(self.app, "/run", run_input):
            yield event


def create_adapter(workflow: Any, *, name: str | None = None, **options: Any) -> LlamaIndexAdapter:
    if not isinstance(workflow, Workflow):
        raise TypeError(
            "the LlamaIndex adapter serves a Workflow that speaks AG-UI, e.g. "
            "llama_index.protocols.ag_ui.agent.AGUIChatWorkflow(llm=..., backend_tools=[...])"
        )
    return LlamaIndexAdapter(workflow, name=name, **options)
