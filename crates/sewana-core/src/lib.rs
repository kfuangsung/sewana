//! # sewana-core
//!
//! AG-UI 1.0 protocol types: [`Event`], [`Message`], [`RunAgentInput`], and JSON Patch
//! support for `STATE_DELTA`. Pure data: no async runtime, no GPUI, no I/O, so it can be
//! reused by any Rust AG-UI client and tested headless.
//!
//! ```
//! use sewana_core::Event;
//!
//! let event = Event::from_json(r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"m1","delta":"Hi"}"#).unwrap();
//! assert_eq!(event.type_name(), "TEXT_MESSAGE_CONTENT");
//! ```

pub mod events;
pub mod input;
pub mod messages;
pub mod state_patch;

pub use events::*;
pub use input::{Context, ResumeEntry, RunAgentInput, Tool};
pub use messages::{
    ActivityMessage, AssistantMessage, FunctionCall, Message, MessageExtra, ReasoningMessage, TextMessage,
    ToolCall, ToolContent, ToolMessage, UserContent, UserMessage,
};
pub use state_patch::{PatchError, apply_patch};

/// The AG-UI protocol version this crate implements.
pub const PROTOCOL_VERSION: &str = "1.0";
