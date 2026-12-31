//! macOS: the Spotify app is asked through AppleScript.

use super::{load_art, Control, Controls, Repeat, Snapshot};
use anyhow::{bail, Context, Result};
use std::process::Command;

/// Prints state, title, artist, album, length (ms), position (s), cover address, repeating and shuffling.
const SCRIPT: &str = r#"tell application "Spotify"
if player state is stopped then return ""
set t to current track
return (player state as text) & linefeed & name of t & linefeed & artist of t & linefeed & album of t & linefeed & (duration of t as text) & linefeed & (player position as text) & linefeed & artwork url of t & linefeed & (repeating as text) & linefeed & (shuffling as text)
end tell"#;

#[derive(Default)]
pub struct Backend {
    art_url: String,
    cached: Option<(String, Vec<u8>)>,
}

fn parse(output: &str) -> Option<(Snapshot, String)> {
    let lines: Vec<&str> = output.trim_end_matches('\n').split('\n').collect();
    let [state, track, artist, album, duration, position, art, repeating, shuffling] = lines.as_slice() else { return None };
    // Some regions write decimals with a comma.
    let number = |text: &str| text.replace(',', ".").parse::<f64>().unwrap_or(0.0);
    let controls = Controls {
        repeat: Some(if *repeating == "true" { Repeat::All } else { Repeat::Off }),
        shuffle: Some(*shuffling == "true"),
        seek: true,
        repeat_one: false,
    };
    let song = Snapshot {
        controls,
        track: (*track).to_string(),
        artist: (*artist).to_string(),
        album: (*album).to_string(),
        playing: *state == "playing",
        position_ms: (number(position) * 1000.0) as i64,
        duration_ms: number(duration) as i64,
    };
    Some((song, (*art).to_string()))
}

impl Backend {
    pub fn read(&mut self, _last: &mut String) -> Result<Option<Snapshot>> {
        // Asking about an app that is absent would make macOS prompt to locate it.
        if !Command::new("pgrep").args(["-x", "Spotify"]).output()?.status.success() {
            return Ok(None);
        }
        let reply = Command::new("osascript").args(["-e", SCRIPT]).output()?;
        if !reply.status.success() {
            bail!("Allow Runout to control Spotify in System Settings, Privacy & Security, Automation.");
        }
        Ok(parse(&String::from_utf8_lossy(&reply.stdout)).map(|(song, art)| {
            self.art_url = art;
            song
        }))
    }

    pub fn control(&mut self, control: Control, last: &mut String) -> Result<()> {
        self.read(last)?.context("Spotify is not open on this Mac")?;
        // Only fixed words and numbers reach the script.
        let command = match control {
            Control::Toggle => "playpause".to_string(),
            Control::Next => "next track".to_string(),
            Control::Previous => "previous track".to_string(),
            Control::Shuffle(on) => format!("set shuffling to {on}"),
            Control::Repeat(repeat) => format!("set repeating to {}", repeat != Repeat::Off),
            Control::Seek(ms) => format!("set player position to {}", ms.max(0) / 1000),
        };
        let script = format!("tell application \"Spotify\" to {command}");
        let done = Command::new("osascript").args(["-e", &script]).status()?;
        anyhow::ensure!(done.success(), "Spotify did not accept that");
        Ok(())
    }

    pub fn art(&mut self) -> Result<Vec<u8>> {
        if let Some((url, bytes)) = &self.cached {
            if *url == self.art_url {
                return Ok(bytes.clone());
            }
        }
        let bytes = load_art(&self.art_url)?;
        self.cached = Some((self.art_url.clone(), bytes.clone()));
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_spotifys_answer() {
        let (song, art) = parse("playing\nT\nA\nAl\n200000\n12,5\nhttps://x/y\ntrue\nfalse\n").unwrap();
        assert_eq!((song.track.as_str(), song.position_ms, song.duration_ms, song.playing), ("T", 12_500, 200_000, true));
        assert_eq!(art, "https://x/y");
        assert!(parse("").is_none());
    }
}
