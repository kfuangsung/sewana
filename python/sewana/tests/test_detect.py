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
