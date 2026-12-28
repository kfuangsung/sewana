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

## Agent info

`GET /info`, and the `sewana.ready` line of an agent the app launches, say who the agent is:
`name`, `framework`, `protocolVersion`, `sewana` (the package's version) and, if it has any,
`branding` with `logo` (a `data:` URL), `accent` (`#rrggbb`) and `welcome`. This is a Sewana
extension; the app works without it.

## Resumable runs

`sewana serve` and the app add one extension to plain AG-UI over HTTP: a run survives a
dropped connection. Other clients and servers never notice it.

1. The app sends `Sewana-Resumable: 1` with its `POST`. The answer carries a `Sewana-Run: <id>`
   header, and every event has a number (`id: 1`, `id: 2`, …).
2. If the connection drops, the app reconnects with `GET {url}/runs/<id>` and
   `Last-Event-ID: <number>`, and gets every event after that one. It tries for about a minute.
3. **Stop** sends `DELETE {url}/runs/<id>`. So does quitting the app.

The server keeps a run for 2 minutes after its last connection ends, then stops it if it is
still going. It keeps the last 16 MB of events of each run, in memory: a restarted server, or a
second instance behind the same URL, does not know the run (`404`).

Without the header, hanging up cancels the run, as AG-UI clients expect. Every quiet stream gets
a keep-alive comment every 15 seconds.
