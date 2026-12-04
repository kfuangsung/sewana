"""Scenario agents: the same conformance scenario built in each framework.

Every builder takes a scenario dict (``conformance/scenarios/*.json``) and returns an
:class:`~sewana.adapters.AgentAdapter` driven by a scripted fake model, so runs are
deterministic, offline and free. Tools are identical across frameworks:

* ``get_weather(city)``    backend tool, returns a fixed forecast
* ``add_item(item)``       updates shared state ``{"items": [...]}``
* ``delete_file(path)``    destructive: needs human approval (interrupt)
"""

from collections.abc import Callable
from typing import Any

from sewana.adapters import AgentAdapter
from sewana.testing.fake_models import Script

WEATHER = "Sunny, 32°C, light breeze"


def weather_for(city: str) -> str:
    return f"{WEATHER} in {city}"


# --------------------------------------------------------------------------- LangGraph


def langgraph_agent(scenario: dict[str, Any]) -> AgentAdapter:
    from langchain.agents import AgentState, create_agent
    from langchain.tools import ToolRuntime, tool
    from langchain_core.messages import ToolMessage
    from langgraph.types import Command, interrupt

    from sewana.adapters.langgraph import LangGraphAdapter
    from sewana.testing.fake_models import fake_chat_model

    model = fake_chat_model(Script(scenario["script"]))
    name = scenario["name"]

    @tool
    def get_weather(city: str) -> str:
        """Get the current weather for a city."""
        return weather_for(city)

    class ShoppingState(AgentState):
        items: list[str]

    @tool
    def add_item(item: str, runtime: ToolRuntime) -> Command:
        """Add an item to the user's shopping list."""
        items = [*runtime.state.get("items", []), item]
        return Command(
            update={
                "items": items,
                "messages": [ToolMessage(f"Added {item}.", tool_call_id=runtime.tool_call_id)],
            }
        )

    @tool
    def delete_file(path: str) -> str:
        """Delete a file. Requires the user's approval."""
        answer = interrupt({"action": "delete_file", "path": path, "message": f"Delete {path}?"})
        approved = answer.get("approved") if isinstance(answer, dict) else bool(answer)
        return f"Deleted {path}." if approved else f"The user declined to delete {path}."

    tools = {
        "chat": [],
        "tool_call": [get_weather],
        "state": [add_item],
        "interrupt": [delete_file],
    }
    if name not in tools:
        raise KeyError(f"no LangGraph agent for scenario {name!r}")
    graph = create_agent(
        model,
        tools=tools[name],
        state_schema=ShoppingState if name == "state" else None,
        name=f"langgraph-{name}",
    )
    return LangGraphAdapter(graph, name=f"langgraph-{name}")


def deepagents_agent(scenario: dict[str, Any]) -> AgentAdapter:
    from deepagents import create_deep_agent
    from langchain.agents.middleware import TodoListMiddleware

    from sewana.adapters.langgraph import LangGraphAdapter
    from sewana.testing.fake_models import fake_chat_model

    model = fake_chat_model(Script(scenario["script"]))
    # Deep Agents 0.7 dropped write_todos from the defaults; the planning view needs it.
    graph = create_deep_agent(
        model=model, middleware=[TodoListMiddleware()], name=f"deepagents-{scenario['name']}"
    )
    return LangGraphAdapter(graph, name=f"deepagents-{scenario['name']}")


# --------------------------------------------------------------------------- PydanticAI


def pydantic_ai_agent(scenario: dict[str, Any]) -> AgentAdapter:
    from ag_ui.core import StateSnapshotEvent
    from pydantic import BaseModel
    from pydantic_ai import Agent, DeferredToolRequests, RunContext, ToolReturn
    from pydantic_ai.ui import StateDeps

    from sewana.adapters.pydantic_ai import PydanticAIAdapter
    from sewana.testing.fake_models import fake_pydantic_model

    model = fake_pydantic_model(Script(scenario["script"]))
    name = scenario["name"]

    class ShoppingState(BaseModel):
        items: list[str] = []

    if name in ("chat", "tool_call"):
        agent: Agent[Any, Any] = Agent(model, name=f"pydantic_ai-{name}")
        if name == "tool_call":

            @agent.tool_plain
            def get_weather(city: str) -> str:
                """Get the current weather for a city."""
                return weather_for(city)

        return PydanticAIAdapter(agent)

    if name == "state":
        state_agent = Agent(model, name="pydantic_ai-state", deps_type=StateDeps[ShoppingState])

        @state_agent.tool
        def add_item(ctx: RunContext[StateDeps[ShoppingState]], item: str) -> ToolReturn:
            """Add an item to the user's shopping list."""
            ctx.deps.state.items.append(item)
            return ToolReturn(
                return_value=f"Added {item}.",
                metadata=[StateSnapshotEvent(snapshot=ctx.deps.state.model_dump())],
            )

        factory: Callable[[], Any] = lambda: StateDeps(ShoppingState())
        return PydanticAIAdapter(state_agent, deps_factory=factory)

    if name == "interrupt":
        hitl = Agent(model, name="pydantic_ai-interrupt", output_type=[str, DeferredToolRequests])

        @hitl.tool_plain(requires_approval=True)
        def delete_file(path: str) -> str:
            """Delete a file. Requires the user's approval."""
            return f"Deleted {path}."

        return PydanticAIAdapter(hitl)

    raise KeyError(f"no PydanticAI agent for scenario {name!r}")


BUILDERS: dict[str, Callable[[dict[str, Any]], AgentAdapter]] = {
    "langgraph": langgraph_agent,
    "deepagents": deepagents_agent,
    "pydantic_ai": pydantic_ai_agent,
}


def build(framework: str, scenario: dict[str, Any]) -> AgentAdapter:
    try:
        builder = BUILDERS[framework]
    except KeyError:
        raise KeyError(f"no scenario agents for framework {framework!r}") from None
    return builder(scenario)
