# Frameworks

`serve(agent)` detects the framework from the object's type and wraps it in that
framework's own AG-UI adapter; the bridge adds no framework logic of its own. Install
only the extra you need:

| Framework | Extra | Pass |
| --- | --- | --- |
| LangGraph / LangChain | `langgraph` | a compiled graph or `create_agent(...)` |
| Deep Agents | `deepagents` | `create_deep_agent(...)` |
| PydanticAI | `pydantic-ai` | an `Agent` |
| CrewAI | `crewai` | a `Flow` (CopilotKit style) or a `@CrewBase` crew |
| LlamaIndex | `llamaindex` | an AG-UI workflow such as `AGUIChatWorkflow` |

What each adapter actually emits is measured, not assumed: see the
[capability matrix](../capabilities.md).
