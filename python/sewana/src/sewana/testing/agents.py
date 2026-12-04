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
    from pydantic import BaseModel, Field
    from pydantic_ai import Agent, DeferredToolRequests, RunContext, ToolReturn
    from pydantic_ai.ui import StateDeps

    from sewana.adapters.pydantic_ai import PydanticAIAdapter
    from sewana.testing.fake_models import fake_pydantic_model

    model = fake_pydantic_model(Script(scenario["script"]))
    name = scenario["name"]

    class ShoppingState(BaseModel):
        items: list[str] = Field(default_factory=list)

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


# --------------------------------------------------------------------------- CrewAI


def crewai_agent(scenario: dict[str, Any]) -> AgentAdapter:
    """A CopilotKit-style CrewAI Flow: the model call goes through ``copilotkit_stream``."""
    import json
    import os

    os.environ.setdefault("OPENAI_API_KEY", "sk-sewana-fake")  # litellm checks; never used
    from ag_ui_crewai import CopilotKitState, copilotkit_emit_tool_result, copilotkit_stream
    from crewai.flow.flow import Flow, start
    from litellm import acompletion
    from pydantic import Field

    from sewana.adapters.crewai import CrewAIAdapter
    from sewana.testing.fake_models import litellm_mock_response

    script = Script(scenario["script"])
    name = scenario["name"]
    if name not in ("chat", "tool_call", "state"):
        raise KeyError(f"no CrewAI agent for scenario {name!r}")

    class ShoppingState(CopilotKitState):
        items: list[str] = Field(default_factory=list)

    def run_tool(tool: str, args: dict[str, Any], state: Any) -> str:
        if tool == "get_weather":
            return weather_for(args["city"])
        if tool == "add_item":
            state.items.append(args["item"])
            return f"Added {args['item']}."
        return f"unknown tool {tool}"

    class ScenarioFlow(Flow[ShoppingState]):
        @start()
        async def chat(self) -> None:
            for _ in range(8):  # bounded agent loop
                turn = script.next_turn()
                response = await copilotkit_stream(
                    await acompletion(
                        model="openai/sewana-scripted",
                        messages=[{"role": "user", "content": "scripted"}],
                        stream=True,
                        mock_response=litellm_mock_response(turn, script),
                    )
                )
                message = response.choices[0].message
                self.state.messages.append(message)
                if not message.tool_calls:
                    return
                for call in message.tool_calls:
                    result = run_tool(
                        call.function.name, json.loads(call.function.arguments), self.state
                    )
                    self.state.messages.append(
                        {"role": "tool", "content": result, "tool_call_id": call.id}
                    )
                    await copilotkit_emit_tool_result(call.id, result)

    flow = ScenarioFlow()
    flow.name = f"crewai-{name}"
    return CrewAIAdapter(flow, name=f"crewai-{name}")


# --------------------------------------------------------------------------- LlamaIndex


def llamaindex_agent(scenario: dict[str, Any]) -> AgentAdapter:
    from llama_index.core.workflow import Context
    from llama_index.protocols.ag_ui.agent import AGUIChatWorkflow

    from sewana.adapters.llamaindex import LlamaIndexAdapter
    from sewana.testing.fake_models import fake_llamaindex_llm

    name = scenario["name"]
    llm = fake_llamaindex_llm(Script(scenario["script"]))

    def get_weather(city: str) -> str:
        """Get the current weather for a city."""
        return weather_for(city)

    async def add_item(ctx: Context, item: str) -> str:
        """Add an item to the user's shopping list."""
        state = await ctx.store.get("state", default={})
        state["items"] = [*state.get("items", []), item]
        await ctx.store.set("state", state)
        return f"Added {item}."

    tools = {"chat": [], "tool_call": [get_weather], "state": [add_item]}
    if name not in tools:
        raise KeyError(f"no LlamaIndex agent for scenario {name!r}")
    workflow = AGUIChatWorkflow(llm=llm, backend_tools=tools[name], timeout=60)
    return LlamaIndexAdapter(workflow, name=f"llamaindex-{name}")


BUILDERS: dict[str, Callable[[dict[str, Any]], AgentAdapter]] = {
    "langgraph": langgraph_agent,
    "deepagents": deepagents_agent,
    "pydantic_ai": pydantic_ai_agent,
    "crewai": crewai_agent,
    "llamaindex": llamaindex_agent,
}


def build(framework: str, scenario: dict[str, Any]) -> AgentAdapter:
    try:
        builder = BUILDERS[framework]
    except KeyError:
        raise KeyError(f"no scenario agents for framework {framework!r}") from None
    return builder(scenario)
