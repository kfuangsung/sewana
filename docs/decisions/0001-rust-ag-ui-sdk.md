# 0001: Own `sewana-core` instead of adopting a community Rust AG-UI SDK

Status: accepted (Phase 0, 2026-12-04)

## Options reviewed

| Crate | Version | Notes |
| --- | --- | --- |
| `ag-ui` | 1.0.0 (MIT) | Complete 1.0 types plus SSE client, axum server, protobuf, schemars. ~20,800 lines; pulls `jiff`, `getrandom`, `js-sys` for the client feature. |
| `agui-sdk` | 0.9.1 | Types plus client and server; pre-1.0. |
| Own crate | n/a | Types only, validated against goldens from the official Python SDK. |

## Decision

Write `sewana-core` ourselves (~900 lines): serde types for the AG-UI 1.0 event set,
messages, `RunAgentInput`, outcomes and interrupts, plus JSON Patch for `STATE_DELTA`.

- **Forward compatibility is a requirement.** `sewana-core` parses unknown event types into
  `Event::Unknown` and unknown outcome types into `RunOutcome::Other`, so a newer agent never
  breaks an older app. That policy has to live in the type layer.
- **No async or network code in the protocol crate.** Transport lives in `sewana-transport`
  on its own Tokio runtime; the community crates bundle client and server code into the types.
- **The official Python SDK is the source of truth.** Every golden event (recorded through the
  frameworks' official adapters with `ag-ui-protocol` 1.0.0) must round-trip byte-for-byte
  (`crates/sewana-core/tests/golden_roundtrip.rs`).

Revisit if `ag-ui` splits a types-only crate with the same forward-compatibility behaviour.
