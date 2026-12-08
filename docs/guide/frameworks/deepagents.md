# Deep Agents

```python
from deepagents import create_deep_agent
from langchain.agents.middleware import TodoListMiddleware
from sewana import serve

graph = create_deep_agent(model=..., middleware=[TodoListMiddleware()])
serve(graph)
```

Deep Agents is served through the LangGraph adapter, so everything on the LangGraph page
applies. On top of that, Sewana's workspace reads Deep Agents' conventions:

- `todos` (from `write_todos`) → the **Plan** panel. Deep Agents 0.7 no longer adds
  `write_todos` by default; add `TodoListMiddleware()` to get it.
- `files` (from `write_file` / `edit_file`) → the **Files** panel.
- `task` calls → nested subagent blocks in the chat and the **Agents** panel.

Example: [`examples/deep_agent_research`](https://github.com/kfuangsung/sewana/tree/main/examples/deep_agent_research).
