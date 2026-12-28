//! Reads a CSV of plays, such as the ones Last.fm export tools make.
//! Either named columns, or the common headerless order: artist, album, track, time.

use crate::listenbrainz::Listen;
use anyhow::{bail, Result};
use chrono::{DateTime, NaiveDateTime};
use std::path::Path;

const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Text formats with no zone are UTC, as export tools write them.
const TIME_FORMATS: [&str; 5] = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%d %b %Y %H:%M", "%d %b %Y, %H:%M", "%Y-%m-%dT%H:%M:%S"];
/// A number this large is already in milliseconds.
const MILLISECONDS_FROM: i64 = 100_000_000_000;

#[derive(Clone, Copy)]
struct Columns {
    time: usize,
    artist: usize,
    track: usize,
    album: Option<usize>,
}

const HEADERLESS: Columns = Columns { artist: 0, album: Some(1), track: 2, time: 3 };

fn columns(header: &csv::StringRecord) -> Option<Columns> {
    let find = |names: &[&str]| {
        names.iter().find_map(|name| header.iter().position(|cell| cell.trim().eq_ignore_ascii_case(name)))
    };
    Some(Columns {
        time: find(&["uts", "timestamp", "utc_time", "date", "time", "played_at"])?,
        artist: find(&["artist", "artist name", "artist_name"])?,
        track: find(&["track", "track name", "track_name", "song", "name", "title"])?,
        album: find(&["album", "album name", "album_name"]),
    })
}

fn time_ms(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Ok(number) = text.parse::<i64>() {
        return Some(if number >= MILLISECONDS_FROM { number } else { number * 1000 });
    }
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Some(time.timestamp_millis());
    }
    TIME_FORMATS
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
        .map(|time| time.and_utc().timestamp_millis())
}

pub fn parse(data: &[u8]) -> Result<Vec<Listen>> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(data);
    let mut layout = None;
    let mut listens = Vec::new();
    for record in reader.records() {
        let record = record?;
        let Some(found) = layout else {
            let named = columns(&record);
            layout = Some(named.unwrap_or(HEADERLESS));
            if named.is_some() {
                continue;
            }
            listens.extend(listen(&record, HEADERLESS));
            continue;
        };
        listens.extend(listen(&record, found));
    }
    if listens.is_empty() {
        bail!("no plays found; it needs time, artist and track columns");
    }
    Ok(listens)
}

fn listen(record: &csv::StringRecord, at: Columns) -> Option<Listen> {
    let cell = |i: usize| record.get(i).map(str::trim).unwrap_or_default();
    let (track, artist) = (cell(at.track), cell(at.artist));
    if track.is_empty() || artist.is_empty() {
        return None;
    }
    Some(Listen {
        at: time_ms(cell(at.time)).filter(|ms| *ms > 0)?,
        track: track.into(),
        artist: artist.into(),
        album: at.album.map(cell).unwrap_or_default().into(),
        ms: 0,
        end_stamped: false,
    })
}

pub fn read_path(path: &Path) -> Result<Vec<Listen>> {
    if std::fs::metadata(path)?.len() > MAX_BYTES {
        bail!("the file is too large");
    }
    parse(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_named_columns_in_any_order() {
        let listens = parse(b"\xef\xbb\xbfuts,artist,track,album\n1700000000,A,\"T, part 2\",Al\n").unwrap();
        assert_eq!((listens[0].at, listens[0].track.as_str()), (1_700_000_000_000, "T, part 2"));
    }

    #[test]
    fn reads_the_headerless_export() {
        let listens = parse(b"A,Al,T,14 Nov 2023 22:13\nA,Al,,14 Nov 2023 22:13\n").unwrap();
        assert_eq!((listens.len(), listens[0].at), (1, 1_699_999_980_000));
    }

    #[test]
    fn says_so_when_nothing_is_readable() {
        assert!(parse(b"colour,size\nred,2\n").is_err());
    }
}
