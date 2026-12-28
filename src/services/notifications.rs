//! Privacy-hardened desktop notifications through the operating system's notification service
//! (`notify-rust`), plus safe auto-clearing clipboard hygiene for verification codes.
//!
//! ## Screen-Capture & Privacy Boundary (Important)
//! Because this crate enforces `unsafe_code = "forbid"`, pure-Rust cannot invoke raw OS FFI
//! capture-exclusion flags directly (`SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` on
//! Windows or `NSWindow.sharingType = NSWindowSharingNone` on macOS). On Linux X11, no universal
//! kernel-enforced capture-proof window flag exists at all; desktop notification daemons
//! (GNOME/KDE/mako/swaync) render popups outside this process.
//!
//! Accordingly, the strongest cross-platform privacy guarantee is **zero-exposure**:
//! - Pair with `NotifyContent::Hidden` so sender, subject, snippet, and digits are never sent
//!   to the OS notification daemon or visible to screen-sharing tools.
//! - On Linux, set `Hint::Transient(true)` so daemons never persist notifications to history logs.
//! - Offer an opaque `"Copy code"` action button when a 4- or 6-digit verification code is
//!   detected — copying the code without displaying its digits on screen or logging it.
//! - Automatically clear the clipboard after [`OTP_CLIPBOARD_TTL_SECS`] (only if it still holds
//!   that code) and scrub temporary code strings in memory.

use std::time::Duration;

use crate::models::notify::Notice;
use crate::models::otp;

const APP_NAME: &str = "Gmail Native";
/// How long a notification stays up, in milliseconds.
const EXPIRE_MS: u32 = 15_000;
/// Seconds before a copied verification code is automatically cleared from the clipboard.
pub const OTP_CLIPBOARD_TTL_SECS: u64 = 45;

/// FNV-1a hash of the notice key, used as a replace id so a newer notice about the same
/// conversation replaces the older one instead of stacking.
#[cfg(all(unix, not(target_os = "macos")))]
fn replace_id(key: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in key.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash.max(1)
}

/// Freedesktop notification bodies may be read as markup, so mail text is escaped there.
/// Windows and macOS show the text as it is.
fn body_text(body: &str) -> String {
    if cfg!(all(unix, not(target_os = "macos"))) {
        body.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    } else {
        body.to_owned()
    }
}

/// Copies a sensitive verification code to the OS clipboard and schedules an automatic
/// clear after `ttl_secs` (only if the clipboard still holds that exact code). Never logs
/// the secret value and scrubs its in-memory buffer afterwards.
pub fn copy_secret_with_ttl(mut secret: String, ttl_secs: u64) -> bool {
    let copied = arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(&secret))
        .is_ok();
    if !copied {
        otp::scrub_string(&mut secret);
        return false;
    }
    let spawned = std::thread::Builder::new()
        .name("gmail-native-clip-clear".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(ttl_secs));
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(current) = cb.get_text() {
                    if current == secret {
                        let _ = cb.set_text("");
                    }
                }
            }
            otp::scrub_string(&mut secret);
        });
    if spawned.is_err() {
        tracing::warn!("could not schedule clipboard auto-clear for verification code");
    }
    true
}

/// Shows `notice` and blocks until it is dismissed, clicked or expires. Call from a thread
/// that may block (a plain `std::thread` or `spawn_blocking`).
pub fn show_blocking(notice: &Notice, on_click: impl FnOnce(String)) {
    let mut note = notify_rust::Notification::new();
    note.appname(APP_NAME)
        .summary(&notice.title)
        .timeout(notify_rust::Timeout::Milliseconds(EXPIRE_MS));
    if !notice.body.is_empty() {
        note.body(&body_text(&notice.body));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        note.id(replace_id(&notice.key));
        // Prevent notification daemons from writing this alert into persistent history logs.
        note.hint(notify_rust::Hint::Transient(true));
        let thread = notice.thread.as_ref().map(|id| id.as_str().to_owned());
        let mut otp_code = notice.otp_code.clone();
        if otp_code.is_some() {
            note.action("copy_otp", "Copy code");
        }
        if thread.is_some() {
            note.action("default", "Open");
        }
        match note.show() {
            Ok(handle) => {
                handle.wait_for_action(|action| match action {
                    "copy_otp" => {
                        if let Some(code) = otp_code.take() {
                            let _ = copy_secret_with_ttl(code, OTP_CLIPBOARD_TTL_SECS);
                        }
                    }
                    "default" => {
                        on_click(thread.clone().unwrap_or_default());
                    }
                    _ => {}
                });
            }
            Err(error) => tracing::warn!(%error, "could not show a notification"),
        }
        if let Some(mut code) = otp_code {
            otp::scrub_string(&mut code);
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = on_click;
        if let Err(error) = note.show() {
            tracing::warn!(%error, "could not show a notification");
        }
    }
}

/// Shows `notice` on its own thread; `on_click` runs there when the person clicks it.
pub fn send(notice: Notice, on_click: impl FnOnce(String) + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("gmail-native-notice".into())
        .spawn(move || show_blocking(&notice, on_click));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the notification thread");
    }
}
