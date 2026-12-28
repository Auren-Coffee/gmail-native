//! What to announce when new mail arrives, and how much the notification reveals.
//!
//! Pure logic only: detecting new conversations and building the text. Showing the
//! notification is `services::notifications`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::thread::{ThreadId, ThreadSummary};

/// How much of a message a notification shows (lock screens and screen sharing can expose it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotifyContent {
    /// Sender and subject.
    Full,
    /// Sender only.
    SenderOnly,
    /// Just "New message" (privacy-safe default so screen-sharers and history logs cannot capture content).
    #[default]
    Hidden,
}

impl NotifyContent {
    pub const ALL: [NotifyContent; 3] = [
        NotifyContent::Full,
        NotifyContent::SenderOnly,
        NotifyContent::Hidden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NotifyContent::Full => "Sender and subject",
            NotifyContent::SenderOnly => "Sender only",
            NotifyContent::Hidden => "Nothing (just “New message”)",
        }
    }
}

/// Which new mail is announced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotifyScope {
    /// Unread mail in the Primary tab (Gmail's default).
    #[default]
    Primary,
    /// Any unread mail that reaches the inbox.
    Inbox,
}

impl NotifyScope {
    pub const ALL: [NotifyScope; 2] = [NotifyScope::Primary, NotifyScope::Inbox];

    pub fn label(self) -> &'static str {
        match self {
            NotifyScope::Primary => "Primary tab only",
            NotifyScope::Inbox => "Whole inbox",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifySettings {
    pub enabled: bool,
    pub content: NotifyContent,
    pub scope: NotifyScope,
    /// Senders to never notify about: each entry is either a full address
    /// ("newsletter@example.com") or, prefixed with `@`, a whole domain ("@example.com").
    /// Matching is case-insensitive. Applied by both the GUI's own notification check and
    /// the background notifier (`gmail-native --background`), so it behaves the same either way.
    pub blacklist: Vec<String>,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            content: NotifyContent::default(),
            scope: NotifyScope::default(),
            blacklist: Vec::new(),
        }
    }
}

/// Normalizes one blacklist entry as typed in Settings: trims whitespace and lower-cases
/// it, so `is_blacklisted` can compare case-insensitively without redoing this per check.
pub fn normalize_blacklist_entry(entry: &str) -> String {
    entry.trim().to_ascii_lowercase()
}

/// Parses the Settings blacklist text box (comma- or newline-separated) into entries,
/// dropping blanks and duplicates.
pub fn parse_blacklist(text: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for raw in text.split([',', '\n']) {
        let entry = normalize_blacklist_entry(raw);
        if !entry.is_empty() && !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    entries
}

/// Whether any of a conversation's sender addresses matches the blacklist (exact address,
/// or a `@domain` entry matching any address at that domain).
pub fn is_blacklisted(sender_emails: &[String], blacklist: &[String]) -> bool {
    if blacklist.is_empty() || sender_emails.is_empty() {
        return false;
    }
    sender_emails.iter().any(|email| {
        let email = email.to_ascii_lowercase();
        blacklist.iter().any(|raw_entry| {
            let entry = normalize_blacklist_entry(raw_entry);
            match entry.strip_prefix('@') {
                Some(domain) => !domain.is_empty() && email.ends_with(&format!("@{domain}")),
                None => !entry.is_empty() && email == entry,
            }
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Notification id: a repeat with the same key replaces the earlier one.
    pub key: String,
    pub title: String,
    pub body: String,
    /// The account that received this mail (used to route clicks to the right mailbox and
    /// isolate notification replacement keys across accounts).
    pub account: Option<String>,
    /// The conversation to open when the notification is clicked.
    pub thread: Option<ThreadId>,
    /// Optional detected 4- or 6-digit verification code. NEVER formatted into `title` or
    /// `body` so screen-sharers and notification history logs cannot capture the digits;
    /// used strictly for an opaque "Copy code" action.
    pub otp_code: Option<String>,
}

/// Unread inbox conversations that were not seen before and whose sender is not
/// blacklisted (see [`is_blacklisted`]).
pub fn new_arrivals<'a>(
    known: &HashSet<String>,
    threads: &'a [ThreadSummary],
    blacklist: &[String],
) -> Vec<&'a ThreadSummary> {
    threads
        .iter()
        .filter(|t| {
            t.unread
                && t.has_label("INBOX")
                && !known.contains(t.id.as_str())
                && !is_blacklisted(&t.sender_emails, blacklist)
        })
        .collect()
}

/// Remembers conversations so they are announced once. Bounded, so a long session cannot grow it.
pub fn remember(known: &mut HashSet<String>, threads: &[ThreadSummary]) {
    if known.len() > 2000 {
        // Gmail ids grow over time: forget the older half, not everything.
        let mut ids: Vec<String> = known.iter().cloned().collect();
        ids.sort_unstable_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        for id in ids.iter().take(ids.len() / 2) {
            known.remove(id);
        }
    }
    known.extend(threads.iter().map(|t| t.id.as_str().to_owned()));
}

fn sender_of(thread: &ThreadSummary) -> String {
    thread
        .participants
        .first()
        .cloned()
        .unwrap_or_else(|| "Someone".to_owned())
}

/// One notice per conversation, or a single summary when many arrive at once.
pub fn notices(
    arrivals: &[&ThreadSummary],
    content: NotifyContent,
    max_individual: usize,
) -> Vec<Notice> {
    if arrivals.is_empty() {
        return Vec::new();
    }
    if arrivals.len() <= max_individual {
        return arrivals
            .iter()
            .map(|thread| {
                let (title, body) = match content {
                    NotifyContent::Full => (sender_of(thread), thread.subject.clone()),
                    NotifyContent::SenderOnly => (sender_of(thread), "New message".to_owned()),
                    NotifyContent::Hidden => ("New message".to_owned(), String::new()),
                };
                let otp_code = super::otp::extract_from_thread(&thread.subject, &thread.snippet);
                Notice {
                    key: format!("thread-{}", thread.id),
                    title,
                    body,
                    account: None,
                    thread: Some(thread.id.clone()),
                    otp_code,
                }
            })
            .collect();
    }

    let body = match content {
        NotifyContent::Hidden => String::new(),
        _ => {
            let mut senders: Vec<String> = Vec::new();
            for thread in arrivals {
                let sender = sender_of(thread);
                if !senders.contains(&sender) {
                    senders.push(sender);
                }
            }
            let more = senders.len() > 3;
            senders.truncate(3);
            let mut text = senders.join(", ");
            if more {
                text.push_str(" and others");
            }
            text
        }
    };
    let latest_otp = arrivals
        .iter()
        .max_by_key(|t| t.last_message_at)
        .and_then(|t| super::otp::extract_from_thread(&t.subject, &t.snippet));
    vec![Notice {
        key: "new-mail".to_owned(),
        title: format!("{} new messages", arrivals.len()),
        body,
        account: None,
        thread: None,
        otp_code: latest_otp,
    }]
}

/// Builds notices scoped to a specific signed-in `account`.
///
/// Keys are prefixed with the normalized account address so simultaneous notifications from
/// different accounts never replace each other. When `show_account_label` is true (multiple
/// accounts are signed in) and `content` is not [`NotifyContent::Hidden`], the derived
/// display name (without `@`) is appended to the title so you can tell which mailbox
/// received the message without leaking an email address in the popup.
pub fn notices_for_account(
    arrivals: &[&ThreadSummary],
    account: &str,
    content: NotifyContent,
    max_individual: usize,
    show_account_label: bool,
) -> Vec<Notice> {
    let account_key = account.trim().to_ascii_lowercase();
    let label = (show_account_label && content != NotifyContent::Hidden)
        .then(|| super::account::Account::from_email(account).display_name);
    let mut list = notices(arrivals, content, max_individual);
    for notice in &mut list {
        notice.key = format!("acct-{account_key}-{}", notice.key);
        notice.account = Some(account.to_owned());
        if let Some(name) = &label {
            notice.title = format!("{} · {name}", notice.title);
        }
    }
    list
}

/// Announcement for snoozed conversations that came back.
pub fn wake_notice(count: usize) -> Notice {
    Notice {
        key: "snooze-wake".to_owned(),
        title: if count == 1 {
            "A snoozed conversation is back in your inbox".to_owned()
        } else {
            format!("{count} snoozed conversations are back in your inbox")
        },
        body: String::new(),
        account: None,
        thread: None,
        otp_code: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::label::LabelId;
    use jiff::Timestamp;

    fn thread(id: &str, from: &str, subject: &str, unread: bool, inbox: bool) -> ThreadSummary {
        ThreadSummary {
            id: ThreadId::new(id),
            participants: vec![from.to_owned()],
            sender_emails: vec![format!("{}@example.com", from.to_ascii_lowercase())],
            subject: subject.to_owned(),
            snippet: String::new(),
            last_message_at: Timestamp::now(),
            message_count: 1,
            unread,
            starred: false,
            has_attachment: false,
            label_ids: if inbox {
                vec![LabelId::new("INBOX")]
            } else {
                Vec::new()
            },
            snoozed_until: None,
        }
    }

    #[test]
    fn only_new_unread_inbox_mail_counts() {
        let threads = [
            thread("a", "Ann", "Hi", true, true),
            thread("b", "Bob", "Seen", true, true),
            thread("c", "Cy", "Read", false, true),
            thread("d", "Di", "Archived", true, false),
        ];
        let mut known = HashSet::new();
        known.insert("b".to_owned());
        let ids: Vec<_> = new_arrivals(&known, &threads, &[])
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(ids, ["a"]);
        remember(&mut known, &threads);
        assert!(new_arrivals(&known, &threads, &[]).is_empty());
    }

    #[test]
    fn a_blacklisted_sender_is_never_a_new_arrival() {
        let threads = [thread("a", "Ann", "Hi", true, true)];
        let known = HashSet::new();
        assert!(!new_arrivals(&known, &threads, &[]).is_empty());
        assert!(new_arrivals(&known, &threads, &["ann@example.com".to_owned()]).is_empty());
        // A whole-domain entry blocks it too, case-insensitively.
        assert!(new_arrivals(&known, &threads, &["@EXAMPLE.com".to_owned()]).is_empty());
        // An unrelated entry does not.
        assert!(
            !new_arrivals(&known, &threads, &["someoneelse@example.com".to_owned()]).is_empty()
        );
    }

    #[test]
    fn content_setting_controls_what_is_revealed() {
        let t = thread("a", "Ann", "Secret plans", true, true);
        let one = [&t];
        let full = &notices(&one, NotifyContent::Full, 3)[0];
        assert_eq!(
            (full.title.as_str(), full.body.as_str()),
            ("Ann", "Secret plans")
        );
        let sender = &notices(&one, NotifyContent::SenderOnly, 3)[0];
        assert_eq!(
            (sender.title.as_str(), sender.body.as_str()),
            ("Ann", "New message")
        );
        let hidden = &notices(&one, NotifyContent::Hidden, 3)[0];
        assert_eq!(
            (hidden.title.as_str(), hidden.body.as_str()),
            ("New message", "")
        );
        assert!(![
            &full.title,
            &full.body,
            &sender.body,
            &hidden.title,
            &hidden.body
        ]
        .iter()
        .any(|s| s.contains("@")));
        assert_eq!(full.thread.as_ref().unwrap().as_str(), "a");
    }

    #[test]
    fn a_flood_becomes_one_summary() {
        let threads: Vec<_> = ["Ann", "Bob", "Cy", "Di", "Ed"]
            .iter()
            .enumerate()
            .map(|(i, name)| thread(&format!("t{i}"), name, "Subject", true, true))
            .collect();
        let refs: Vec<&ThreadSummary> = threads.iter().collect();
        let list = notices(&refs, NotifyContent::Full, 3);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "5 new messages");
        assert_eq!(list[0].body, "Ann, Bob, Cy and others");
        assert!(list[0].thread.is_none());
        assert_eq!(notices(&refs, NotifyContent::Hidden, 3)[0].body, "");
        assert!(notices(&[], NotifyContent::Full, 3).is_empty());
    }

    #[test]
    fn wake_notice_pluralises_and_never_reveals_content() {
        assert!(wake_notice(1).title.starts_with("A snoozed conversation"));
        assert_eq!(
            wake_notice(3).title,
            "3 snoozed conversations are back in your inbox"
        );
        assert!(wake_notice(2).body.is_empty());
    }

    #[test]
    fn notices_for_account_isolates_keys_and_respects_hidden_mode() {
        let t = thread("a", "Ann", "Hi", true, true);
        let one = [&t];
        let work =
            &notices_for_account(&one, "work.box@example.com", NotifyContent::Full, 3, true)[0];
        let home =
            &notices_for_account(&one, "home.box@example.com", NotifyContent::Full, 3, true)[0];
        assert_ne!(work.key, home.key);
        assert_eq!(work.account.as_deref(), Some("work.box@example.com"));
        assert_eq!(work.title, "Ann · Work Box");
        assert!(!work.title.contains('@'));

        let hidden =
            &notices_for_account(&one, "work.box@example.com", NotifyContent::Hidden, 3, true)[0];
        assert_eq!(hidden.title, "New message");
        assert_eq!(hidden.body, "");
        assert_eq!(hidden.account.as_deref(), Some("work.box@example.com"));
    }
}
