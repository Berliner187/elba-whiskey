//! RFC 6238 vectors, links, Google exports and QR pictures.
//! Expected values were computed independently with Python's hmac and `qrcode`.
use elba_app::totp::{self, Error};
use elba_app::{qr, totp::parse_base32};
use elba_core::items::Totp;

const TIMES: [u64; 6] = [59, 1_111_111_109, 1_111_111_111, 1_234_567_890, 2_000_000_000, 20_000_000_000];

fn t(secret: &[u8], algorithm: u8, digits: u8) -> Totp {
    Totp { secret: secret.to_vec(), digits, period: 30, algorithm }
}

#[test]
fn rfc6238_vectors_for_all_three_hashes() {
    let cases: [(&[u8], u8, [&str; 6]); 3] = [
        (b"12345678901234567890", 0, ["94287082", "07081804", "14050471", "89005924", "69279037", "65353130"]),
        (b"12345678901234567890123456789012", 1, ["46119246", "68084774", "67062674", "91819424", "90698825", "77737706"]),
        (
            b"1234567890123456789012345678901234567890123456789012345678901234",
            2,
            ["90693936", "25091201", "99943326", "93441116", "38618901", "47863826"],
        ),
    ];
    for (secret, algo, want) in cases {
        let totp = t(secret, algo, 8);
        for (time, w) in TIMES.iter().zip(want) {
            assert_eq!(totp::code(&totp, *time), w, "algo {algo} at {time}");
        }
    }
}

#[test]
fn six_digits_keep_leading_zeros_and_period_is_respected() {
    let totp = t(b"12345678901234567890", 0, 6);
    assert_eq!(totp::code(&totp, 1_111_111_109), "081804");
    // Same step -> same code; next step -> different.
    assert_eq!(totp::code(&totp, 60), totp::code(&totp, 89));
    assert_ne!(totp::code(&totp, 89), totp::code(&totp, 90));
    let mut p60 = totp.clone();
    p60.period = 60;
    assert_eq!(totp::code(&p60, 0), totp::code(&p60, 59));
    assert_eq!(totp::seconds_left(&totp, 60), 30);
    assert_eq!(totp::seconds_left(&totp, 89), 1);
    assert_eq!(totp::seconds_left(&p60, 61), 59);
}

#[test]
fn codes_are_grouped_for_reading() {
    assert_eq!(totp::grouped("123456"), "123 456");
    assert_eq!(totp::grouped("1234567"), "1234 567");
    assert_eq!(totp::grouped("12345678"), "1234 5678");
}

#[test]
fn base32_is_lenient_but_strict_about_letters() {
    let want = parse_base32("JBSWY3DPEHPK3PXP").unwrap();
    assert_eq!(want, b"Hello!\xde\xad\xbe\xef");
    assert_eq!(parse_base32("jbsw y3dp-ehpk 3pxp").unwrap(), want);
    assert_eq!(parse_base32("JBSWY3DPEHPK3PXP====").unwrap(), want);
    assert_eq!(parse_base32("JBSWY3DP1HPK3PXP"), Err(Error::BadSecret)); // '1' is not base32
    assert_eq!(parse_base32(""), Err(Error::BadSecret));
    assert_eq!(parse_base32(&"A".repeat(400)), Err(Error::BadSecret)); // too long
}

#[test]
fn otpauth_link_is_read_with_all_parameters() {
    let p = totp::parse_otpauth(
        "otpauth://TOTP/Acme%20Co:john%40acme.com?secret=jbswy3dpehpk3pxp&issuer=Acme%20Co&algorithm=sha256&digits=8&period=60",
    )
    .unwrap();
    assert_eq!((p.issuer.as_str(), p.account.as_str()), ("Acme Co", "john@acme.com"));
    assert_eq!((p.totp.algorithm, p.totp.digits, p.totp.period), (1, 8, 60));
    assert_eq!(p.title(), "Acme Co");
}

#[test]
fn otpauth_defaults_and_label_without_issuer() {
    let p = totp::parse_otpauth("otpauth://totp/bob?secret=JBSWY3DPEHPK3PXP").unwrap();
    assert_eq!((p.issuer.as_str(), p.account.as_str()), ("", "bob"));
    assert_eq!((p.totp.algorithm, p.totp.digits, p.totp.period), (0, 6, 30));
    assert_eq!(p.title(), "bob");
    // Issuer taken from the label when the parameter is missing; parameter wins when both exist.
    let p = totp::parse_otpauth("otpauth://totp/Old:bob?secret=JBSWY3DPEHPK3PXP&issuer=New").unwrap();
    assert_eq!(p.issuer, "New");
}

#[test]
fn bad_links_are_refused_without_echoing_the_secret() {
    let bad = |s: &str| totp::parse_otpauth(s).unwrap_err();
    assert_eq!(bad("https://example.com"), Error::NotOtp);
    assert_eq!(bad("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1"), Error::Unsupported);
    assert_eq!(bad("otpauth://totp/x"), Error::BadSecret);
    assert_eq!(bad("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=9"), Error::BadParam);
    assert_eq!(bad("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=0"), Error::BadParam);
    assert_eq!(bad("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5"), Error::BadParam);
    assert_eq!(bad(&format!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&pad={}", "a".repeat(20_000))), Error::TooBig);
    let shown = format!("{:?}", totp::parse_otpauth("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP").unwrap());
    assert!(!shown.contains("JBSW"));
    assert!(shown.contains("<hidden>"));
}

#[test]
fn parse_any_takes_links_and_bare_secrets_but_link_only_refuses_bare() {
    let one = totp::parse_any("  JBSW Y3DP EHPK 3PXP ").unwrap();
    assert_eq!(one.items.len(), 1);
    assert_eq!(totp::code(&one.items[0].totp, 1_700_000_000), "324550");
    assert_eq!(totp::parse_link("JBSWY3DPEHPK3PXP").unwrap_err(), Error::NotOtp);
    assert_eq!(totp::parse_any("   ").unwrap_err(), Error::Empty);
    assert_eq!(totp::parse_any("not a secret!").unwrap_err(), Error::BadSecret);
}

fn migration() -> String {
    // Built by tests/fixtures generator: two TOTP accounts and one HOTP that must be skipped.
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/migration.txt")).unwrap()
}

#[test]
fn google_export_gives_accounts_and_skips_counter_based_ones() {
    let got = totp::parse_migration(&migration()).unwrap();
    assert_eq!((got.items.len(), got.skipped), (2, 1));
    let (a, b) = (&got.items[0], &got.items[1]);
    assert_eq!((a.issuer.as_str(), a.account.as_str()), ("Example", "alice@example.com"));
    assert_eq!((a.totp.algorithm, a.totp.digits, a.totp.period), (0, 6, 30));
    assert_eq!((b.issuer.as_str(), b.account.as_str()), ("Work", "bob@work"));
    assert_eq!((b.totp.algorithm, b.totp.digits), (1, 8));
    assert_eq!(totp::code(&a.totp, 1_700_000_000), "921300");
    assert_eq!(totp::code(&b.totp, 1_700_000_000), "47769631");
}

#[test]
fn damaged_google_exports_are_errors_not_panics() {
    for s in [
        "otpauth-migration://offline",
        "otpauth-migration://offline?data=",
        "otpauth-migration://offline?data=%%%",
        "otpauth-migration://offline?data=CgQ", // cut in the middle of a field
        "otpauth-migration://offline?data=/////////w==",
    ] {
        assert!(totp::parse_migration(s).is_err(), "{s}");
    }
    // Every prefix of a real export must be refused or parsed, never panic.
    let full = migration();
    for n in 0..full.len() {
        if full.is_char_boundary(n) {
            let _ = totp::parse_migration(&full[..n]);
        }
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn qr_with_an_account_is_read_from_a_png() {
    let got = qr::import_png(&fixture("otpauth.png")).unwrap();
    assert_eq!(got.items.len(), 1);
    let p = &got.items[0];
    assert_eq!((p.issuer.as_str(), p.account.as_str()), ("Example", "alice@example.com"));
    assert_eq!(totp::code(&p.totp, 1_700_000_000), "324550");
}

#[test]
fn qr_with_a_google_export_is_read_from_a_png() {
    let got = qr::import_png(&fixture("migration.png")).unwrap();
    assert_eq!((got.items.len(), got.skipped), (2, 1));
}

#[test]
fn qr_is_found_inside_a_noisy_rgba_screenshot() {
    let got = qr::import_png(&fixture("screenshot.png")).unwrap();
    assert_eq!(got.items.len(), 1);
    assert_eq!(got.items[0].issuer, "Example");
}

#[test]
fn pictures_without_an_account_are_refused_clearly() {
    assert_eq!(qr::import_png(&fixture("not_otp.png")).unwrap_err(), Error::NotOtp);
    assert_eq!(qr::import_png(&fixture("blank.png")).unwrap_err(), Error::NoQr);
    assert_eq!(qr::import_png(b"this is not a png").unwrap_err(), Error::BadImage);
    assert_eq!(qr::import_png(&[]).unwrap_err(), Error::BadImage);
    // A truncated real file is an error, not a panic.
    let png = fixture("otpauth.png");
    assert!(qr::import_png(&png[..png.len() / 2]).is_err());
}

#[test]
fn huge_pictures_are_refused_before_decoding() {
    // A valid PNG header that claims 20000 x 20000 pixels.
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend_from_slice(&20_000u32.to_be_bytes());
    b.extend_from_slice(&20_000u32.to_be_bytes());
    b.extend_from_slice(&[8, 0, 0, 0, 0]);
    let crc = {
        // CRC-32 of "IHDR" + data
        let mut c = 0xffff_ffffu32;
        for byte in &b[12..] {
            c ^= u32::from(*byte);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
            }
        }
        !c
    };
    b.extend_from_slice(&crc.to_be_bytes());
    let err = qr::import_png(&b).unwrap_err();
    assert!(matches!(err, Error::TooBig | Error::BadImage), "{err:?}");
    assert_eq!(qr::import_png(&vec![0u8; qr::MAX_FILE + 1]).unwrap_err(), Error::TooBig);
}
