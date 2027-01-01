//! Background threads (tracking, import watching) and the commands the UI calls.

use crate::db::Db;
use crate::lastfm;
use crate::spotify_sync;
use crate::lastfm_sync::{self, LastfmStatus};
use crate::listenbrainz::{self, Account};
use crate::sync::{self, SyncStatus};
use crate::player::{self, now_ms, Control, Controls, Player};
use crate::stats::{self, Dashboard, DayRow};
use crate::tracker::{self, Observation, Session};
use crate::csv_import;
use crate::import;
use crate::insights;
use crate::model::{Play, Source};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::{Local, TimeZone};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

const TICK: Duration = Duration::from_secs(1);
const SETTLE_AFTER_CONTROL: Duration = Duration::from_millis(250);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
const SCAN_EVERY: Duration = Duration::from_secs(30);
/// A control asked of the player, and where to say how it went.
type Request = (Control, Sender<Result<(), String>>);

/// A download must be untouched this long before it is read.
const SETTLED: Duration = Duration::from_secs(5);
const MAX_LEDGER: usize = 5_000;
#[derive(Clone, Default, Serialize)]
pub struct Now {
    track: Option<String>,
    artist: String,
    album: String,
    playing: bool,
    spotify_open: bool,
    position_ms: i64,
    duration_ms: i64,
    listened_ms: i64,
    art: Option<String>,
    controls: Controls,
    total_ms: i64,
    today_ms: i64,
    plays: i64,
    error: Option<String>,
    sync: SyncStatus,
    lastfm: LastfmStatus,
}

pub struct AppState {
    /// Controls go to the tracking thread, which owns the player.
    controls: Mutex<Sender<Request>>,
    pub sync: Mutex<SyncStatus>,
    wake: Mutex<Sender<()>>,
    pub lastfm: Mutex<LastfmStatus>,
    wake_lastfm: Mutex<Sender<()>>,
    pub db: Mutex<Db>,
    now: Mutex<Now>,
}

type Shared<'a> = State<'a, Arc<AppState>>;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Kept under the user profile so every launch sees the same history.
fn data_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("RUNOUT_HOME") {
        return Ok(dir.into());
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or_else(|| anyhow::anyhow!("no home folder"))?;
    Ok(PathBuf::from(home).join("Runout").join("data"))
}

fn today_start() -> i64 {
    let midnight = Local::now().date_naive().and_hms_opt(0, 0, 0);
    midnight
        .and_then(|m| Local.from_local_datetime(&m).earliest())
        .map_or(0, |d| d.timestamp_millis())
}

pub fn start(app: &AppHandle) -> anyhow::Result<()> {
    let dir = data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let (wake, woken) = mpsc::channel();
    let (wake_lastfm, lastfm_woken) = mpsc::channel();
    let (controls, asked) = mpsc::channel();
    let state = Arc::new(AppState {
        controls: Mutex::new(controls),
        lastfm: Mutex::new(LastfmStatus::default()),
        wake_lastfm: Mutex::new(wake_lastfm),
        sync: Mutex::new(SyncStatus::default()),
        wake: Mutex::new(wake),
        db: Mutex::new(Db::open(&dir.join("history.db"))?),
        now: Mutex::new(Now::default()),
    });
    app.manage(state.clone());

    let (handle, shared) = (app.clone(), state.clone());
    std::thread::spawn(move || track_forever(handle, shared, asked));
    let (handle, shared) = (app.clone(), state.clone());
    std::thread::spawn(move || sync::run(handle, shared, woken));
    let (handle, shared) = (app.clone(), state.clone());
    std::thread::spawn(move || spotify_sync::run(handle, shared));
    let (handle, shared) = (app.clone(), state.clone());
    std::thread::spawn(move || lastfm_sync::run(handle, shared, lastfm_woken));
    // A separate database for tests never picks up real downloads.
    let test_downloads = std::env::var_os("RUNOUT_DOWNLOADS").map(PathBuf::from);
    if std::env::var_os("RUNOUT_HOME").is_none() || test_downloads.is_some() {
        let downloads = match test_downloads {
            Some(dir) => dir,
            None => app.path().download_dir()?,
        };
        let handle = app.clone();
        std::thread::spawn(move || loop {
            scan_downloads(&handle, &state, &downloads);
            std::thread::sleep(SCAN_EVERY);
        });
    }
    Ok(())
}

fn track_forever(app: AppHandle, state: Arc<AppState>, asked: Receiver<Request>) {
    let mut player = Player::default();
    let last = lock(&state.db).last_live().ok().flatten();
    let mut session = last.and_then(|play| Session::resume(&play, now_ms()));
    let mut milestone = None;
    // The page needs a moment to start listening.
    let mut warm_up = 5_u8;
    loop {
        let now = tick(&mut player, &mut session, &state);
        warm_up = warm_up.saturating_sub(1);
        if warm_up == 0 && now.error.is_none() {
            insights::announce(&app, &state, now.total_ms, &mut milestone);
        }
        *lock(&state.now) = now.clone();
        // Failing to reach the window is harmless; counting continues.
        let _ = app.emit("tick", now);
        // A control is carried out at once and the screen refreshed right after.
        match asked.recv_timeout(TICK) {
            Ok((control, reply)) => {
                let done = player.control(control).map_err(|e| e.to_string());
                // Give the player a moment to report what changed.
                std::thread::sleep(SETTLE_AFTER_CONTROL);
                let _ = reply.send(done);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(TICK),
        }
    }
}

fn tick(player: &mut Player, session: &mut Option<Session>, state: &AppState) -> Now {
    let mut error = None;
    let snapshot = player.read().unwrap_or_else(|e| {
        error = Some(format!("Cannot read your player: {e}"));
        None
    });
    let observation = snapshot.as_ref().map(|s| Observation {
        now_ms: now_ms(),
        track: s.track.clone(),
        artist: s.artist.clone(),
        album: s.album.clone(),
        playing: s.playing,
        position_ms: s.position_ms,
        duration_ms: s.duration_ms,
    });
    let (next, writes) = tracker::step(session.as_ref(), observation.as_ref());
    *session = next;

    let db = lock(&state.db);
    let art = player.art();
    let color = art.and_then(player::cover_color);
    let saved = writes
        .iter()
        .try_for_each(|p| db.save_live(p))
        .and_then(|_| match (&snapshot, color) {
            (Some(s), Some(color)) if !s.artist.is_empty() => db.save_color(&s.artist, &s.album, &color),
            _ => Ok(()),
        })
        .and_then(|_| db.totals(today_start()));
    let totals = saved.map_err(|e| error = Some(format!("Could not save history: {e}"))).ok();

    drop(db);
    let playing_song = snapshot.filter(|_| session.is_some());
    let playing_song_controls = playing_song.as_ref().map(|s| s.controls).unwrap_or_default();
    Now {
        spotify_open: observation.is_some(),
        track: playing_song.as_ref().map(|s| s.track.clone()),
        artist: playing_song.as_ref().map(|s| s.artist.clone()).unwrap_or_default(),
        album: playing_song.as_ref().map(|s| s.album.clone()).unwrap_or_default(),
        playing: playing_song.as_ref().is_some_and(|s| s.playing),
        position_ms: playing_song.as_ref().map_or(0, |s| s.position_ms),
        duration_ms: playing_song.as_ref().map_or(0, |s| s.duration_ms),
        listened_ms: session.as_ref().map_or(0, |s| s.listened_ms),
        art: playing_song.and(art).map(|bytes| {
            let kind = if bytes.starts_with(&[0x89, b'P']) { "png" } else { "jpeg" };
            format!("data:image/{kind};base64,{}", BASE64.encode(bytes))
        }),
        controls: playing_song_controls,
        total_ms: totals.as_ref().map_or(0, |t| t.ms),
        today_ms: totals.as_ref().map_or(0, |t| t.today_ms),
        plays: totals.as_ref().map_or(0, |t| t.plays),
        error,
        sync: lock(&state.sync).clone(),
        lastfm: lock(&state.lastfm).clone(),
    }
}

fn import_one(state: &AppState, path: &Path) -> anyhow::Result<usize> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        let listens = csv_import::read_path(path)?;
        let mut db = lock(&state.db);
        let added = db.add_extra(&listens, "csv")?;
        db.rebuild_synced()?;
        return Ok(added);
    }
    let plays = import::read_path(path)?;
    lock(&state.db).import(&plays)
}

/// Size and modification time of the history at `path`, once it stops changing.
fn settled_stamp(path: &Path) -> Option<String> {
    let files = if path.is_dir() { import::history_files(path, 3) } else { vec![path.to_path_buf()] };
    if files.is_empty() {
        return None;
    }
    let (mut size, mut newest) = (0, UNIX_EPOCH);
    for file in files {
        let meta = std::fs::metadata(file).ok()?;
        size += meta.len();
        newest = newest.max(meta.modified().ok()?);
    }
    (SystemTime::now().duration_since(newest).ok()? >= SETTLED)
        .then(|| format!("{size}:{}", newest.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())))
}

fn looks_like_spotify_download(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    if import::is_history_name(&name) {
        return true;
    }
    let named = name.contains("spotify") || name.contains("streaming history");
    named && (path.is_dir() || name.ends_with(".zip"))
}

fn scan_downloads(app: &AppHandle, state: &AppState, downloads: &Path) {
    let Ok(entries) = std::fs::read_dir(downloads) else { return };
    for path in entries.flatten().map(|e| e.path()).filter(|p| looks_like_spotify_download(p)) {
        let Some(stamp) = settled_stamp(&path) else { continue };
        let key = path.to_string_lossy().into_owned();
        if lock(&state.db).already_imported(&key, &stamp).unwrap_or(true) {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let notice = match import_one(state, &path) {
            Ok(added) => Some(format!("Read {name}: {added} plays added")),
            // An unrelated file that merely mentions Spotify stays quiet.
            Err(e) if name.to_ascii_lowercase().contains("my_spotify_data") => Some(format!("Could not read {name}: {e}")),
            Err(_) => None,
        };
        if let Err(e) = lock(&state.db).mark_imported(&key, &stamp) {
            eprintln!("could not remember {key}: {e}");
        }
        if let Some(notice) = notice {
            let _ = app.emit("notice", notice);
        }
    }
}

fn all_plays(state: &AppState) -> Result<Vec<Play>, String> {
    lock(&state.db).plays().map_err(text)
}

#[derive(Serialize)]
pub struct DashboardReply {
    dashboard: Dashboard,
    imported: bool,
    /// The all-time export is in, not just the last year.
    extended: bool,
    today_ms: i64,
}

#[tauri::command(async)]
pub fn control_player(state: Shared, control: Control) -> Result<(), String> {
    let (reply, done) = mpsc::channel();
    lock(&state.controls).send((control, reply)).map_err(text)?;
    done.recv_timeout(CONTROL_TIMEOUT).map_err(|_| "the player did not answer".to_string())?
}

#[tauri::command]
pub fn get_now(state: Shared) -> Now {
    lock(&state.now).clone()
}

#[tauri::command(async)]
pub fn get_dashboard(state: Shared, days: Option<u64>) -> Result<DashboardReply, String> {
    let plays = all_plays(&state)?;
    let db = lock(&state.db);
    Ok(DashboardReply {
        imported: db.has_file_history().map_err(text)?,
        extended: plays.iter().any(|p| p.source == Source::Extended),
        today_ms: db.totals(today_start()).map_err(text)?.today_ms,
        dashboard: stats::dashboard(&plays, &Local, now_ms(), days),
    })
}

#[tauri::command(async)]
pub fn get_strip(state: Shared, days: u64) -> Result<Vec<DayRow>, String> {
    let plays = all_plays(&state)?;
    let colors = lock(&state.db).colors().map_err(text)?;
    Ok(stats::strip(&plays, &colors, &Local, now_ms(), days.clamp(1, 366)))
}

#[derive(Serialize)]
pub struct LedgerRow {
    started_at: i64,
    ms: i64,
    track: String,
    artist: String,
    album: String,
    /// The length was worked out from a synced listen, not measured.
    estimated: bool,
}

#[derive(Serialize)]
pub struct Ledger {
    rows: Vec<LedgerRow>,
    total: usize,
}

#[tauri::command(async)]
pub fn get_ledger(state: Shared, query: String, limit: usize) -> Result<Ledger, String> {
    let needle = query.trim().to_lowercase();
    let mut matches: Vec<Play> = all_plays(&state)?
        .into_iter()
        .rev()
        .filter(|p| {
            needle.is_empty()
                || [&p.track, &p.artist, &p.album].iter().any(|field| field.to_lowercase().contains(&needle))
        })
        .collect();
    let total = matches.len();
    matches.truncate(limit.min(MAX_LEDGER));
    let rows = matches
        .into_iter()
        .map(|p| LedgerRow {
            estimated: p.source == Source::Synced,
            started_at: p.started_at,
            ms: p.ms,
            track: p.track,
            artist: p.artist,
            album: p.album,
        })
        .collect();
    Ok(Ledger { rows, total })
}

/// Asks ListenBrainz whose token this is before saving it.
#[tauri::command(async)]
pub fn connect_listenbrainz(state: Shared, token: String) -> Result<(), String> {
    let token = token.trim().to_string();
    if token.len() != 36 || !token.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("The user token looks like 12345678-abcd-1234-abcd-1234567890ab.".into());
    }
    let user = listenbrainz::validate(&token).map_err(text)?;
    let previous = sync::account(&state).map_err(text)?;
    let account = Account { user, token };
    let json = serde_json::to_string(&account).map_err(text)?;
    {
        let mut db = lock(&state.db);
        if previous.is_some_and(|p| p.user != account.user) {
            db.clear_listens().map_err(text)?;
            // Plays from other sources are still wanted.
            db.rebuild_synced().map_err(text)?;
        }
        db.set_setting(sync::SETTING, Some(&json)).map_err(text)?;
        // Connecting again is how the user asks for everything to be read afresh.
        db.set_setting(sync::GAP_SETTING, None).map_err(text)?;
    }
    lock(&state.wake).send(()).map_err(text)
}

#[tauri::command(async)]
pub fn disconnect_listenbrainz(state: Shared) -> Result<(), String> {
    lock(&state.db).set_setting(sync::SETTING, None).map_err(text)?;
    *lock(&state.sync) = SyncStatus::default();
    Ok(())
}

/// Tries the username and key against Last.fm before saving them.
#[tauri::command(async)]
pub fn connect_lastfm(state: Shared, user: String, key: String) -> Result<(), String> {
    let account = lastfm::Account { user: user.trim().to_string(), key: key.trim().to_string() };
    let name_ok = !account.user.is_empty() && account.user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !name_ok || account.key.len() != 32 || !account.key.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Enter your Last.fm username and the 32-character API key.".into());
    }
    lastfm::recent(&account, player::now_ms() / 1000 + 60).map_err(text)?;
    let previous = lastfm_sync::account(&state).map_err(text)?;
    let json = serde_json::to_string(&account).map_err(text)?;
    {
        let mut db = lock(&state.db);
        if previous.is_some_and(|p| p.user != account.user) {
            db.clear_extra(lastfm_sync::ORIGIN).map_err(text)?;
            db.rebuild_synced().map_err(text)?;
        }
        db.set_setting(lastfm_sync::SETTING, Some(&json)).map_err(text)?;
        db.set_setting(lastfm_sync::CURSOR_SETTING, None).map_err(text)?;
    }
    lock(&state.wake_lastfm).send(()).map_err(text)
}

#[tauri::command(async)]
pub fn disconnect_lastfm(state: Shared) -> Result<(), String> {
    lock(&state.db).set_setting(lastfm_sync::SETTING, None).map_err(text)?;
    *lock(&state.lastfm) = LastfmStatus::default();
    Ok(())
}

#[tauri::command(async)]
pub fn import_paths(app: AppHandle, state: Shared, paths: Vec<String>) {
    let mut added = 0;
    let mut failures = Vec::new();
    for path in paths.iter().map(Path::new) {
        match import_one(&state, path) {
            Ok(count) => added += count,
            Err(e) => failures.push(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
        }
    }
    let notice = if failures.is_empty() {
        format!("Import finished: {added} plays added")
    } else {
        format!("{added} plays added. Not read: {}", failures.join("; "))
    };
    let _ = app.emit("notice", notice);
}
