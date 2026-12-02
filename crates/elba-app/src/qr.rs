//! Reading one-time-code QR codes from a PNG picture (for example a screenshot).
//!
//! Only PNG is read, with hard limits on size, so a hostile file cannot exhaust memory.
use std::io::Cursor;

use crate::totp::{self, Error, Imported};

/// Largest file read, in bytes.
pub const MAX_FILE: usize = 16 * 1024 * 1024;
/// Largest picture, in pixels (a 5K screenshot is about 14.7 million).
pub const MAX_PIXELS: u64 = 40_000_000;

struct Gray {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn decode_png(bytes: &[u8]) -> Result<Gray, Error> {
    if bytes.len() > MAX_FILE {
        return Err(Error::TooBig);
    }
    let limits = png::Limits { bytes: 192 * 1024 * 1024 };
    let mut dec = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|_| Error::BadImage)?;
    let (w, h) = reader.info().size();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(Error::TooBig);
    }
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or(Error::TooBig)?];
    let info = reader.next_frame(&mut buf).map_err(|_| Error::BadImage)?;
    let (w, h) = (info.width as usize, info.height as usize);

    // Alpha is laid over white, as a screenshot viewer would show it.
    let over_white = |v: u8, a: u8| ((u16::from(v) * u16::from(a) + 255 * (255 - u16::from(a))) / 255) as u8;
    let luma = |r: u8, g: u8, b: u8| ((u16::from(r) * 77 + u16::from(g) * 150 + u16::from(b) * 29) >> 8) as u8;
    let data = &buf[..info.buffer_size()];
    let px: Vec<u8> = match info.color_type {
        png::ColorType::Grayscale => data.to_vec(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|p| over_white(p[0], p[1])).collect(),
        png::ColorType::Rgb => data.chunks_exact(3).map(|p| luma(p[0], p[1], p[2])).collect(),
        png::ColorType::Rgba => data
            .chunks_exact(4)
            .map(|p| over_white(luma(p[0], p[1], p[2]), p[3]))
            .collect(),
        png::ColorType::Indexed => return Err(Error::BadImage),
    };
    if px.len() != w * h {
        return Err(Error::BadImage);
    }
    Ok(Gray { w, h, px })
}

/// Text of every QR code found in the picture.
pub fn scan_png(bytes: &[u8]) -> Result<Vec<String>, Error> {
    let g = decode_png(bytes)?;
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(g.w, g.h, |x, y| g.px[y * g.w + x]);
    let texts: Vec<String> = img
        .detect_grids()
        .iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
        .collect();
    if texts.is_empty() {
        Err(Error::NoQr)
    } else {
        Ok(texts)
    }
}

/// Accounts from every one-time-code QR in the picture. QR codes with other content are ignored.
pub fn import_png(bytes: &[u8]) -> Result<Imported, Error> {
    let mut all = Imported { items: Vec::new(), skipped: 0 };
    for text in scan_png(bytes)? {
        if let Ok(mut one) = totp::parse_link(&text) {
            all.items.append(&mut one.items);
            all.skipped += one.skipped;
        }
    }
    if all.items.is_empty() && all.skipped == 0 {
        return Err(Error::NotOtp);
    }
    Ok(all)
}
