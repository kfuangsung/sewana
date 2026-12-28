# 0003: Resolved open decisions

Status: accepted (Phase 0, 2026-12-04). The design doc listed these as open; each takes its
suggested default unless noted.

| Decision | Resolution |
| --- | --- |
| License | **MIT OR Apache-2.0** (dual, the Rust convention). This replaces the doc's Apache-2.0 default at the owner's request. `LICENSE-MIT` and `LICENSE-APACHE` at the root. |
| GPUI distribution | `gpui-kit` 0.12.0, see ADR 0002. |
| Component base | `gpui-component` (via `gpui-kit`). |
| Transports in v0.1 | HTTP/SSE and stdio. Both are implemented early, because stdio was cheap once the protocol was settled. |
| Library or app first | Library first. `sewana-ui` never depends on `sewana-transport`; `sewana-app` is the reference consumer. |
| OS priority if one lags | Linux first, Windows as preview. macOS was dropped on 2026-12-28: it is no longer built or tested. |
| Remote agent auth | One bearer token per connection (`Authorization: Bearer`). Served by `sewana serve --token` / `SEWANA_TOKEN`. |
| Python floor | **3.11**, not the doc's 3.10. pydantic-ai-slim 2.x, deepagents 0.7 and llama-index-protocols-ag-ui 0.7 all require 3.11; CI tests 3.11 to 3.13. |
| Name reservation | Not done automatically. Publishing placeholders on crates.io and PyPI and creating the GitHub repo are outward-facing, so the owner does them. |

## Protocol choices made while recording the goldens

- LangGraph: `emit_raw_events=False` (RAW events can be megabytes), `emit_interrupt_outcome=True`
  (AG-UI 1.0 interrupts and `resume[]`), `subagent_visibility="attributed"` (SUBAGENT_* events).
- Deep Agents 0.7 dropped `write_todos` from its defaults; the subagents scenario adds
  `TodoListMiddleware` so the plan view has data.
- PydanticAI 2.x: `AGUIAdapter.run_stream()`. Approval-gated tools end the run with an interrupt
  outcome, and the resume payload must validate as `{"approved": true}` (deny by default).
