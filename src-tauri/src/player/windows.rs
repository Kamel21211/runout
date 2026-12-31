//! Windows: the system media controls.

use super::{choose, is_spotify_player, now_ms, Control, Controls, Repeat, Snapshot, MAX_ART_BYTES};
use anyhow::{Context, Result};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as MediaSession,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::DataReader;

/// A player that does not report a setting does not let it be changed.
fn controls(session: &MediaSession) -> Result<Controls> {
    let info = session.GetPlaybackInfo()?;
    let allowed = info.Controls()?;
    let repeat = info.AutoRepeatMode().and_then(|mode| mode.Value()).ok().map(|mode| match mode {
        RepeatMode::Track => Repeat::One,
        RepeatMode::List => Repeat::All,
        _ => Repeat::Off,
    });
    let shuffle = info.IsShuffleActive().and_then(|active| active.Value()).ok();
    Ok(Controls {
        repeat: repeat.filter(|_| allowed.IsRepeatEnabled().unwrap_or(false)),
        shuffle: shuffle.filter(|_| allowed.IsShuffleEnabled().unwrap_or(false)),
        seek: allowed.IsPlaybackPositionEnabled().unwrap_or(false),
        repeat_one: true,
    })
}

/// Milliseconds between 1601 (Windows time) and 1970 (Unix time).
const EPOCH_GAP_MS: i64 = 11_644_473_600_000;

#[derive(Default)]
pub struct Backend {
    manager: Option<Manager>,
    media: Option<Properties>,
}

impl Backend {
    fn session(&mut self, last: &mut String) -> Result<Option<MediaSession>> {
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
        let Some(index) = choose(&players, last) else { return Ok(None) };
        last.clone_from(&players[index].0);
        Ok(sessions.into_iter().nth(index))
    }

    pub fn read(&mut self, last: &mut String) -> Result<Option<Snapshot>> {
        let Some(session) = self.session(last)? else { return Ok(None) };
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
            controls: controls(&session)?,
            track: media.Title()?.to_string_lossy(),
            artist: media.Artist()?.to_string_lossy(),
            album: media.AlbumTitle()?.to_string_lossy(),
            playing,
            position_ms,
            duration_ms,
        };
        self.media = Some(media);
        Ok(Some(snapshot))
    }

    pub fn control(&mut self, control: Control, last: &mut String) -> Result<()> {
        let session = self.session(last)?.context("Spotify is not open on this PC")?;
        let asked = match control {
            Control::Toggle => session.TryTogglePlayPauseAsync()?,
            Control::Next => session.TrySkipNextAsync()?,
            Control::Previous => session.TrySkipPreviousAsync()?,
            Control::Shuffle(on) => session.TryChangeShuffleActiveAsync(on)?,
            Control::Repeat(repeat) => session.TryChangeAutoRepeatModeAsync(match repeat {
                Repeat::Off => RepeatMode::None,
                Repeat::All => RepeatMode::List,
                Repeat::One => RepeatMode::Track,
            })?,
            // Windows counts in units of 100 nanoseconds.
            Control::Seek(ms) => session.TryChangePlaybackPositionAsync(ms.max(0) * 10_000)?,
        };
        anyhow::ensure!(asked.join()?, "the player did not accept that");
        Ok(())
    }

    pub fn art(&mut self) -> Result<Vec<u8>> {
        let media = self.media.as_ref().context("nothing loaded")?;
        let stream = media.Thumbnail()?.OpenReadAsync()?.join()?;
        let size = stream.Size()?;
        anyhow::ensure!(size > 0 && size <= MAX_ART_BYTES, "unusable cover size");
        let reader = DataReader::CreateDataReader(&stream)?;
        reader.LoadAsync(size as u32)?.join()?;
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    }
}
