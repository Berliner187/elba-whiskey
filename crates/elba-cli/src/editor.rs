//! Built-in text editor for notes. Never writes temp or swap files, never shells out.
use crate::markdown::{cw, marker_len, style_line};
use crate::theme::ThemeCtx;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use zeroize::{Zeroize, Zeroizing};

pub const MAX_CHARS: usize = 1_000_000;

#[derive(Clone)]
struct Snap {
    lines: Vec<Vec<char>>,
    cy: usize,
    cx: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Typing,
    Other,
}

pub struct Editor {
    pub lines: Vec<Vec<char>>,
    pub cy: usize,
    pub cx: usize,
    anchor: Option<(usize, usize)>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last_edit: Option<(Edit, usize)>,
    pub dirty: bool,
    top_line: usize,
    top_sub: usize,
    pub width: usize,
    pub height: usize,
    want_col: Option<usize>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        for l in &mut self.lines {
            l.zeroize();
        }
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for l in &mut s.lines {
                l.zeroize();
            }
        }
    }
}

/// Word-aware wrapping: segments (start, end) over `line`.
pub fn wrap(line: &[char], width: usize) -> Vec<(usize, usize)> {
    let width = width.max(4);
    let n = line.len();
    let mut segs = Vec::new();
    let mut start = 0;
    loop {
        let mut w = 0;
        let mut end = start;
        while end < n && w + cw(line[end]) <= width {
            w += cw(line[end]);
            end += 1;
        }
        if end >= n {
            segs.push((start, n));
            break;
        }
        if end == start {
            end = start + 1; // a single glyph wider than the viewport
        } else if let Some(sp) = (start + 1..=end).rev().find(|k| line[*k - 1] == ' ') {
            end = sp;
        }
        segs.push((start, end));
        start = end;
    }
    segs
}

fn width_of(s: &[char]) -> usize {
    s.iter().map(|c| cw(*c)).sum()
}

impl Editor {
    pub fn from_text(t: &str) -> Editor {
        let mut lines: Vec<Vec<char>> = t.replace('\r', "").split('\n').map(|l| l.chars().collect()).collect();
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        Editor {
            lines,
            cy: 0,
            cx: 0,
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            dirty: false,
            top_line: 0,
            top_sub: 0,
            width: 78,
            height: 20,
            want_col: None,
        }
    }

    pub fn text(&self) -> Zeroizing<String> {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.extend(l.iter());
        }
        Zeroizing::new(s)
    }

    pub fn char_count(&self) -> usize {
        self.lines.iter().map(|l| l.len()).sum::<usize>() + self.lines.len() - 1
    }

    pub fn word_count(&self) -> usize {
        self.lines.iter().map(|l| l.split(|c| c.is_whitespace()).filter(|w| !w.is_empty()).count()).sum()
    }

    pub fn set_viewport(&mut self, w: usize, h: usize) {
        self.width = w.max(10);
        self.height = h.max(3);
    }

    // ------------------------------------------------------------ history

    fn snap(&self) -> Snap {
        Snap { lines: self.lines.clone(), cy: self.cy, cx: self.cx }
    }

    fn record(&mut self, kind: Edit) {
        let coalesce = kind == Edit::Typing && self.last_edit == Some((Edit::Typing, self.cy));
        if !coalesce {
            let cap = if self.char_count() > 200_000 { 8 } else { 200 };
            self.undo.push(self.snap());
            if self.undo.len() > cap {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some((kind, self.cy));
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.snap());
            self.lines = s.lines;
            self.cy = s.cy;
            self.cx = s.cx;
            self.anchor = None;
            self.last_edit = None;
            self.dirty = true;
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.snap());
            self.lines = s.lines;
            self.cy = s.cy;
            self.cx = s.cx;
            self.anchor = None;
            self.last_edit = None;
            self.dirty = true;
        }
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    // ------------------------------------------------------------ selection

    fn sel(&self) -> Option<((usize, usize), (usize, usize))> {
        let a = self.anchor?;
        let b = (self.cy, self.cx);
        if a == b {
            return None;
        }
        Some(if a < b { (a, b) } else { (b, a) })
    }

    pub fn has_selection(&self) -> bool {
        self.sel().is_some()
    }

    pub fn select_all(&mut self) {
        self.anchor = Some((0, 0));
        self.cy = self.lines.len() - 1;
        self.cx = self.lines[self.cy].len();
    }

    pub fn selected_text(&self) -> Option<Zeroizing<String>> {
        let ((y1, x1), (y2, x2)) = self.sel()?;
        let mut s = String::new();
        for y in y1..=y2 {
            let l = &self.lines[y];
            let (a, b) = (if y == y1 { x1 } else { 0 }, if y == y2 { x2 } else { l.len() });
            s.extend(l[a..b].iter());
            if y < y2 {
                s.push('\n');
            }
        }
        Some(Zeroizing::new(s))
    }

    fn delete_selection(&mut self) -> bool {
        let Some(((y1, x1), (y2, x2))) = self.sel() else { return false };
        if y1 == y2 {
            self.lines[y1].drain(x1..x2);
        } else {
            let tail: Vec<char> = self.lines[y2][x2..].to_vec();
            self.lines[y1].truncate(x1);
            self.lines[y1].extend(tail);
            self.lines.drain(y1 + 1..=y2);
        }
        self.cy = y1;
        self.cx = x1;
        self.anchor = None;
        true
    }

    pub fn cut(&mut self) -> Option<Zeroizing<String>> {
        let t = self.selected_text()?;
        self.record(Edit::Other);
        self.delete_selection();
        Some(t)
    }

    // ------------------------------------------------------------ editing

    pub fn insert_char(&mut self, c: char) {
        if c == '\n' {
            return self.newline();
        }
        if c.is_control() && c != '\t' || self.char_count() >= MAX_CHARS {
            return;
        }
        let kind = if self.has_selection() { Edit::Other } else { Edit::Typing };
        self.record(kind);
        self.delete_selection();
        if c == '\t' {
            for _ in 0..4 {
                self.lines[self.cy].insert(self.cx, ' ');
                self.cx += 1;
            }
        } else {
            self.lines[self.cy].insert(self.cx, c);
            self.cx += 1;
        }
        self.want_col = None;
    }

    pub fn insert_str(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        if s.chars().count() + self.char_count() > MAX_CHARS {
            return;
        }
        self.record(Edit::Other);
        self.delete_selection();
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                let tail: Vec<char> = self.lines[self.cy].split_off(self.cx);
                self.cy += 1;
                self.lines.insert(self.cy, tail);
                self.cx = 0;
            }
            for c in part.chars().filter(|c| !c.is_control() || *c == '\t') {
                let c = if c == '\t' { ' ' } else { c };
                self.lines[self.cy].insert(self.cx, c);
                self.cx += 1;
            }
        }
        self.want_col = None;
    }

    pub fn newline(&mut self) {
        if self.char_count() >= MAX_CHARS {
            return;
        }
        self.record(Edit::Other);
        self.delete_selection();
        let line = self.lines[self.cy].clone();
        let mp = marker_len(&line);
        if mp > 0 && self.cx >= mp {
            if line.len() == mp {
                // empty list item: leave the list
                self.lines[self.cy].clear();
                self.cx = 0;
                return;
            }
            let indent = line.iter().take_while(|c| **c == ' ').count();
            let marker: String = line[indent..mp].iter().collect();
            let next_marker = if let Some(num) = marker.strip_suffix(". ").and_then(|d| d.parse::<u64>().ok()) {
                format!("{}. ", num + 1)
            } else if marker.starts_with("- [") {
                "- [ ] ".to_string()
            } else {
                marker
            };
            let tail: Vec<char> = self.lines[self.cy].split_off(self.cx);
            let mut new_line: Vec<char> = " ".repeat(indent).chars().collect();
            new_line.extend(next_marker.chars());
            let at = new_line.len();
            new_line.extend(tail);
            self.cy += 1;
            self.lines.insert(self.cy, new_line);
            self.cx = at;
            return;
        }
        let indent = line.iter().take_while(|c| **c == ' ').count().min(self.cx);
        let tail: Vec<char> = self.lines[self.cy].split_off(self.cx);
        let mut new_line: Vec<char> = vec![' '; indent];
        new_line.extend(tail);
        self.cy += 1;
        self.lines.insert(self.cy, new_line);
        self.cx = indent;
        self.want_col = None;
    }

    pub fn backspace(&mut self) {
        if self.has_selection() {
            self.record(Edit::Other);
            self.delete_selection();
            return;
        }
        if self.cx == 0 && self.cy == 0 {
            return;
        }
        self.record(Edit::Typing);
        if self.cx > 0 {
            self.cx -= 1;
            self.lines[self.cy].remove(self.cx);
        } else {
            let cur = self.lines.remove(self.cy);
            self.cy -= 1;
            self.cx = self.lines[self.cy].len();
            self.lines[self.cy].extend(cur);
        }
        self.want_col = None;
    }

    pub fn delete(&mut self) {
        if self.has_selection() {
            self.record(Edit::Other);
            self.delete_selection();
            return;
        }
        let at_end = self.cx >= self.lines[self.cy].len();
        if at_end && self.cy + 1 >= self.lines.len() {
            return;
        }
        self.record(Edit::Typing);
        if at_end {
            let next = self.lines.remove(self.cy + 1);
            self.lines[self.cy].extend(next);
        } else {
            self.lines[self.cy].remove(self.cx);
        }
    }

    pub fn delete_word_back(&mut self) {
        if self.has_selection() || self.cx == 0 {
            return self.backspace();
        }
        self.record(Edit::Other);
        let l = &mut self.lines[self.cy];
        let mut i = self.cx;
        while i > 0 && l[i - 1] == ' ' {
            i -= 1;
        }
        while i > 0 && l[i - 1] != ' ' {
            i -= 1;
        }
        l.drain(i..self.cx);
        self.cx = i;
    }

    // ------------------------------------------------------------ markdown helpers

    pub fn toggle_inline(&mut self, marker: &str) {
        let m: Vec<char> = marker.chars().collect();
        let k = m.len();
        self.record(Edit::Other);
        if let Some(((y1, x1), (y2, x2))) = self.sel() {
            // unwrap if the selection itself is wrapped
            let sel: Vec<char> = self.selected_text().map(|t| t.chars().collect()).unwrap_or_default();
            if sel.len() >= 2 * k && sel[..k] == m[..] && sel[sel.len() - k..] == m[..] {
                let inner: String = sel[k..sel.len() - k].iter().collect();
                self.delete_selection();
                let start = (self.cy, self.cx);
                self.insert_raw(&inner);
                self.anchor = Some(start);
                return;
            }
            // unwrap if markers sit just outside the selection
            if y1 == y2 && x1 >= k && x2 + k <= self.lines[y1].len()
                && self.lines[y1][x1 - k..x1] == m[..] && self.lines[y1][x2..x2 + k] == m[..]
            {
                self.lines[y1].drain(x2..x2 + k);
                self.lines[y1].drain(x1 - k..x1);
                self.anchor = Some((y1, x1 - k));
                self.cy = y2;
                self.cx = x2 - k;
                return;
            }
            let (a, b) = ((y1, x1), (y2, x2));
            self.lines[b.0].splice(b.1..b.1, m.clone());
            self.lines[a.0].splice(a.1..a.1, m.clone());
            self.anchor = Some((a.0, a.1 + k));
            self.cy = b.0;
            self.cx = b.1 + if a.0 == b.0 { k } else { 0 };
        } else {
            // Cursor right before a closing marker: step out of the formatting instead of
            // stacking another pair (Ctrl-B, type, Ctrl-B, keep typing).
            let l = &mut self.lines[self.cy];
            let at = self.cx;
            let matches_here = l.len() >= at + k && l[at..at + k] == m[..];
            let run = l[at.min(l.len())..].iter().take_while(|c| **c == m[0]).count();
            // for `*`: a run of 2 is a bold closer, so only 1 (italic) or 3 (bold+italic) is stepped over
            let ambiguous = k == 1 && m[0] == '*' && run == 2;
            if matches_here && !ambiguous {
                self.cx += k;
                self.undo.pop(); // nothing was modified
                self.last_edit = None;
                return;
            }
            l.splice(self.cx..self.cx, m.iter().chain(m.iter()).copied());
            self.cx += k;
        }
    }

    fn insert_raw(&mut self, s: &str) {
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                let tail: Vec<char> = self.lines[self.cy].split_off(self.cx);
                self.cy += 1;
                self.lines.insert(self.cy, tail);
                self.cx = 0;
            }
            for c in part.chars() {
                self.lines[self.cy].insert(self.cx, c);
                self.cx += 1;
            }
        }
    }

    pub fn insert_link(&mut self) {
        self.record(Edit::Other);
        if self.has_selection() {
            let t = self.selected_text().unwrap_or_default();
            self.delete_selection();
            self.insert_raw(&format!("[{}]()", &*t));
            self.cx -= 1; // inside the parentheses
        } else {
            self.lines[self.cy].splice(self.cx..self.cx, "[]()".chars());
            self.cx += 1; // inside the brackets
        }
    }

    pub fn cycle_heading(&mut self) {
        self.record(Edit::Other);
        let l = &mut self.lines[self.cy];
        let n = l.iter().take_while(|c| **c == '#').count();
        let has = n > 0 && l.get(n) == Some(&' ');
        if has {
            if n < 3 {
                l.insert(0, '#');
                self.cx += 1;
            } else {
                l.drain(0..n + 1);
                self.cx = self.cx.saturating_sub(n + 1);
            }
        } else {
            l.splice(0..0, "# ".chars());
            self.cx += 2;
        }
    }

    pub fn toggle_list(&mut self) {
        self.record(Edit::Other);
        let (y1, y2) = match self.sel() {
            Some(((a, _), (b, _))) => (a, b),
            None => (self.cy, self.cy),
        };
        let all = (y1..=y2).all(|y| self.lines[y].starts_with(&['-', ' ']));
        for y in y1..=y2 {
            if all {
                self.lines[y].drain(0..2);
            } else if !self.lines[y].starts_with(&['-', ' ']) {
                self.lines[y].splice(0..0, "- ".chars());
            }
        }
        self.cx = self.cx.min(self.lines[self.cy].len());
        self.anchor = None;
    }

    // ------------------------------------------------------------ movement

    fn seg_of(&self, y: usize, x: usize) -> (usize, Vec<(usize, usize)>) {
        let segs = wrap(&self.lines[y], self.width);
        let i = segs.iter().position(|(s, e)| x >= *s && x < *e).unwrap_or(segs.len() - 1);
        (i, segs)
    }

    fn begin_move(&mut self, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some((self.cy, self.cx));
            }
        } else {
            self.anchor = None;
        }
    }

    pub fn left(&mut self, extend: bool) {
        if !extend {
            if let Some((a, _)) = self.sel() {
                self.anchor = None;
                self.cy = a.0;
                self.cx = a.1;
                return;
            }
        }
        self.begin_move(extend);
        if self.cx > 0 {
            self.cx -= 1;
        } else if self.cy > 0 {
            self.cy -= 1;
            self.cx = self.lines[self.cy].len();
        }
        self.want_col = None;
    }

    pub fn right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, b)) = self.sel() {
                self.anchor = None;
                self.cy = b.0;
                self.cx = b.1;
                return;
            }
        }
        self.begin_move(extend);
        if self.cx < self.lines[self.cy].len() {
            self.cx += 1;
        } else if self.cy + 1 < self.lines.len() {
            self.cy += 1;
            self.cx = 0;
        }
        self.want_col = None;
    }

    pub fn word_left(&mut self, extend: bool) {
        self.begin_move(extend);
        loop {
            if self.cx == 0 {
                if self.cy == 0 { break }
                self.cy -= 1;
                self.cx = self.lines[self.cy].len();
                break;
            }
            let l = &self.lines[self.cy];
            while self.cx > 0 && l[self.cx - 1] == ' ' { self.cx -= 1 }
            while self.cx > 0 && l[self.cx - 1] != ' ' { self.cx -= 1 }
            break;
        }
        self.want_col = None;
    }

    pub fn word_right(&mut self, extend: bool) {
        self.begin_move(extend);
        let l = &self.lines[self.cy];
        if self.cx >= l.len() {
            if self.cy + 1 < self.lines.len() {
                self.cy += 1;
                self.cx = 0;
            }
        } else {
            while self.cx < l.len() && l[self.cx] != ' ' { self.cx += 1 }
            while self.cx < l.len() && l[self.cx] == ' ' { self.cx += 1 }
        }
        self.want_col = None;
    }

    pub fn home(&mut self, extend: bool) {
        self.begin_move(extend);
        let (i, segs) = self.seg_of(self.cy, self.cx);
        self.cx = segs[i].0;
        self.want_col = None;
    }

    pub fn end(&mut self, extend: bool) {
        self.begin_move(extend);
        let (i, segs) = self.seg_of(self.cy, self.cx);
        let last = i + 1 == segs.len();
        self.cx = if last { segs[i].1 } else { segs[i].1.saturating_sub(1).max(segs[i].0) };
        self.want_col = None;
    }

    pub fn doc_start(&mut self, extend: bool) {
        self.begin_move(extend);
        self.cy = 0;
        self.cx = 0;
    }

    pub fn doc_end(&mut self, extend: bool) {
        self.begin_move(extend);
        self.cy = self.lines.len() - 1;
        self.cx = self.lines[self.cy].len();
    }

    fn col_in_seg(&self, y: usize, seg: (usize, usize), want: usize, last: bool) -> usize {
        let l = &self.lines[y];
        let mut w = 0;
        let mut x = seg.0;
        while x < seg.1 && w + cw(l[x]) <= want {
            w += cw(l[x]);
            x += 1;
        }
        if !last && x >= seg.1 {
            x = seg.1.saturating_sub(1).max(seg.0);
        }
        x
    }

    pub fn up(&mut self, extend: bool) {
        self.begin_move(extend);
        let (i, segs) = self.seg_of(self.cy, self.cx);
        let want = self.want_col.unwrap_or_else(|| width_of(&self.lines[self.cy][segs[i].0..self.cx]));
        self.want_col = Some(want);
        if i > 0 {
            self.cx = self.col_in_seg(self.cy, segs[i - 1], want, false);
        } else if self.cy > 0 {
            self.cy -= 1;
            let s = wrap(&self.lines[self.cy], self.width);
            let last = s.len() - 1;
            self.cx = self.col_in_seg(self.cy, s[last], want, true);
        } else {
            self.cx = 0;
        }
    }

    pub fn down(&mut self, extend: bool) {
        self.begin_move(extend);
        let (i, segs) = self.seg_of(self.cy, self.cx);
        let want = self.want_col.unwrap_or_else(|| width_of(&self.lines[self.cy][segs[i].0..self.cx]));
        self.want_col = Some(want);
        if i + 1 < segs.len() {
            self.cx = self.col_in_seg(self.cy, segs[i + 1], want, i + 2 == segs.len());
        } else if self.cy + 1 < self.lines.len() {
            self.cy += 1;
            let s = wrap(&self.lines[self.cy], self.width);
            self.cx = self.col_in_seg(self.cy, s[0], want, s.len() == 1);
        } else {
            self.cx = self.lines[self.cy].len();
        }
    }

    pub fn page(&mut self, down: bool, extend: bool) {
        for _ in 0..self.height.saturating_sub(1).max(1) {
            if down { self.down(extend) } else { self.up(extend) }
        }
    }

    // ------------------------------------------------------------ search

    /// Select the next case-insensitive match after (or before) the cursor. Returns found.
    pub fn find(&mut self, q: &str, forward: bool) -> bool {
        if q.is_empty() {
            return false;
        }
        let ql: Vec<char> = q.to_lowercase().chars().collect();
        let n = self.lines.len();
        let lower = |l: &Vec<char>| -> Vec<char> { l.iter().flat_map(|c| c.to_lowercase()).collect() };
        for step in 0..=n {
            let y = if forward { (self.cy + step) % n } else { (self.cy + n - step % n) % n };
            let l = lower(&self.lines[y]);
            if l.len() != self.lines[y].len() {
                continue; // case folding changed the length: skip exotic lines
            }
            let positions: Vec<usize> = (0..l.len().saturating_sub(ql.len() - 1)).filter(|i| l[*i..*i + ql.len()] == ql[..]).collect();
            let pick = if forward {
                positions.into_iter().find(|p| step > 0 || *p >= self.cx.max(if self.has_selection() { self.cx } else { 0 }) && (*p > self.cx || !self.has_selection()))
                    .or(None)
            } else {
                positions.into_iter().rev().find(|p| step > 0 || *p + ql.len() <= self.cx.saturating_sub(if self.has_selection() { ql.len() } else { 0 }))
            };
            if let Some(p) = pick {
                self.cy = y;
                self.anchor = Some((y, p));
                self.cx = p + ql.len();
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------ drawing

    /// (visual row of the cursor relative to the top anchor, or None if outside)
    fn ensure_visible(&mut self) {
        let (ci, _) = self.seg_of(self.cy, self.cx);
        if self.cy < self.top_line || (self.cy == self.top_line && ci < self.top_sub) {
            self.top_line = self.cy;
            self.top_sub = ci;
            return;
        }
        loop {
            let mut rows = 0usize;
            let mut y = self.top_line;
            let mut found = false;
            while y <= self.cy {
                let segs = wrap(&self.lines[y], self.width);
                let from = if y == self.top_line { self.top_sub.min(segs.len() - 1) } else { 0 };
                if y == self.cy {
                    rows += ci.saturating_sub(from);
                    found = true;
                } else {
                    rows += segs.len() - from;
                }
                y += 1;
                if rows >= self.height {
                    break;
                }
            }
            if found && rows < self.height {
                break;
            }
            // advance the top by one visual row
            let segs = wrap(&self.lines[self.top_line], self.width);
            if self.top_sub + 1 < segs.len() {
                self.top_sub += 1;
            } else if self.top_line < self.cy {
                self.top_line += 1;
                self.top_sub = 0;
            } else {
                break;
            }
        }
    }

    pub fn render(&mut self, th: &ThemeCtx, show_cursor: bool) -> Vec<Line<'static>> {
        self.ensure_visible();
        // fence state at the top line
        let mut in_code = false;
        for l in &self.lines[..self.top_line] {
            in_code = style_line(l, th, in_code).1;
        }
        let sel = self.sel();
        let mut out = Vec::new();
        let mut y = self.top_line;
        let mut first = true;
        while y < self.lines.len() && out.len() < self.height {
            let line = &self.lines[y];
            let (styles, next) = style_line(line, th, in_code);
            let segs = wrap(line, self.width);
            for (si, (s, e)) in segs.iter().enumerate() {
                if first && si < self.top_sub {
                    continue;
                }
                if out.len() >= self.height {
                    break;
                }
                let mut spans: Vec<Span<'static>> = Vec::new();
                let last_seg = si + 1 == segs.len();
                let upto = if last_seg { *e + 1 } else { *e };
                for x in *s..upto {
                    let (ch, mut st) = if x < line.len() { (line[x], styles[x]) } else { (' ', th.a4()) };
                    let selected = sel.map_or(false, |(a, b)| (y, x) >= a && (y, x) < b);
                    if selected {
                        st = st.bg(th.c(th.pal.a3)).fg(th.c(th.pal.bg));
                    }
                    if show_cursor && y == self.cy && x == self.cx && (x < *e || last_seg) {
                        st = st.add_modifier(Modifier::REVERSED);
                    }
                    if x >= line.len() && !(show_cursor && y == self.cy && x == self.cx) {
                        continue;
                    }
                    spans.push(Span::styled(ch.to_string(), st));
                }
                out.push(Line::from(spans));
            }
            first = false;
            in_code = next;
            y += 1;
        }
        out
    }

    pub fn position(&self) -> (usize, usize) {
        (self.cy + 1, self.cx + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{preset, ThemeCtx};

    fn ed(t: &str) -> Editor {
        Editor::from_text(t)
    }
    fn typ(e: &mut Editor, s: &str) {
        for c in s.chars() {
            e.insert_char(c);
        }
    }

    #[test]
    fn typing_and_text_roundtrip() {
        let mut e = ed("");
        typ(&mut e, "hello");
        e.newline();
        typ(&mut e, "world");
        assert_eq!(&*e.text(), "hello\nworld");
        assert!(e.dirty);
        assert_eq!(e.word_count(), 2);
    }

    #[test]
    fn undo_redo_with_typing_coalesced() {
        let mut e = ed("");
        typ(&mut e, "abc");
        e.newline();
        typ(&mut e, "def");
        e.undo();
        assert_eq!(&*e.text(), "abc\n");
        e.undo();
        assert_eq!(&*e.text(), "abc");
        e.undo();
        assert_eq!(&*e.text(), "");
        e.redo();
        e.redo();
        assert_eq!(&*e.text(), "abc\n");
    }

    #[test]
    fn list_continuation_numbering_and_exit() {
        let mut e = ed("- one");
        e.doc_end(false);
        e.newline();
        assert_eq!(&*e.text(), "- one\n- ");
        typ(&mut e, "two");
        e.newline();
        e.newline(); // empty item ends the list
        assert_eq!(&*e.text(), "- one\n- two\n");
        let mut n = ed("9. nine");
        n.doc_end(false);
        n.newline();
        assert_eq!(&*n.text(), "9. nine\n10. ");
        let mut t = ed("- [x] done");
        t.doc_end(false);
        t.newline();
        assert_eq!(&*t.text(), "- [x] done\n- [ ] ");
    }

    #[test]
    fn selection_cut_and_replace() {
        let mut e = ed("hello world");
        e.doc_start(false);
        for _ in 0..5 {
            e.right(true);
        }
        assert_eq!(&*e.selected_text().unwrap(), "hello");
        assert_eq!(&*e.cut().unwrap(), "hello");
        assert_eq!(&*e.text(), " world");
        e.select_all();
        e.insert_char('x');
        assert_eq!(&*e.text(), "x");
    }

    #[test]
    fn multiline_selection_delete() {
        let mut e = ed("ab\ncd\nef");
        e.doc_start(false);
        e.right(false);
        e.down(true);
        e.down(true);
        assert_eq!(&*e.selected_text().unwrap(), "b\ncd\ne");
        e.backspace();
        assert_eq!(&*e.text(), "af");
    }

    #[test]
    fn bold_italic_code_toggle_and_unwrap() {
        let mut e = ed("make this bold");
        e.cx = 9;
        e.anchor = Some((0, 5));
        e.toggle_inline("**");
        assert_eq!(&*e.text(), "make **this** bold");
        e.toggle_inline("**"); // markers just outside the selection are removed
        assert_eq!(&*e.text(), "make this bold");
        let mut c = ed("");
        c.toggle_inline("`");
        typ(&mut c, "x");
        assert_eq!(&*c.text(), "`x`");
    }

    #[test]
    fn toggling_twice_steps_out_of_the_markup_without_stray_markers() {
        let mut e = ed("");
        typ(&mut e, "Some ");
        e.toggle_inline("**");
        typ(&mut e, "bold");
        e.toggle_inline("**");
        typ(&mut e, " and ");
        e.toggle_inline("*");
        typ(&mut e, "italic");
        e.toggle_inline("*");
        typ(&mut e, " and ");
        e.toggle_inline("`");
        typ(&mut e, "code");
        e.toggle_inline("`");
        typ(&mut e, ".");
        assert_eq!(&*e.text(), "Some **bold** and *italic* and `code`.");
        // italic inside bold must not eat half of the closing bold marker
        let mut b = ed("");
        b.toggle_inline("**");
        b.toggle_inline("*");
        typ(&mut b, "x");
        b.toggle_inline("*");
        b.toggle_inline("**");
        typ(&mut b, "!");
        assert_eq!(&*b.text(), "***x***!");
    }

    #[test]
    fn link_heading_and_list_helpers() {
        let mut e = ed("site");
        e.select_all();
        e.insert_link();
        assert_eq!(&*e.text(), "[site]()");
        typ(&mut e, "https://e.x");
        assert_eq!(&*e.text(), "[site](https://e.x)");
        let mut h = ed("Title");
        h.cycle_heading();
        h.cycle_heading();
        h.cycle_heading();
        assert_eq!(&*h.text(), "### Title");
        h.cycle_heading();
        assert_eq!(&*h.text(), "Title");
        let mut l = ed("a\nb");
        l.select_all();
        l.toggle_list();
        assert_eq!(&*l.text(), "- a\n- b");
        l.select_all();
        l.toggle_list();
        assert_eq!(&*l.text(), "a\nb");
    }

    #[test]
    fn wrapping_is_word_aware_and_movement_follows_visual_rows() {
        let segs = wrap(&"aaaa bbbb cccc".chars().collect::<Vec<_>>(), 8);
        assert_eq!(segs, vec![(0, 5), (5, 10), (10, 14)]);
        let mut e = ed("aaaa bbbb cccc\nxy");
        e.set_viewport(10, 10); // minimum viewport width is 10
        e.doc_start(false);
        e.right(false);
        e.right(false);
        e.down(false);
        assert_eq!((e.cy, e.cx), (0, 12), "moves to the wrapped row below, same column");
        e.down(false);
        assert_eq!((e.cy, e.cx), (1, 2));
        e.up(false);
        assert_eq!(e.cy, 0);
    }

    #[test]
    fn wide_characters_do_not_break_layout() {
        let mut e = ed("\u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30b9}\u{30c8}");
        e.set_viewport(6, 5);
        let segs = wrap(&e.lines[0], 6);
        assert!(segs.iter().all(|(s, t)| e.lines[0][*s..*t].iter().map(|c| cw(*c)).sum::<usize>() <= 6));
        e.down(false);
    }

    #[test]
    fn find_cycles_through_matches() {
        let mut e = ed("One two\nthree TWO\nfour");
        assert!(e.find("two", true));
        assert_eq!((e.cy, e.cx), (0, 7));
        assert!(e.find("two", true));
        assert_eq!(e.cy, 1);
        assert!(e.find("two", true));
        assert_eq!(e.cy, 0, "wraps around");
        assert!(!e.find("zzz", true));
    }

    #[test]
    fn paste_normalises_newlines_and_controls() {
        let mut e = ed("");
        e.insert_str("a\r\nb\tc\u{7}d");
        assert_eq!(&*e.text(), "a\nb cd");
    }

    #[test]
    fn size_limit_is_enforced() {
        let mut e = ed(&"x".repeat(MAX_CHARS));
        e.doc_end(false);
        e.insert_char('y');
        e.insert_str("zzz");
        e.newline();
        assert_eq!(e.char_count(), MAX_CHARS);
    }

    #[test]
    fn render_marks_cursor_and_selection_and_scrolls() {
        let th = ThemeCtx::new(preset("Mint"), true);
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let mut e = ed(&text);
        e.set_viewport(30, 10);
        for _ in 0..50 {
            e.down(false);
        }
        let r = e.render(&th, true);
        assert_eq!(r.len(), 10);
        let joined: String = r.iter().flat_map(|l| l.spans.iter().map(|s| s.content.to_string())).collect::<Vec<_>>().join("");
        assert!(joined.contains("line 50"));
        assert!(!joined.contains("line 5\n"));
    }

    #[test]
    fn random_operations_never_break_invariants() {
        let mut e = ed("start\n- item\n```\ncode\n```");
        e.set_viewport(12, 6);
        let th = ThemeCtx::new(preset("Delta"), true);
        let mut x = 0x2545F491u32;
        for _ in 0..4000 {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            match x % 22 {
                0 => e.insert_char('a'),
                1 => e.insert_char(' '),
                2 => e.newline(),
                3 => e.backspace(),
                4 => e.delete(),
                5 => e.left(x % 2 == 0),
                6 => e.right(x % 2 == 0),
                7 => e.up(x % 2 == 0),
                8 => e.down(x % 2 == 0),
                9 => e.home(false),
                10 => e.end(x % 2 == 0),
                11 => e.undo(),
                12 => e.redo(),
                13 => e.toggle_inline("**"),
                14 => e.insert_link(),
                15 => e.cycle_heading(),
                16 => e.toggle_list(),
                17 => { e.cut(); }
                18 => e.word_left(x % 2 == 0),
                19 => e.word_right(x % 2 == 0),
                20 => e.insert_str("p\nq"),
                _ => e.select_all(),
            }
            assert!(e.cy < e.lines.len() && e.cx <= e.lines[e.cy].len(), "cursor out of range");
            let _ = e.render(&th, true);
        }
    }
}
