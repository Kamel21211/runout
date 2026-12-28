//! Keeps the local history level with Last.fm, when the user has connected it.

use crate::lastfm::{self, Account};
use crate::service::{lock, AppState};
use crate::player::now_ms;
use serde::Serialize;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub const SETTING: &str = "lastfm";
/// Where an unfinished full read has got to, in seconds; "done" once finished.
pub const CURSOR_SETTING: &str = "lastfm_cursor";
pub const ORIGIN: &str = "lastfm";
const DONE: &str = "done";
const SYNC_EVERY: Duration = Duration::from_secs(60);
const POLITE_PAUSE: Duration = Duration::from_millis(1_000);
const OVERLAP_SECONDS: i64 = 2 * 24 * 60 * 60;
/// Recounting the whole history is slow, so it is not done after every page.
const REBUILD_EVERY: u32 = 10;

#[derive(Clone, Default, Serialize)]
pub struct LastfmStatus {
    user: Option<String>,
    checked_at: Option<i64>,
    error: Option<String>,
    busy: bool,
    received: i64,
    remote: Option<(String, String)>,
}

pub fn account(state: &AppState) -> anyhow::Result<Option<Account>> {
    let stored = lock(&state.db).setting(SETTING)?;
    Ok(stored.and_then(|json| serde_json::from_str(&json).ok()))
}

pub fn run(app: AppHandle, state: Arc<AppState>, woken: Receiver<()>) {
    loop {
        match account(&state) {
            Ok(Some(account)) => {
                if let Err(e) = pass(&app, &state, &account) {
                    let mut status = lock(&state.lastfm);
                    status.user = Some(account.user.clone());
                    status.busy = false;
                    status.error = Some(e.to_string());
                }
            }
            Ok(None) => *lock(&state.lastfm) = LastfmStatus::default(),
            Err(e) => lock(&state.lastfm).error = Some(e.to_string()),
        }
        if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(SYNC_EVERY) {
            return;
        }
    }
}

/// Reads everything once, then only the newest part each time.
fn pass(app: &AppHandle, state: &AppState, account: &Account) -> anyhow::Result<()> {
    let (full, mut before, floor) = {
        let db = lock(&state.db);
        let cursor = db.setting(CURSOR_SETTING)?;
        let now = now_ms() / 1000 + 60;
        if cursor.as_deref() == Some(DONE) {
            let newest = db.newest_extra(ORIGIN)?.map_or(0, |at| at / 1000 - OVERLAP_SECONDS);
            (false, now, newest)
        } else {
            (true, cursor.and_then(|c| c.parse().ok()).unwrap_or(now), 0)
        }
    };
    let (mut pages, mut unsaved) = (0_u32, 0);
    loop {
        let page = lastfm::recent(account, before)?;
        // The user may have disconnected or switched while this was loading.
        if self::account(state)?.as_ref() != Some(account) {
            return Ok(());
        }
        let oldest = page.listens.iter().map(|l| l.at / 1000).min();
        let more = oldest.is_some_and(|oldest| oldest > floor);
        pages += 1;
        let received = {
            let mut db = lock(&state.db);
            unsaved += db.add_extra(&page.listens, ORIGIN)?;
            if unsaved > 0 && (!more || pages % REBUILD_EVERY == 0) {
                db.rebuild_synced()?;
                unsaved = 0;
                // Failing to reach the window is harmless; the data is saved.
                let _ = app.emit("synced", ());
            }
            if let Some(oldest) = oldest.filter(|_| more) {
                // One second of overlap keeps plays that share a timestamp across pages.
                before = if oldest + 1 < before { oldest + 1 } else { oldest };
            }
            if full {
                let cursor = if more { before.to_string() } else { DONE.into() };
                db.set_setting(CURSOR_SETTING, Some(&cursor))?;
            }
            db.extra_count(ORIGIN)?
        };
        {
            let mut status = lock(&state.lastfm);
            // Only the first page of a pass knows what is playing now.
            let remote = if pages == 1 { page.playing } else { status.remote.clone() };
            *status = LastfmStatus {
                user: Some(account.user.clone()),
                checked_at: Some(now_ms()),
                error: None,
                busy: more,
                received,
                remote,
            };
        }
        if !more {
            return Ok(());
        }
        std::thread::sleep(POLITE_PAUSE);
    }
}
