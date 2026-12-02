use elba_app::view::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]));
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

#[test]
fn kinds_by_extension() {
    assert_eq!(kind_of("a.MD"), Kind::Markdown);
    assert_eq!(kind_of("shot.PNG"), Kind::Picture);
    assert_eq!(kind_of("main.rs"), Kind::Text);
    assert_eq!(kind_of("archive.zip"), Kind::Other);
    assert_eq!(kind_of("noext"), Kind::Other);
}

#[test]
fn small_picture_decodes_and_big_one_is_shrunk() {
    let p = decode_picture(&png(40, 20)).unwrap();
    assert_eq!((p.width, p.height, p.rgba.len()), (40, 20, 40 * 20 * 4));
    assert_eq!(&p.rgba[..4], &[10, 200, 30, 255]);
    let big = decode_picture(&png(5000, 1000)).unwrap();
    assert!(big.width <= FIT && big.height <= FIT);
    assert_eq!(big.original, (5000, 1000));
}

#[test]
fn hostile_pictures_are_refused() {
    assert!(decode_picture(b"not an image at all").is_err());
    let mut broken = png(50, 50);
    broken.truncate(broken.len() / 2);
    assert!(decode_picture(&broken).is_err());
    // header claims 12000 x 12000 = 144M pixels: refused without decoding
    let mut huge = png(8, 8);
    huge[16..20].copy_from_slice(&12000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&12000u32.to_be_bytes());
    assert!(decode_picture(&huge).is_err());
}

#[test]
fn text_must_be_utf8_without_nul() {
    assert_eq!(&*decode_text(b"a\r\nb").unwrap(), "a\nb");
    assert!(decode_text(b"a\0b").is_err());
    assert!(decode_text(&[0xff, 0xfe, 0x41]).is_err());
}
