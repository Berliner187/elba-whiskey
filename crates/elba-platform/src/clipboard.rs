//! The system clipboard, used for secrets.
//!
//! Rules (SPEC.md S12 to S16): native API only, content marked so clipboard-history tools skip
//! it, and clearing only if the content is still ours (the OS change counter is the proof).

/// The system clipboard as the clipboard guard needs it. The real implementation is
/// [`SystemClipboard`]; tests use a fake.
pub trait Clipboard {
    /// Put a secret on the clipboard. Returns a token that identifies this exact content
    /// (the OS change counter).
    fn set_secret(&mut self, text: &str) -> Result<u64, String>;
    /// Clear the clipboard only if its content is still the one identified by `token`.
    /// Must never wipe something the user copied afterwards.
    fn clear_if_unchanged(&mut self, token: u64);
}

#[derive(Default)]
pub struct SystemClipboard;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use super::{Clipboard, SystemClipboard};
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::{NSArray, NSData, NSString};

    /// Respected by clipboard managers (Maccy, Paste, Alfred, ...): do not record.
    const CONCEALED: &str = "org.nspasteboard.ConcealedType";
    /// Content is short-lived.
    const TRANSIENT: &str = "org.nspasteboard.TransientType";

    impl Clipboard for SystemClipboard {
        fn set_secret(&mut self, text: &str) -> Result<u64, String> {
            // SAFETY: NSPasteboard calls with valid, live Objective-C objects created here;
            // `NSPasteboardTypeString` is a constant provided by AppKit.
            unsafe {
                let pb = NSPasteboard::generalPasteboard();
                let concealed = NSString::from_str(CONCEALED);
                let transient = NSString::from_str(TRANSIENT);
                let types = NSArray::from_slice(&[NSPasteboardTypeString, &*concealed, &*transient]);
                pb.declareTypes_owner(&types, None);
                let ok = pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString);
                pb.setData_forType(Some(&NSData::new()), &concealed);
                pb.setData_forType(Some(&NSData::new()), &transient);
                if !ok {
                    return Err("the clipboard refused the text".into());
                }
                Ok(pb.changeCount() as u64)
            }
        }

        fn clear_if_unchanged(&mut self, token: u64) {
            let pb = NSPasteboard::generalPasteboard();
            if pb.changeCount() as u64 == token {
                pb.clearContents();
            }
        }
    }
}

/// No secure clipboard on this platform yet. Fail loudly rather than copy insecurely.
#[cfg(not(target_os = "macos"))]
impl Clipboard for SystemClipboard {
    fn set_secret(&mut self, _text: &str) -> Result<u64, String> {
        Err("a secure clipboard is not available on this platform yet".into())
    }
    fn clear_if_unchanged(&mut self, _token: u64) {}
}
