use elba_app::import::*;

fn table(s: &str) -> Table {
    parse_csv(s).unwrap()
}

fn run(csv: &str) -> (Format, Extracted) {
    let t = table(csv);
    let f = detect(&t.header);
    let m = mapping_for(f, &t.header);
    (f, extract(&t, &m))
}

#[test]
fn csv_quotes_newlines_delimiters_and_bom() {
    let t = table("\u{feff}a,b,c\r\n\"x, y\",\"he said \"\"hi\"\"\",\"line1\nline2\"\r\n\r\n1,,3");
    assert_eq!(t.header, ["a", "b", "c"]);
    assert_eq!(t.rows.len(), 2);
    assert_eq!(t.rows[0], ["x, y", "he said \"hi\"", "line1\nline2"]);
    assert_eq!(t.rows[1], ["1", "", "3"]);
    assert_eq!(table("a;b\n1;2").rows[0], ["1", "2"]);
    assert_eq!(table("a\tb\n1\t2").rows[0], ["1", "2"]);
    assert_eq!(table("a,b\r1,2\r3,4").rows.len(), 2, "old Mac line ends");
    assert_eq!(table("a,b\n\"\",2").rows[0], ["", "2"], "an empty quoted cell is a cell");
}

#[test]
fn bad_csv_is_refused() {
    assert_eq!(parse_csv("a,b\n\"never closed,1").err(), Some(Error::Malformed("a quote is never closed")));
    assert!(parse_csv("").is_err());
    assert!(decode_text(&[0xff, 0xff, 0xff]).is_err());
    assert!(decode_text(&vec![b'a'; MAX_BYTES + 1]).is_err());
    let wide = (0..MAX_COLS + 1).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    assert!(parse_csv(&wide).is_err());
}

#[test]
fn utf16_from_excel_and_cyrillic() {
    let mut b = vec![0xFF, 0xFE];
    for u in "name,password\r\nПочта,пароль1\r\n".encode_utf16() {
        b.extend(u.to_le_bytes());
    }
    let text = decode_text(&b).unwrap();
    let (f, ex) = run(&text);
    assert_eq!(f, Format::Generic);
    assert_eq!(ex.candidates[0].cred.service, "Почта");
    assert_eq!(&*ex.candidates[0].cred.password, "пароль1");
}

#[test]
fn bitwarden() {
    let (f, ex) = run("folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,1,login,GitHub,\"a note\",,0,https://github.com,me,hunter2,otpauth://totp/GitHub:me?secret=JBSWY3DPEHPK3PXP&issuer=GitHub\n,0,note,Secret note,text,,0,,,,\n");
    assert_eq!(f, Format::Bitwarden);
    assert_eq!((ex.candidates.len(), ex.skipped), (1, 1));
    let c = &ex.candidates[0].cred;
    assert_eq!((c.service.as_str(), c.login.as_str(), &*c.password, c.url.as_str(), c.notes.as_str()), ("GitHub", "me", "hunter2", "https://github.com", "a note"));
    assert!(c.totp.is_some());
}

#[test]
fn onepassword_and_apple_share_a_shape() {
    let (f, ex) = run("Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\nYandex,https://yandex.com,u,p1,JBSWY3DPEHPK3PXP,0,0,,hi\n");
    assert_eq!(f, Format::OnePassword);
    assert_eq!(ex.candidates[0].cred.service, "Yandex");
    assert!(ex.candidates[0].cred.totp.is_some(), "a bare base32 secret is accepted");
    let (f, ex) = run("Title,URL,Username,Password,Notes,OTPAuth\nApple,https://apple.com,a@b.c,pw,,\n");
    assert_eq!(f, Format::Apple);
    assert_eq!(ex.candidates.len(), 1);
}

#[test]
fn lastpass_skips_secure_notes() {
    let (f, ex) = run("url,username,password,totp,extra,name,grouping,fav\nhttps://a.com,u,p,,note,A,work,0\nhttp://sn,,,,secret,Note,,0\n");
    assert_eq!(f, Format::LastPass);
    assert_eq!((ex.candidates.len(), ex.skipped), (1, 1));
}

#[test]
fn keepass_both_flavours() {
    let (f, ex) = run("\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Last Modified\"\n\"Root\",\"Mail\",\"me\",\"pw\",\"https://m.com\",\"n\",\"\",\"2021-03-04T10:00:00Z\"\n");
    assert_eq!(f, Format::KeePass);
    let c = &ex.candidates[0].cred;
    assert_eq!(c.fields[0].name, CHANGED_FIELD);
    assert_eq!(c.fields[0].value, "2021-03-04");
    let (f, ex) = run("\"Account\",\"Login Name\",\"Password\",\"Web Site\",\"Comments\"\n\"Bank\",\"me\",\"pw\",\"https://b.com\",\"\"\n");
    assert_eq!(f, Format::KeePass);
    assert_eq!(ex.candidates[0].cred.service, "Bank");
}

#[test]
fn proton_dashlane_firefox_chrome() {
    let (f, ex) = run("name,url,email,username,password,note,totp,createTime,modifyTime,vault\nP,https://p.me,e@p.me,,pw,,,1600000000,1700000000,Personal\n");
    assert_eq!(f, Format::ProtonPass);
    assert_eq!(ex.candidates[0].cred.login, "e@p.me", "the e-mail stands in for an empty username");
    assert_eq!(ex.candidates[0].cred.fields[0].value, "2023-11-14");

    let (f, ex) = run("username,username2,username3,title,password,note,url,category,otpSecret\nme,,,Dash,pw,n,https://d.com,Login,JBSWY3DPEHPK3PXP\n");
    assert_eq!(f, Format::Dashlane);
    assert!(ex.candidates[0].cred.totp.is_some());

    let (f, ex) = run("url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\nhttps://www.example.org/login,me,pw,,https://www.example.org,{g},1,1,1609459200000\n");
    assert_eq!(f, Format::Firefox);
    assert_eq!(ex.candidates[0].cred.service, "example.org", "no title: the host is used");
    assert_eq!(ex.candidates[0].cred.fields[0].value, "2021-01-01");

    let (f, ex) = run("name,url,username,password,note\nSite,https://s.com,u,p,\n");
    assert_eq!(f, Format::Chrome);
    assert_eq!(ex.candidates.len(), 1);
}

#[test]
fn generic_csv_maps_by_hand() {
    let t = table("Konto;Zugang;Geheim\nBank;me;pw");
    assert_eq!(detect(&t.header), Format::Generic);
    let m = Mapping { service: Some(0), login: Some(1), password: Some(2), ..Default::default() };
    let ex = extract(&t, &m);
    assert_eq!(ex.candidates[0].cred.service, "Bank");
    assert_eq!(&*ex.candidates[0].cred.password, "pw");
}

#[test]
fn empty_and_useless_rows_are_skipped_and_bad_totp_is_counted() {
    let (_, ex) = run("name,url,username,password\n,,,\nOnly,,,\nGood,https://g.com,u,p\n");
    assert_eq!(ex.candidates.len(), 1, "a row with no password and no login is dropped");
    let (_, ex) = run("name,username,password,totp\nA,u,p,not-a-secret!!\n");
    assert_eq!((ex.candidates.len(), ex.totp_bad), (1, 1));
}

#[test]
fn duplicates_are_marked_against_the_vault_and_the_file() {
    let (_, mut ex) = run("name,url,username,password\nGitHub,,Me,1\ngithub,,me,2\nOther,,x,3\n");
    mark_duplicates(&mut ex.candidates, &[("GITHUB".into(), "ME".into())]);
    assert_eq!(ex.candidates[0].dup, Dup::InVault);
    assert_eq!(ex.candidates[1].dup, Dup::InVault);
    assert_eq!(ex.candidates[2].dup, Dup::No);
    let (_, mut ex) = run("name,url,username,password\nA,,u,1\nA,,u,2\n");
    mark_duplicates(&mut ex.candidates, &[]);
    assert_eq!((ex.candidates[0].dup, ex.candidates[1].dup), (Dup::No, Dup::InFile));
}

#[test]
fn dates() {
    assert_eq!(parse_date("1700000000"), Some(1_700_000_000));
    assert_eq!(parse_date("1700000000000"), Some(1_700_000_000));
    assert_eq!(parse_date("2023-11-14T22:13:20Z"), Some(1_700_000_000));
    assert_eq!(parse_date("2023-11-14"), Some(1_699_920_000));
    assert_eq!(parse_date("2023-11-14 22:13"), Some(1_699_999_980));
    assert_eq!(parse_date("2023-03-19T10:23:46.013Z"), Some(1_679_221_426));
    assert_eq!(parse_date("2023-11-15T01:13:20+03:00"), Some(1_700_000_000));
    assert_eq!(parse_date("2023-11-14T25:00:00Z"), None);
    assert_eq!(parse_date("tomorrow"), None);
    assert_eq!(parse_date("2023-13-40"), None);
    assert_eq!(date_string(0), "1970-01-01");
    assert_eq!(date_string(1_709_164_800), "2024-02-29");
}

/// Garbage in, no panic out: random bytes and random structured CSV, plus a hostile-size check.
#[test]
fn fuzz_the_parser() {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let alphabet: Vec<char> = "ab1 ,;\t\"\"\"\r\n\n\u{feff}\u{43f}\\'".chars().collect();
    for _ in 0..4000 {
        let n = (next() % 200) as usize;
        let s: String = (0..n).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
        if let Ok(t) = parse_csv(&s) {
            let f = detect(&t.header);
            let m = mapping_for(f, &t.header);
            let _ = extract(&t, &m);
        }
        let bytes: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        if let Ok(text) = decode_text(&bytes) {
            let _ = parse_csv(&text);
        }
    }
    let huge_cell = format!("a\n\"{}\"", "x".repeat(MAX_CELL + 1));
    assert!(parse_csv(&huge_cell).is_err());
    let many = format!("a\n{}", "1\n".repeat(MAX_ROWS + 5));
    assert!(parse_csv(&many).is_err());
}

const BW_JSON: &str = r#"{
  "encrypted": false,
  "folders": [{"id": "f1", "name": "Work stuff"}],
  "items": [
    {"id":"1","folderId":"f1","type":1,"name":"GitHub","notes":"nä","favorite":true,
     "fields":[{"name":"pin","value":"1234","type":0}],
     "login":{"uris":[{"match":null,"uri":"https://github.com"}],"username":"me","password":"p\"w","totp":null},
     "creationDate":"2023-03-19T10:23:46.013Z","revisionDate":"2023-09-30T20:27:15.716Z"},
    {"id":"2","folderId":null,"type":2,"name":"A secure note","notes":"secret","login":null},
    {"id":"3","type":1,"name":"Old","login":{"username":"u","password":"x"},"deletedDate":"2024-01-01T00:00:00.000Z"},
    {"id":"4","type":1,"name":"Plain","login":{"username":"u2","password":"y"}}
  ]
}"#;

#[test]
fn bitwarden_json_gives_folders_and_the_original_dates_and_skips_notes_and_trash() {
    let t = parse_any(BW_JSON).unwrap();
    assert_eq!(detect(&t.header), Format::Bitwarden);
    let ex = extract(&t, &mapping_for(Format::Bitwarden, &t.header));
    assert_eq!((ex.candidates.len(), ex.skipped), (2, 2));
    let gh = &ex.candidates[0];
    assert_eq!((gh.cred.service.as_str(), gh.cred.login.as_str(), gh.cred.url.as_str()), ("GitHub", "me", "https://github.com"));
    assert_eq!(&*gh.cred.password, "p\"w");
    assert_eq!(gh.folder_tag.as_deref(), Some("Work-stuff"));
    assert_eq!(gh.times(), Some((1_679_221_426, 1_696_105_635)));
    // No dates in the file: nothing is invented here.
    assert_eq!(ex.candidates[1].times(), None);
}

#[test]
fn bitwarden_json_refuses_encrypted_exports_garbage_and_deep_nesting() {
    assert!(parse_any(r#"{"encrypted": true, "data": "x"}"#).is_err());
    assert!(parse_any("{\"items\": [").is_err());
    assert!(parse_any("{\"items\": [] } trailing").is_err());
    assert!(parse_any(r#"{"foo": 1}"#).is_err());
    let deep = format!("{}1{}", "[".repeat(100), "]".repeat(100));
    assert!(parse_any(&format!("{{\"items\": {deep}}}")).is_err());
    // A lone surrogate is not text.
    assert!(parse_any(r#"{"items":[{"name":"\ud800"}]}"#).is_err());
}

#[test]
fn csv_dates_become_the_entry_dates_when_the_file_has_them() {
    let ff = "url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\nhttps://a.com,u,p,,,{g},1700000000000,0,1700086400000\n";
    let t = parse_csv(ff).unwrap();
    let ex = extract(&t, &mapping_for(detect(&t.header), &t.header));
    assert_eq!(ex.candidates[0].times(), Some((1_700_000_000, 1_700_086_400)));
    // Bitwarden's CSV has no dates at all.
    let bw = "folder,favorite,type,name,notes,fields,reprompt,archivedDate,login_uri,login_username,login_password,login_totp\n,,login,N,,,0,,https://x.io,u,p,\n";
    let t = parse_csv(bw).unwrap();
    assert_eq!(detect(&t.header), Format::Bitwarden);
    let ex = extract(&t, &mapping_for(Format::Bitwarden, &t.header));
    assert_eq!((ex.candidates.len(), ex.candidates[0].times()), (1, None));
}

#[test]
fn json_reader_survives_mangled_input() {
    // Deterministic pseudo-random damage to a good file: it may be refused, never panic or hang.
    let base = BW_JSON.as_bytes().to_vec();
    let mut x: u64 = 0x9E3779B97F4A7C15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..3000 {
        let mut b = base.clone();
        for _ in 0..(1 + next() % 6) {
            if b.len() < 2 {
                break;
            }
            let i = (next() % b.len() as u64) as usize;
            match next() % 3 {
                0 => b[i] = (next() % 256) as u8,
                1 => {
                    b.remove(i);
                }
                _ => b.truncate(i.max(1)),
            }
        }
        if let Ok(s) = String::from_utf8(b) {
            let _ = parse_any(&s);
        }
    }
}
