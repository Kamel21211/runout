//! Reads what Spotify on this PC is playing from Windows media controls.
//! No login, token or network is involved.

use anyhow::Result;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as MediaSession,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

/// The cover often trails the title by a moment, so it is read a few times.
const ART_READS: u8 = 5;
/// Parts of the app names Windows gives Spotify players, official and third-party.
const SPOTIFY_PLAYERS: [&str; 3] = ["spotify", "spotifast", "rustify"];
const MAX_ART_BYTES: u64 = 4 * 1024 * 1024;
/// Milliseconds between 1601 (Windows time) and 1970 (Unix time).
const EPOCH_GAP_MS: i64 = 11_644_473_600_000;

pub struct Snapshot {
    pub track: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[derive(Default)]
pub struct Player {
    manager: Option<Manager>,
    art_key: String,
    art_reads: u8,
    art: Option<Vec<u8>>,
    /// The player followed last, kept while nothing else is playing.
    app: String,
}

/// Which of several players to follow: one that is playing, else the last one, else the first.
/// Each entry is (app name, playing).
fn choose(players: &[(String, bool)], last: &str) -> Option<usize> {
    let is_last = |p: &&(String, bool)| p.0 == last;
    players
        .iter()
        .position(|p| p.1 && is_last(&p))
        .or_else(|| players.iter().position(|p| p.1))
        .or_else(|| players.iter().position(|p| is_last(&p)))
        .or_else(|| (!players.is_empty()).then_some(0))
}

fn is_spotify_player(app: &str) -> bool {
    // Tests name another player so they never touch a real Spotify.
    match std::env::var("RUNOUT_PLAYER") {
        Ok(wanted) => app.contains(&wanted),
        Err(_) => SPOTIFY_PLAYERS.iter().any(|name| app.contains(name)),
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Player {
    fn spotify(&mut self) -> Result<Option<MediaSession>> {
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.join()?);
        }
        let Some(manager) = &self.manager else { return Ok(None) };
        let mut sessions = Vec::new();
        let mut players = Vec::new();
        for session in manager.GetSessions()? {
            let app = session.SourceAppUserModelId()?.to_string_lossy().to_ascii_lowercase();
            if is_spotify_player(&app) {
                let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
                players.push((app, playing));
                sessions.push(session);
            }
        }
        let Some(index) = choose(&players, &self.app) else { return Ok(None) };
        self.app.clone_from(&players[index].0);
        Ok(sessions.into_iter().nth(index))
    }

    /// None means Spotify has no media session (closed, or nothing loaded).
    pub fn read(&mut self) -> Result<Option<Snapshot>> {
        let result = self.try_read();
        if result.is_err() {
            self.manager = None; // ask Windows for a fresh one next time
        }
        result
    }

    fn try_read(&mut self) -> Result<Option<Snapshot>> {
        let Some(session) = self.spotify()? else { return Ok(None) };
        let media = session.TryGetMediaPropertiesAsync()?.join()?;
        let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
        let timeline = session.GetTimelineProperties()?;
        let duration_ms = timeline.EndTime()?.duration / 10_000;
        let mut position_ms = timeline.Position()?.duration / 10_000;
        let updated = timeline.LastUpdatedTime()?.universal_time / 10_000 - EPOCH_GAP_MS;
        if playing && updated > 0 {
            position_ms += (now_ms() - updated).max(0);
        }
        if duration_ms > 0 {
            position_ms = position_ms.min(duration_ms);
        }
        let snapshot = Snapshot {
            track: media.Title()?.to_string_lossy(),
            artist: media.Artist()?.to_string_lossy(),
            album: media.AlbumTitle()?.to_string_lossy(),
            playing,
            position_ms,
            duration_ms,
        };

        let key = format!("{}\u{1}{}", snapshot.track, snapshot.artist);
        if key != self.art_key {
            (self.art_key, self.art_reads, self.art) = (key, 0, None);
        }
        if self.art_reads < ART_READS {
            self.art_reads += 1;
            // A missing cover is normal and must not stop counting.
            if let Ok(bytes) = read_art(&media) {
                self.art = Some(bytes);
            }
        }
        Ok(Some(snapshot))
    }

    pub fn art(&self) -> Option<&[u8]> {
        self.art.as_deref()
    }
}

fn read_art(
    media: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Result<Vec<u8>> {
    let stream = media.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    anyhow::ensure!(size > 0 && size <= MAX_ART_BYTES, "unusable cover size");
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// The cover's dominant colour, weighted towards saturated pixels.
pub fn cover_color(bytes: &[u8]) -> Option<String> {
    let small = image::load_from_memory(bytes).ok()?.thumbnail(24, 24).to_rgb8();
    let mut sum = [0f64; 3];
    let mut total = 0f64;
    for pixel in small.pixels() {
        let [r, g, b] = pixel.0.map(f64::from);
        let weight = (r.max(g).max(b) - r.min(g).min(b)).powi(2) + 1.0;
        sum = [sum[0] + r * weight, sum[1] + g * weight, sum[2] + b * weight];
        total += weight;
    }
    (total > 0.0).then(|| {
        let [r, g, b] = sum.map(|v| (v / total).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_third_party_players_but_not_browsers() {
        for app in ["spotify.exe", "spotifyab.spotifymusic_zpdnekdrzrea0!spotify", "spotifast.exe", "rustify.exe"] {
            assert!(SPOTIFY_PLAYERS.iter().any(|name| app.contains(name)), "{app}");
        }
        assert!(!SPOTIFY_PLAYERS.iter().any(|name| "brave".contains(name)));
    }

    #[test]
    fn follows_whichever_player_is_playing() {
        let players = |a: bool, b: bool| vec![("spotifast.exe".to_string(), a), ("rustify.exe".to_string(), b)];
        assert_eq!(choose(&players(false, true), "spotifast.exe"), Some(1));
        assert_eq!(choose(&players(true, true), "rustify.exe"), Some(1));
        assert_eq!(choose(&players(false, false), "rustify.exe"), Some(1));
        assert_eq!(choose(&players(false, false), ""), Some(0));
        assert_eq!(choose(&[], ""), None);
    }
}
