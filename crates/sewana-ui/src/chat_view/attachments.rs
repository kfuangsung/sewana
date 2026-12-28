//! Files in the chat: adding them to a message (button, paste, drop) and showing them.

use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    AnyElement, AsyncApp, ClickEvent, ClipboardEntry, ClipboardItem, Context, IntoElement, ObjectFit,
    ParentElement, PathPromptOptions, RenderImage, SharedString, Styled, StyledImage, WeakEntity,
    assets::IconName as MoreIcons,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, img,
    prelude::FluentBuilder,
    px,
};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use sewana_store::{Attachment, AttachmentError, ChatMessage, MAX_MESSAGE_BYTES};

use super::ChatView;

/// The longest side of a thumbnail, in pixels: twice what is shown, for sharp screens.
const THUMBNAIL: u32 = 640;
const MAX_WIDTH: f32 = 320.;
const HEIGHT: f32 = 160.;

/// A picture as the chat shows it, made once in the background.
pub(super) struct Picture {
    /// Holds on to the file: its key is an address, which must not be reused.
    _file: Attachment,
    /// `None` while loading, and for good if the picture is broken.
    thumbnail: Option<Arc<RenderImage>>,
}

impl ChatView {
    /// Offer to attach files. Off by default: it is for apps that send the
    /// [attachments](sewana_store::UserInput::attachments) of a [`ChatEvent::Send`](super::ChatEvent).
    pub fn set_attachable(&mut self, attachable: bool, cx: &mut Context<Self>) {
        self.attachable = attachable;
        cx.notify();
    }

    /// The files waiting to be sent with the next message.
    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }

    /// Read files and add them to the next message. Files that can't be sent are reported.
    pub fn attach_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let read = paths.into_iter().map(|path| (label(&path), move || read_file(&path)));
        self.attach(read.collect(), cx);
    }

    fn attach<R>(&mut self, files: Vec<(String, R)>, cx: &mut Context<Self>)
    where
        R: FnOnce() -> Result<Attachment, String> + Send + 'static,
    {
        if !self.attachable || files.is_empty() {
            return;
        }
        self.attach_error = None;
        self.reading += 1;
        cx.notify();
        let reading = cx
            .background_executor()
            .spawn(async move { files.into_iter().map(|(name, read)| (name, read())).collect::<Vec<_>>() });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let files = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.reading -= 1;
                for (name, result) in files {
                    let used: usize = this.attachments.iter().map(Attachment::size).sum();
                    match result {
                        Ok(file) if used + file.size() <= MAX_MESSAGE_BYTES => this.attachments.push(file),
                        Ok(_) => this.attach_error = Some(problem(&name, AttachmentError::TooLarge)),
                        Err(error) => this.attach_error = Some(problem(&name, error)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(paths))) => this.attach_files(paths, cx),
                Ok(Err(error)) => {
                    this.attach_error = Some(format!("Could not open the file dialog: {error}").into());
                    cx.notify();
                }
                _ => {} // closed without choosing
            });
        })
        .detach();
    }

    /// Attach what was copied, if it is files or a picture. Returns whether it was.
    pub(super) fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        if !self.attachable {
            return false;
        }
        let paths: Vec<PathBuf> = item
            .entries
            .iter()
            .filter_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
                _ => None,
            })
            .flatten()
            .collect();
        if !paths.is_empty() {
            self.attach_files(paths, cx);
            return true;
        }
        // Spreadsheets and documents copy a picture along with the text: the text is meant.
        let text = |e: &ClipboardEntry| matches!(e, ClipboardEntry::String(s) if !s.text().trim().is_empty());
        if item.entries.iter().any(text) {
            return false;
        }
        let pictures: Vec<_> = item
            .entries
            .iter()
            .filter_map(|entry| match entry {
                ClipboardEntry::Image(image) if !image.bytes.is_empty() => {
                    let name = format!("Pasted image.{}", image.format.extension());
                    let (file, bytes) = (name.clone(), image.bytes.clone());
                    Some((name, move || recognise(&file, &bytes)))
                }
                _ => None,
            })
            .collect();
        let any = !pictures.is_empty();
        self.attach(pictures, cx);
        any
    }

    /// The files of a sent message.
    pub(super) fn render_sent_files(
        &mut self,
        message: &ChatMessage,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if message.attachments.is_empty() {
            return None;
        }
        let files: Vec<AnyElement> = message
            .attachments
            .iter()
            .map(|file| {
                if file.is_image() { self.render_picture(file, cx) } else { self.render_file(file, None, cx) }
            })
            .collect();
        let row = h_flex().max_w(px(620.)).flex_wrap().items_end().justify_end().gap_2().children(files);
        Some(row.into_any_element())
    }

    /// The files waiting in the composer, each with a button to remove it.
    pub(super) fn render_waiting_files(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.attachments.is_empty() {
            return None;
        }
        let files: Vec<AnyElement> = self
            .attachments
            .clone()
            .iter()
            .enumerate()
            .map(|(n, file)| self.render_file(file, Some(n), cx))
            .collect();
        Some(h_flex().flex_wrap().gap_2().children(files).into_any_element())
    }

    pub(super) fn render_attach_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (color, hint) = match &self.attach_error {
            _ if !self.connected => (theme.muted_foreground, "Connect to an agent to start".into()),
            Some(error) => (theme.danger, error.clone()),
            None if self.reading > 0 => (theme.muted_foreground, "Reading…".into()),
            None => (theme.muted_foreground, SharedString::default()),
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .when(self.attachable && self.connected, |el| {
                el.child(
                    Button::new("attach")
                        .small()
                        .ghost()
                        .icon(MoreIcons::Paperclip)
                        .tooltip("Attach images, PDFs or text files")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_files(cx))),
                )
            })
            .child(div().flex_1().min_w_0().text_xs().text_color(color).child(hint))
            .into_any_element()
    }

    fn render_file(
        &mut self,
        file: &Attachment,
        waiting: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let small = if file.is_image() { self.thumbnail(file, cx) } else { None };
        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .max_w(px(280.))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_xs()
            .map(|el| match small {
                Some(picture) => {
                    el.child(img(picture).size(px(28.)).flex_none().rounded_sm().object_fit(ObjectFit::Cover))
                }
                None if file.is_image() => el.child(MoreIcons::Image),
                None => el.child(MoreIcons::FileText),
            })
            .child(div().min_w_0().truncate().child(SharedString::from(file.name.clone())))
            .child(div().flex_none().text_color(theme.muted_foreground).child(size_label(file.size())))
            .when_some(waiting, |el, n| {
                el.child(
                    Button::new(SharedString::from(format!("remove-attachment-{n}")))
                        .xsmall()
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip("Remove")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if n < this.attachments.len() {
                                this.attachments.remove(n);
                            }
                            this.attach_error = None;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn render_picture(&mut self, file: &Attachment, cx: &mut Context<Self>) -> AnyElement {
        let Some(picture) = self.thumbnail(file, cx) else {
            return self.render_file(file, None, cx);
        };
        let size = picture.size(0);
        let (width, height) = (size.width.0.max(1) as f32, size.height.0.max(1) as f32);
        // Never larger than the picture itself; the row's height is the same for any other shape.
        let scale = (HEIGHT / height).min(MAX_WIDTH / width).min(1.);
        img(picture)
            .w(px((width * scale).max(24.)))
            .h(px((height * scale).max(24.)))
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    }

    /// The small version of a picture, once it is ready.
    fn thumbnail(&mut self, file: &Attachment, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let key = file.key();
        if let Some(picture) = self.pictures.get(&key) {
            return picture.thumbnail.clone();
        }
        self.pictures.insert(key, Picture { _file: file.clone(), thumbnail: None });
        let source = file.clone();
        let made = cx.background_executor().spawn(async move { make_thumbnail(&source.bytes()?) });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Some(made) = made.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(picture) = this.pictures.get_mut(&key) else { return };
                picture.thumbnail = Some(Arc::new(made));
                let thread = &this.model.read(cx).thread;
                let owner = thread.messages.iter().find(|m| m.attachments.iter().any(|a| a.key() == key));
                match owner.map(|m| m.id.clone()) {
                    Some(id) => this.remeasure_message(&id, cx), // it is taller than the label
                    None => cx.notify(),
                }
            });
        })
        .detach();
        None
    }

    /// Forget the pictures that are no longer in the chat or the composer.
    pub(super) fn drop_old_pictures(&mut self, cx: &mut Context<Self>) {
        let messages = &self.model.read(cx).thread.messages;
        let used: Vec<usize> = messages
            .iter()
            .flat_map(|m| &m.attachments)
            .chain(&self.attachments)
            .map(Attachment::key)
            .collect();
        self.pictures.retain(|key, _| used.contains(key));
    }
}

fn label(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn problem(name: &str, error: impl std::fmt::Display) -> SharedString {
    format!("{name}: {error}.").into()
}

fn read_file(path: &Path) -> Result<Attachment, String> {
    let info = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !info.is_file() {
        return Err("only files can be attached".into()); // not folders, nor pipes that never end
    }
    if info.len() > MAX_MESSAGE_BYTES as u64 {
        return Err(AttachmentError::TooLarge.to_string());
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    file.take(MAX_MESSAGE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    recognise(&label(path), &bytes)
}

/// Make an attachment, turning picture formats that models don't know into PNG.
fn recognise(name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    let result = Attachment::new(name, bytes);
    if result == Err(AttachmentError::Unsupported)
        && let Ok(ImageFormat::Bmp | ImageFormat::Tiff) = image::guess_format(bytes)
        && let Some(picture) = decode(bytes)
    {
        let mut png = Vec::new();
        if picture.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).is_ok() {
            let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
            return Attachment::new(&format!("{stem}.png"), &png).map_err(|e| e.to_string());
        }
    }
    result.map_err(|e| e.to_string())
}

/// Decode a picture the right way up (phones store photos sideways and say so).
fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?; // refuses pictures that need too much memory
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    Some(picture)
}

fn make_thumbnail(bytes: &[u8]) -> Option<RenderImage> {
    let picture = decode(bytes)?;
    let small = if picture.width().max(picture.height()) > THUMBNAIL {
        picture.thumbnail(THUMBNAIL, THUMBNAIL)
    } else {
        picture
    };
    let mut pixels = small.into_rgba8();
    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2)); // GPUI wants BGRA
    Some(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn size_label(bytes: usize) -> SharedString {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::new_rgb8(width, height).write_to(&mut Cursor::new(&mut bytes), format).expect("encode");
        bytes
    }

    #[test]
    fn formats_models_do_not_know_become_png() {
        for format in [ImageFormat::Bmp, ImageFormat::Tiff] {
            let file = recognise("shot.bmp", &encoded(4, 3, format)).expect("converted");
            assert_eq!((file.name.as_str(), file.mime_type.as_str()), ("shot.png", "image/png"));
        }
        assert!(recognise("a.docx", b"PK\x03\x04\xff\xfe").expect_err("refused").contains("only images"));
    }

    #[test]
    fn thumbnails_are_small_and_broken_pictures_are_refused() {
        let made = make_thumbnail(&encoded(2000, 1000, ImageFormat::Jpeg)).expect("thumbnail");
        assert_eq!((made.size(0).width.0, made.size(0).height.0), (640, 320));
        assert!(make_thumbnail(b"\x89PNG\r\n\x1a\nnot really").is_none());
    }

    #[test]
    fn folders_and_missing_files_are_refused() {
        assert!(read_file(&std::env::temp_dir()).expect_err("folder").contains("only files"));
        assert!(read_file(Path::new("/no/such/file")).is_err());
    }
}
