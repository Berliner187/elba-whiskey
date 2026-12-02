//! Light Markdown for notes: which parts of a line to style, how Enter continues a list,
//! how a check box toggles, and where a note's title comes from. Pure functions, no drawing,
//! so the rules are tested without a window.
//!
//! The styles apply to the text as typed (the `**` stay, dimmed): there is no separate preview.
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// Text of a heading, level 1 to 6.
    Heading(u8),
    /// `#`, `**`, `` ` ``, `>`: syntax characters, drawn dim.
    Marker,
    Bold,
    Italic,
    Code,
    /// The words of `[words](address)`.
    Link,
    /// The `(address)` part, always visible.
    LinkUrl,
    Quote,
    /// `-`, `*`, `+` or `1.`
    ListMark,
    CheckOpen,
    CheckDone,
    /// Text of a finished check-list item.
    Done,
    Rule,
    /// Inside a fenced code block, or the fence line itself.
    Fence,
}

/// Styled parts of one line, ascending and not overlapping (byte ranges in `line`).
/// `in_fence` says whether a fenced code block is open at the start of the line; the
/// returned flag says the same for the next line.
pub fn highlight_line(line: &str, in_fence: bool) -> (Vec<(Range<usize>, Span)>, bool) {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        if !line.is_empty() {
            out.push((0..line.len(), Span::Fence));
        }
        return (out, !in_fence);
    }
    if in_fence {
        if !line.is_empty() {
            out.push((0..line.len(), Span::Fence));
        }
        return (out, true);
    }
    let indent = line.len() - trimmed.len();

    // Heading
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        let marker_end = indent + hashes + 1;
        out.push((indent..marker_end, Span::Marker));
        if marker_end < line.len() {
            out.push((marker_end..line.len(), Span::Heading(hashes as u8)));
        }
        return (out, false);
    }
    // Rule
    if matches!(trimmed, "---" | "***" | "___") {
        out.push((0..line.len(), Span::Rule));
        return (out, false);
    }
    // Quote
    if trimmed.starts_with('>') {
        let m = indent + 1 + usize::from(trimmed[1..].starts_with(' '));
        out.push((indent..m, Span::Marker));
        if m < line.len() {
            out.push((m..line.len(), Span::Quote));
        }
        return (out, false);
    }
    // List and check list
    if let Some(p) = list_prefix(line) {
        out.push((p.indent..p.marker_end, Span::ListMark));
        let mut rest = p.marker_end;
        if let Some(done) = p.check {
            out.push((rest..rest + 3, if done { Span::CheckDone } else { Span::CheckOpen }));
            rest += 3;
            if rest < line.len() && line[rest..].starts_with(' ') {
                rest += 1;
            }
            if done {
                if rest < line.len() {
                    out.push((rest..line.len(), Span::Done));
                }
                return (out, false);
            }
        }
        inline(line, rest, &mut out);
        return (out, false);
    }
    inline(line, 0, &mut out);
    (out, false)
}

/// Bold, italic, code and links in `line[from..]`.
fn inline(line: &str, from: usize, out: &mut Vec<(Range<usize>, Span)>) {
    let b = line.as_bytes();
    let mut i = from;
    let alnum_before = |i: usize| line[..i].chars().next_back().map_or(false, |c| c.is_alphanumeric());
    while i < b.len() {
        match b[i] {
            b'`' => {
                if let Some(j) = line[i + 1..].find('`').filter(|j| *j > 0) {
                    out.push((i..i + j + 2, Span::Code));
                    i += j + 2;
                    continue;
                }
            }
            b'*' if line[i..].starts_with("**") => {
                if let Some(j) = line[i + 2..].find("**").filter(|j| *j > 0) {
                    let body = &line[i + 2..i + 2 + j];
                    if !body.starts_with(' ') && !body.ends_with(' ') {
                        out.push((i..i + 2, Span::Marker));
                        out.push((i + 2..i + 2 + j, Span::Bold));
                        out.push((i + 2 + j..i + 4 + j, Span::Marker));
                        i += j + 4;
                        continue;
                    }
                }
            }
            c @ (b'*' | b'_') => {
                let ok_open = c == b'*' || !alnum_before(i);
                if ok_open {
                    let ch = c as char;
                    if let Some(j) = line[i + 1..].find(ch).filter(|j| *j > 0) {
                        let body = &line[i + 1..i + 1 + j];
                        let after = line[i + j + 2..].chars().next();
                        let ok_close = c == b'*' || !after.map_or(false, |a| a.is_alphanumeric());
                        if ok_close && !body.starts_with(' ') && !body.ends_with(' ') && !body.contains("**") {
                            out.push((i..i + 1, Span::Marker));
                            out.push((i + 1..i + 1 + j, Span::Italic));
                            out.push((i + 1 + j..i + 2 + j, Span::Marker));
                            i += j + 2;
                            continue;
                        }
                    }
                }
            }
            b'[' => {
                if let Some(close) = line[i + 1..].find(']') {
                    let after = i + 1 + close + 1;
                    if line[after..].starts_with('(') {
                        if let Some(end) = line[after..].find(')') {
                            out.push((i..after, Span::Link));
                            out.push((after..after + end + 1, Span::LinkUrl));
                            i = after + end + 1;
                            continue;
                        }
                    }
                }
            }
            _ => {}
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// What a list line starts with.
#[derive(Debug, PartialEq, Eq)]
struct ListPrefix {
    indent: usize,
    /// End of the marker and the space after it.
    marker_end: usize,
    /// `Some(true)` for `[x]`, `Some(false)` for `[ ]`.
    check: Option<bool>,
    number: Option<u64>,
}

fn list_prefix(line: &str) -> Option<ListPrefix> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let (marker_len, number) = if trimmed.starts_with(|c| matches!(c, '-' | '*' | '+')) {
        if trimmed[1..].starts_with(' ') {
            (2, None)
        } else {
            return None;
        }
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 || !trimmed[digits..].starts_with(". ") {
            return None;
        }
        (digits + 2, trimmed[..digits].parse().ok())
    };
    let marker_end = indent + marker_len;
    let rest = &line[marker_end..];
    let check = if rest.starts_with("[ ]") && (rest.len() == 3 || rest[3..].starts_with(' ')) {
        Some(false)
    } else if (rest.starts_with("[x]") || rest.starts_with("[X]")) && (rest.len() == 3 || rest[3..].starts_with(' ')) {
        Some(true)
    } else {
        None
    };
    Some(ListPrefix { indent, marker_end, check, number })
}

/// What pressing Enter at the end of `line` should do.
#[derive(Debug, PartialEq, Eq)]
pub enum Enter {
    /// An ordinary new line.
    Plain,
    /// A new line that starts with this text (the next bullet, number or check box).
    Continue(String),
    /// The list item was empty: remove this many characters (the marker) and stay on the line.
    Clear(usize),
}

pub fn on_enter(line: &str) -> Enter {
    let Some(p) = list_prefix(line) else { return Enter::Plain };
    let body_start = p.marker_end + if p.check.is_some() { if line.len() > p.marker_end + 3 { 4 } else { 3 } } else { 0 };
    let body = line.get(body_start..).unwrap_or("");
    if body.trim().is_empty() {
        return Enter::Clear(line.chars().count());
    }
    let indent = &line[..p.indent];
    let marker = match p.number {
        Some(n) => format!("{}. ", n + 1),
        None => line[p.indent..p.marker_end].to_string(),
    };
    let check = if p.check.is_some() { "[ ] " } else { "" };
    Enter::Continue(format!("{indent}{marker}{check}"))
}

/// The line with its check box flipped, if it has one.
pub fn toggle_check(line: &str) -> Option<String> {
    let p = list_prefix(line)?;
    let done = p.check?;
    let at = p.marker_end;
    Some(format!("{}{}{}", &line[..at], if done { "[ ]" } else { "[x]" }, &line[at + 3..]))
}

/// The title of a note: its first non-empty line, without heading marks. At most 80 characters.
pub fn title_of(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let t = line.trim_start_matches('#').trim();
    let t = if t.is_empty() { line } else { t };
    Some(t.chars().take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(line: &str) -> Vec<(&str, Span)> {
        highlight_line(line, false).0.into_iter().map(|(r, s)| (&line[r], s)).collect()
    }

    #[test]
    fn headings_dim_the_marks_and_style_the_text() {
        assert_eq!(spans("## Plan"), [("## ", Span::Marker), ("Plan", Span::Heading(2))]);
        assert_eq!(spans("#nospace"), []);
        assert_eq!(spans("####### seven"), []);
    }

    #[test]
    fn inline_styles_keep_their_marks_visible_but_dim() {
        assert_eq!(
            spans("a **bold** and *it* `x`"),
            [
                ("**", Span::Marker),
                ("bold", Span::Bold),
                ("**", Span::Marker),
                ("*", Span::Marker),
                ("it", Span::Italic),
                ("*", Span::Marker),
                ("`x`", Span::Code),
            ]
        );
        assert_eq!(spans("snake_case_name"), [], "underscores inside words are not italic");
        assert_eq!(spans("2 * 3 * 4"), [], "a star with spaces is not italic");
        assert_eq!(spans("**open"), [], "an unclosed mark stays plain");
    }

    #[test]
    fn links_show_the_real_address() {
        assert_eq!(spans("see [site](https://a.example/x)"), [("[site]", Span::Link), ("(https://a.example/x)", Span::LinkUrl)]);
        assert_eq!(spans("[no url]"), []);
    }

    #[test]
    fn lists_and_check_lists() {
        assert_eq!(spans("- item"), [("- ", Span::ListMark)]);
        assert_eq!(spans("  12. step **x**")[0], ("12. ", Span::ListMark));
        assert_eq!(spans("- [ ] todo"), [("- ", Span::ListMark), ("[ ]", Span::CheckOpen)]);
        assert_eq!(spans("- [x] done"), [("- ", Span::ListMark), ("[x]", Span::CheckDone), ("done", Span::Done)]);
        assert_eq!(spans("-not a list"), []);
    }

    #[test]
    fn quotes_rules_and_fences() {
        assert_eq!(spans("> quoted"), [("> ", Span::Marker), ("quoted", Span::Quote)]);
        assert_eq!(spans("---"), [("---", Span::Rule)]);
        let (a, open) = highlight_line("```rust", false);
        assert_eq!((a.len(), open), (1, true));
        let (b, still) = highlight_line("let x = **1**;", true);
        assert_eq!((b, still), (vec![(0..14, Span::Fence)], true));
        let (_, closed) = highlight_line("```", true);
        assert!(!closed);
    }

    #[test]
    fn ranges_are_ascending_inside_the_line_and_on_char_boundaries() {
        for line in [
            "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} **\u{43c}\u{438}\u{440}** `\u{43a}\u{43e}\u{434}` [\u{441}\u{441}\u{44b}\u{43b}\u{43a}\u{430}](http://x)",
            "- [x] \u{434}\u{435}\u{43b}\u{43e} *\u{438}*",
            "**a** **b** _c_ `d` [e](f) [g](h",
            "\u{2605} *\u{2605}* ` ` ** **",
        ] {
            let mut end = 0;
            for (r, _) in highlight_line(line, false).0 {
                assert!(r.start >= end && r.end <= line.len() && r.start < r.end, "{line:?} {r:?}");
                assert!(line.is_char_boundary(r.start) && line.is_char_boundary(r.end), "{line:?} {r:?}");
                end = r.end;
            }
        }
    }

    #[test]
    fn enter_continues_lists_and_ends_them_on_an_empty_item() {
        assert_eq!(on_enter("plain"), Enter::Plain);
        assert_eq!(on_enter("- milk"), Enter::Continue("- ".into()));
        assert_eq!(on_enter("  * milk"), Enter::Continue("  * ".into()));
        assert_eq!(on_enter("9. nine"), Enter::Continue("10. ".into()));
        assert_eq!(on_enter("- [x] done"), Enter::Continue("- [ ] ".into()));
        assert_eq!(on_enter("- "), Enter::Clear(2));
        assert_eq!(on_enter("3. "), Enter::Clear(3));
        assert_eq!(on_enter("- [ ] "), Enter::Clear(6));
        assert_eq!(on_enter("- [ ]"), Enter::Clear(5));
    }

    #[test]
    fn check_boxes_toggle_both_ways_and_only_where_they_exist() {
        assert_eq!(toggle_check("- [ ] a").as_deref(), Some("- [x] a"));
        assert_eq!(toggle_check("  - [x] a").as_deref(), Some("  - [ ] a"));
        assert_eq!(toggle_check("- a"), None);
        assert_eq!(toggle_check("[ ] a"), None);
    }

    #[test]
    fn the_title_is_the_first_line() {
        assert_eq!(title_of("\n\n# Trip plan\nbody").as_deref(), Some("Trip plan"));
        assert_eq!(title_of("  \n"), None);
        assert_eq!(title_of("###").as_deref(), Some("###"));
        assert_eq!(title_of(&"\u{44f}".repeat(200)).unwrap().chars().count(), 80);
    }
}
