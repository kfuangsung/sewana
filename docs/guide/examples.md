# Examples

Every example runs offline with a scripted model; set `SEWANA_MODEL` for a real one.
Each folder has its own `pyproject.toml`: `cd` into it and `uv run sewana serve …`.

| Example | Shows |
| --- | --- |
| [`langgraph_chat`](https://github.com/kfuangsung/sewana/tree/main/examples/langgraph_chat) | Streaming markdown (tables, code), one tool |
| [`pydantic_ai_tools`](https://github.com/kfuangsung/sewana/tree/main/examples/pydantic_ai_tools) | Shared state and an approval |
| [`deep_agent_research`](https://github.com/kfuangsung/sewana/tree/main/examples/deep_agent_research) | Plan, subagents, files, timeline |
| [`crewai_flow`](https://github.com/kfuangsung/sewana/tree/main/examples/crewai_flow) | A CrewAI Flow with tools and state |
| [`llamaindex_rag`](https://github.com/kfuangsung/sewana/tree/main/examples/llamaindex_rag) | A LlamaIndex workflow answering from local notes |
| [`deploy`](https://github.com/kfuangsung/sewana/tree/main/examples/deploy) | An agent in a container; see [Run your agent in the cloud](deploy.md) |
