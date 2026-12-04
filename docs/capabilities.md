# Capability matrix

What each framework's AG-UI adapter actually emitted in the conformance scenarios. Generated from `conformance/golden/` by `cargo run -p sewana-store --example capability_matrix`; do not edit by hand.

"Seen" means the golden streams contain it; "not seen" means no scenario produced it, which is not proof the framework cannot. Sewana hides panels an agent never feeds, so these gaps degrade gracefully.

| Capability | CrewAI | Deep Agents | LangGraph / LangChain | LlamaIndex | PydanticAI |
| --- | --- | --- | --- | --- | --- |
| Text streaming | Seen | Seen | Seen | Seen | Seen |
| Tool call events | Seen | Seen | Seen | Seen | Seen |
| Tool results | Seen | Seen | Seen | Not seen | Seen |
| State snapshot | Seen | Seen | Seen | Seen | Seen |
| State delta (JSON Patch) | Not seen | Not seen | Not seen | Not seen | Not seen |
| Messages snapshot | Seen | Seen | Seen | Seen | Not seen |
| Steps | Seen | Seen | Seen | Not seen | Not seen |
| Human-in-the-loop interrupts | Not seen | Not seen | Seen | Not seen | Seen |
| Frontend tools | Not seen | Not seen | Not seen | Not seen | Not seen |
| Subagent events | Not seen | Seen | Not seen | Not seen | Not seen |
| Reasoning | Not seen | Not seen | Not seen | Not seen | Not seen |

## Scenarios recorded

- **CrewAI**: chat, state, tool_call
- **Deep Agents**: subagents
- **LangGraph / LangChain**: chat, interrupt, state, tool_call
- **LlamaIndex**: chat, state, tool_call
- **PydanticAI**: chat, interrupt, state, tool_call
