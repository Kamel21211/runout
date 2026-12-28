//! Keeps the local history level with ListenBrainz.
//! Each start reads the whole history once (older imports may have appeared), then only the newest part.

use crate::listenbrainz::{self, Account};
use crate::service::{lock, AppState};
use crate::player::now_ms;
use serde::Serialize;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const SETTING: &str = "listenbrainz";
/// How far the account's count exceeded ours after the last full read (duplicates it holds).
pub const GAP_SETTING: &str = "synced_gap";
const SYNC_EVERY: Duration = Duration::from_secs(60);
/// The service allows one request a second.
const POLITE_PAUSE: Duration = Duration::from_millis(1_100);
/// Wait after a failure while history is still arriving.
const RETRY_AFTER: Duration = Duration::from_secs(20);
/// Looks back this far each time, for phones that report late.
const OVERLAP_SECONDS: i64 = 2 * 24 * 60 * 60;
/// This much growth since the last full read means older history was imported.
const IMPORT_GROWTH: i64 = 100;
const COUNT_EVERY: Duration = Duration::from_secs(120);
/// Failures in a row before the problem is shown prominently.
const LOUD_AFTER: u8 = 5;

#[derive(Clone, Default, Serialize)]
pub struct SyncStatus {
    user: Option<String>,
    checked_at: Option<i64>,
    error: Option<String>,
    /// A passing hiccup; it becomes `error` only if it keeps happening.
    notice: Option<String>,
    failures: u8,
    /// Older history is still being downloaded.
    busy: bool,
    /// Plays ListenBrainz has handed over so far.
    received: i64,
    /// Song playing on any device, as (track, artist).
    remote: Option<(String, String)>,
}

/// Where the current pass through the history has got to.
#[derive(Default)]
struct Progress {
    user: String,
    /// Next page is older than this; None between passes.
    before: Option<i64>,
    /// The pass stops once it reaches this time. 0 reads everything.
    floor: i64,
    playing_checked: Option<Instant>,
    counted: Option<Instant>,
}

pub fn account(state: &AppState) -> anyhow::Result<Option<Account>> {
    let stored = lock(&state.db).setting(SETTING)?;
    Ok(stored.and_then(|json| serde_json::from_str(&json).ok()))
}

pub fn run(app: AppHandle, state: Arc<AppState>, woken: Receiver<()>) {
    let mut progress = Progress::default();
    // A newer version may count stored listens differently, so derive them again once.
    if let Err(e) = lock(&state.db).rebuild_synced() {
        lock(&state.sync).error = Some(e.to_string());
    }
    loop {
        let more = match account(&state) {
            Ok(Some(account)) => step(&app, &state, &account, &mut progress).unwrap_or_else(|e| {
                let mut status = lock(&state.sync);
                status.user = Some(account.user.clone());
                status.failures = status.failures.saturating_add(1);
                let message = e.to_string();
                // A refused token or missing user will not fix itself.
                let lasting = message.contains("token") || message.contains("no such user");
                if lasting || status.failures >= LOUD_AFTER {
                    status.error = Some(message);
                } else {
                    status.notice = Some(message);
                }
                false
            }),
            Ok(None) => {
                *lock(&state.sync) = SyncStatus::default();
                progress = Progress::default();
                false
            }
            Err(e) => {
                lock(&state.sync).error = Some(e.to_string());
                false
            }
        };
        let wait = if more {
            POLITE_PAUSE
        } else if progress.before.is_some() {
            RETRY_AFTER
        } else {
            SYNC_EVERY
        };
        if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(wait) {
            return;
        }
    }
}

/// Reads one page. True while there are older pages left.
fn step(app: &AppHandle, state: &AppState, account: &Account, progress: &mut Progress) -> anyhow::Result<bool> {
    if progress.user != account.user {
        *progress = Progress { user: account.user.clone(), ..Progress::default() };
        let db = lock(&state.db);
        // A history already read in full only needs its newest part.
        if db.setting(GAP_SETTING)?.is_some() {
            progress.floor = db.newest_listen()?.map_or(0, |at| at / 1000 - OVERLAP_SECONDS);
        }
    }
    let before = progress.before.unwrap_or_else(|| now_ms() / 1000 + 60);
    let page = listenbrainz::listens(account, before)?;
    let oldest = page.iter().map(|l| l.at / 1000).min();
    let more = oldest.is_some_and(|oldest| oldest > progress.floor);

    let (added, received) = {
        let mut db = lock(&state.db);
        let added = db.add_listens(&page)?;
        if added > 0 {
            db.rebuild_synced()?;
        }
        (added, db.listen_count()?)
    };
    match oldest {
        // One second of overlap keeps plays that share a timestamp across pages.
        Some(oldest) if more => progress.before = Some(if oldest + 1 < before { oldest + 1 } else { oldest }),
        _ => {
            progress.before = None;
            let full = progress.floor == 0;
            let newest = lock(&state.db).newest_listen()?;
            progress.floor = newest.map_or(0, |at| at / 1000 - OVERLAP_SECONDS);
            check_for_imports(state, account, progress, full, received)?;
        }
    }

    let due = progress.playing_checked.is_none_or(|at| at.elapsed() >= SYNC_EVERY / 2);
    let remote = if due {
        std::thread::sleep(POLITE_PAUSE);
        progress.playing_checked = Some(Instant::now());
        // "Now playing" is a nicety; losing it must not lose the page just saved.
        listenbrainz::playing(account).unwrap_or_else(|_| lock(&state.sync).remote.clone())
    } else {
        lock(&state.sync).remote.clone()
    };
    *lock(&state.sync) = SyncStatus {
        user: Some(account.user.clone()),
        checked_at: Some(now_ms()),
        error: None,
        notice: None,
        failures: 0,
        busy: more,
        received,
        remote,
    };
    // Failing to reach the window is harmless; the data is already saved.
    if added > 0 {
        let _ = app.emit("synced", ());
    }
    Ok(more)
}

/// An import into ListenBrainz adds old plays, which the newest pages never show.
/// When the account outgrows what was read, the next pass reads everything again.
fn check_for_imports(
    state: &AppState,
    account: &Account,
    progress: &mut Progress,
    full: bool,
    received: i64,
) -> anyhow::Result<()> {
    if !full && progress.counted.is_some_and(|at| at.elapsed() < COUNT_EVERY) {
        return Ok(());
    }
    std::thread::sleep(POLITE_PAUSE);
    let gap = listenbrainz::total(account)? - received;
    progress.counted = Some(Instant::now());
    let db = lock(&state.db);
    let known: Option<i64> = db.setting(GAP_SETTING)?.and_then(|v| v.parse().ok());
    if full {
        db.set_setting(GAP_SETTING, Some(&gap.max(0).to_string()))?;
    } else if known.is_none_or(|k| gap >= k + IMPORT_GROWTH) {
        progress.floor = 0;
    }
    Ok(())
}
