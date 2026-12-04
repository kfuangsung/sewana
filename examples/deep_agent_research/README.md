# Deep Agents: a researcher with a plan, subagents and files

A [Deep Agents](https://github.com/langchain-ai/deepagents) agent that plans with
`write_todos`, delegates questions to subagents with `task`, and writes its findings to
`/report.md`. It exercises the whole Sewana workspace:

- **Plan** panel: the todo list, updated as steps complete.
- **Agents** panel and nested blocks in the chat: each subagent, its status and output.
- **Files** panel: `/report.md`, rendered as markdown.
- **Timeline**: the run's steps and tool calls with timings.

```sh
uv run sewana serve agent.py:graph
```

Connect Sewana to `http://127.0.0.1:8000/` and ask for research on anything. Without
`SEWANA_MODEL` a scripted model plays one session (Bangkok's canals). For a real model:
`SEWANA_MODEL=anthropic:claude-sonnet-5-5 ANTHROPIC_API_KEY=... uv run sewana serve agent.py:graph`.

Or let Sewana launch it: **Add an agent → Launch locally**, agent `agent.py:graph`, project
this folder.
