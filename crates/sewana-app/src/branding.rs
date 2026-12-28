//! How agents look: checking what they send, and turning logos into small pictures.

use std::{io::Cursor, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use gpui_kit::{Image, ImageFormat, component::try_parse_color};
use image::{DynamicImage, ImageReader, Limits};
use sewana_transport::Branding;

/// Logos are kept at this size: sharp at every place they are shown, and small in the settings.
const LOGO_PIXELS: u32 = 128;
/// The largest logo file to choose, and the largest picture (either side) to open.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_PIXELS: u32 = 4096;
const MAX_WELCOME_CHARS: usize = 500;
const PNG_URL: &str = "data:image/png;base64,";

/// What can be used of a look that came from an agent. Slow for large logos.
pub fn checked(sent: Branding) -> Branding {
    let logo = sent.logo.and_then(|url| {
        let (kind, data) = url.split_once(";base64,")?;
        kind.starts_with("data:image/").then_some(())?;
        logo_from(&BASE64.decode(data).ok()?).ok()
    });
    let accent = sent.accent.filter(|a| a.len() == 7 && a.starts_with('#') && try_parse_color(a).is_ok());
    let welcome = sent.welcome.map(|text| text.trim().chars().take(MAX_WELCOME_CHARS).collect::<String>());
    Branding { logo, accent, welcome: welcome.filter(|text| !text.is_empty()) }
}

/// Make a logo, as a `data:` URL, from the bytes of a picture.
pub fn logo_from(bytes: &[u8]) -> Result<String, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    // A small file can claim to be a huge picture.
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PIXELS);
    limits.max_image_height = Some(MAX_PIXELS);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| e.to_string())?;
    let small = if picture.width().max(picture.height()) > LOGO_PIXELS {
        picture.thumbnail(LOGO_PIXELS, LOGO_PIXELS)
    } else {
        picture
    };
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(small.into_rgba8())
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(format!("{PNG_URL}{}", BASE64.encode(png)))
}

/// A logo made by [`logo_from`], ready to draw.
pub fn picture(logo: &str) -> Option<Arc<Image>> {
    let png = BASE64.decode(logo.strip_prefix(PNG_URL)?).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A picture as an agent would send it.
    pub fn sent_logo(width: u32, height: u32) -> String {
        let picture = image::RgbaImage::from_fn(width, height, |x, y| {
            let inside = (x * 2).abs_diff(width).pow(2) + (y * 2).abs_diff(height).pow(2) < width * height;
            if inside { image::Rgba([15, 118, 110, 255]) } else { image::Rgba([0, 0, 0, 0]) }
        });
        let mut png = Vec::new();
        picture.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).expect("png");
        format!("{PNG_URL}{}", BASE64.encode(png))
    }

    fn bytes(logo: &str) -> Vec<u8> {
        BASE64.decode(logo.strip_prefix(PNG_URL).expect("png")).expect("base64")
    }

    fn size(logo: &str) -> (u32, u32) {
        let picture = image::load_from_memory(&bytes(logo)).expect("picture");
        (picture.width(), picture.height())
    }

    #[test]
    fn logos_are_made_small() {
        let look = checked(Branding { logo: Some(sent_logo(600, 300)), ..Branding::default() });
        let logo = look.logo.expect("logo");
        assert_eq!(size(&logo), (128, 64));
        assert!(picture(&logo).is_some());
        assert_eq!(size(&logo_from(&bytes(&sent_logo(20, 20))).expect("logo")), (20, 20));
    }

    #[test]
    fn what_makes_no_sense_is_left_out() {
        for logo in
            ["https://example.com/logo.png", "data:image/png;base64,!!", "data:image/png;base64,aGVsbG8="]
        {
            let sent = Branding {
                logo: Some(logo.into()),
                accent: Some("teal-500".into()),
                welcome: Some(" ".into()),
            };
            assert!(checked(sent).is_empty(), "{logo}");
        }
        assert!(logo_from(&bytes(&sent_logo(5000, 2))).is_err(), "too wide");
        let long = Branding { welcome: Some("é".repeat(900)), ..Branding::default() };
        assert_eq!(checked(long).welcome.expect("text").chars().count(), 500);
    }
}
