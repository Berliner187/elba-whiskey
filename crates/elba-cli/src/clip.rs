use std::io::Write;
use std::process::{Command, Stdio};

fn candidates() -> Vec<(&'static str, &'static [&'static str])> {
    if cfg!(target_os = "macos") {
        vec![("pbcopy", &[])]
    } else {
        vec![
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    }
}

/// Put text on the system clipboard through the platform tool (no extra dependencies).
pub fn copy(text: &str) -> Result<(), String> {
    for (cmd, args) in candidates() {
        let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
        return Ok(());
    }
    Err("no clipboard tool found (pbcopy / wl-copy / xclip / xsel)".into())
}

pub fn clear() {
    let _ = copy("");
}
