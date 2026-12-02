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

#[cfg(target_os = "macos")]
mod session {
    use std::ffi::{c_char, c_void, CStr};

    pub type CFRef = *const c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> CFRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDictionaryGetValue(dict: CFRef, key: CFRef) -> CFRef;
        fn CFStringCreateWithCString(alloc: CFRef, s: *const c_char, encoding: u32) -> CFRef;
        fn CFBooleanGetValue(b: CFRef) -> u8;
        fn CFRelease(r: CFRef);
    }

    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8

    /// The boolean stored under `key` in the current session dictionary, if present.
    fn flag(dict: CFRef, key: &CStr) -> Option<bool> {
        // SAFETY: `key` is a valid NUL-terminated string; the CFString we create is released
        // below; `dict` is a live dictionary owned by the caller; the value returned by
        // CFDictionaryGetValue is borrowed (not retained) and only read before `dict` is freed.
        unsafe {
            let k = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
            if k.is_null() {
                return None;
            }
            let v = CFDictionaryGetValue(dict, k);
            CFRelease(k);
            if v.is_null() {
                None
            } else {
                Some(CFBooleanGetValue(v) != 0)
            }
        }
    }

    pub fn locked() -> bool {
        // SAFETY: the dictionary is created by a "Copy" function, so we own it and release it
        // exactly once; a null result (no session information) means "not locked".
        unsafe {
            let d = CGSessionCopyCurrentDictionary();
            if d.is_null() {
                return false;
            }
            // Present and true only while the screen is locked; absent otherwise.
            let screen_locked = flag(d, c"CGSSessionScreenIsLocked").unwrap_or(false);
            // False when another user's session is in front (fast user switching).
            let on_console = flag(d, c"kCGSSessionOnConsoleKey").unwrap_or(true);
            CFRelease(d);
            screen_locked || !on_console
        }
    }
}

/// True while the screen is locked, or while another user's session is in front
/// (macOS; SPEC S19). Cheap enough to ask once a second. Other platforms: false for now.
pub fn session_locked() -> bool {
    #[cfg(target_os = "macos")]
    {
        session::locked()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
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
    #[cfg(not(target_os = "macos"))]
    fn session_is_never_reported_locked_off_macos() {
        assert!(!session_locked());
    }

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
