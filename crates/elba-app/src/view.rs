//! What can be looked at inside Elba without writing anything to disk: plain text, Markdown
//! and pictures. The bytes come from the vault into memory; here they are checked and decoded
//! with hard limits, so a hostile or broken file is refused instead of eating the machine.
use std::io::Cursor;
use zeroize::Zeroizing;

/// Largest text file shown.
pub const MAX_TEXT: u64 = 4 * 1024 * 1024;
/// Largest picture file decoded.
pub const MAX_PICTURE: u64 = 32 * 1024 * 1024;
/// Most pixels in a picture (width x height) before it is refused.
pub const MAX_PIXELS: u64 = 40_000_000;
/// A picture is shrunk to fit this box before it is shown.
pub const FIT: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Markdown,
    Picture,
    /// Not something Elba shows; offer export or "open in another program" instead.
    Other,
}

/// What a file is, by its name.
pub fn kind_of(name: &str) -> Kind {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => Kind::Markdown,
        "png" | "jpg" | "jpeg" | "gif" | "webp" => Kind::Picture,
        "txt" | "log" | "csv" | "tsv" | "json" | "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "xml" | "html"
        | "css" | "js" | "ts" | "rs" | "py" | "sh" | "c" | "h" | "cpp" | "go" | "java" | "rb" | "sql" | "env" => {
            Kind::Text
        }
        _ => Kind::Other,
    }
}

/// The largest size worth reading into memory for this kind.
pub fn limit_for(kind: Kind) -> u64 {
    match kind {
        Kind::Text | Kind::Markdown => MAX_TEXT,
        Kind::Picture => MAX_PICTURE,
        Kind::Other => 0,
    }
}

/// A decoded picture: RGBA, 8 bits per channel.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Zeroizing<Vec<u8>>,
    /// Size of the original, before it was shrunk to fit.
    pub original: (u32, u32),
}

fn reader(bytes: &[u8]) -> Result<image::ImageReader<Cursor<&[u8]>>, String> {
    let mut r = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| "not a picture".to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(MAX_PIXELS * 4 + (64 << 20));
    r.limits(limits);
    Ok(r)
}

pub fn decode_picture(bytes: &[u8]) -> Result<Picture, String> {
    if bytes.len() as u64 > MAX_PICTURE {
        return Err("the picture file is too large".into());
    }
    // The size is known from the header alone: refuse before decoding anything.
    let (w, h) = reader(bytes)?.into_dimensions().map_err(|_| "not a picture Elba can read".to_string())?;
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(format!("the picture is too big ({w}x{h} pixels)"));
    }
    let img = reader(bytes)?.decode().map_err(|_| "the picture is damaged or not supported".to_string())?;
    let original = (img.width(), img.height());
    let img = if img.width() > FIT || img.height() > FIT { img.thumbnail(FIT, FIT) } else { img };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Picture { width, height, rgba: Zeroizing::new(rgba.into_raw()), original })
}

/// Text for the viewer: UTF-8 without NUL bytes.
pub fn decode_text(bytes: &[u8]) -> Result<Zeroizing<String>, String> {
    if bytes.contains(&0) {
        return Err("this looks like a binary file".into());
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Ok(Zeroizing::new(s.replace("\r\n", "\n"))),
        Err(_) => Err("this is not UTF-8 text".into()),
    }
}
