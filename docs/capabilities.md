# Capability matrix

What each framework's AG-UI adapter actually emitted in the conformance scenarios. Generated from `conformance/golden/` by `cargo run -p sewana-store --example capability_matrix`; do not edit by hand.

"Seen" means the golden streams contain it; "not seen" means no scenario produced it, which is not proof the framework cannot. Sewana hides panels an agent never feeds, so these gaps degrade gracefully.

| Capability | Deep Agents | LangGraph / LangChain | PydanticAI |
| --- | --- | --- | --- |
| Text streaming | Seen | Seen | Seen |
| Tool call events | Seen | Seen | Seen |
| Tool results | Seen | Seen | Seen |
| State snapshot | Seen | Seen | Seen |
| State delta (JSON Patch) | Not seen | Not seen | Not seen |
| Messages snapshot | Seen | Seen | Not seen |
| Steps | Seen | Seen | Not seen |
| Human-in-the-loop interrupts | Not seen | Seen | Seen |
| Frontend tools | Not seen | Not seen | Not seen |
| Subagent events | Seen | Not seen | Not seen |
| Reasoning | Not seen | Not seen | Not seen |

## Scenarios recorded

- **Deep Agents**: subagents
- **LangGraph / LangChain**: chat, interrupt, state, tool_call
- **PydanticAI**: chat, interrupt, state, tool_call
