//! Headless new-mail notifier: `gmail-native --background`.
//!
//! Started by the window when it closes in background mode, and at login by the entry that
//! `integration` creates, so notifications work after a reboot. It never creates a window or any
//! UI state; it polls every signed-in Gmail account every few seconds, shows desktop
//! notifications for all of them, and quits as soon as a window is open again (see `ipc`).
//! A click on a notification (Linux) reopens the window at that account and conversation.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use jiff::Timestamp;

use crate::config::Config;
use crate::errors::AppError;
use crate::gmail::client::{build_http_client, GmailClient};
use crate::gmail::credential_store;
use crate::gmail::threads::ThreadQuery;
use crate::gmail::token_store;
use crate::ipc;
use crate::models::notify::{self, NotifySettings};
use crate::models::thread::ThreadSummary;
use crate::services;

/// Consecutive "signed out" answers tolerated for one account before pausing checks on that
/// account. A single transient auth hiccup (token endpoint blip, keyring briefly unavailable)
/// must not silence notifications permanently, and one signed-out account must never stop
/// monitoring the other signed-in accounts.
const MAX_SIGNED_OUT_STRIKES: u32 = 20;

/// Delay before retrying an account that had no usable credential or exceeded
/// [`MAX_SIGNED_OUT_STRIKES`], so it recovers automatically if signed back in later without
/// spamming the keyring or API on every tick.
const MISSING_CREDENTIAL_RETRY_DELAY: Duration = Duration::from_secs(60);

/// Per-conversation state remembered between polls: (message count, newest message time).
/// A conversation is announced again whenever either of these grows, so a *new message in
/// an existing conversation* (same sender + subject threads together in Gmail) is
/// noticed, not only brand-new conversation ids.
type Seen = HashMap<String, (u32, Timestamp)>;

/// How long to wait between attempts to read the credential store at start-up (about nine
/// minutes in all). Only the notifier started at login needs this: the session's keyring can
/// come up a little after the autostart entries run.
static STARTUP_RETRY_DELAYS: [Duration; 8] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(120),
    Duration::from_secs(180),
];

/// Independent polling state for one signed-in account.
struct AccountWatcher {
    email: String,
    client: Option<GmailClient>,
    known: Option<Seen>,
    /// Thread id -> Gmail's `historyId` as of the last successful check. `threads.list`
    /// (10 quota units) reports it per row, so an idle poll costs one cheap call and the
    /// pricier `threads.get` runs only for conversations that are new or changed. That is
    /// what makes a 2-5 second interval affordable across multiple accounts.
    versions: HashMap<String, String>,
    signed_out_strikes: u32,
    startup_retry_index: usize,
    next_retry_at: Option<Instant>,
}

impl AccountWatcher {
    fn new(email: String) -> Self {
        Self {
            email,
            client: None,
            known: None,
            versions: HashMap::new(),
            signed_out_strikes: 0,
            startup_retry_index: 0,
            next_retry_at: None,
        }
    }

    fn reset_baseline(&mut self) {
        self.known = None;
        self.versions.clear();
    }
}

pub fn run() {
    let Some(_notifier_slot) = ipc::hold_notifier_lock() else {
        return; // one is already running
    };
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run_loop()),
        Err(error) => tracing::error!(%error, "could not start the async runtime"),
    }
}

async fn run_loop() {
    let initial_config = Config::load();
    if !initial_config.background {
        tracing::info!("background mode is off; nothing to do");
        return;
    }
    if initial_config.all_accounts().is_empty() {
        tracing::info!("no signed-in account; nothing to do");
        return;
    }

    let mut watchers: HashMap<String, AccountWatcher> = HashMap::new();
    loop {
        // A window took over: hand the job back to it.
        if ipc::gui_is_running() {
            tracing::info!("a window is open; stopping the background notifier");
            return;
        }
        // Re-read settings and account list every tick (not just once at start-up): changes
        // made in the GUI (notifications toggled off, blacklist edited, interval, accounts
        // added or removed) take effect on the very next poll without restarting the daemon.
        let config = Config::load();
        if !config.background {
            tracing::info!("background mode turned off; stopping the background notifier");
            return;
        }
        let accounts = config.all_accounts();
        if accounts.is_empty() {
            tracing::info!("no signed-in accounts remain; stopping the background notifier");
            return;
        }

        let active_keys: HashSet<String> = accounts
            .iter()
            .map(|email| email.trim().to_ascii_lowercase())
            .collect();
        watchers.retain(|key, _| active_keys.contains(key));
        for email in &accounts {
            let key = email.trim().to_ascii_lowercase();
            watchers
                .entry(key)
                .or_insert_with(|| AccountWatcher::new(email.clone()));
        }

        let settings = config.notifications.clone();
        let show_account_label = accounts.len() > 1;
        if settings.enabled {
            let now = Instant::now();
            for email in &accounts {
                let key = email.trim().to_ascii_lowercase();
                let Some(watcher) = watchers.get_mut(&key) else {
                    continue;
                };
                if watcher.client.is_none() {
                    if watcher.next_retry_at.is_some_and(|at| now < at) {
                        continue;
                    }
                    match build_client(&config, &watcher.email).await {
                        Startup::Ready(client) => {
                            watcher.client = Some(client);
                            watcher.signed_out_strikes = 0;
                            watcher.startup_retry_index = 0;
                            watcher.next_retry_at = None;
                        }
                        Startup::Nothing => {
                            watcher.next_retry_at = Some(now + MISSING_CREDENTIAL_RETRY_DELAY);
                            continue;
                        }
                        Startup::Retry => {
                            let delay = STARTUP_RETRY_DELAYS
                                .get(watcher.startup_retry_index)
                                .copied()
                                .unwrap_or(MISSING_CREDENTIAL_RETRY_DELAY);
                            watcher.startup_retry_index =
                                watcher.startup_retry_index.saturating_add(1);
                            watcher.next_retry_at = Some(now + delay);
                            tracing::info!(
                                account = %watcher.email,
                                seconds = delay.as_secs(),
                                "credential store not ready; waiting"
                            );
                            continue;
                        }
                    }
                }
                let Some(client) = watcher.client.clone() else {
                    continue;
                };
                match check_mail(
                    &client,
                    &watcher.email,
                    &settings,
                    show_account_label,
                    &mut watcher.known,
                    &mut watcher.versions,
                )
                .await
                {
                    Ok(()) => watcher.signed_out_strikes = 0,
                    Err(error) if error.is_signed_out() => {
                        watcher.signed_out_strikes += 1;
                        tracing::warn!(
                            account = %watcher.email,
                            strikes = watcher.signed_out_strikes,
                            "new-mail check rejected as signed out"
                        );
                        if watcher.signed_out_strikes >= MAX_SIGNED_OUT_STRIKES {
                            tracing::warn!(
                                account = %watcher.email,
                                "account appears signed out; pausing checks for it while other accounts continue"
                            );
                            watcher.client = None;
                            watcher.reset_baseline();
                            watcher.next_retry_at =
                                Some(Instant::now() + MISSING_CREDENTIAL_RETRY_DELAY);
                        }
                    }
                    Err(error) => {
                        // Warn (not debug) so a failing check is visible in the logs
                        // instead of silently looking like "no new mail".
                        tracing::warn!(
                            account = %watcher.email,
                            error = %error.user_message(),
                            "new-mail check failed"
                        );
                    }
                }
            }
        } else {
            // Notifications switched off: forget every account's baseline so turning them
            // back on does not announce everything that arrived in the meantime.
            for watcher in watchers.values_mut() {
                watcher.reset_baseline();
            }
        }
        // A window that came back is noticed through its lock (`ipc::gui_is_running`).
        tokio::time::sleep(config.sync.background_poll_interval()).await;
    }
}

/// One new-mail check: list the unread inbox ids (cheap), fetch details only for
/// conversations that are new or whose `historyId` changed, then announce arrivals.
/// `versions` is updated only after the detail fetch succeeded, so a failed fetch is
/// retried on the next tick instead of being skipped.
async fn check_mail(
    client: &GmailClient,
    email: &str,
    settings: &NotifySettings,
    show_account_label: bool,
    known: &mut Option<Seen>,
    versions: &mut HashMap<String, String>,
) -> Result<(), AppError> {
    let page = client
        .list_thread_id_page(&ThreadQuery::unread_inbox(settings.scope))
        .await?;
    let baseline = known.is_none();
    let changed: Vec<String> = page
        .ids
        .iter()
        .filter(|id| {
            baseline
                || match (page.versions.get(*id), versions.get(*id)) {
                    (Some(now), Some(before)) => now != before,
                    // New to us, or Gmail gave no version: look at it.
                    _ => true,
                }
        })
        .cloned()
        .collect();

    if !changed.is_empty() {
        let (threads, _seen) = client.fetch_summaries(changed, email).await?;
        handle_page(threads, email, show_account_label, known, settings).await;
    } else if baseline {
        // Nothing unread at start-up: still establish the baseline.
        *known = Some(Seen::new());
    }
    *versions = page.versions;
    Ok(())
}

/// What [`build_client`] found.
enum Startup {
    Ready(GmailClient),
    /// Nothing to do right now (no OAuth client or no stored refresh token).
    Nothing,
    /// The credential store could not be read; it may simply not be unlocked yet.
    Retry,
}

async fn build_client(config: &Config, email: &str) -> Startup {
    // The client this account signed in with (each account may use its own), else the
    // shared default.
    let resolved = credential_store::resolve_for(
        Some(email),
        Config::env_oauth_client(),
        config.file_oauth_client(),
    )
    .await;
    let Some(oauth) = resolved.client else {
        tracing::info!(account = %email, "no OAuth client configured for account");
        return Startup::Nothing;
    };
    let refresh_token = match token_store::load(email).await {
        Ok(Some(token)) => token,
        Ok(None) => {
            tracing::info!(account = %email, "no stored credential for the account");
            return Startup::Nothing;
        }
        Err(error) => {
            tracing::warn!(account = %email, %error, "could not read the stored credential");
            return Startup::Retry;
        }
    };
    let http = match build_http_client() {
        Ok(http) => http,
        Err(error) => {
            tracing::warn!(account = %email, %error, "could not build the HTTP client");
            return Startup::Nothing;
        }
    };
    Startup::Ready(GmailClient::new_for_account(
        http,
        oauth,
        refresh_token,
        None,
        Some(email.to_owned()),
    ))
}

async fn handle_page(
    threads: Vec<ThreadSummary>,
    email: &str,
    show_account_label: bool,
    known: &mut Option<Seen>,
    settings: &NotifySettings,
) {
    let is_candidate = |t: &ThreadSummary| t.unread && t.has_label("INBOX");
    let current: Seen = threads
        .iter()
        .filter(|t| is_candidate(t))
        .map(|t| {
            (
                t.id.as_str().to_owned(),
                (t.message_count, t.last_message_at),
            )
        })
        .collect();

    match known {
        // First look after this daemon (or the GUI) last ran: remember what is already
        // unread without announcing it, exactly like the GUI's own first check.
        None => *known = Some(current),
        Some(previous) => {
            // New = a conversation not seen before, OR one that gained a message / has a
            // newer message than last time. Tracking only the thread id (the old
            // behaviour) meant a second message in the same conversation — or a new
            // message in a conversation that had been read in between — was never
            // announced, which is why only the first test message ever showed up.
            let arrivals: Vec<&ThreadSummary> = threads
                .iter()
                .filter(|t| is_candidate(t))
                .filter(|t| match previous.get(t.id.as_str()) {
                    None => true,
                    Some(&(count, at)) => t.message_count > count || t.last_message_at > at,
                })
                .filter(|t| !notify::is_blacklisted(&t.sender_emails, &settings.blacklist))
                .collect();
            let notices = notify::notices_for_account(
                &arrivals,
                email,
                settings.content,
                3,
                show_account_label,
            );

            // Merge rather than replace: the page only holds the newest few unread
            // conversations, and an older one sliding into view must not look "new".
            // Entries only ever move forward, so a later message still compares as newer.
            previous.extend(current);
            if previous.len() > 4000 {
                // Drop the oldest half, not everything outside the current page.
                let mut times: Vec<Timestamp> = previous.values().map(|seen| seen.1).collect();
                times.sort_unstable();
                let cutoff = times[times.len() - 2000];
                previous.retain(|_, seen| seen.1 >= cutoff);
            }

            for notice in notices {
                send_notification(notice).await;
            }
        }
    }
}

/// Shows one notification. Where the platform reports clicks (Linux), a click reopens the
/// window at that account and conversation; the wait happens on its own thread, so polling
/// never stalls.
async fn send_notification(notice: notify::Notice) {
    let account = notice.account.clone();
    // The notification call blocks until it is closed, so it gets its own thread.
    services::notifications::send(notice, move |thread| {
        if !thread.is_empty() || account.is_some() {
            ipc::write_pending_open_for(account.as_deref(), &thread);
        }
        ipc::relaunch_main();
    });
}
