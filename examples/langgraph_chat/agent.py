"""A LangChain agent with one tool, served to Sewana.

    uv run sewana serve agent.py:graph            # HTTP on 127.0.0.1:8000
    uv run python agent.py                         # same, via serve()

Set SEWANA_MODEL to a LangChain model string (e.g. "anthropic:claude-sonnet-5-5",
"openai:gpt-5") to use a real model; without it a scripted fake model answers, so the
example runs offline and free.
"""

import os

from langchain.agents import create_agent
from langchain.tools import tool


@tool
def get_weather(city: str) -> str:
    """Get the current weather for a city."""
    return f"Sunny, 32°C, light breeze in {city}"


def make_model():
    name = os.environ.get("SEWANA_MODEL")
    if name:
        from langchain.chat_models import init_chat_model

        return init_chat_model(name)
    from sewana.testing.fake_models import fake_chat_model

    return fake_chat_model(
        [
            {"tool_calls": [{"name": "get_weather", "args": {"city": "Bangkok"}}]},
            {
                "text": "It's **sunny and 32°C** in Bangkok right now.\n\n"
                "| Time | Forecast |\n| --- | --- |\n| Now | Sunny, 32°C |\n| Tonight | Clear, 27°C |\n\n"
                "```python\nprint('stay hydrated')\n```"
            },
        ]
    )


graph = create_agent(
    make_model(),
    tools=[get_weather],
    system_prompt="You are a concise, friendly assistant. Use tools when they help.",
    name="weather-chat",
)

if __name__ == "__main__":
    from sewana import serve

    serve(graph)
