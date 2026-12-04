# Protocol support

Sewana implements the AG-UI 1.0 client side in `sewana-core` (types) and `sewana-store`
(a pure reducer from events to a thread):

- Runs and steps, including `RUN_FINISHED.outcome` (success, interrupt, cancelled).
- Text messages (start/content/end and chunks), reasoning, activities.
- Tool calls (start/args/end/chunks/results), including re-announced calls and
  pending client tools.
- State snapshots and JSON Patch deltas (applied atomically), messages snapshots.
- Subagent events, nested under the tool call that spawned them.
- `resume[]` for interrupts; `RAW` and `CUSTOM` are kept; unknown event types are kept
  verbatim and never break a stream.

Malformed or out-of-order events become recorded issues, not crashes. The conformance
suite replays golden streams recorded from each framework's real adapter; see the
[capability matrix](capabilities.md) for what each one emits.
