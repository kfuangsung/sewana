# 0004: Markdown rendering reuses GPUI Kit's TextView

**Decision.** Messages render with `gpui_component::text::TextView` backed by a
`TextViewState` per message part, not a hand-rolled pulldown-cmark renderer.

**Why.** `TextViewState::set_text` appends when the new text extends the old and reparses
only the tail block on a background task, which is exactly the doc's "re-parse only the
tail block" requirement, and it brings tables, code highlighting and selection.

**Consequence.** One very long message is still one layout. `sewana-ui` therefore splits
assistant messages into list rows at block boundaries outside code fences (at least 1,200
bytes per part; boundaries never move as text streams). With that, the 10k-token perf gate
holds a flat ~1 ms per frame instead of growing to ~20 ms.
