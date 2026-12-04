use elba_app::audit::*;
use elba_app::import::CHANGED_FIELD;
use elba_core::items::{Credential, CustomField};
use elba_core::ItemId;

fn id(n: u8) -> ItemId {
    n as ItemId
}

fn cred(pw: &str) -> Credential {
    Credential::new("x", "u", pw, "", "")
}

/// A service of its own, so that entries are not taken for one account.
fn named(name: &str, pw: &str) -> Credential {
    Credential::new(name, "u", pw, "", "")
}

#[test]
fn strength_orders_passwords_sensibly() {
    for weak in ["password", "Password1", "123456", "qwerty123", "пароль", "aaaaaaaaaaaa", "abcdefgh", "qwertyuiop", "Ab1!", "hunter2"] {
        assert!(strength_bits(weak) < WEAK_BITS, "{weak} should be weak: {}", strength_bits(weak));
    }
    for strong in ["k9#Vz!q2Lm8@Xr4T", "correct horse battery staple", "Tr0ub4dor&3-wl7Qp", "vV7$kP2mQz9w"] {
        assert!(strength_bits(strong) >= WEAK_BITS, "{strong} should pass: {}", strength_bits(strong));
    }
    assert!(strength_bits("") == 0.0);
}

#[test]
fn the_report_finds_weak_repeated_and_old_without_leaking_passwords() {
    let now = 1_800_000_000i64;
    let year = 86_400 * 365;
    let mut kept = cred("k9#Vz!q2Lm8@Xr4T");
    kept.service = "Imported".into();
    kept.fields.push(CustomField { name: CHANGED_FIELD.into(), value: "2019-01-01".into(), hidden: false });
    let entries = vec![
        (id(1), "Mail".to_string(), now - 10, named("Mail", "k9#Vz!q2Lm8@Xr4T")),
        (id(2), "Bank".to_string(), now - 10, named("Bank", "123456")),
        (id(3), "Shop".to_string(), now - 10, named("Shop", "Tr0ub4dor&3-wl7Qp")),
        (id(4), "Forum".to_string(), now - 10, named("Forum", "Tr0ub4dor&3-wl7Qp")),
        (id(5), "Old site".to_string(), now - 3 * year, named("Old site", "vV7$kP2mQz9w")),
        (id(6), "Imported".to_string(), now - 10, kept),
        (id(7), "TOTP only".to_string(), now - 5 * year, named("TOTP only", "")),
    ];
    let r = audit(&entries, now);
    assert_eq!(r.checked, 6, "an entry without a password is not checked");
    assert_eq!(r.weak.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Bank"]);
    // Mail and Imported share a password; Shop and Forum share another.
    let mut groups: Vec<Vec<&str>> = r.repeated.iter().map(|g| g.members.iter().map(|m| m.1.as_str()).collect()).collect();
    groups.sort();
    assert_eq!(groups, vec![vec!["Forum", "Shop"], vec!["Imported", "Mail"]]);
    let old: Vec<&str> = r.old.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(old, ["Imported", "Old site"], "the oldest first; the kept import date counts");
    let text = format!("{r:?}");
    assert!(!text.contains("123456") && !text.contains("Tr0ub4dor"), "no password in the report");
    assert_eq!(r.problems(), 1 + 4 + 2);
}

#[test]
fn one_account_saved_twice_is_a_duplicate_not_a_repeated_password() {
    let now = 1_800_000_000i64;
    let acc = |name: &str, login: &str, url: &str, pw: &str| Credential::new(name, login, pw, url, "");
    let pw = "k9#Vz!q2Lm8@Xr4T";
    let entries = vec![
        (id(1), "Google".to_string(), now - 500, acc("Google", "me@gmail.com", "https://google.com", pw)),
        (id(2), "Google login".to_string(), now - 100, acc("Google login", "ME@gmail.com", "https://www.google.com/login", pw)),
        // Another login on the same site with another password: neither.
        (id(3), "Google work".to_string(), now - 10, acc("Google work", "me@corp.io", "google.com/a", "Tr0ub4dor&3-wl7Qp")),
        // The same password elsewhere: repeated, with the pair above counting once.
        (id(4), "Forum".to_string(), now - 10, acc("Forum", "me", "https://forum.example", pw)),
        // Same site, same login, other password: not a duplicate.
        (id(5), "Shop".to_string(), now - 10, acc("Shop", "me", "https://shop.example", "vV7$kP2mQz9w")),
        (id(6), "Shop old".to_string(), now - 10, acc("Shop old", "me", "https://shop.example/old", "Zq8!mN4#xT2wLp9")),
    ];
    let r = audit(&entries, now);
    assert_eq!(r.duplicates.len(), 1);
    let names: Vec<&str> = r.duplicates[0].members.iter().map(|m| m.1.as_str()).collect();
    assert_eq!(names, ["Google login", "Google"], "the newest first");
    // The password is shared by Google (two entries, one account) and Forum.
    assert_eq!(r.repeated.len(), 1);
    assert_eq!(r.repeated[0].members.len(), 3);
    // A pair that is only duplicates is not also "repeated".
    let only = vec![entries[0].clone(), entries[1].clone()];
    let r = audit(&only, now);
    assert_eq!(r.duplicates.len(), 1);
    assert!(r.repeated.is_empty());
    assert_eq!(r.problems(), 2);
}
