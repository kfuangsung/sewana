//! # sewana-store
//!
//! The thread model behind Sewana's UI. [`Thread::apply`] is a pure reducer from AG-UI
//! events to messages, tool calls, runs, steps, subagents and shared state; it never
//! panics on a bad stream and records protocol problems as [`Issue`]s. [`Store`] keeps
//! threads in SQLite as replayable logs. No GPUI, no async.
//!
//! ```
//! use sewana_core::Event;
//! use sewana_store::Thread;
//!
//! let mut thread = Thread::new("t1");
//! thread.add_user_message("u1", "Hi");
//! for line in [
//!     r#"{"type":"RUN_STARTED","threadId":"t1","runId":"r1"}"#,
//!     r#"{"type":"TEXT_MESSAGE_START","messageId":"m1","role":"assistant"}"#,
//!     r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"m1","delta":"Hello!"}"#,
//!     r#"{"type":"TEXT_MESSAGE_END","messageId":"m1"}"#,
//!     r#"{"type":"RUN_FINISHED","threadId":"t1","runId":"r1"}"#,
//! ] {
//!     thread.apply(&Event::from_json(line).unwrap());
//! }
//! assert_eq!(thread.message("m1").unwrap().content, "Hello!");
//! assert!(!thread.is_running());
//! ```

pub mod attachment;
pub mod capabilities;
pub mod persist;
pub mod recording;
pub mod reducer;
pub mod thread;
pub mod transcript;

pub use attachment::{Attachment, AttachmentError, MAX_MESSAGE_BYTES, Media, UserInput};
pub use capabilities::Capabilities;
pub use persist::{LogEntry, PersistError, Store, ThreadSummary, Variants};
pub use recording::{Recording, RecordingError, TimedEntry};
pub use reducer::Change;
pub use thread::{
    ChatMessage, Issue, Role, RunState, RunStatus, Stamp, StepState, SubagentState, SubagentStatus, Thread,
    ToolCallState, ToolCallStatus,
};
