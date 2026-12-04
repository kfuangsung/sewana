# LangGraph and LangChain

```python
from langchain.agents import create_agent
from sewana import serve

graph = create_agent("anthropic:claude-sonnet-5-5", tools=[get_weather])
serve(graph)
```

- Any compiled `StateGraph` works. An uncompiled graph is rejected with a hint to call
  `.compile()`.
- Sewana adds an in-memory checkpointer when the graph has none, so threads and
  interrupts work out of the box. Pass your own checkpointer for persistence across restarts.
- Human in the loop: call `interrupt(...)` in a tool or node. The tool card shows
  **Approve / Reject**, and the answer comes back as the resume value: `{"approved": true}`
  or `{"approved": false, "reason": ...}`.
- Shared state streams to the **State** panel (the `messages` key is hidden; it is the chat).

Example: [`examples/langgraph_chat`](https://github.com/kfuangsung/sewana/tree/main/examples/langgraph_chat).
