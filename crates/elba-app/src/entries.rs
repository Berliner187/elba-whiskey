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

/// The tags the user typed, without the reserved one.
pub fn user_tags(tags: &[String]) -> Vec<String> {
    tags.iter().filter(|t| *t != FAV_TAG).cloned().collect()
}

/// `work, mail #bank` -> `["work", "mail", "bank"]`. Commas and spaces separate, a leading `#`
/// is dropped, repeats (ignoring case) and the reserved tag are removed.
pub fn parse_tags(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let t = raw.trim().trim_start_matches('#');
        if t.is_empty() || t == FAV_TAG || out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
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
}
