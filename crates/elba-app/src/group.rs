//! The password list as one site per row, and the list cut into segments. Pure functions: the
//! caller passes the entries already in display order, and the time.
//!
//! Nothing here changes the vault: `google.com` and `google.com/login` stay two entries; they
//! are only shown together. Joining them for real is the audit's "Merge" (with a question).
use crate::settings::Sort;
use elba_core::ItemId;

/// The site an entry belongs to: the host of its address without scheme, `www.`, port, path,
/// query and login part (`https://www.Google.com:443/login?x=1` -> `google.com`). Without an
/// address, the service name stands for it, lower-cased; a name that looks like a host
/// (`google.com`) is read as one.
pub fn site_key(url: &str, service: &str) -> String {
    let from_url = host_of(url);
    if !from_url.is_empty() {
        return from_url;
    }
    let name = service.trim();
    if !name.is_empty() && !name.contains(char::is_whitespace) && name.contains('.') {
        let h = host_of(name);
        if !h.is_empty() {
            return h;
        }
    }
    name.to_lowercase()
}

fn host_of(raw: &str) -> String {
    let mut s = raw.trim().to_lowercase();
    if let Some(i) = s.find("://") {
        s = s[i + 3..].to_string();
    }
    let end = s.find(|c| c == '/' || c == '?' || c == '#').unwrap_or(s.len());
    s.truncate(end);
    if let Some(i) = s.rfind('@') {
        s = s[i + 1..].to_string();
    }
    if let Some(i) = s.rfind(':') {
        if s[i + 1..].chars().all(|c| c.is_ascii_digit()) {
            s.truncate(i);
        }
    }
    let s = s.trim_matches('.');
    s.strip_prefix("www.").unwrap_or(s).to_string()
}

/// What the vault thread tells about an entry for the grouping (never the password).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub id: ItemId,
    pub key: String,
    pub login: String,
}

/// One entry as the list needs it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: ItemId,
    pub name: String,
    pub key: String,
    pub favorite: bool,
    pub created: i64,
    pub modified: i64,
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A segment title.
    Header(String),
    Single(ItemId),
    /// Several entries of one site, in display order.
    Group { key: String, members: Vec<ItemId> },
}

/// `entries` in display order. `group`: one row per site. `segments`: titles in between
/// (letters for the name order, ages for the date orders). `offset`: seconds east of UTC.
pub fn layout(entries: &[Entry], sort: Sort, group: bool, segments: bool, now: i64, offset: i64) -> Vec<Line> {
    // Units: a site's entries sit where its first entry is.
    let mut units: Vec<Vec<&Entry>> = Vec::new();
    if group {
        let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for e in entries {
            match (e.key.is_empty(), at.get(e.key.as_str())) {
                (false, Some(&i)) => units[i].push(e),
                _ => {
                    if !e.key.is_empty() {
                        at.insert(&e.key, units.len());
                    }
                    units.push(vec![e]);
                }
            }
        }
    } else {
        units = entries.iter().map(|e| vec![e]).collect();
    }
    let mut out = Vec::new();
    let mut last: Option<String> = None;
    for u in units {
        if segments {
            let h = header_of(u[0], sort, now, offset);
            if last.as_deref() != Some(h.as_str()) {
                out.push(Line::Header(h.clone()));
                last = Some(h);
            }
        }
        if u.len() == 1 {
            out.push(Line::Single(u[0].id));
        } else {
            out.push(Line::Group { key: u[0].key.clone(), members: u.iter().map(|e| e.id).collect() });
        }
    }
    out
}

/// The segment title of an entry.
pub fn header_of(e: &Entry, sort: Sort, now: i64, offset: i64) -> String {
    if e.favorite {
        return "\u{2605} FAVORITES".to_string();
    }
    let t = match sort {
        Sort::Name => {
            return match e.name.trim().chars().next() {
                Some(c) if c.is_alphabetic() => c.to_uppercase().collect(),
                _ => "#".to_string(),
            };
        }
        Sort::Changed => e.modified,
        Sort::Created => e.created,
    };
    age_title(t, now, offset)
}

fn age_title(t: i64, now: i64, offset: i64) -> String {
    let day = |s: i64| (s + offset).div_euclid(86_400);
    let age = day(now) - day(t);
    if age <= 0 {
        return "TODAY".to_string();
    }
    if age < 7 {
        return "THIS WEEK".to_string();
    }
    if age < 31 {
        return "THIS MONTH".to_string();
    }
    let (y, y_now) = (year_of_day(day(t)), year_of_day(day(now)));
    if y == y_now {
        "EARLIER THIS YEAR".to_string()
    } else {
        y.to_string()
    }
}

/// The calendar year of a day number counted from 1970-01-01.
fn year_of_day(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + i64::from(month <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: ItemId, name: &str, key: &str, modified: i64) -> Entry {
        Entry { id, name: name.into(), key: key.into(), favorite: false, created: modified, modified }
    }

    #[test]
    fn the_site_is_the_host_without_the_noise() {
        for u in ["google.com", "https://google.com/login", "http://www.Google.com:443/a?x=1#y", "https://me@google.com/", "google.com.", "WWW.GOOGLE.COM/"] {
            assert_eq!(site_key(u, "Whatever"), "google.com", "{u}");
        }
        assert_eq!(site_key("https://accounts.google.com", "x"), "accounts.google.com");
        assert_eq!(site_key("localhost:8080/admin", "x"), "localhost");
        // No address: the name, or the name read as a host.
        assert_eq!(site_key("", "GitHub"), "github");
        assert_eq!(site_key("", "My Bank"), "my bank");
        assert_eq!(site_key("", "Google.com"), "google.com");
        assert_eq!(site_key("  ", "  "), "");
    }

    #[test]
    fn entries_of_one_site_become_one_row_where_the_first_one_stands() {
        let list = vec![e(1, "Apple", "apple.com", 0), e(2, "Google", "google.com", 0), e(3, "Google login", "google.com", 0), e(4, "Yandex", "yandex.ru", 0), e(5, "Google work", "google.com", 0)];
        let l = layout(&list, Sort::Name, true, false, 0, 0);
        assert_eq!(l, vec![Line::Single(1), Line::Group { key: "google.com".into(), members: vec![2, 3, 5] }, Line::Single(4)]);
        // Off: the plain list.
        assert_eq!(layout(&list, Sort::Name, false, false, 0, 0).len(), 5);
        // Entries without any site are never joined.
        let blank = vec![e(1, "A", "", 0), e(2, "B", "", 0)];
        assert_eq!(layout(&blank, Sort::Name, true, false, 0, 0), vec![Line::Single(1), Line::Single(2)]);
    }

    #[test]
    fn name_segments_are_letters_and_a_hash_for_the_rest() {
        let list = vec![e(1, "apple", "a", 0), e(2, "Amazon", "b", 0), e(3, "Bank", "c", 0), e(4, "\u{41f}\u{43e}\u{447}\u{442}\u{430}", "d", 0), e(5, "1Password", "e", 0)];
        let l = layout(&list, Sort::Name, false, true, 0, 0);
        let heads: Vec<_> = l.iter().filter_map(|x| if let Line::Header(h) = x { Some(h.as_str()) } else { None }).collect();
        assert_eq!(heads, ["A", "B", "\u{41f}", "#"]);
    }

    #[test]
    fn date_segments_follow_the_age_and_end_with_the_years() {
        let now = 1_796_040_000; // mid-day, so an hour ago is still today
        let day = 86_400;
        let list = vec![
            e(1, "a", "a", now - 3600),
            e(2, "b", "b", now - 3 * day),
            e(3, "c", "c", now - 20 * day),
            e(4, "d", "d", now - 100 * day),
            e(5, "e", "e", now - 500 * day),
            e(6, "f", "f", now - 900 * day),
        ];
        let l = layout(&list, Sort::Changed, false, true, now, 0);
        let heads: Vec<String> = l.iter().filter_map(|x| if let Line::Header(h) = x { Some(h.clone()) } else { None }).collect();
        assert_eq!(&heads[..4], ["TODAY", "THIS WEEK", "THIS MONTH", "EARLIER THIS YEAR"]);
        assert!(heads[4].parse::<i64>().is_ok() && heads[5].parse::<i64>().is_ok(), "{heads:?}");
        // The time zone moves midnight: 23:30 and 00:10 UTC are two days, but one evening at UTC-1.
        let late = vec![e(1, "a", "a", 86_400 - 1800)];
        assert_eq!(layout(&late, Sort::Changed, false, true, 86_400 + 600, 0)[0], Line::Header("THIS WEEK".into()));
        assert_eq!(layout(&late, Sort::Changed, false, true, 86_400 + 600, -3600)[0], Line::Header("TODAY".into()));
    }

    #[test]
    fn favorites_have_their_own_segment_and_stay_first() {
        let mut f = e(1, "zed", "z", 0);
        f.favorite = true;
        let list = vec![f, e(2, "alpha", "a", 0)];
        let l = layout(&list, Sort::Name, false, true, 0, 0);
        assert_eq!(l[0], Line::Header("\u{2605} FAVORITES".into()));
        assert_eq!(l[2], Line::Header("A".into()));
    }

    #[test]
    fn years_are_right_around_new_year() {
        assert_eq!(year_of_day(0), 1970);
        assert_eq!(year_of_day(364), 1970);
        assert_eq!(year_of_day(365), 1971);
        assert_eq!(year_of_day(20_453), 2025); // 2025-12-31
        assert_eq!(year_of_day(20_454), 2026);
    }
}
