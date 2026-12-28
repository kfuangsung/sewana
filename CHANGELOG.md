# Changelog

All notable changes are listed here. The Rust crates and the Python package share
version numbers.

## 0.3.0 (2026-12-28)

Work with answers: edit, retry, compare and inspect them, attach files, and make the app and your
agents look the way you like.

- Edit a message, try an answer again, or branch into a new chat. Earlier versions are kept, and
  you can switch between them.
- An **Events** tab with the raw event log: search it, look at the JSON, export a chat to a file,
  open an exported one, and replay a chat without running the agent.
- The timeline shows input and output tokens, the model, and a total for the chat, when the agent
  reports them. PydanticAI agents now do; `adapt(agent, include_usage=False)` turns it off.
- Attach images, PDFs and text files to a message: with the paperclip button, by pasting, or by
  dropping them on the chat. Up to 10 MB per message.
- Compare two agents side by side: one message goes to both, and each side shows its time, tool
  calls and tokens.
- Themes: four more built-in ones (Paper, Ocean, Forest and High contrast), an accent colour, and
  text size, from the palette button at the bottom left.
- Your own themes: a JSON file in the `themes` folder, shown as you edit it, with warnings for
  text that is hard to read.
- Agents can bring a logo, an accent colour and a welcome text:
  `serve(agent, logo="logo.png", accent="#0F766E", welcome="Ask me about orders")`, or
  `--logo`, `--accent` and `--welcome`. You can change them in the app for each agent, and your
  own theme or accent colour wins.
- Agents launched by the app now show their framework in the header, like agents behind a URL.
- `sewana-transport`: a run by a launched agent starts with the new `RunUpdate::Ready`.

## 0.2.0 (2026-12-28)

Run agents in the cloud and use them from your desktop, plus a built-in demo.

- `sewana serve` and `serve()` refuse a `--host` other machines can reach unless a token is
  set. Pass `--allow-unauthenticated` if something else controls access.
- The port defaults to the `PORT` environment variable when it is set, else 8000.
- There are no macOS builds any more, and macOS is no longer tested. 0.1.0 is the last version
  with one.
- Quiet runs stay connected: the server sends a keep-alive every 15 seconds, so proxies and
  the app's own 5-minute limit no longer cut off an agent that is thinking.
- Runs survive a dropped connection: the app reconnects and carries on where it left off.
  The agent waits up to 2 minutes for it to come back. **Stop** still cancels at once, and
  for other AG-UI clients, hanging up still cancels the run.
- Bearer tokens move from `settings.json` to the system keychain (Windows Credential
  Manager, or Secret Service on Linux). Existing ones are moved at startup. Without
  a keychain they stay in the file, which only your user can now read.
- A deployment guide and example: a container for any host, Docker Compose with HTTPS, and
  LangGraph memory in Postgres.
- `sewana serve` stops within a few seconds when asked to, even with a run in progress, and
  lets the agent clean up.
- A built-in demo agent: try plans, subagents, files and approvals with no Python, server or
  API key. New installs open on it; `sewana open --demo` and **Add an agent** also have it.

## 0.1.1 (2026-12-28)

Fixes for the Python package. The app and the crates are unchanged.

- `sewana[crewai]` now holds pydantic below 2.13. Newer versions crash every CrewAI flow,
  so a fresh install of 0.1.0 could not complete a run.
- `GET /health` no longer needs the bearer token, so hosting platforms can probe it, and
  it no longer names the agent.

## 0.1.0 (2026-12-09)

First release.

### App (`sewana`)
- Chat with streaming markdown (tables, highlighted code) in a virtualized list that
  stays at about 1 ms per frame through a 10,000-token answer.
- Tool call cards, with **Approve / Reject** for interrupts. A run resumes once every
  pending question is answered.
- Agent workspace: Plan, Files, Agents (subagents), State and Timeline panels.
- Agents over HTTP + SSE (optional bearer token), or launched locally over stdio and
  stopped on quit.
- Conversations are stored in SQLite. Light and dark themes.
- A title bar with minimize, maximize and close where the desktop does not draw one
  (GNOME on Wayland); F11 fullscreen; the window reopens at its last size and state.
- `sewana open --launch agent.py:graph` starts the agent and the app in one command.
- An agent that cannot be reached is reported when you connect, with the cause
  ("nothing is listening at URL; is the agent running?").
- `sewana tail` prints an agent's live AG-UI stream and needs no GUI; `--then` sends
  follow-up turns with the history the app would send.
- The Timeline leaves out LangChain middleware hook steps and indents subagent work.
- The app and the Python package both install a `sewana` command. Whichever comes first
  on PATH hands the other's subcommands (`serve`, `info` / `open`, `tail`) to the other.

### Crates
- `sewana-core`: AG-UI 1.0 types and JSON Patch state deltas.
- `sewana-transport`: HTTP/SSE and stdio clients.
- `sewana-store`: event reducer, capability detection, persistence.
- `sewana-ui`: the GPUI components.

### Python (`sewana`)
- `serve(agent)` and `sewana serve` for LangGraph, LangChain, Deep Agents, PydanticAI,
  CrewAI and LlamaIndex. Each uses its framework's official AG-UI adapter. Agents are
  served over HTTP or stdio. Opening the URL in a browser shows what it is, and
  `sewana serve` prints the URL to connect to at startup.
- `sewana.testing`: scripted models and the conformance scenarios.

### Known limits
- The desktop builds are not signed yet: macOS Gatekeeper and Windows SmartScreen warn
  on first launch.
- CrewAI `@human_feedback` and LlamaIndex interrupts are not wired yet.
- CrewAI and LlamaIndex need Python 3.11 to 3.13.
