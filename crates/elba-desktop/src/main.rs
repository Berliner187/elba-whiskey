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
        .window(iced::window::Settings {
            size: iced::Size::new(1200.0, 720.0),
            icon: window_icon(),
            position: iced::window::Position::Centered,
            ..Default::default()
        })
        .run()
}

/// The window icon (Windows and Linux). On macOS the Dock icon comes from Elba.app, which
/// `scripts/bundle-macos.sh` builds from the same picture.
fn window_icon() -> Option<iced::window::Icon> {
    let p = elba_app::view::decode_picture(include_bytes!("../../../assets/macos/icon-1024.png")).ok()?;
    iced::window::icon::from_rgba(p.rgba.to_vec(), p.width, p.height).ok()
}
