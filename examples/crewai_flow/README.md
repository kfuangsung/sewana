# CrewAI Flow: a day-trip planner

A CrewAI `Flow` that checks the weather, then adds stops to a plan kept in shared state.
It uses the AG-UI-native CrewAI shape (`CopilotKitState` + `copilotkit_stream`), served
through the official `ag-ui-crewai` integration.

```sh
uv run sewana serve agent.py:flow
```

Connect Sewana to `http://127.0.0.1:8000/` and ask for a day out in Chiang Mai. The tool
calls stream as cards, and the State panel shows `plan` growing.

Without `SEWANA_MODEL` a scripted reply is replayed. For a real model, use a LiteLLM
model string: `SEWANA_MODEL=anthropic/claude-sonnet-5-5 ANTHROPIC_API_KEY=... uv run sewana serve agent.py:flow`.

CrewAI sends anonymous telemetry by default; this example turns it off. Requires
Python 3.11–3.13.
