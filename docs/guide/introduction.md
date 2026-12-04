# Sewana

Sewana is a native desktop UI for AI agents. It speaks [AG-UI](https://docs.ag-ui.com),
the open agent-to-UI protocol, so one client works with LangGraph, LangChain, Deep Agents,
PydanticAI, CrewAI and LlamaIndex. It is written in Rust on [GPUI](https://gpui.rs): no
browser, no Electron.

Two halves:

- **The app** (`sewana`): chat with streaming markdown, tool calls you can inspect and
  approve, and an agent workspace that shows the plan, files, subagents, state and a run
  timeline whenever the agent provides them. Conversations are kept in a local SQLite file.
- **The Python bridge** (`pip install sewana`): `serve(agent)` wraps your framework's
  official AG-UI adapter and serves it over HTTP, or over stdio so the app can launch the
  agent itself.

The components are also a library: `sewana-ui` renders any AG-UI thread inside your own
GPUI app.
