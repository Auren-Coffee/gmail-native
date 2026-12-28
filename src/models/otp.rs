//! Detection and safe handling of standalone 4- and 6-digit verification codes (OTP / 2FA).
//!
//! Pure safe Rust with no extra dependencies. Newer codes automatically supersede older ones
//! when scanning a conversation or inbox list.

use super::message::MessageMeta;

/// Keywords that indicate a 4-digit number like `2026` is actually a code rather than a year.
const OTP_KEYWORDS: &[&str] = &[
    "code",
    "otp",
    "verify",
    "verification",
    "passcode",
    "pin",
    "security",
    "login",
    "log in",
    "sign in",
    "sign-in",
    "one-time",
    "one time",
    "2fa",
    "two-factor",
    "auth",
    "token",
    "confirm",
];

/// Safely overwrites a sensitive string's backing bytes with zeros before clearing it.
pub fn scrub_string(secret: &mut String) {
    // Clearing via byte slice is safe because `0u8` is valid UTF-8.
    let bytes = unsafe_free_zero(secret);
    let _ = bytes;
}

fn unsafe_free_zero(secret: &mut String) -> usize {
    let len = secret.len();
    if len == 0 {
        return 0;
    }
    let zeros = "\0".repeat(len);
    secret.replace_range(.., &zeros);
    secret.clear();
    len
}

/// Returns true if `text` contains any OTP-related context keyword (case-insensitive).
fn has_otp_context(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    OTP_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Strips `<...>` HTML tags into spaces so code extraction works cleanly on HTML emails.
fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(4096));
    let mut in_tag = false;
    let mut in_script_or_style = false;
    let mut tag_buf = String::new();
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                let tag = tag_buf.trim().to_ascii_lowercase();
                if tag.starts_with("script") || tag.starts_with("style") {
                    in_script_or_style = true;
                } else if tag.starts_with("/script") || tag.starts_with("/style") {
                    in_script_or_style = false;
                }
                tag_buf.clear();
                in_tag = false;
                out.push(' ');
            } else if tag_buf.len() < 32 {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else if !in_script_or_style {
            out.push(ch);
        }
    }
    out
}

/// Finds standalone 4-digit or 6-digit integer codes in `text`.
///
/// Prefers 6-digit codes over 4-digit codes. Skips 4-digit numbers in `1900..=2099`
/// (typically calendar years) unless `text` contains explicit OTP-context keywords.
pub fn extract_code(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let context = has_otp_context(text);
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut best_four: Option<String> = None;

    let mut i = 0;
    while i < len {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && chars[i].is_ascii_digit() {
            i += 1;
        }
        let end = i;
        let digit_len = end - start;
        if digit_len != 4 && digit_len != 6 {
            continue;
        }

        // Reject numbers attached to letters, underscores, or other digits/slashes/colons
        // that typically indicate URLs, hex ids, timestamps, or version strings.
        let left_ok = start == 0 || {
            let prev = chars[start - 1];
            !prev.is_ascii_alphanumeric() && prev != '_' && prev != '/' && prev != '#'
        };
        let right_ok = end == len || {
            let next = chars[end];
            !next.is_ascii_alphanumeric() && next != '_' && next != '/'
        };
        if !left_ok || !right_ok {
            continue;
        }

        let token: String = chars[start..end].iter().collect();
        if digit_len == 6 {
            return Some(token);
        }
        if digit_len == 4 && best_four.is_none() {
            if let Ok(num) = token.parse::<u32>() {
                let looks_like_year = (1900..=2099).contains(&num);
                if !looks_like_year || context {
                    best_four = Some(token);
                }
            }
        }
    }

    best_four
}

/// Extracts the best standalone verification code from a thread summary's subject or snippet.
pub fn extract_from_thread(subject: &str, snippet: &str) -> Option<String> {
    extract_code(subject).or_else(|| extract_code(snippet))
}

/// Extracts the best standalone verification code from a full message.
pub fn extract_from_message(message: &MessageMeta) -> Option<String> {
    if let Some(code) = extract_code(&message.subject) {
        return Some(code);
    }
    if let Some(body) = &message.body {
        if !body.text.is_empty() {
            if let Some(code) = extract_code(&body.text) {
                return Some(code);
            }
        }
        if let Some(html) = &body.html {
            let stripped = strip_tags(html);
            if let Some(code) = extract_code(&stripped) {
                return Some(code);
            }
        }
    }
    extract_code(&message.snippet)
}

/// Returns `(message_id, code)` for the **newest** message in a conversation that contains
/// a standalone 4- or 6-digit verification code. Newer messages automatically supersede older ones.
pub fn latest_code_in_conversation(messages: &[MessageMeta]) -> Option<(String, String)> {
    let mut ordered: Vec<&MessageMeta> = messages.iter().collect();
    ordered.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
    for message in ordered {
        if let Some(code) = extract_from_message(message) {
            return Some((message.id.clone(), code));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_six_digit_code() {
        assert_eq!(
            extract_code("Your Google verification code is 482913."),
            Some("482913".to_owned())
        );
    }

    #[test]
    fn prefers_six_over_four() {
        assert_eq!(
            extract_code("2026 security alert: code is 918273"),
            Some("918273".to_owned())
        );
    }

    #[test]
    fn skips_years_without_context() {
        assert_eq!(extract_code("Annual Report 2026 published"), None);
    }

    #[test]
    fn accepts_four_digit_code_with_context() {
        assert_eq!(
            extract_code("Your login PIN is 4821"),
            Some("4821".to_owned())
        );
    }

    #[test]
    fn ignores_alphanumeric_and_hex() {
        assert_eq!(extract_code("Order #ab123456 confirmed"), None);
        assert_eq!(extract_code("https://example.com/123456/next"), None);
    }

    #[test]
    fn scrub_clears_string() {
        let mut s = "482913".to_owned();
        scrub_string(&mut s);
        assert!(s.is_empty());
    }
}
