//! Minimal Markdown support: per-character highlighting for the editor (text is never
//! altered) and a renderer for the preview. Nothing here opens links or loads resources.
use crate::theme::ThemeCtx;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

pub fn cw(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0).max(if c == '\t' { 1 } else { 0 })
}

fn is_fence(line: &[char]) -> bool {
    let t: String = line.iter().collect();
    t.trim_start().starts_with("```")
}

fn heading_level(line: &[char]) -> usize {
    let n = line.iter().take_while(|c| **c == '#').count();
    if (1..=6).contains(&n) && line.get(n) == Some(&' ') { n } else { 0 }
}

/// Length of a list / quote marker prefix (including indentation), 0 if none.
pub fn marker_len(line: &[char]) -> usize {
    let indent = line.iter().take_while(|c| **c == ' ').count();
    let rest = &line[indent..];
    let m = |s: &str| -> bool { rest.len() >= s.chars().count() && rest.iter().zip(s.chars()).all(|(a, b)| *a == b) };
    for s in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* ", "+ ", "> "] {
        if m(s) {
            return indent + s.chars().count();
        }
    }
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 9 && rest.get(digits) == Some(&'.') && rest.get(digits + 1) == Some(&' ') {
        return indent + digits + 2;
    }
    0
}

fn is_hr(line: &[char]) -> bool {
    let t: String = line.iter().filter(|c| **c != ' ').collect();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
}

/// One style per character of `line`. Returns the styles and whether a code fence is open after it.
pub fn style_line(line: &[char], th: &ThemeCtx, in_code: bool) -> (Vec<Style>, bool) {
    let n = line.len();
    let base = th.a4();
    if is_fence(line) {
        return (vec![th.a3(); n], !in_code);
    }
    if in_code {
        return (vec![th.a2(); n], true);
    }
    let h = heading_level(line);
    if h > 0 {
        return (vec![th.a5().add_modifier(Modifier::BOLD); n], false);
    }
    if is_hr(line) {
        return (vec![th.a3(); n], false);
    }
    let mut st = vec![base; n];
    let mp = marker_len(line);
    let quote = line.iter().position(|c| *c != ' ') .map_or(false, |i| line[i] == '>');
    for s in st.iter_mut().take(mp) {
        *s = th.a5();
    }
    let body_style = if quote { th.a2().add_modifier(Modifier::ITALIC) } else { base };
    let (mut bold, mut ital, mut strike) = (false, false, false);
    let mut i = mp;
    let mark = th.a3();
    let styled = |bold: bool, ital: bool, strike: bool| {
        let mut s = body_style;
        if bold { s = s.add_modifier(Modifier::BOLD); }
        if ital { s = s.add_modifier(Modifier::ITALIC); }
        if strike { s = s.add_modifier(Modifier::CROSSED_OUT); }
        s
    };
    while i < n {
        let c = line[i];
        let two = |a: char| i + 1 < n && line[i] == a && line[i + 1] == a;
        if c == '`' {
            if let Some(j) = (i + 1..n).find(|k| line[*k] == '`') {
                st[i] = mark;
                st[j] = mark;
                for k in i + 1..j {
                    st[k] = th.a2();
                }
                i = j + 1;
                continue;
            }
        }
        if c == '[' {
            // [text](url)
            if let Some(close) = (i + 1..n).find(|k| line[*k] == ']') {
                if line.get(close + 1) == Some(&'(') {
                    if let Some(end) = (close + 2..n).find(|k| line[*k] == ')') {
                        st[i] = mark;
                        for k in i + 1..close {
                            st[k] = th.a5().add_modifier(Modifier::UNDERLINED);
                        }
                        for k in close..=end {
                            st[k] = th.a3();
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if two('*') {
            bold = !bold;
            st[i] = mark;
            st[i + 1] = mark;
            i += 2;
            continue;
        }
        if two('~') {
            strike = !strike;
            st[i] = mark;
            st[i + 1] = mark;
            i += 2;
            continue;
        }
        let prev_alnum = i > 0 && line[i - 1].is_alphanumeric();
        let next_space = i + 1 >= n || line[i + 1] == ' ';
        if c == '*' || (c == '_' && !prev_alnum && !next_space) || (c == '_' && ital && !prev_alnum == false && next_space) {
            ital = !ital;
            st[i] = mark;
            i += 1;
            continue;
        }
        st[i] = styled(bold, ital, strike);
        i += 1;
    }
    (st, false)
}

// ---------------------------------------------------------------------- preview

#[derive(Clone, Copy, Default)]
struct Flags {
    bold: bool,
    ital: bool,
    strike: bool,
    code: bool,
    link: bool,
}

/// Inline parse with markers removed: (text, flags) runs.
fn inline_runs(s: &[char]) -> Vec<(String, Flags)> {
    let n = s.len();
    let mut out: Vec<(String, Flags)> = Vec::new();
    let mut f = Flags::default();
    let mut cur = String::new();
    let flush = |cur: &mut String, f: Flags, out: &mut Vec<(String, Flags)>| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), f));
        }
    };
    let mut i = 0;
    while i < n {
        let c = s[i];
        if c == '`' {
            if let Some(j) = (i + 1..n).find(|k| s[*k] == '`') {
                flush(&mut cur, f, &mut out);
                let mut cf = f;
                cf.code = true;
                out.push((s[i + 1..j].iter().collect(), cf));
                i = j + 1;
                continue;
            }
        }
        if c == '[' {
            if let Some(close) = (i + 1..n).find(|k| s[*k] == ']') {
                if s.get(close + 1) == Some(&'(') {
                    if let Some(end) = (close + 2..n).find(|k| s[*k] == ')') {
                        flush(&mut cur, f, &mut out);
                        let mut lf = f;
                        lf.link = true;
                        out.push((s[i + 1..close].iter().collect(), lf));
                        let url: String = s[close + 2..end].iter().collect();
                        let mut df = Flags::default();
                        df.code = false;
                        out.push((format!(" <{url}>"), df));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if i + 1 < n && s[i] == '*' && s[i + 1] == '*' {
            flush(&mut cur, f, &mut out);
            f.bold = !f.bold;
            i += 2;
            continue;
        }
        if i + 1 < n && s[i] == '~' && s[i + 1] == '~' {
            flush(&mut cur, f, &mut out);
            f.strike = !f.strike;
            i += 2;
            continue;
        }
        let prev_alnum = i > 0 && s[i - 1].is_alphanumeric();
        let next_space = i + 1 >= n || s[i + 1] == ' ';
        if c == '*' || (c == '_' && !prev_alnum && !next_space) || (c == '_' && f.ital && next_space) {
            flush(&mut cur, f, &mut out);
            f.ital = !f.ital;
            i += 1;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    flush(&mut cur, f, &mut out);
    out
}

fn run_style(th: &ThemeCtx, base: Style, f: Flags, is_url: bool) -> Style {
    let mut s = base;
    if f.code {
        s = th.a2();
    }
    if f.link {
        s = th.a5().add_modifier(Modifier::UNDERLINED);
    }
    if is_url {
        s = th.a3();
    }
    if f.bold { s = s.add_modifier(Modifier::BOLD); }
    if f.ital { s = s.add_modifier(Modifier::ITALIC); }
    if f.strike { s = s.add_modifier(Modifier::CROSSED_OUT); }
    s
}

/// Greedy word wrap of styled text. `first` / `rest` are the prefixes of the first / next rows.
fn wrap_runs(
    runs: Vec<(String, Style)>,
    width: usize,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    let plen = |v: &Vec<Span<'static>>| v.iter().map(|s| s.content.chars().map(cw).sum::<usize>()).sum::<usize>();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut row: Vec<Span<'static>> = first.clone();
    let mut x = plen(&first);
    let avail = width.max(10);
    for (text, style) in runs {
        // split into words keeping trailing spaces
        let mut word = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            word.push(c);
            let boundary = c == ' ' || chars.peek().is_none();
            if boundary {
                let w: usize = word.chars().map(cw).sum();
                if x + w > avail && x > plen(&rest).min(plen(&first)) {
                    lines.push(Line::from(std::mem::take(&mut row)));
                    row = rest.clone();
                    x = plen(&rest);
                }
                row.push(Span::styled(std::mem::take(&mut word), style));
                x += w;
            }
        }
    }
    lines.push(Line::from(row));
    lines
}

fn split_row(l: &str) -> Vec<String> {
    let t = l.trim().trim_matches('|');
    t.split('|').map(|c| c.trim().to_string()).collect()
}

pub fn render_preview(text: &str, width: usize, th: &ThemeCtx) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    let mut in_code = false;
    let width = width.max(20);
    while i < lines.len() {
        let raw = lines[i];
        let chars: Vec<char> = raw.chars().collect();
        if is_fence(&chars) {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if in_code {
            out.push(Line::from(vec![Span::styled("  \u{2502} ", th.a3()), Span::styled(raw.to_string(), th.a2())]));
            i += 1;
            continue;
        }
        if raw.trim().is_empty() {
            out.push(Line::from(""));
            i += 1;
            continue;
        }
        let h = heading_level(&chars);
        if h > 0 {
            let body: Vec<char> = chars[h + 1..].to_vec();
            let txt: String = inline_runs(&body).into_iter().map(|(t, _)| t).collect();
            let st = th.a5().add_modifier(Modifier::BOLD);
            out.push(Line::from(Span::styled(txt.clone(), st)));
            if h == 1 {
                out.push(Line::from(Span::styled("\u{2550}".repeat(txt.chars().map(cw).sum::<usize>().min(width)), th.a3())));
            }
            i += 1;
            continue;
        }
        if is_hr(&chars) {
            out.push(Line::from(Span::styled("\u{2500}".repeat(width.min(60)), th.a3())));
            i += 1;
            continue;
        }
        // table
        if raw.trim_start().starts_with('|') && i + 1 < lines.len() && lines[i + 1].trim_start().starts_with('|')
            && lines[i + 1].chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
        {
            let mut rows = vec![split_row(raw)];
            let mut j = i + 2;
            while j < lines.len() && lines[j].trim_start().starts_with('|') {
                rows.push(split_row(lines[j]));
                j += 1;
            }
            let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let plain = |c: &str| -> String { inline_runs(&c.chars().collect::<Vec<_>>()).into_iter().map(|(t, _)| t).collect() };
            let widths: Vec<usize> = (0..cols)
                .map(|c| rows.iter().map(|r| r.get(c).map(|x| plain(x).chars().map(cw).sum()).unwrap_or(0)).max().unwrap_or(0))
                .collect();
            for (ri, r) in rows.iter().enumerate() {
                let mut spans = vec![Span::styled("\u{2502}", th.a3())];
                for c in 0..cols {
                    let cell = plain(r.get(c).map(|s| s.as_str()).unwrap_or(""));
                    let pad = widths[c].saturating_sub(cell.chars().map(cw).sum());
                    let st = if ri == 0 { th.a1().add_modifier(Modifier::BOLD) } else { th.a4() };
                    spans.push(Span::styled(format!(" {cell}{} ", " ".repeat(pad)), st));
                    spans.push(Span::styled("\u{2502}", th.a3()));
                }
                out.push(Line::from(spans));
                if ri == 0 {
                    let sep: String = widths.iter().map(|w| "\u{2500}".repeat(w + 2)).collect::<Vec<_>>().join("\u{253c}");
                    out.push(Line::from(Span::styled(format!("\u{251c}{sep}\u{2524}"), th.a3())));
                }
            }
            i = j;
            continue;
        }
        // paragraph / list / quote
        let mp = marker_len(&chars);
        let indent = chars.iter().take_while(|c| **c == ' ').count();
        let marker: String = chars[indent..mp].iter().collect();
        let is_quote = marker.starts_with('>');
        let (first, rest): (Vec<Span<'static>>, Vec<Span<'static>>) = if is_quote {
            let b = vec![Span::styled("\u{2502} ", th.a3())];
            (b.clone(), b)
        } else if mp > 0 {
            let bullet = if marker.starts_with("- [x]") || marker.starts_with("- [X]") {
                "\u{2611} ".to_string()
            } else if marker.starts_with("- [ ]") {
                "\u{2610} ".to_string()
            } else if marker.chars().next().map_or(false, |c| c.is_ascii_digit()) {
                marker.clone()
            } else {
                "\u{2022} ".to_string()
            };
            let pad = " ".repeat(indent);
            let hang = " ".repeat(bullet.chars().count());
            (
                vec![Span::raw(pad.clone()), Span::styled(bullet, th.a5())],
                vec![Span::raw(pad), Span::raw(hang)],
            )
        } else {
            (vec![], vec![])
        };
        let body: Vec<char> = chars[mp..].to_vec();
        let base = if is_quote { th.a2().add_modifier(Modifier::ITALIC) } else { th.a4() };
        let runs: Vec<(String, Style)> = inline_runs(&body)
            .into_iter()
            .map(|(t, f)| {
                let url = f.link == false && t.starts_with(" <") && t.ends_with('>');
                (t, run_style(th, base, f, url))
            })
            .collect();
        out.extend(wrap_runs(runs, width, first, rest));
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{preset, ThemeCtx};

    fn th() -> ThemeCtx {
        ThemeCtx::new(preset("Mint"), true)
    }
    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn highlight_keeps_one_style_per_char() {
        let line: Vec<char> = "a **bold** and *it* `c` [t](u) ~~s~~".chars().collect();
        let (st, open) = style_line(&line, &th(), false);
        assert_eq!(st.len(), line.len());
        assert!(!open);
        let bold_i = line.iter().position(|c| *c == 'b').unwrap();
        assert!(st[bold_i].add_modifier.contains(Modifier::BOLD));
        assert!(!st[0].add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn fences_toggle_code_state() {
        let t = th();
        let (_, a) = style_line(&"```rust".chars().collect::<Vec<_>>(), &t, false);
        assert!(a);
        let (_, b) = style_line(&"**not bold**".chars().collect::<Vec<_>>(), &t, true);
        assert!(b);
        let (_, c) = style_line(&"```".chars().collect::<Vec<_>>(), &t, true);
        assert!(!c);
    }

    #[test]
    fn preview_renders_blocks_without_markers() {
        let md = "# Title\n\nSome **bold** and *italic* with `code` and [site](https://e.x).\n\n- one\n- two\n\n> quote\n\n1. first\n\n---\n\n```\nlet x = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let out = text(&render_preview(md, 60, &th())).join("\n");
        assert!(out.contains("Title") && out.contains("\u{2550}"));
        assert!(out.contains("Some bold and italic with code and site <https://e.x>."), "{out}");
        assert!(out.contains("\u{2022} one") && out.contains("\u{2502} quote") && out.contains("1. first"));
        assert!(out.contains("let x = 1;") && !out.contains("```"));
        assert!(out.contains("\u{2502} a ") && out.contains("\u{253c}"));
        assert!(!out.contains("**"));
    }

    #[test]
    fn preview_wraps_to_width() {
        let long = "word ".repeat(60);
        for l in text(&render_preview(&long, 40, &th())) {
            assert!(l.chars().count() <= 41, "{l:?}");
        }
    }

    #[test]
    fn links_are_never_hidden() {
        let out = text(&render_preview("[click](https://evil.example)", 60, &th())).join("");
        assert!(out.contains("https://evil.example"), "the real target must be visible");
    }
}
