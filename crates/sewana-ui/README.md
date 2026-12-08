# sewana-ui

GPUI components for agent UIs, driven by a `sewana_store::Thread`:

- `ChatView`: virtualized conversation with streaming markdown (incremental tail parsing;
  long answers split into block-aligned rows so frame cost stays flat), tool call cards
  with **Approve / Reject** for interrupts, nested subagent blocks, failure notices, and
  the composer. It emits `ChatEvent`s (`Send`, `Cancel`, `Answer`) and never touches a
  network, so any GPUI app can embed it.
- `SidePanel`: Plan (todos), Files, Agents (subagent tree), State and Timeline tabs. A tab
  appears only once the agent feeds it.
- `ToolRenderers`: custom card bodies per tool name (built in: `write_todos`,
  `write_file`, `edit_file`, `read_file`, `ls`, `task`).

Part of [Sewana](https://github.com/kfuangsung/sewana).
