import pytest

from sewana import AgentAdapter, adapt
from sewana.adapters import MissingExtraError
from sewana.detect import detect_framework
from sewana.testing.fake_models import fake_chat_model, fake_pydantic_model


def test_detects_langchain_create_agent():
    from langchain.agents import create_agent

    graph = create_agent(fake_chat_model([{"text": "hi"}]), tools=[])
    assert detect_framework(graph) == "langgraph"
    adapter = adapt(graph, name="mine")
    assert isinstance(adapter, AgentAdapter)
    assert (adapter.framework, adapter.name) == ("langgraph", "mine")
    assert adapter.graph.checkpointer is not None  # added automatically


def test_detects_pydantic_ai_agent():
    from pydantic_ai import Agent

    agent = Agent(fake_pydantic_model([{"text": "hi"}]), name="pyd")
    assert detect_framework(agent) == "pydantic_ai"
    assert adapt(agent).name == "pyd"


def test_adapter_passes_through():
    from pydantic_ai import Agent

    from sewana.adapters.pydantic_ai import PydanticAIAdapter

    adapter = PydanticAIAdapter(Agent(fake_pydantic_model([{"text": "x"}])))
    assert adapt(adapter) is adapter


def test_unknown_object_is_rejected_with_guidance():
    with pytest.raises(TypeError, match="expected an agent from one of"):
        adapt(object())


def test_uncompiled_state_graph_is_rejected():
    from langgraph.graph import StateGraph
    from typing_extensions import TypedDict

    class S(TypedDict):
        x: int

    with pytest.raises(TypeError, match="compile"):
        adapt(StateGraph(S))


def test_missing_extra_message():
    err = MissingExtraError("crewai", "crewai", ImportError("no module"))
    assert 'pip install "sewana[crewai]"' in str(err)


def test_detects_crewai_flow():
    pytest.importorskip("ag_ui_crewai")
    from ag_ui_crewai import CopilotKitState
    from crewai.flow.flow import Flow, start

    class Hello(Flow[CopilotKitState]):
        @start()
        def go(self) -> None:
            pass

    flow = Hello()
    assert detect_framework(flow) == "crewai"
    adapter = adapt(flow, name="trip")
    assert (adapter.framework, adapter.name) == ("crewai", "trip")


def test_detects_llamaindex_workflow():
    pytest.importorskip("llama_index.protocols.ag_ui")
    from llama_index.protocols.ag_ui.agent import AGUIChatWorkflow

    from sewana.testing.fake_models import fake_llamaindex_llm

    workflow = AGUIChatWorkflow(llm=fake_llamaindex_llm([{"text": "hi"}]))
    assert detect_framework(workflow) == "llamaindex"
    assert adapt(workflow).framework == "llamaindex"


def test_llamaindex_rejects_non_workflow():
    pytest.importorskip("llama_index.protocols.ag_ui")
    from sewana.adapters.llamaindex import create_adapter

    with pytest.raises(TypeError, match="AGUIChatWorkflow"):
        create_adapter(object())


@pytest.mark.parametrize("include_usage", [True, False])
async def test_pydantic_ai_reports_token_use_unless_told_not_to(include_usage):
    from ag_ui.core import RunAgentInput
    from pydantic_ai import Agent
    from pydantic_ai.models.test import TestModel

    agent = adapt(Agent(TestModel()), include_usage=include_usage)
    message = {"id": "u", "role": "user", "content": "hi"}
    run_input = RunAgentInput.model_validate(
        {
            "threadId": "t",
            "runId": "r",
            "state": {},
            "messages": [message],
            "tools": [],
            "context": [],
            "forwardedProps": {},
        }
    )
    finished = [event async for event in agent.run(run_input)][-1]
    assert finished.type == "RUN_FINISHED"
    assert bool(finished.usage) is include_usage
