//! Reads Spotify's data download: JSON files, a ZIP of them, or a folder.
//! Only song, artist, album and timing are kept; IP addresses are never read.

use crate::model::{Play, Source};
use anyhow::{bail, Context, Result};
use chrono::{DateTime, NaiveDateTime};
use serde::Deserialize;
use std::{fs, io::Read, path::Path};

const MAX_ENTRY_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Deserialize)]
struct Entry {
    // Extended streaming history
    ts: Option<String>,
    ms_played: Option<i64>,
    master_metadata_track_name: Option<String>,
    master_metadata_album_artist_name: Option<String>,
    master_metadata_album_album_name: Option<String>,
    // Account data
    #[serde(rename = "endTime")]
    end_time: Option<String>,
    #[serde(rename = "msPlayed")]
    basic_ms: Option<i64>,
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
}

impl Entry {
    /// Both formats stamp the END of a play, in UTC.
    fn into_play(self) -> Option<Play> {
        if let (Some(ts), Some(ms)) = (&self.ts, self.ms_played) {
            let end = DateTime::parse_from_rfc3339(ts).ok()?.timestamp_millis();
            return song(end, ms, self.master_metadata_track_name?, self.master_metadata_album_artist_name?,
                self.master_metadata_album_album_name.unwrap_or_default(), Source::Extended);
        }
        let end = NaiveDateTime::parse_from_str(self.end_time.as_deref()?, "%Y-%m-%d %H:%M")
            .ok()?
            .and_utc()
            .timestamp_millis();
        song(end, self.basic_ms?, self.track_name?, self.artist_name?, String::new(), Source::Basic)
    }
}

fn song(end: i64, ms: i64, track: String, artist: String, album: String, source: Source) -> Option<Play> {
    (ms > 0 && !track.is_empty()).then(|| Play { started_at: end - ms, ms, track, artist, album, source })
}

/// True for the music history files inside Spotify's download (not video, not podcasts).
pub fn is_history_name(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    file.ends_with(".json")
        && (file.starts_with("streaming_history_audio")
            || file.starts_with("streaming_history_music")
            || file.starts_with("streaminghistory_music")
            || file.starts_with("endsong")
            || (file.starts_with("streaminghistory") && !file.contains("podcast")))
}

pub fn parse_json(bytes: &[u8]) -> Result<Vec<Play>> {
    let entries: Vec<Entry> = serde_json::from_slice(bytes).context("not a Spotify history file")?;
    Ok(entries.into_iter().filter_map(Entry::into_play).collect())
}

fn read_zip(path: &Path) -> Result<Vec<Play>> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path)?)?;
    let mut plays = Vec::new();
    let mut matched = false;
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if !is_history_name(&file.name()?) {
            continue;
        }
        let mut bytes = Vec::new();
        file.take(MAX_ENTRY_BYTES).read_to_end(&mut bytes)?;
        plays.extend(parse_json(&bytes)?);
        matched = true;
    }
    if !matched {
        bail!("no streaming history inside this ZIP");
    }
    Ok(plays)
}

/// History files directly in a folder or up to `depth` folders below it.
pub fn history_files(dir: &Path, depth: u8) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() && depth > 0 {
                history_files(&path, depth - 1)
            } else if is_history_name(&entry.file_name().to_string_lossy()) {
                vec![path]
            } else {
                Vec::new()
            }
        })
        .collect()
}

pub fn read_path(path: &Path) -> Result<Vec<Play>> {
    if path.is_dir() {
        let files = history_files(path, 3);
        if files.is_empty() {
            bail!("no streaming history in this folder");
        }
        let mut plays = Vec::new();
        for file in files {
            plays.extend(parse_json(&fs::read(file)?)?);
        }
        return Ok(plays);
    }
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "zip" => read_zip(path),
        "json" => parse_json(&fs::read(path)?),
        _ => bail!("choose the ZIP or JSON files from Spotify"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const EXTENDED: &str = r#"[
      {"ts":"2023-05-01T10:03:00Z","ms_played":180000,"ip_addr":"1.2.3.4",
       "master_metadata_track_name":"Song","master_metadata_album_artist_name":"Artist",
       "master_metadata_album_album_name":"Album"},
      {"ts":"2023-05-01T11:00:00Z","ms_played":60000,"master_metadata_track_name":null,
       "master_metadata_album_artist_name":null,"episode_name":"A podcast"}]"#;

    #[test]
    fn extended_timestamps_mark_the_end() {
        let plays = parse_json(EXTENDED.as_bytes()).unwrap();
        assert_eq!(plays.len(), 1);
        let start = DateTime::parse_from_rfc3339("2023-05-01T10:00:00Z").unwrap().timestamp_millis();
        assert_eq!(plays[0].started_at, start);
    }

    #[test]
    fn reads_account_data_format() {
        let json = r#"[{"endTime":"2024-01-02 08:30","artistName":"A","trackName":"T","msPlayed":30000}]"#;
        assert_eq!(parse_json(json.as_bytes()).unwrap()[0].source, Source::Basic);
    }

    #[test]
    fn reads_a_zip_and_skips_video() {
        let path = std::env::temp_dir().join(format!("runout-test-{}.zip", std::process::id()));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("Spotify Extended Streaming History/Streaming_History_Audio_2023.json", options).unwrap();
        zip.write_all(EXTENDED.as_bytes()).unwrap();
        zip.start_file("Spotify Extended Streaming History/Streaming_History_Video_2023.json", options).unwrap();
        zip.write_all(b"not json").unwrap();
        zip.finish().unwrap();
        assert_eq!(read_path(&path).unwrap().len(), 1);
        fs::remove_file(path).unwrap();
    }
}
