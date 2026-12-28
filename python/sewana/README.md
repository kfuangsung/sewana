# sewana

Serve any AG-UI agent to the [Sewana](https://github.com/kfuangsung/sewana) desktop client with
one call.

```python
from sewana import serve

serve(agent)  # HTTP + SSE on 127.0.0.1:8000
serve(agent, transport="stdio")  # newline-delimited JSON, for agents the app launches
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
| CrewAI | a `Flow` built on `CopilotKitState` + `copilotkit_stream` (or a `@CrewBase` crew) |
| LlamaIndex | an AG-UI workflow, e.g. `AGUIChatWorkflow(llm=..., backend_tools=[...])` |

CrewAI and LlamaIndex ship their AG-UI support as FastAPI routes only; sewana mounts those
routes on a private app and runs them in-process, so stdio and HTTP behave the same for
every framework. Both extras need Python 3.11–3.13 (their integrations do not support
3.14 yet). Human-in-the-loop approvals are covered for LangGraph and PydanticAI; CrewAI's
`@human_feedback` pause and LlamaIndex interrupts are not wired yet. See
`docs/capabilities.md` for what each adapter emits.

Routes: `POST /` (run, `text/event-stream`), `GET /` (what this endpoint is; a page in a
browser), `GET /health`, `GET /info`. `--token` (or
`SEWANA_TOKEN`) requires `Authorization: Bearer <token>` on every route but `/health`.

Serving on a `--host` other machines can reach needs a token, or `--allow-unauthenticated` if
something else controls access. The port defaults to `$PORT`, else 8000.
