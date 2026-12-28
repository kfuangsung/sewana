"""The agent to deploy: replace this file with your own.

Set SEWANA_MODEL (e.g. "anthropic:claude-sonnet-5-5") and add that model's package to
requirements.txt for a real model. Without it a scripted one answers, offline and free.
"""

import os

from langchain.agents import create_agent
from langchain.tools import tool


@tool
def get_weather(city: str) -> str:
    """Get the current weather for a city."""
    return f"Sunny, 32°C, light breeze in {city}"


def make_model():
    if name := os.environ.get("SEWANA_MODEL"):
        from langchain.chat_models import init_chat_model

        return init_chat_model(name)
    from sewana.testing.fake_models import fake_chat_model

    return fake_chat_model(
        [
            {"tool_calls": [{"name": "get_weather", "args": {"city": "Bangkok"}}]},
            {"text": "It's **sunny and 32°C** in Bangkok, says the container."},
        ]
    )


def build(checkpointer=None):
    return create_agent(
        make_model(), tools=[get_weather], checkpointer=checkpointer, name="weather-chat"
    )


graph = build()
