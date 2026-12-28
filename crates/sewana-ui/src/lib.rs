//! GPUI components for agent UIs, driven by `sewana-store`.
//!
//! - [`ChatView`]: virtualized conversation with streaming markdown, tool call cards with
//!   approvals, subagent blocks and the composer. It emits [`ChatEvent`]s; it never talks
//!   to a transport.
//! - [`SidePanel`]: plan, files, subagents, state, run timeline and raw events, each shown only
//!   once the agent feeds it.
//! - [`ToolRenderers`]: custom card bodies per tool name.

pub mod assets;
pub mod chat_view;
pub mod markdown;
pub mod model;
pub mod panels;
pub mod renderers;

pub use assets::Assets;
pub use chat_view::{ChatEvent, ChatView, DEFAULT_WELCOME, approval_payload};
pub use model::{Row, RowLayout, ThreadChanged, ThreadModel};
pub use panels::{PanelEvent, PanelTab, SidePanel, last_answer_label};
pub use renderers::{ToolRenderFn, ToolRenderers};
