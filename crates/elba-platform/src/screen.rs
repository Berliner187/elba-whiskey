//! What the operating system can see of our window and keystrokes.
#![allow(unsafe_code)]

/// Hide every window of this process from screenshots and screen recording
/// (macOS `NSWindow.sharingType = none`). Returns how many windows were changed.
/// Call again until it returns non-zero: the window may not exist yet at start-up.
/// Other platforms: 0 for now.
pub fn exclude_windows_from_capture() -> usize {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSWindowSharingType};
        let Some(mtm) = MainThreadMarker::new() else { return 0 };
        let app = NSApplication::sharedApplication(mtm);
        let windows = app.windows();
        let n = windows.len();
        for w in windows.iter() {
            w.setSharingType(NSWindowSharingType::None);
        }
        n
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

/// macOS "secure event input": while on, other processes cannot read our keystrokes through
/// event taps (keyloggers built on them). Turn it on while a password field has focus.
/// The OS keeps a counter, so this type tracks its own state and never double-enables.
pub struct SecureInput {
    on: bool,
}

#[cfg(target_os = "macos")]
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn EnableSecureEventInput() -> i32;
    fn DisableSecureEventInput() -> i32;
}

impl SecureInput {
    pub fn new() -> SecureInput {
        SecureInput { on: false }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn set(&mut self, want: bool) {
        if want == self.on {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: argument-less C functions from Carbon; calls are balanced by `self.on`.
            let status = unsafe { if want { EnableSecureEventInput() } else { DisableSecureEventInput() } };
            if status != 0 {
                return; // the OS refused: keep our idea of the state in line with reality
            }
        }
        self.on = want;
    }
}

impl Default for SecureInput {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SecureInput {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_input_state_never_double_enables() {
        let mut s = SecureInput::new();
        assert!(!s.is_on());
        s.set(false);
        assert!(!s.is_on());
        #[cfg(not(target_os = "macos"))]
        {
            s.set(true);
            assert!(s.is_on());
            s.set(true);
            s.set(false);
            assert!(!s.is_on());
        }
    }
}
