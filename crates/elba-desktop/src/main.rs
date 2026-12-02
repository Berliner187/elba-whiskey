#![forbid(unsafe_code)]
use elba_desktop::app::Elba;
use elba_desktop::{theme, FONT_BOLD, FONT_MEDIUM, FONT_REGULAR};

fn main() -> iced::Result {
    elba_platform::hardening::apply();
    iced::application(Elba::boot, Elba::update, Elba::view)
        .title("Elba")
        .theme(|_: &Elba| theme::theme())
        .subscription(Elba::subscription)
        .font(FONT_REGULAR)
        .font(FONT_MEDIUM)
        .font(FONT_BOLD)
        .default_font(iced::Font::with_name("IBM Plex Mono"))
        .window_size((1200.0, 720.0))
        .centered()
        .run()
}
