# LlamaIndex: answer from your notes

A LlamaIndex `AGUIChatWorkflow` with one backend tool, `search_notes`, over the markdown
files in `notes/`. Retrieval is keyword overlap, so the example needs no embedding model
and runs offline.

```sh
uv run sewana serve agent.py:workflow
```

Connect Sewana to `http://127.0.0.1:8000/` and ask "what's on the release checklist?".
The search call appears as a tool card with its result, followed by the answer.

Without `SEWANA_MODEL` a scripted model answers. For a real model, install its LlamaIndex
package and set the variable, e.g.
`uv add llama-index-llms-anthropic && SEWANA_MODEL=anthropic:claude-sonnet-5-5 ANTHROPIC_API_KEY=... uv run sewana serve agent.py:workflow`.
Requires Python 3.11–3.13.
