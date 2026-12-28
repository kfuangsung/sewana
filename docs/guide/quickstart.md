# Quick start

> **Just want to look around?** From version 0.2, the app opens on a built-in demo agent that
> needs no Python, server or API key. Its answers are scripted and nothing leaves your computer.
> `sewana open --demo` brings it back later.

## 1. Serve an agent

```sh
pip install "sewana[langgraph]"        # or [deepagents], [pydantic-ai], [crewai], [llamaindex]
sewana serve my_agent.py:graph         # http://127.0.0.1:8000/
```

or from Python:

```python
from sewana import serve

serve(graph)                           # any supported agent object
```

It prints the URL to connect to. That URL is for the app: opening it in a browser only
shows a short page saying the agent is running. `sewana info my_agent.py:graph` shows
what was detected. Add `--token` (or set
`SEWANA_TOKEN`) to require a bearer token.

## 2. Open the app

Download it from [Releases](https://github.com/kfuangsung/sewana/releases): an AppImage or
tarball for Linux, a `.dmg` for macOS (Apple silicon or Intel), a zip for Windows. The builds
are not signed yet, so macOS and Windows warn the first time you open them. Or build it with
`cargo install sewana-app` (on Linux this needs a few `-dev` packages; see
[Development](development.md)). Then connect to the agent:

```sh
sewana open --connect http://127.0.0.1:8000/
```

Or skip step 1 and let the app start the agent itself (one command; the agent stops
when you quit):

```sh
sewana open --launch my_agent.py:graph
```

Both the app and the Python package install a `sewana` command. Each hands the other's
subcommands over (`open` and `tail` belong to the app, `serve` and `info` to Python), so these
work whichever one comes first on PATH.

`--launch` finds the agent's uv project (the nearest `pyproject.toml` above the file);
pass `--project DIR` to choose another. The same is available in the app under
**+ (Add an agent) → Launch locally**: enter
`my_agent.py:graph` and, if the agent has its own uv project, that folder. Sewana starts
`sewana serve … -t stdio` when you send the first message and stops it when you quit.

## 3. Look at the raw stream

```sh
sewana tail http://127.0.0.1:8000/ -m "Hello" --transcript
```
