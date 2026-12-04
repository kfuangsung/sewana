# PydanticAI tools, state and approvals

A PydanticAI agent that keeps a shopping list in shared state and asks for approval
before clearing it.

```sh
uv run sewana serve agent.py:agent
```

Connect Sewana to `http://127.0.0.1:8000/`. Ask it to add something, then to clear the
list: the clear call shows **Approve / Reject** buttons, and the State panel follows the list.

Without `SEWANA_MODEL` a scripted model answers. For a real model:
`SEWANA_MODEL=anthropic:claude-sonnet-5-5 ANTHROPIC_API_KEY=... uv run sewana serve agent.py:agent`.
