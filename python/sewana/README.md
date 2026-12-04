# sewana

Serve any AG-UI agent to the [Sewana](https://github.com/kfuangsung/sewana) desktop client with
one call.

```python
from sewana import serve

serve(agent)                       # HTTP + SSE on 127.0.0.1:8000
serve(agent, transport="stdio")    # newline-delimited JSON, for agents the app launches
```

```sh
pip install "sewana[langgraph]"    # or [pydantic-ai], [crewai], [llamaindex], [deepagents], [all]
sewana serve my_agent.py:graph --port 8000
sewana info my_agent.py:graph      # what sewana detects
```

`serve()` detects the framework and wraps it in that framework's official AG-UI adapter:

| Framework | Pass this |
| --- | --- |
| LangGraph, LangChain `create_agent()`, Deep Agents `create_deep_agent()` | the compiled graph |
| PydanticAI | the `Agent` (use `sewana.adapt(agent, deps_factory=...)` for `StateDeps`) |
| CrewAI | the `Crew` or `Flow` |
| LlamaIndex | the `Workflow` / `AgentWorkflow` |

Routes: `POST /` (run, `text/event-stream`), `GET /health`, `GET /info`. `--token` (or
`SEWANA_TOKEN`) requires `Authorization: Bearer <token>`.
