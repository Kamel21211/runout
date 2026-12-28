//! Windows: the system media controls.

use super::{choose, is_spotify_player, now_ms, Snapshot, MAX_ART_BYTES};
use anyhow::{Context, Result};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as MediaSession,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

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
