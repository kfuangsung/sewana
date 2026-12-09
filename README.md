# Sewana (เสวนา)

A native desktop UI for AI agents, built on Rust's [GPUI](https://gpui.rs). It speaks the
[AG-UI](https://docs.ag-ui.com) protocol, so one client works with LangGraph, LangChain,
Deep Agents, PydanticAI, CrewAI and LlamaIndex. Think CopilotKit-style agent UI, but native:
no browser, no Electron.

*Sewana* means both "keeping company with the wise" (Pali *sevanā*) and "a discussion" (modern Thai).

![Sewana running a Deep Agents researcher: the plan ticks off, two subagents report back, a report file appears in the Files panel and the answer streams in with a table](docs/assets/demo.gif)

<sub>A [Deep Agents example](examples/deep_agent_research) run with its scripted model, rendered
offscreen from the real app by [`scripts/demo/make-gif.sh`](scripts/demo/make-gif.sh).</sub>

## Install

- **Desktop app**: download it from [Releases](https://github.com/kfuangsung/sewana/releases):
  an AppImage or tarball for Linux, a `.dmg` for macOS (Apple silicon or Intel), a zip for
  Windows. The builds are not signed yet, so macOS and Windows warn on first launch.
  Or build it: `cargo install sewana-app` (Linux needs a few dev packages, see
  [docs/development.md](docs/development.md)).
- **Python bridge**, next to your agent: `pip install "sewana[langgraph]"` (extras:
  `langgraph`, `deepagents`, `pydantic-ai`, `crewai`, `llamaindex`, `all`).

Both install a `sewana` command; each hands the other's subcommands over, so `sewana serve`
and `sewana open` work whichever comes first on PATH.

## Quick start

Serve any supported agent with one call:

```python
from sewana import serve

serve(agent)   # LangGraph graph, create_agent(), create_deep_agent(), PydanticAI Agent, CrewAI Crew/Flow, LlamaIndex Workflow
```

or from the shell: `pip install "sewana[langgraph]"`, then `sewana serve my_agent.py:graph`.

Open the Sewana app and connect to `http://127.0.0.1:8000/`, or let the app launch the agent
itself over stdio. To see the raw stream: `sewana tail http://127.0.0.1:8000/ -m "Hello"`.

## What's in the repo

| Part | What it is |
| --- | --- |
| [`sewana-core`](crates/sewana-core) | AG-UI 1.0 types (serde), JSON Patch state deltas. No async, no GPUI. |
| [`sewana-transport`](crates/sewana-transport) | HTTP/SSE and stdio clients on a private Tokio runtime; events arrive over executor-agnostic channels. |
| [`sewana-store`](crates/sewana-store) | Pure reducer from events to a thread model; capability detection; SQLite persistence. |
| [`sewana-ui`](crates/sewana-ui) | GPUI components: chat, streaming markdown, tool cards with approvals, state, plan, files, subagents, timeline. |
| [`sewana-app`](crates/sewana-app) | The desktop app (binary `sewana`), plus the headless `sewana tail`. |
| [`python/sewana`](python/sewana) | `serve(agent)`: wraps each framework's official AG-UI adapter; HTTP and stdio transports; CLI. |
| [`conformance/`](conformance) | Scenarios and recorded golden event streams, shared by both test suites. |
| [`examples/`](examples) | Runnable agents per framework (offline by default, real models via `SEWANA_MODEL`). |

Documentation: **https://kfuangsung.github.io/sewana/** (quick start, a guide per framework,
the app, embedding the components). API reference: the crates on [docs.rs](https://docs.rs/sewana-ui) and the
[Python API](https://kfuangsung.github.io/sewana/python/sewana.html). Framework support today: see [docs/capabilities.md](docs/capabilities.md). Design decisions are in
[docs/decisions](docs/decisions); contributor setup is in [docs/development.md](docs/development.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT)
at your option.
