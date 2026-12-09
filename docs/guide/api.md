# API reference

## Rust crates (docs.rs)

| Crate | What it is |
| --- | --- |
| [`sewana-core`](https://docs.rs/sewana-core) | AG-UI 1.0 types (serde) and JSON Patch state deltas. No async, no GPUI. |
| [`sewana-transport`](https://docs.rs/sewana-transport) | HTTP/SSE and stdio clients on a private Tokio runtime. |
| [`sewana-store`](https://docs.rs/sewana-store) | The reducer from events to a thread model, capability detection, SQLite persistence. |
| [`sewana-ui`](https://docs.rs/sewana-ui) | The GPUI components; see [Embedding the components](embedding.md). |

`sewana-app` is the desktop app and has no library API.

## Python package

The [Python API reference](python/sewana.html) covers `serve`, `adapt`, the adapter for each
framework (the options `adapt` passes through), the HTTP and stdio transports, and the
`sewana.testing` helpers (scripted models and the stream recorder). It is generated from the
docstrings of the released package.
