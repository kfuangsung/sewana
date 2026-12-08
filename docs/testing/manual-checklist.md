# Manual UI checklist

Automated tests cover behaviour (headless UI tests), rendering (offscreen screenshots) and
UI-thread frame cost (perf gates). This list covers what needs a real screen and a person.
Run it on each OS before a release; note the OS, display server and scale factor.

## Setup

```sh
cd examples/langgraph_chat && uv run sewana serve agent.py:graph            # :8000
cd examples/pydantic_ai_tools && uv run sewana serve agent.py:agent --port 8001
cd examples/deep_agent_research && uv run sewana serve agent.py:graph --port 8002
cargo run --release -p sewana-app
```

## Chat (LangGraph example, :8000)

- [ ] The header shows the agent name, `langgraph` and the URL.
- [ ] Enter sends; Shift+Enter adds a line; the composer clears after sending.
- [ ] The answer streams smoothly: no flicker, no jumps; the view follows the tail.
- [ ] Scroll up while it streams: following stops and "Jump to latest" appears.
- [ ] The tool card shows `get_weather Bangkok`, a spinner, then a check; clicking expands
      arguments and result.
- [ ] Tables, lists and code blocks render; code is highlighted and selectable.
- [ ] Stop during a run: it ends as "Stopped." and the composer is usable again.
- [ ] The chat appears in the sidebar, titled after the first message; restart the app and
      reopen it: the conversation is identical.

## Approvals and state (PydanticAI example, :8001)

- [ ] Add the agent (+ next to AGENTS, URL mode). Ask to add milk: the State tab shows the list.
- [ ] Ask to clear the list: the card shows **Needs approval** with Approve / Reject.
- [ ] Reject: the agent continues without clearing. Ask again and Approve: the list empties.

## Workspace (Deep Agents example, :8002)

- [ ] Plan shows three todos ticking off; Agents shows two subagents; Files shows
      `/report.md` rendered; Timeline lists steps and tool calls with durations.
- [ ] Subagent blocks in the chat collapse and expand.

## Launch locally

- [ ] Add an agent → Launch locally → `agent.py:graph`, project `examples/langgraph_chat`.
      The first run starts the agent (a few seconds); the header then shows `langgraph`.
- [ ] Quit the app: no `sewana serve` process is left behind.

## Look and feel

- [ ] Toggle light/dark (bottom left); restart: the choice is kept.
- [ ] Resize the window narrow and wide; HiDPI (200%) text is crisp.
- [ ] GNOME: the title bar shows minimize, maximize and close, and each works; drag moves
      the window; double-click maximizes. KDE: only the desktop's own title bar shows.
- [ ] F11 enters and leaves fullscreen. Maximize, quit and reopen: it opens maximized.
- [ ] A 10,000-token answer (`SEWANA_MODEL` with a "write a very long essay" prompt) scrolls
      at full frame rate (use the OS frame-rate overlay where available).
