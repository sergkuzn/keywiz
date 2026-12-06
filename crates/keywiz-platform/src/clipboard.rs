//! Clipboard via `arboard` (Windows natively; on GNOME Wayland through `XWayland`).
//!
//! Mutter has no data-control protocol, so `arboard`'s `wayland-data-control`
//! feature would only fall back to X11 anyway. The X11 clipboard works from a
//! windowless process and is synced with Wayland apps (Phase 0 spike).

use std::borrow::Cow;

use crate::{Clipboard, ClipboardContent, Error, Result};

pub struct SystemClipboard {
    inner: arboard::Clipboard,
}

impl SystemClipboard {
    pub fn new() -> Result<Self> {
        let inner = arboard::Clipboard::new().map_err(err)?;
        Ok(Self { inner })
    }
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(err)`
fn err(e: arboard::Error) -> Error {
    Error::Clipboard(e.to_string())
}

/// `Ok(None)` when the clipboard has no content of the requested kind.
fn available<T>(result: std::result::Result<T, arboard::Error>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(arboard::Error::ContentNotAvailable | arboard::Error::ConversionFailure) => Ok(None),
        Err(e) => Err(err(e)),
    }
}

impl Clipboard for SystemClipboard {
    fn get_text(&mut self) -> Result<Option<String>> {
        available(self.inner.get_text())
    }

    fn set_text(&mut self, text: &str) -> Result<()> {
        self.inner.set_text(text).map_err(err)
    }

    /// Richest kind first: files, image, HTML, then plain text.
    fn save(&mut self) -> Result<ClipboardContent> {
        if let Some(files) = available(self.inner.get().file_list())?.filter(|f| !f.is_empty()) {
            return Ok(ClipboardContent::Files(files));
        }
        if let Some(image) = available(self.inner.get_image())? {
            return Ok(ClipboardContent::Image {
                width: image.width,
                height: image.height,
                rgba: image.bytes.into_owned(),
            });
        }
        if let Some(html) = available(self.inner.get().html())? {
            let alt_text = self.get_text()?;
            return Ok(ClipboardContent::Html { html, alt_text });
        }
        Ok(self.get_text()?.map_or(ClipboardContent::Empty, ClipboardContent::Text))
    }

    fn restore(&mut self, content: &ClipboardContent) -> Result<()> {
        match content {
            ClipboardContent::Empty => self.inner.clear(),
            ClipboardContent::Text(text) => self.inner.set_text(text),
            ClipboardContent::Html { html, alt_text } => {
                self.inner.set_html(html.as_str(), alt_text.as_deref())
            }
            ClipboardContent::Image { width, height, rgba } => {
                self.inner.set_image(arboard::ImageData {
                    width: *width,
                    height: *height,
                    bytes: Cow::Borrowed(rgba),
                })
            }
            ClipboardContent::Files(files) => self.inner.set().file_list(files),
        }
        .map_err(err)
    }
}
