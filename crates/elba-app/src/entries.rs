//! How password entries are listed, searched and tagged. Pure functions, no interface.
//!
//! The list the vault returns holds names and tags only (the passwords stay encrypted until
//! asked for), so "favorite" is mirrored into a reserved tag: it shows a star and sorts
//! first without opening every entry.
use elba_core::ItemInfo;

/// The reserved tag that marks a favorite. Never shown as an ordinary tag.
pub const FAV_TAG: &str = "\u{2605}";

pub fn is_favorite(tags: &[String]) -> bool {
    tags.iter().any(|t| t == FAV_TAG)
}

/// The reserved tag that marks a pinned note.
pub const PIN_TAG: &str = "\u{25B2}";

pub fn is_pinned(tags: &[String]) -> bool {
    tags.iter().any(|t| t == PIN_TAG)
}

fn reserved(t: &str) -> bool {
    t == FAV_TAG || t == PIN_TAG
}

/// The tags the user typed, without the reserved ones.
pub fn user_tags(tags: &[String]) -> Vec<String> {
    tags.iter().filter(|t| !reserved(t)).cloned().collect()
}

/// `work, mail #bank` -> `["work", "mail", "bank"]`. Commas and spaces separate, a leading `#`
/// is dropped, repeats (ignoring case) and the reserved tag are removed.
pub fn parse_tags(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let t = raw.trim().trim_start_matches('#');
        if t.is_empty() || reserved(t) || out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            continue;
        }
        out.push(t.to_string());
    }
    out
}

/// The tag list to store: the user's tags, plus the reserved one for a favorite.
pub fn compose_tags(user: &[String], favorite: bool) -> Vec<String> {
    let mut t = user_tags(user);
    if favorite {
        t.insert(0, FAV_TAG.to_string());
    }
    t
}

/// The tag list of a note: the user's tags, plus the reserved one when pinned.
pub fn compose_note_tags(user: &[String], pinned: bool) -> Vec<String> {
    let mut t = user_tags(user);
    if pinned {
        t.insert(0, PIN_TAG.to_string());
    }
    t
}

/// Every word of `query` must appear (ignoring case) in the name or in a tag.
/// An empty query matches everything.
pub fn matches(info: &ItemInfo, query: &str) -> bool {
    let name = info.name.to_lowercase();
    let tags: Vec<String> = user_tags(&info.tags).iter().map(|t| t.to_lowercase()).collect();
    query.split_whitespace().map(|w| w.trim_start_matches('#').to_lowercase()).all(|w| {
        w.is_empty() || name.contains(&w) || tags.iter().any(|t| t.contains(&w))
    })
}

/// Favorites first, then by name (ignoring case).
pub fn order(items: &mut [ItemInfo]) {
    items.sort_by(|a, b| {
        is_favorite(&b.tags)
            .cmp(&is_favorite(&a.tags))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Favourites first, then by the chosen key (dates: newest first; ties by name).
pub fn order_by(items: &mut [ItemInfo], sort: crate::settings::Sort) {
    use crate::settings::Sort;
    items.sort_by(|a, b| {
        let key = match sort {
            Sort::Name => std::cmp::Ordering::Equal,
            Sort::Changed => b.modified.cmp(&a.modified),
            Sort::Created => b.created.cmp(&a.created),
        };
        is_favorite(&b.tags)
            .cmp(&is_favorite(&a.tags))
            .then(key)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// The address to open in the browser for a stored URL: `http` or `https` only (a missing
/// scheme means https), no spaces or control characters, at most 2048 bytes.
pub fn web_url(raw: &str) -> Option<String> {
    let u = raw.trim();
    if u.is_empty() || u.len() > 2048 || u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(u.to_string());
    }
    // Something like `javascript:`, `file:` or `ssh://` is not a web address.
    let head: String = u.chars().take_while(|c| *c != '/' && *c != '?' && *c != '#').collect();
    if head.contains(':') && !head.rsplit(':').next().map_or(false, |p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if u.contains("://") || !head.contains('.') {
        return None;
    }
    Some(format!("https://{u}"))
}

/// Pinned notes first, then the most recently changed.
pub fn order_notes(items: &mut [ItemInfo]) {
    items.sort_by(|a, b| is_pinned(&b.tags).cmp(&is_pinned(&a.tags)).then_with(|| b.modified.cmp(&a.modified)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use elba_core::{ItemId, ItemKind};

    fn info(name: &str, tags: &[&str]) -> ItemInfo {
        ItemInfo {
            id: name.len() as ItemId,
            kind: ItemKind::Credential,
            name: name.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            created: 0,
            modified: 0,
            size: 0,
        }
    }

    #[test]
    fn tags_are_parsed_cleaned_and_never_contain_the_reserved_one() {
        assert_eq!(parse_tags("work, mail #bank ,, Work \u{2605}"), ["work", "mail", "bank"]);
        assert!(parse_tags("   ").is_empty());
    }

    #[test]
    fn favorite_is_mirrored_in_a_reserved_tag() {
        let t = compose_tags(&["work".into()], true);
        assert_eq!(t, [FAV_TAG, "work"]);
        assert!(is_favorite(&t));
        assert_eq!(user_tags(&t), ["work"]);
        assert!(!is_favorite(&compose_tags(&["work".into()], false)));
        assert_eq!(compose_tags(&t, true), [FAV_TAG, "work"], "no duplicate star");
    }

    #[test]
    fn search_finds_by_name_or_tag_in_any_case_and_script() {
        let a = info("GitHub", &["work", "dev"]);
        let b = info("\u{41f}\u{43e}\u{447}\u{442}\u{430}", &["\u{43b}\u{438}\u{447}\u{43d}\u{43e}\u{435}"]);
        assert!(matches(&a, "") && matches(&a, "git") && matches(&a, "HUB") && matches(&a, "#work"));
        assert!(matches(&a, "git dev") && !matches(&a, "git bank"));
        assert!(matches(&b, "\u{43f}\u{43e}\u{447}") && matches(&b, "\u{41b}\u{418}\u{427}"));
        assert!(!matches(&info("Bank", &[FAV_TAG]), "\u{2605}"), "the reserved tag is not searchable");
    }

    #[test]
    fn favorites_come_first_then_names() {
        let mut v = vec![info("zeta", &[]), info("Alpha", &[]), info("beta", &[FAV_TAG]), info("Omega", &[FAV_TAG])];
        order(&mut v);
        assert_eq!(v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["beta", "Omega", "Alpha", "zeta"]);
    }

    #[test]
    fn pinned_notes_come_first_then_the_newest() {
        let mut a = info("old", &[]);
        a.modified = 1;
        let mut b = info("new", &[]);
        b.modified = 9;
        let mut c = info("pinned old", &[PIN_TAG]);
        c.modified = 0;
        let mut v = vec![a, b, c];
        order_notes(&mut v);
        assert_eq!(v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["pinned old", "new", "old"]);
        let t = compose_note_tags(&["x".into(), PIN_TAG.into(), FAV_TAG.into()], true);
        assert_eq!(t, [PIN_TAG, "x"]);
        assert_eq!(user_tags(&t), ["x"]);
        assert_eq!(parse_tags("a \u{25B2} b"), ["a", "b"]);
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use crate::settings::Sort;
    use elba_core::{ItemInfo, ItemKind};

    fn it(id: u128, name: &str, created: i64, modified: i64, tags: &[&str]) -> ItemInfo {
        ItemInfo { id, kind: ItemKind::Credential, name: name.into(), tags: tags.iter().map(|t| t.to_string()).collect(), created, modified, size: 0 }
    }

    #[test]
    fn dates_newest_first_favourites_stay_on_top() {
        let mut v = vec![it(1, "b", 10, 50, &[]), it(2, "a", 30, 20, &[]), it(3, "c", 20, 90, &[]), it(4, "z", 1, 1, &[FAV_TAG])];
        order_by(&mut v, Sort::Changed);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), vec![4, 3, 1, 2]);
        order_by(&mut v, Sort::Created);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), vec![4, 2, 3, 1]);
        order_by(&mut v, Sort::Name);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), vec![4, 2, 1, 3]);
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert_eq!(web_url("https://coinkeeper.me/introduce-yourself#").as_deref(), Some("https://coinkeeper.me/introduce-yourself#"));
        assert_eq!(web_url("HTTP://a.io").as_deref(), Some("HTTP://a.io"));
        assert_eq!(web_url("coinkeeper.me").as_deref(), Some("https://coinkeeper.me"));
        assert_eq!(web_url("example.com:8080/x").as_deref(), Some("https://example.com:8080/x"));
        for bad in ["", "javascript:alert(1)", "file:///etc/passwd", "ssh://host", "ftp://a.b", "localhost", "a b.com", "https://a.com/\nx", "mailto:x@y.z", "-flag.com\u{0}"] {
            assert_eq!(web_url(bad), None, "{bad:?}");
        }
        assert_eq!(web_url(&format!("https://a.com/{}", "x".repeat(3000))), None);
    }
}
