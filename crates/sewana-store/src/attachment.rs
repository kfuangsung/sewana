//! Files sent with a message.
//!
//! Agents get images and PDFs as AG-UI media parts, and text files as text, because most models
//! refuse text documents. Agents often echo the conversation back, several times a run, so the log
//! keeps each file once: [`Media::shrink`] replaces the echoes with a short reference, and
//! [`Media::restore`] puts the content back in state that goes to the agent.

use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sewana_core::{Event, Message, ToolContent, UserContent};

/// The most one message can carry, over all its files. Chats are sent whole with every message,
/// and web services commonly refuse requests over about 30 MB.
pub const MAX_MESSAGE_BYTES: usize = 10 * 1024 * 1024;
/// Text goes into the model's context as is, so it is limited much earlier.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
/// Echoes shorter than this are not worth replacing.
const MIN_SHRINK: usize = 1024;
const REFERENCE: &str = "sewana-attachment:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub mime_type: String,
    #[serde(flatten)]
    content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Content {
    Text(Arc<str>),
    Base64(Arc<str>),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AttachmentError {
    #[error("only images (PNG, JPEG, GIF, WebP), PDFs and text files can be attached")]
    Unsupported,
    #[error("the file is empty")]
    Empty,
    #[error("text files can be up to {} KB", MAX_TEXT_BYTES / 1024)]
    TextTooLarge,
    #[error("a message can carry up to {} MB of files", MAX_MESSAGE_BYTES / 1024 / 1024)]
    TooLarge,
}

impl Attachment {
    /// Recognise a file by its content; the name is only a label.
    pub fn new(name: &str, bytes: &[u8]) -> Result<Self, AttachmentError> {
        if bytes.is_empty() {
            return Err(AttachmentError::Empty);
        }
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(AttachmentError::TooLarge);
        }
        let (mime_type, content) = match media_type(bytes) {
            Some(mime) => (mime, Content::Base64(BASE64.encode(bytes).into())),
            None => {
                let text = std::str::from_utf8(bytes).map_err(|_| AttachmentError::Unsupported)?;
                if text.contains('\0') {
                    return Err(AttachmentError::Unsupported);
                }
                if text.len() > MAX_TEXT_BYTES {
                    return Err(AttachmentError::TextTooLarge);
                }
                ("text/plain", Content::Text(text.trim_start_matches('\u{feff}').into()))
            }
        };
        Ok(Attachment { name: clean_name(name), mime_type: mime_type.into(), content })
    }

    /// Tells files apart cheaply: the same for clones, as long as one of them exists.
    pub fn key(&self) -> usize {
        let (Content::Text(data) | Content::Base64(data)) = &self.content;
        data.as_ptr() as usize
    }

    pub fn is_image(&self) -> bool {
        self.mime_type.starts_with("image/")
    }

    /// The file's size in bytes.
    pub fn size(&self) -> usize {
        match &self.content {
            Content::Text(text) => text.len(),
            Content::Base64(data) => {
                (data.len() / 4 * 3).saturating_sub(data.bytes().rev().take_while(|b| *b == b'=').count())
            }
        }
    }

    /// The file itself, or `None` if a chat from elsewhere holds broken data.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match &self.content {
            Content::Text(text) => Some(text.as_bytes().to_vec()),
            Content::Base64(data) => BASE64.decode(data.as_bytes()).ok(),
        }
    }

    /// The string that carries the content in a message, and so in every echo of it.
    fn wire(&self) -> Arc<str> {
        match &self.content {
            Content::Text(text) => format!("<file name=\"{}\">\n{text}\n</file>", self.name).into(),
            Content::Base64(data) => data.clone(),
        }
    }

    /// The AG-UI content part an agent receives.
    pub fn to_part(&self) -> Value {
        match &self.content {
            Content::Text(_) => json!({"type": "text", "text": &*self.wire()}),
            Content::Base64(data) => json!({
                "type": if self.is_image() { "image" } else { "document" },
                "source": {"type": "data", "value": &**data, "mimeType": self.mime_type},
                "metadata": {"filename": self.name},
            }),
        }
    }

    /// The file in a content part, if the part holds one we could have sent.
    fn from_part(part: &Value) -> Option<Self> {
        let source = part.get("source").filter(|s| s["type"] == "data")?;
        let name = part["metadata"]["filename"].as_str().or_else(|| part["type"].as_str())?;
        let bytes = BASE64.decode(source["value"].as_str()?).ok()?;
        Attachment::new(name, &bytes).ok().filter(|a| matches!(a.content, Content::Base64(_)))
    }
}

/// What the user sends: text, files or both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserInput {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

impl UserInput {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

impl From<String> for UserInput {
    fn from(text: String) -> Self {
        UserInput { text, attachments: Vec::new() }
    }
}

impl From<&str> for UserInput {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

/// A user message's content as agents get it.
pub(crate) fn user_content(text: &str, attachments: &[Attachment]) -> UserContent {
    if attachments.is_empty() {
        return UserContent::Text(text.to_string());
    }
    let typed = (!text.is_empty()).then(|| json!({"type": "text", "text": text}));
    UserContent::Parts(typed.into_iter().chain(attachments.iter().map(Attachment::to_part)).collect())
}

/// Tell what the user typed from their files in an agent's copy of message `id`. `known` are the
/// files we sent with it; none if the message did not come from here.
pub(crate) fn read_user_content(id: &str, content: &UserContent, known: &[Attachment]) -> UserInput {
    match content {
        UserContent::Parts(parts) if known.is_empty() => UserInput {
            text: content.text(),
            attachments: parts.iter().filter_map(Attachment::from_part).collect(),
        },
        UserContent::Parts(parts) => {
            let files: Vec<(Arc<str>, String)> =
                known.iter().enumerate().map(|(n, a)| (a.wire(), reference(id, n))).collect();
            let typed: Vec<&str> = parts
                .iter()
                .filter(|p| p["type"] == "text")
                .filter_map(|p| p["text"].as_str())
                .filter(|text| !files.iter().any(|(wire, short)| *text == &**wire || text == short))
                .collect();
            UserInput { text: typed.join("\n"), attachments: known.to_vec() }
        }
        UserContent::Text(text) => {
            // Agents may join the parts into one text.
            let mut typed = text.as_str();
            for (n, file) in known.iter().enumerate().rev() {
                let rest = typed.strip_suffix(&*file.wire()).or(typed.strip_suffix(&*reference(id, n)));
                typed = rest.map_or(typed, |rest| rest.strip_suffix('\n').unwrap_or(rest));
            }
            UserInput { text: typed.to_string(), attachments: known.to_vec() }
        }
    }
}

fn reference(message_id: &str, n: usize) -> String {
    format!("{REFERENCE}{message_id}/{n}")
}

/// The files of a chat, to recognise them in what agents send back.
#[derive(Debug, Clone, Default)]
pub struct Media(Vec<(String, Arc<str>)>);

impl Media {
    pub(crate) fn new<'a>(messages: impl Iterator<Item = (&'a str, &'a [Attachment])>) -> Self {
        let files = messages.flat_map(|(id, files)| {
            files.iter().enumerate().map(move |(n, file)| (reference(id, n), file.wire()))
        });
        Media(files.filter(|(_, wire)| wire.len() >= MIN_SHRINK).collect())
    }

    /// Replace the files in an event with references to them.
    pub fn shrink(&self, event: &mut Event) {
        if self.0.is_empty() {
            return;
        }
        // The file may follow a prefix, as in `data:image/png;base64,…`.
        let shrink = |text: &mut String| {
            if let Some((short, wire)) = self.0.iter().find(|(_, wire)| text.ends_with(&**wire)) {
                text.truncate(text.len() - wire.len());
                text.push_str(short);
            }
        };
        match event {
            Event::StateSnapshot(e) => each_string(&mut e.snapshot, &shrink),
            Event::StateDelta(e) => e.delta.iter_mut().for_each(|op| each_string(op, &shrink)),
            Event::Raw(e) => each_string(&mut e.event, &shrink),
            Event::Custom(e) => each_string(&mut e.value, &shrink),
            Event::MessagesSnapshot(e) => {
                for message in &mut e.messages {
                    match message {
                        Message::User(m) => match &mut m.content {
                            UserContent::Text(text) => shrink(text),
                            UserContent::Parts(parts) => {
                                parts.iter_mut().for_each(|part| each_string(part, &shrink))
                            }
                        },
                        Message::Tool(m) => match &mut m.content {
                            ToolContent::Text(text) => shrink(text),
                            ToolContent::Parts(parts) => {
                                parts.iter_mut().for_each(|part| each_string(part, &shrink))
                            }
                        },
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Put the files back where [`Media::shrink`] took them out.
    pub fn restore(&self, value: &mut Value) {
        if self.0.is_empty() {
            return;
        }
        each_string(value, &|text: &mut String| {
            if let Some((short, wire)) = self.0.iter().find(|(short, _)| text.ends_with(short.as_str())) {
                text.truncate(text.len() - short.len());
                text.push_str(wire);
            }
        });
    }
}

fn each_string(value: &mut Value, change: &impl Fn(&mut String)) {
    match value {
        Value::String(text) => change(text),
        Value::Array(items) => items.iter_mut().for_each(|v| each_string(v, change)),
        Value::Object(map) => map.values_mut().for_each(|v| each_string(v, change)),
        _ => {}
    }
}

fn media_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'%', b'P', b'D', b'F', b'-', ..] => Some("application/pdf"),
        _ => None,
    }
}

/// The name goes into the text the model reads: keep it on one line and inside its quotes.
fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '"' | '<' | '>') { '\'' } else { c })
        .take(120)
        .collect();
    if name.trim().is_empty() { "file".into() } else { name }
}
