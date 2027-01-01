//! Keeps the history level with Spotify's "recently played" list, so plays from
//! other devices are counted. Spotify only hands out the last 50.

use crate::listenbrainz::Listen;
use crate::service::{lock, AppState};
use crate::spotify;
use anyhow::{ensure, Context, Result};
use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

const SETTING: &str = "spotify_sync";
const ORIGIN: &str = "spotify";
const PERMISSION: &str = "user-read-recently-played";
/// Fifty songs take well over this long to play, so none slip past.
const SYNC_EVERY: Duration = Duration::from_secs(5 * 60);

/// What the last check said, for the Sources page.
static NOTE: Mutex<String> = Mutex::new(String::new());

#[derive(Serialize)]
pub struct Status {
    linked: bool,
    on: bool,
    note: String,
}

fn listens(reply: &Value) -> Result<Vec<Listen>> {
    let items = reply["items"].as_array().context("unexpected reply from Spotify")?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let track = &item["track"];
            let ended = DateTime::parse_from_rfc3339(item["played_at"].as_str()?).ok()?;
            Some(Listen {
                // Whole seconds, as ListenBrainz stamps the same play.
                at: ended.timestamp() * 1000,
                track: track["name"].as_str()?.into(),
                artist: track["artists"][0]["name"].as_str()?.into(),
                album: track["album"]["name"].as_str().unwrap_or_default().into(),
                ms: track["duration_ms"].as_i64().unwrap_or(0).max(0),
                end_stamped: true,
            })
        })
        .collect())
}

fn is_on(state: &AppState) -> Result<bool> {
    Ok(lock(&state.db).setting(SETTING)?.is_some())
}

/// Returns how many plays were new.
fn pass(app: &AppHandle, state: &AppState) -> Result<usize> {
    let (status, reply) = spotify::recently_played(state)?;
    ensure!(status == 200, "Spotify answered {status}");
    let found = listens(&reply)?;
    let mut db = lock(&state.db);
    let added = db.add_extra(&found, ORIGIN)?;
    if added > 0 {
        db.rebuild_synced()?;
        // Failing to reach the window is harmless; the data is saved.
        let _ = app.emit("synced", ());
    }
    Ok(added)
}

fn check(app: &AppHandle, state: &AppState) {
    let note = match pass(app, state) {
        Ok(added) => format!("Checked {}. {added} new.", chrono::Local::now().format("%H:%M")),
        Err(e) => format!("Could not check: {e:#}"),
    };
    *lock(&NOTE) = note;
}

pub fn run(app: AppHandle, state: Arc<AppState>) {
    loop {
        match (is_on(&state), spotify::permitted(&state, PERMISSION)) {
            (Ok(true), Ok(Some(true))) => check(&app, &state),
            (Err(e), _) | (_, Err(e)) => *lock(&NOTE) = format!("Could not check: {e:#}"),
            _ => {}
        }
        std::thread::sleep(SYNC_EVERY);
    }
}

fn status(state: &AppState) -> Result<Status> {
    let permitted = spotify::permitted(state, PERMISSION)?;
    Ok(Status {
        linked: permitted.is_some(),
        on: permitted == Some(true) && is_on(state)?,
        note: lock(&NOTE).clone(),
    })
}

/// Turns recording on and reads what Spotify has right away.
pub fn enable(app: &AppHandle, state: &AppState) -> Result<()> {
    lock(&state.db).set_setting(SETTING, Some("on"))?;
    check(app, state);
    Ok(())
}

fn switch(app: &AppHandle, state: &AppState, on: bool) -> Result<()> {
    if on {
        // An account linked before this existed has to agree to one more thing.
        if spotify::permitted(state, PERMISSION)? == Some(false) {
            spotify::reconnect(app, state)?;
            ensure!(spotify::permitted(state, PERMISSION)? == Some(true), "Spotify did not grant the permission");
        }
        enable(app, state)?;
    } else {
        lock(&state.db).set_setting(SETTING, None)?;
        lock(&NOTE).clear();
    }
    Ok(())
}

#[tauri::command(async)]
pub fn spotify_sync_status(state: State<'_, Arc<AppState>>) -> Result<Status, String> {
    status(&state).map_err(|e| format!("{e:#}"))
}

#[tauri::command(async)]
pub fn set_spotify_sync(app: AppHandle, state: State<'_, Arc<AppState>>, on: bool) -> Result<(), String> {
    switch(&app, &state, on).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply() -> Value {
        serde_json::json!({ "items": [{ "played_at": "2027-01-01T10:03:00.750Z", "track": {
            "name": "T", "duration_ms": 180000, "artists": [{ "name": "A" }, { "name": "B" }], "album": { "name": "Al" } } }] })
    }

    #[test]
    fn reads_the_recently_played_list() {
        let found = listens(&reply()).unwrap();
        assert_eq!((found[0].artist.as_str(), found[0].ms, found[0].end_stamped), ("A", 180_000, true));
        assert_eq!(found[0].at % 1000, 0);
    }

    #[test]
    fn the_same_play_from_listenbrainz_counts_once() {
        let mut both = listens(&reply()).unwrap();
        // ListenBrainz may round the second up and know a slightly different length.
        let mut theirs = both[0].clone();
        (theirs.at, theirs.ms, theirs.album) = (theirs.at + 1000, 179_000, String::new());
        both.push(theirs);
        assert_eq!(crate::synced::derive(&both, &[], None).len(), 1);
    }
}
