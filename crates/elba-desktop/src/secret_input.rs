//! The password field (SPEC S5, S8, S9).
//!
//! Unlike `iced::widget::text_input`, this widget never owns, copies or hands out the whole
//! password. It reports single edits ([`SecretEdit`]) to the application, which applies them
//! to a fixed-size wiped buffer, and it draws a mask that does not depend on how many
//! characters were typed: nothing on screen shows the length. Residual risk, documented:
//! the windowing layer holds each typed character briefly in its own event.
use crate::theme::{self, a3, a4, blue, bg, mint};
use elba_app::secret::SecretEdit;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Text};
use iced::advanced::widget::operation::{self, Operation};
use iced::advanced::widget::{self, tree, Tree};
use iced::advanced::{mouse, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key};
use iced::{alignment, Border, Element, Event, Length, Pixels, Point, Rectangle, Size};

/// The mask is always this many bullets once anything is typed.
pub const MASK_BULLETS: usize = 8;
const PAD: f32 = 8.0;

pub struct SecretInput<'a, Message> {
    id: Option<widget::Id>,
    filled: bool,
    width: Length,
    size: f32,
    on_edit: Box<dyn Fn(SecretEdit) -> Message + 'a>,
    on_submit: Option<Message>,
    /// Box and hint text (forms). Without it the prompt and caret say where to type (login).
    frame: Option<&'static str>,
    /// A click outside does not take the focus away (the login box).
    sticky: bool,
}

pub fn secret_input<'a, Message>(filled: bool, on_edit: impl Fn(SecretEdit) -> Message + 'a) -> SecretInput<'a, Message> {
    SecretInput { id: None, filled, width: Length::Fixed(200.0), size: 16.0, on_edit: Box::new(on_edit), on_submit: None, frame: None, sticky: false }
}

impl<'a, Message> SecretInput<'a, Message> {
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }

    /// Draw a box like the other form fields, with `hint` shown while empty.
    pub fn framed(mut self, hint: &'static str) -> Self {
        self.frame = Some(hint);
        self
    }

    /// The caret never leaves: clicking anywhere else keeps typing going into this field.
    pub fn sticky(mut self, on: bool) -> Self {
        self.sticky = on;
        self
    }

    pub fn on_submit(mut self, m: Message) -> Self {
        self.on_submit = Some(m);
        self
    }

    fn height(&self) -> f32 {
        self.size * 1.4 + 12.0
    }
}

/// The caret blinks: on for this long, then off for this long.
const BLINK: std::time::Duration = std::time::Duration::from_millis(530);

struct State {
    focused: bool,
    /// Since when the caret has been blinking (reset by typing, so it stays solid while you type).
    since: std::time::Instant,
}

impl Default for State {
    fn default() -> State {
        State { focused: false, since: std::time::Instant::now() }
    }
}

impl operation::Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }
    fn focus(&mut self) {
        self.focused = true;
        self.since = std::time::Instant::now();
    }
    fn unfocus(&mut self) {
        self.focused = false;
    }
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for SecretInput<'a, Message>
where
    Message: Clone,
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Fixed(self.height()))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(self.width, Length::Fixed(self.height()), Size::ZERO))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, _renderer: &Renderer, operation: &mut dyn Operation) {
        let state = tree.state.downcast_mut::<State>();
        operation.focusable(self.id.as_ref(), layout.bounds(), state);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let over = cursor.is_over(layout.bounds());
                let want = over || self.sticky;
                if want != state.focused {
                    state.focused = want;
                    state.since = std::time::Instant::now();
                    shell.request_redraw();
                }
                if over {
                    shell.capture_event();
                }
            }
            Event::Window(iced::window::Event::RedrawRequested(now)) if state.focused => {
                // Wake up again at the next change of the caret.
                let phase = now.saturating_duration_since(state.since).as_millis() % (2 * BLINK.as_millis());
                let next = if phase < BLINK.as_millis() { BLINK.as_millis() - phase } else { 2 * BLINK.as_millis() - phase };
                shell.request_redraw_at(*now + std::time::Duration::from_millis(next as u64 + 5));
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, text, .. }) if state.focused => {
                state.since = std::time::Instant::now();
                match key.as_ref() {
                    Key::Named(Named::Enter) => {
                        if let Some(m) = &self.on_submit {
                            shell.publish(m.clone());
                        }
                        shell.capture_event();
                    }
                    Key::Named(Named::Backspace) => {
                        let e = if modifiers.command() { SecretEdit::Clear } else { SecretEdit::Backspace };
                        shell.publish((self.on_edit)(e));
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    // Shortcuts (Cmd+L to lock, ...) are not for us.
                    _ if modifiers.command() || modifiers.control() => {}
                    _ => {
                        if let Some(t) = text {
                            if !t.is_empty() && !t.chars().any(|c| c.is_control()) {
                                shell.publish((self.on_edit)(SecretEdit::Insert(t.to_string())));
                                shell.capture_event();
                                shell.request_redraw();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let b = layout.bounds();
        let cy = b.y + b.height / 2.0;
        if let Some(hint) = self.frame {
            renderer.fill_quad(
                Quad {
                    bounds: b,
                    border: Border { color: if state.focused { blue() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    ..Quad::default()
                },
                theme::surface(),
            );
            if !self.filled && !state.focused {
                renderer.fill_text(
                    Text {
                        content: hint.to_string(),
                        bounds: Size::new(b.width, b.height),
                        size: Pixels(self.size - 1.0),
                        line_height: text::LineHeight::default(),
                        font: renderer.default_font(),
                        align_x: text::Alignment::Left,
                        align_y: alignment::Vertical::Center,
                        shaping: text::Shaping::Basic,
                        wrapping: text::Wrapping::None,
                    },
                    Point::new(b.x + PAD, cy),
                    theme::mix(bg(), a3(), 0.6),
                    b,
                );
            }
        }
        if self.filled {
            renderer.fill_text(
                Text {
                    content: "\u{2022}".repeat(MASK_BULLETS),
                    bounds: Size::new(b.width, b.height),
                    size: Pixels(self.size),
                    line_height: text::LineHeight::default(),
                    font: renderer.default_font(),
                    align_x: text::Alignment::Left,
                    align_y: alignment::Vertical::Center,
                    shaping: text::Shaping::Basic,
                    wrapping: text::Wrapping::None,
                },
                Point::new(b.x + PAD, cy),
                a4(),
                b,
            );
        }
        let caret_on = std::time::Instant::now().saturating_duration_since(state.since).as_millis() % (2 * BLINK.as_millis()) < BLINK.as_millis();
        if state.focused && caret_on {
            let advance = self.size * 0.6; // IBM Plex Mono: 600/1000 em
            let n = if self.filled { MASK_BULLETS } else { 0 };
            let caret = Rectangle {
                x: b.x + PAD + n as f32 * advance,
                y: cy - self.size * 0.7,
                width: advance * 0.9,
                height: self.size * 1.4,
            };
            renderer.fill_quad(Quad { bounds: caret, border: Border::default(), ..Quad::default() }, mint());
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

impl<'a, Message, Theme, Renderer> From<SecretInput<'a, Message>> for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: 'a,
    Renderer: text::Renderer<Font = iced::Font> + 'a,
{
    fn from(w: SecretInput<'a, Message>) -> Self {
        Element::new(w)
    }
}
