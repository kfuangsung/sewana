# Embedding the components

`sewana-ui` is a GPUI component library. It renders a `sewana_store::Thread` and reports
what the user did. It never opens a connection, so you choose the transport.

- `ThreadModel` owns the thread. `apply_batch` applies AG-UI events and notifies the
  views once per batch, so apply events in batches (one per frame or channel drain).
- `ChatView` emits `ChatEvent::Send`, `Cancel` and `Answer { interrupt_id, approved }`.
- `SidePanel` shows the Plan, Files, Agents, State and Timeline tabs for the same model.
- `ToolRenderers::register` replaces a tool card's body. Return `None` to fall back to
  the generic arguments and result view.

The full example below is compiled in CI. Run it with
`cargo run -p sewana-ui --example embed`:

```rust
{{#include ../../crates/sewana-ui/examples/embed.rs}}
```
