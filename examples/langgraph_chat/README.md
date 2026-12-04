# LangGraph chat

A LangChain `create_agent()` agent with one tool (`get_weather`), served to Sewana.

```sh
uv run sewana serve agent.py:graph
```

Then open Sewana and connect to `http://127.0.0.1:8000/`, or watch the raw stream with
`sewana tail http://127.0.0.1:8000/ -m "Weather in Bangkok?"`.

Without `SEWANA_MODEL` a scripted model answers (offline, free). For a real model:

```sh
SEWANA_MODEL=anthropic:claude-sonnet-5-5 ANTHROPIC_API_KEY=... uv run sewana serve agent.py:graph
```
