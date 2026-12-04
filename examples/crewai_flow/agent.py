"""A CrewAI Flow that plans a day out, served to Sewana.

    uv run sewana serve agent.py:flow             # HTTP on 127.0.0.1:8000

The flow is the AG-UI-native CrewAI shape: CopilotKitState plus copilotkit_stream around
a LiteLLM call, so text and tool calls stream to the UI. Set SEWANA_MODEL to a LiteLLM
model string (e.g. "anthropic/claude-sonnet-5-5", "openai/gpt-5") to use a real model;
without it a scripted reply is replayed, so the example runs offline and free.
"""

import json
import os

from ag_ui_crewai import CopilotKitState, copilotkit_emit_tool_result, copilotkit_stream
from crewai.flow.flow import Flow, start
from litellm import acompletion
from pydantic import Field

from sewana.testing.fake_models import Script, litellm_mock_response

os.environ.setdefault("CREWAI_DISABLE_TELEMETRY", "true")
os.environ.setdefault("OTEL_SDK_DISABLED", "true")

MODEL = os.environ.get("SEWANA_MODEL")
SYSTEM = "You plan short day trips. Check the weather first, then add stops to the plan."

TOOLS = [
    {
        "type": "function",
        "function": {
            "name": "get_weather",
            "description": "Get the current weather for a city.",
            "parameters": {
                "type": "object",
                "properties": {"city": {"type": "string"}},
                "required": ["city"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "add_stop",
            "description": "Add a stop to the day plan.",
            "parameters": {
                "type": "object",
                "properties": {"stop": {"type": "string"}},
                "required": ["stop"],
            },
        },
    },
]

# Replayed when SEWANA_MODEL is unset.
SCRIPT = Script(
    [
        {"tool_calls": [{"name": "get_weather", "args": {"city": "Chiang Mai"}}]},
        {
            "tool_calls": [
                {"name": "add_stop", "args": {"stop": "Wat Phra That Doi Suthep at sunrise"}},
                {"name": "add_stop", "args": {"stop": "Lunch at the Nimman cafes"}},
            ]
        },
        {
            "text": "It's **sunny and 31°C** in Chiang Mai, so I planned an outdoor day:\n\n"
            "1. Wat Phra That Doi Suthep at sunrise\n2. Lunch at the Nimman cafes\n\n"
            "The plan is in the State panel."
        },
    ]
)


class TripState(CopilotKitState):
    plan: list[str] = Field(default_factory=list)


def run_tool(name: str, args: dict, state: TripState) -> str:
    if name == "get_weather":
        return f"Sunny, 31°C in {args['city']}"
    if name == "add_stop":
        state.plan.append(args["stop"])
        return f"Added: {args['stop']}"
    return f"Unknown tool {name}"


class TripFlow(Flow[TripState]):
    @start()
    async def chat(self) -> None:
        for _ in range(10):  # bounded agent loop
            messages = [{"role": "system", "content": SYSTEM}, *self.state.messages]
            if MODEL:
                stream = await acompletion(model=MODEL, messages=messages, tools=TOOLS, stream=True)
            else:
                turn = SCRIPT.next_turn()
                stream = await acompletion(
                    model="openai/scripted",
                    messages=messages,
                    stream=True,
                    mock_response=litellm_mock_response(turn, SCRIPT),
                    api_key="unused",
                )
            message = (await copilotkit_stream(stream)).choices[0].message
            self.state.messages.append(message)
            if not message.tool_calls:
                return
            for call in message.tool_calls:
                result = run_tool(call.function.name, json.loads(call.function.arguments), self.state)
                self.state.messages.append({"role": "tool", "content": result, "tool_call_id": call.id})
                await copilotkit_emit_tool_result(call.id, result)


flow = TripFlow()

if __name__ == "__main__":
    import sewana

    sewana.serve(flow)
