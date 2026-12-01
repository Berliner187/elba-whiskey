#![deny(unsafe_code)]
mod anim;
mod app;
mod clip;
mod config;
mod decor;
mod editor;
mod form;
mod markdown;
mod gen;
mod theme;
mod util;

use app::App;
use crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), DisableBracketedPaste, LeaveAlternateScreen, crossterm::cursor::Show);
}

fn usage() {
    println!("Elba {} \"{}\" - encrypted local vault for the terminal", app::RELEASE, app::CODENAME);
    println!();
    println!("USAGE: elba [--vault PATH] | --selftest | --version | --help");
    println!();
    println!("  --vault PATH   use this vault file (default: ~/.elba/vault.elba, or $ELBA_VAULT)");
    println!("  --selftest     run the known-answer self-tests and exit");
    println!("  ELBA_HOME      directory for the vault and settings (default ~/.elba)");
}

fn main() -> io::Result<()> {
    let mut vault_path: Option<PathBuf> = std::env::var_os("ELBA_VAULT").map(PathBuf::from);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--help" | "-h" => {
                usage();
                return Ok(());
            }
            "--version" | "-V" => {
                println!("elba {} ({})", app::RELEASE, app::CODENAME);
                return Ok(());
            }
            "--selftest" => {
                let mut ok = true;
                for c in elba_core::selftest() {
                    println!("[ {} ] - {}", if c.ok { " OK " } else { "FAIL" }, c.name);
                    ok &= c.ok;
                }
                std::process::exit(if ok { 0 } else { 1 });
            }
            "--vault" => match args.next() {
                Some(p) => vault_path = Some(PathBuf::from(p)),
                None => {
                    eprintln!("--vault needs a path");
                    std::process::exit(2);
                }
            },
            other => {
                eprintln!("unknown argument: {other}");
                usage();
                std::process::exit(2);
            }
        }
    }

    elba_platform::hardening::apply();
    let home = config::home_dir();
    let cfg = config::Config::load(&home);
    let path = vault_path.unwrap_or_else(|| home.join("vault.elba"));
    let mut app = App::new(path, home, cfg, None);

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));

    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste, crossterm::cursor::Hide)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    let mut last = Instant::now();
    let result: io::Result<()> = (|| {
        loop {
            terminal.draw(|f| app.draw(f))?;
            if app.has_pending() {
                app.run_pending();
                last = Instant::now();
                continue;
            }
            let timeout = if app.animating() { Duration::from_millis(33) } else { Duration::from_millis(250) };
            if event::poll(timeout)? {
                match event::read()? {
                    Event::Key(k) => app.on_key(k),
                    Event::Paste(text) => app.on_paste(text),
                    _ => {}
                }
            }
            let now = Instant::now();
            app.tick(now - last);
            last = now;
            if app.quit {
                break;
            }
        }
        Ok(())
    })();

    app.shutdown();
    restore_terminal();
    result
}
