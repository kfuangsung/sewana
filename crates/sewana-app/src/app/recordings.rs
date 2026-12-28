//! Export a chat to a file, open one, and play a chat back.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::{AsyncApp, Context, PathPromptOptions, Task, WeakEntity};
use sewana_store::{LogEntry, Recording, TimedEntry, UserInput};

use super::{Workspace, new_id, now_ms};

/// Bigger files are refused before reading them.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Replays shorten the waits, so a slow tool does not make for a long pause.
const LONGEST_WAIT_MS: u64 = 1_000;
/// Between events with no times, as from `sewana tail`.
const DEFAULT_WAIT_MS: u64 = 25;

pub(super) struct Replay {
    /// The whole chat, to put back afterwards.
    log: Vec<TimedEntry>,
    _task: Task<()>,
}

/// How long to wait before each entry.
fn waits(log: &[TimedEntry]) -> Vec<Duration> {
    let mut last = None;
    log.iter()
        .map(|(_, at)| {
            let wait = match (last, at) {
                (Some(last), Some(at)) => at.saturating_sub(last).min(LONGEST_WAIT_MS),
                (None, Some(_)) => 0,
                (_, None) => DEFAULT_WAIT_MS,
            };
            last = at.or(last);
            Duration::from_millis(wait)
        })
        .collect()
}

fn read(path: &Path) -> anyhow::Result<Recording> {
    let size = std::fs::metadata(path)?.len();
    anyhow::ensure!(size <= MAX_BYTES, "it is larger than {} MB", MAX_BYTES / 1024 / 1024);
    Ok(Recording::parse(&std::fs::read_to_string(path)?)?)
}

/// `Research canals…` → `research-canals.sewana.jsonl`
fn file_name(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut name: String = words.join("-").chars().take(40).collect();
    name.truncate(name.trim_end_matches('-').len());
    format!("{}.sewana.jsonl", if name.is_empty() { "chat" } else { &name })
}

impl Workspace {
    pub(super) fn export_chat(&mut self, cx: &mut Context<Self>) {
        let title = self.chat_title();
        let entries = self.model.read(cx).log().to_vec();
        let home = std::env::home_dir().unwrap_or_default();
        let downloads = home.join("Downloads");
        let folder = if downloads.is_dir() { downloads } else { home };
        let name = file_name(title.as_deref().unwrap_or_default());
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => {
                    let target = path.clone();
                    let written = cx.background_executor().spawn(async move {
                        std::fs::write(&target, Recording { title, entries }.to_jsonl()?)?;
                        anyhow::Ok(())
                    });
                    written.await.map(|()| path)
                }
                Ok(Err(err)) => Err(err),
                _ => return, // closed without choosing
            };
            let _ = this.update(cx, |ws, cx| {
                ws.notice = Some(match result {
                    Ok(path) => (format!("Exported to {}", path.display()).into(), false),
                    Err(err) => (format!("Could not export the chat: {err}").into(), true),
                });
                ws.notice_is_reachability = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_chat(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let path = match chosen.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(err)) => {
                    let _ = this.update(cx, |ws, cx| ws.notify_error(format!("{err}"), cx));
                    None
                }
                _ => None,
            };
            if let (Some(path), Some(this)) = (path, this.upgrade()) {
                this.update(cx, |ws, cx| ws.open_recording(path, cx));
            }
        })
        .detach();
    }

    /// Add the chat in the file at `path` to the history, and show it.
    pub fn open_recording(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let reading = cx.background_executor().spawn(async move { read(&path) });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = reading.await;
            let _ = this.update(cx, |ws, cx| {
                if let Err(err) = result.and_then(|recording| ws.add_recording(recording, cx)) {
                    ws.notify_error(format!("Could not open {file}: {err}"), cx);
                }
            });
        })
        .detach();
    }

    fn add_recording(&mut self, recording: Recording, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(connection) = &self.connection else { anyhow::bail!("add or pick an agent first") };
        let Some(store) = self.store.clone() else { anyhow::bail!("the chat history is off") };
        let (id, now) = (new_id("thread"), now_ms());
        // The list sorts by time: a file must not claim to be from the future.
        let entries: Vec<TimedEntry> =
            recording.entries.into_iter().map(|(entry, at)| (entry, at.map(|at| at.min(now)))).collect();
        store.borrow().create_thread(&id, None, &connection.id, now)?;
        let added = store.borrow_mut().append(&id, &entries);
        if let Err(err) = added {
            let _ = store.borrow().delete_thread(&id);
            return Err(err.into());
        }
        self.open_thread(&id, cx);
        let title = recording.title.or_else(|| self.model.read(cx).thread.derived_title());
        store.borrow().rename_thread(&id, title.as_deref().unwrap_or("Opened chat"))?;
        self.notice = None;
        self.refresh_threads();
        self.update_header(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn start_replay(&mut self, cx: &mut Context<Self>) {
        if self.model.read(cx).thread.is_running() {
            return;
        }
        let log = self.model.read(cx).log().to_vec();
        let id = self.model.read(cx).thread.id.clone();
        self.answers.clear();
        self.model.update(cx, |model, cx| model.load(&id, Vec::new(), cx));
        let playing = log.clone();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let waits = waits(&playing);
            let mut entries = playing.into_iter().zip(waits).peekable();
            while let Some((entry, wait)) = entries.next() {
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                // What arrived together is shown together.
                let mut batch = vec![entry];
                while let Some((entry, _)) = entries.next_if(|(_, wait)| wait.is_zero()) {
                    batch.push(entry);
                }
                if this.update(cx, |ws, cx| ws.replay_batch(batch, cx)).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |ws, cx| {
                ws.replay = None;
                cx.notify();
            });
        });
        self.replay = Some(Replay { log, _task: task });
        cx.notify();
    }

    fn replay_batch(&mut self, batch: Vec<TimedEntry>, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            let mut events = Vec::new();
            for (entry, at) in batch {
                match entry {
                    LogEntry::Event { event } => events.push((event, at)),
                    LogEntry::User { id, text, attachments } => {
                        model.apply_batch(&std::mem::take(&mut events), cx);
                        model.add_user_message(id, UserInput { text, attachments }, at, cx);
                    }
                }
            }
            model.apply_batch(&events, cx);
        });
    }

    /// Show the whole chat again. Returns whether one was being replayed.
    pub(super) fn stop_replay(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(replay) = self.replay.take() else { return false };
        let id = self.model.read(cx).thread.id.clone();
        self.model.update(cx, |model, cx| model.load(&id, replay.log, cx));
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe_everywhere() {
        assert_eq!(
            file_name("Research Bangkok's canals & more…"),
            "research-bangkok-s-canals-more.sewana.jsonl"
        );
        assert_eq!(file_name("../../etc/passwd"), "etc-passwd.sewana.jsonl");
        assert!(file_name("สวัสดี").ends_with(".sewana.jsonl"));
        assert_eq!(file_name("?!"), "chat.sewana.jsonl");
    }

    #[test]
    fn waits_are_shortened_and_never_negative() {
        let entry = || LogEntry::user("u", "t");
        let log: Vec<TimedEntry> =
            [Some(5_000), Some(5_040), Some(65_000), Some(1), None].map(|at| (entry(), at)).into();
        let ms: Vec<u128> = waits(&log).iter().map(Duration::as_millis).collect();
        assert_eq!(ms, [0, 40, 1_000, 0, 25]);
    }
}
