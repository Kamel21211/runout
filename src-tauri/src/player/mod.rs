//! Reads what Spotify on this computer is playing: Windows media controls,
//! MPRIS on Linux, AppleScript on macOS. No login or token is involved.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod backend;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod backend;
#[cfg(windows)]
#[path = "windows.rs"]
mod backend;

/// The cover often trails the title by a moment, so it is read a few times.
const ART_READS: u8 = 5;
/// Parts of the names systems give Spotify players, official and third-party.
const SPOTIFY_PLAYERS: [&str; 4] = ["spotify", "spotifast", "rustify", "ncspot"];
const MAX_ART_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Off,
    All,
    One,
}

/// Something the user asks the player to do.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(tag = "action", content = "to", rename_all = "lowercase")]
pub enum Control {
    Toggle,
    Next,
    Previous,
    Repeat(Repeat),
    Shuffle(bool),
    /// Position in the song, in milliseconds.
    Seek(i64),
}

/// What this player lets Runout change. A missing state means it cannot.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Controls {
    pub repeat: Option<Repeat>,
    pub shuffle: Option<bool>,
    pub seek: bool,
    /// macOS only knows repeating on or off.
    pub repeat_one: bool,
}

pub struct Snapshot {
    pub controls: Controls,
    pub track: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[derive(Default)]
pub struct Player {
    backend: backend::Backend,
    art_key: String,
    art_reads: u8,
    art: Option<Vec<u8>>,
    /// The player followed last, kept while nothing else is playing.
    app: String,
}

/// Which of several players to follow: one that is playing, else the last one, else the first.
/// Each entry is (app name, playing).
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn choose(players: &[(String, bool)], last: &str) -> Option<usize> {
    let is_last = |p: &&(String, bool)| p.0 == last;
    players
        .iter()
        .position(|p| p.1 && is_last(&p))
        .or_else(|| players.iter().position(|p| p.1))
        .or_else(|| players.iter().position(|p| is_last(&p)))
        .or_else(|| (!players.is_empty()).then_some(0))
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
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
    /// None means no Spotify player is open with something loaded.
    pub fn read(&mut self) -> Result<Option<Snapshot>> {
        let snapshot = match self.backend.read(&mut self.app) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                self.backend = backend::Backend::default(); // start afresh next time
                return Err(e);
            }
        };
        let Some(snapshot) = snapshot else { return Ok(None) };
        let key = format!("{}\u{1}{}", snapshot.track, snapshot.artist);
        if key != self.art_key {
            (self.art_key, self.art_reads, self.art) = (key, 0, None);
        }
        if self.art_reads < ART_READS {
            self.art_reads += 1;
            // A missing cover is normal and must not stop counting.
            if let Ok(bytes) = self.backend.art() {
                self.art = Some(bytes);
            }
        }
        Ok(Some(snapshot))
    }

    /// Asks the player being followed to do something.
    pub fn control(&mut self, control: Control) -> Result<()> {
        self.backend.control(control, &mut self.app)
    }

    pub fn art(&self) -> Option<&[u8]> {
        self.art.as_deref()
    }
}

/// Downloads or opens the cover a player points at.
#[cfg(not(windows))]
fn load_art(url: &str) -> Result<Vec<u8>> {
    if let Some(path) = url.strip_prefix("file://") {
        anyhow::ensure!(std::fs::metadata(path)?.len() <= MAX_ART_BYTES, "cover too large");
        return Ok(std::fs::read(path)?);
    }
    anyhow::ensure!(url.starts_with("https://") || url.starts_with("http://"), "no cover");
    let mut response = ureq::get(url)
        .config()
        .timeout_global(Some(std::time::Duration::from_secs(3)))
        .build()
        .call()?;
    Ok(response.body_mut().with_config().limit(MAX_ART_BYTES).read_to_vec()?)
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
        for app in ["spotify.exe", "org.mpris.mediaplayer2.spotifyd", "spotifast.exe", "rustify.exe", "ncspot"] {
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
