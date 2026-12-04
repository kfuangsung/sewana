# sewana-ui

GPUI components for agent UIs: `ChatView`, streaming-markdown `MessageBubble`, `Composer`,
`ToolCallCard` with approve/reject, `StatePanel`, `TodoPanel`, `FilesPanel`, `SubagentTree`,
`RunTimeline`, and a registry for custom per-tool renderers. Renders a `sewana_store::Thread`; brings
no networking of its own, so any GPUI app can embed it. Part of
[Sewana](https://github.com/kfuangsung/sewana).
