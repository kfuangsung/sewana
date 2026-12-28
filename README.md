<div align="center">

<img src="packaging/icons/sewana.svg" width="96" alt="Sewana logo">

# Sewana (เสวนา)

**A fast, native desktop app for talking to your AI agents.**<br>
Watch them plan, call tools and hand work to subagents, and approve steps when they ask.

[![crates.io](https://img.shields.io/crates/v/sewana-app)](https://crates.io/crates/sewana-app)
[![PyPI](https://img.shields.io/pypi/v/sewana)](https://pypi.org/project/sewana/)
[![Rust tests](https://github.com/kfuangsung/sewana/actions/workflows/rust.yml/badge.svg?branch=main)](https://github.com/kfuangsung/sewana/actions/workflows/rust.yml)
[![Python tests](https://github.com/kfuangsung/sewana/actions/workflows/python.yml/badge.svg?branch=main)](https://github.com/kfuangsung/sewana/actions/workflows/python.yml)
[![License: MIT or Apache-2.0](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

[**Download**](https://github.com/kfuangsung/sewana/releases) ·
[**Quick start**](#quick-start) ·
[**Documentation**](https://kfuangsung.github.io/sewana/) ·
[**Examples**](examples) ·
[**Good to know**](#good-to-know)

![Sewana running a Deep Agents researcher: the plan ticks off, two subagents report back, a report file appears in the Files panel and the answer streams in with a table](docs/assets/demo.gif)

<sub>A [Deep Agents example](examples/deep_agent_research) with a scripted model, rendered
offscreen from the real app by [`scripts/demo/make-gif.sh`](scripts/demo/make-gif.sh).</sub>

</div>

## Why Sewana

- **One app for every agent.** It works with LangGraph, LangChain, Deep Agents, PydanticAI,
  CrewAI and LlamaIndex through the open [AG-UI](https://docs.ag-ui.com) protocol.
- **One line to connect.** Add `serve(agent)` to the agent you already have. There is no
  frontend to build.
- **See what the agent is doing.** Tool calls, plans, files, subagents, shared state and a
  timeline each get their own view, shown only when the agent uses them.
- **Stay in control.** When an agent asks for permission, you get **Approve** and **Reject**
  buttons.
- **Try things out.** Edit a message, retry an answer or branch the chat, compare two agents side
  by side, attach files, and look at the raw events (from version 0.3).
- **Make it yours.** Pick a theme or write your own, and give each agent a logo, a colour and a
  welcome text (from version 0.3).
- **Native and quick.** Built in Rust on [GPUI](https://gpui.rs), with no browser and no
  Electron. Long answers keep streaming smoothly.
- **No account, no Sewana telemetry.** Chat history is saved on your computer.

| Approve or reject a step | Dark theme, with the agent's plan |
| :---: | :---: |
| ![A delete_file tool card marked Needs approval, with Reject and Approve buttons](docs/assets/screenshot-approval.png) | ![A research run in the dark theme: tool calls and a subagent's findings in the chat, the finished plan on the right](docs/assets/screenshot-dark.png) |

## Performance

Sewana 0.3.0 on an ordinary desktop PC:

| | |
| --- | --- |
| **Opens in** | 0.23 s; 0.56 s for the first launch |
| **Memory** | 124 MB when opened, 129 MB after a demo research run with subagents |
| **Drawing a frame**, long answer (10,000+ tokens at about 600 a second) | 0.9 ms |
| **Drawing a frame**, busy agent (60 tool calls with plans and files) | 1.5 ms |
| **Download** | 20 MB (Linux AppImage), 15 MB (Windows zip) |

A 60 Hz screen allows 16.7 ms per frame. Every change is tested against that limit.

<sub>Measured on 2026-12-28 on Linux (Ubuntu 26.04, Wayland, Core i5-13400F, GeForce RTX 3060). Opening is
the time until the window's first picture: the median of 10 launches, with the first launch measured
once. Memory leaves out the graphics card, which used 56 MB more. For frame times, 95% of
frames are at least this fast; they cover the app's own layout and paint work, without a real screen.
Your numbers will differ; [here is how to measure them](docs/development.md#benchmarks).</sub>

## Quick start

**1. Get the app** from [Releases](https://github.com/kfuangsung/sewana/releases): an AppImage
or tarball for Linux, or a zip for Windows.

**2. Install the Python bridge** next to your agent (Python 3.11 or newer):

```sh
pip install "sewana[langgraph]"   # or: deepagents, pydantic-ai, crewai, llamaindex, all
```

**3. Serve your agent:**

```python
from sewana import serve

serve(agent)
```

Or from a terminal: `sewana serve my_agent.py:graph`.

**4. Open Sewana** and connect to `http://127.0.0.1:8000/`. That's it.

### No agent or API key yet?

From version 0.2, the app opens on a built-in **demo agent**: scripted answers that show plans,
subagents, files and approvals, with no Python, server or API key. If you already have other
agents set up, run `sewana open --demo`.

To try a served agent, the [examples](examples) come with scripted models, so they are free to
run. With [uv](https://docs.astral.sh/uv/) installed:

```sh
git clone https://github.com/kfuangsung/sewana
cd sewana/examples/deep_agent_research
uv run sewana serve agent.py:graph
```

## Works with

| Framework | Chat | Tool calls | Shared state | Approvals | Subagents |
| --- | :---: | :---: | :---: | :---: | :---: |
| [LangGraph / LangChain](docs/guide/frameworks/langgraph.md) | ✅ | ✅ | ✅ | ✅ | – |
| [Deep Agents](docs/guide/frameworks/deepagents.md) | ✅ | ✅ | ✅ | – | ✅ |
| [PydanticAI](docs/guide/frameworks/pydantic-ai.md) | ✅ | ✅ | ✅ | ✅ | – |
| [CrewAI](docs/guide/frameworks/crewai.md) | ✅ | ✅ | ✅ | – | – |
| [LlamaIndex](docs/guide/frameworks/llamaindex.md) | ✅ | ✅ | ✅ | – | – |

✅ means our recorded test runs cover it. A dash means not covered yet, or not supported.
The [capability matrix](docs/capabilities.md) has the details. CrewAI and LlamaIndex need
Python 3.11 to 3.13.

> [!WARNING]
> **CrewAI with version 0.1.0:** a fresh install picks a pydantic version that makes CrewAI runs
> crash. Use 0.1.1 or later, or install it with `pip install "sewana[crewai]" "pydantic<2.13"`.

## Good to know

Please read this before using Sewana with anything important.

- **Early software.** Expect bugs and breaking changes. The
  Windows build passes automated tests but has had little hands-on use. There is no macOS build.
- **Agents can take real actions.** An agent the app launches runs with your user account's
  permissions, so only run agents and tools you trust.
- **Approvals are not a sandbox.** Sewana asks only when the agent is written to ask. Every
  other tool runs without a prompt.
- **AI makes mistakes.** Check answers and actions yourself, and don't rely on them alone for
  medical, legal, financial or safety decisions.
- **Your data.** Sewana has no telemetry, but your messages go to the agent you connect, and
  from there to any model provider or tool it uses, under their terms and at your cost. Some
  frameworks collect their own telemetry;
  [CrewAI does by default](docs/guide/frameworks/crewai.md).
- **Stored unencrypted.** Chat history is kept in a plain, unencrypted file on your computer.
  So are bearer tokens in version 0.1.0; later versions use the system keychain when there is
  one.
- **Going beyond your own machine.** `sewana serve` listens only on your computer by default.
  Before exposing it to a network, set a token (`--token` or `SEWANA_TOKEN`) and put HTTPS in
  front of it.
- **Unsigned builds.** Windows warns on first launch. Download only from this
  repository's [Releases](https://github.com/kfuangsung/sewana/releases) page, or build it
  yourself.

## More ways to use it

- **Start the agent and the app together:** `sewana open --launch agent.py:graph`
- **Run the agent on a server** and connect from your desktop: see the
  [deployment guide](docs/guide/deploy.md) (needs version 0.2)
- **Watch the raw event stream, no window needed:**
  `sewana tail http://127.0.0.1:8000/ -m "Hello"`
- **Build the app from source:** `cargo install sewana-app` (Linux needs a few packages first,
  see [docs/development.md](docs/development.md))
- **Put the chat UI in your own GPUI app:** see
  [embedding](https://kfuangsung.github.io/sewana/embedding.html)

The app and the Python package both install a `sewana` command. Each hands the other's
subcommands over, so it works whichever comes first on your PATH.

<details>
<summary><b>What's in the repo</b></summary>

| Part | What it is |
| --- | --- |
| [`sewana-app`](crates/sewana-app) | The desktop app (binary `sewana`), plus the headless `sewana tail`. |
| [`sewana-ui`](crates/sewana-ui) | GPUI components: chat, streaming markdown, tool cards with approvals, state, plan, files, subagents, timeline. |
| [`sewana-store`](crates/sewana-store) | Pure reducer from events to a thread model; capability detection; SQLite persistence. |
| [`sewana-transport`](crates/sewana-transport) | HTTP/SSE and stdio clients on a private Tokio runtime. |
| [`sewana-core`](crates/sewana-core) | AG-UI 1.0 types (serde) and JSON Patch state deltas. No async, no GPUI. |
| [`python/sewana`](python/sewana) | `serve(agent)`: wraps each framework's AG-UI adapter; HTTP and stdio; CLI. |
| [`conformance/`](conformance) | Scenarios and recorded event streams, shared by both test suites. |
| [`examples/`](examples) | Runnable agents per framework (offline by default, real models via `SEWANA_MODEL`). |

API reference: the crates on [docs.rs](https://docs.rs/sewana-ui) and the
[Python API](https://kfuangsung.github.io/sewana/python/sewana.html). Design decisions are in
[docs/decisions](docs/decisions).

</details>

## Contributing

Bug reports, ideas and pull requests are welcome in
[Issues](https://github.com/kfuangsung/sewana/issues). Please remove API keys and private data
from any logs you share. To set up a build, see [docs/development.md](docs/development.md).

If Sewana is useful to you, a ⭐ helps other people find it.

## The name

*Sewana* means both "keeping company with the wise" (Pali *sevanā*) and "a discussion"
(modern Thai).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. As both licenses say, the software is provided
"as is", without warranty of any kind.

Sewana is an independent project. It is not affiliated with, endorsed by or sponsored by the
makers of AG-UI, GPUI, LangChain, LangGraph, Deep Agents, PydanticAI, CrewAI, LlamaIndex or any
other product named here. Those names and trademarks belong to their owners and are used only
to say what Sewana works with.
