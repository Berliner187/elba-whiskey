use crate::theme::ThemeCtx;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::{Line, Span};
use zeroize::{Zeroize, Zeroizing};

pub struct Field {
    pub label: String,
    pub value: Zeroizing<String>,
    pub masked: bool,
}

impl Field {
    pub fn new(label: &str, masked: bool) -> Field {
        Field { label: label.to_string(), value: Zeroizing::new(String::new()), masked }
    }
    pub fn with(label: &str, masked: bool, value: &str) -> Field {
        Field { label: label.to_string(), value: Zeroizing::new(value.to_string()), masked }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FormEvent {
    None,
    Submit,
    Cancel,
}

/// Prompt-style form in the spirit of Delta's `template_input`.
pub struct Form {
    pub fields: Vec<Field>,
    pub focus: usize,
}

impl Form {
    pub fn new(fields: Vec<Field>) -> Form {
        Form { fields, focus: 0 }
    }

    pub fn value(&self, i: usize) -> &str {
        &self.fields[i].value
    }

    pub fn clear(&mut self) {
        for f in &mut self.fields {
            f.value.zeroize();
        }
        self.focus = 0;
    }

    pub fn key(&mut self, k: KeyEvent) -> FormEvent {
        let n = self.fields.len();
        match k.code {
            KeyCode::Esc => FormEvent::Cancel,
            KeyCode::Enter => {
                if self.focus + 1 >= n {
                    FormEvent::Submit
                } else {
                    self.focus += 1;
                    FormEvent::None
                }
            }
            KeyCode::Tab | KeyCode::Down => {
                self.focus = (self.focus + 1) % n;
                FormEvent::None
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = (self.focus + n - 1) % n;
                FormEvent::None
            }
            KeyCode::Backspace => {
                self.fields[self.focus].value.pop();
                FormEvent::None
            }
            KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.fields[self.focus].value.zeroize();
                FormEvent::None
            }
            KeyCode::Char(c)
                if !k.modifiers.contains(KeyModifiers::CONTROL) && !k.modifiers.contains(KeyModifiers::ALT) =>
            {
                if self.fields[self.focus].value.chars().count() < 512 {
                    self.fields[self.focus].value.push(c);
                }
                FormEvent::None
            }
            _ => FormEvent::None,
        }
    }

    /// One prompt line per field: ` Label: value█`.
    pub fn lines(&self, th: &ThemeCtx, blink_on: bool) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        for (i, f) in self.fields.iter().enumerate() {
            let shown: String = if f.masked { "*".repeat(f.value.chars().count()) } else { f.value.to_string() };
            let focused = i == self.focus;
            let mut spans = vec![
                Span::styled(format!(" {} ", f.label), th.a1()),
                Span::styled(shown, th.a4()),
            ];
            if focused {
                spans.push(Span::styled(if blink_on { "\u{2588}" } else { " " }, th.a4()));
            }
            out.push(Line::from(spans));
            out.push(Line::from(""));
        }
        out
    }
}
