//! Pure step from raw synced listens to plays with real start times and lengths.

use crate::listenbrainz::Listen;
use crate::model::{Play, Source};
use std::collections::HashMap;

/// Used when nobody knows how long a song is.
const UNKNOWN_LENGTH_MS: i64 = 210_000;
const MIN_LENGTH_MS: i64 = 1_000;
const CLOCK_SLACK_MS: i64 = 60_000;
/// Services only report a song that played at least this long.
const REPORTED_MS: i64 = 30_000;
/// An artist seen alone this often is trusted as the first name in "A, B".
const KNOWN_ARTIST: usize = 3;

/// A play measured on this PC.
pub struct Seen {
    pub started_at: i64,
    pub ms: i64,
    pub track: String,
}

/// Two services can place one play this far apart: a pause moves an end stamp.
const CROSS_SOURCE_MS: i64 = 5 * 60_000;
/// One service reporting a song twice this close together is one play.
const DOUBLE_REPORT_MS: i64 = 30_000;
/// Two readers of Spotify's own list give one play the same end, give or take rounding.
const SAME_END_MS: i64 = 2_000;

/// A listen placed at its start time, whichever way it was stamped.
struct Entry<'a> {
    start: i64,
    length: i64,
    listen: &'a Listen,
    from_spotify: bool,
    from_other: bool,
}

fn key(listen: &Listen) -> (String, String) {
    (listen.track.to_lowercase(), listen.artist.to_lowercase())
}

fn place<'a>(listens: &'a [Listen]) -> Vec<Entry<'a>> {
    // A song's length is often missing from one service and present in another.
    let lengths: HashMap<_, _> = listens.iter().filter(|l| l.ms > 0).map(|l| (key(l), l.ms)).collect();
    let mut previous_end = i64::MIN;
    let mut entries: Vec<Entry> = listens
        .iter()
        .map(|listen| {
            let full = if listen.ms > 0 { listen.ms } else { *lengths.get(&key(listen)).unwrap_or(&UNKNOWN_LENGTH_MS) };
            let (start, length) = if listen.end_stamped {
                // It cannot have begun before the previous song ended.
                let start = (listen.at - full).max(previous_end).min(listen.at - MIN_LENGTH_MS);
                previous_end = listen.at;
                (start, listen.at - start)
            } else {
                (listen.at, full)
            };
            Entry { start, length, listen, from_spotify: listen.end_stamped, from_other: !listen.end_stamped }
        })
        .collect();
    entries.sort_by_key(|e| e.start);
    entries
}

/// Folds reports of the same play into one, keeping the true start and Spotify's details.
fn merge(entries: Vec<Entry>) -> Vec<Entry> {
    let mut kept: Vec<Entry> = Vec::with_capacity(entries.len());
    for entry in entries {
        let title = entry.listen.track.to_lowercase();
        let twin = kept
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, k)| entry.start - k.start <= CROSS_SOURCE_MS)
            .find(|(_, k)| {
                let other_service = !(k.from_spotify && entry.from_spotify) && !(k.from_other && entry.from_other);
                let window = if other_service { CROSS_SOURCE_MS } else { DOUBLE_REPORT_MS };
                entry.start - k.start <= window && k.listen.track.to_lowercase() == title
            })
            .map(|(i, _)| i);
        let Some(i) = twin else {
            kept.push(entry);
            continue;
        };
        let first = &kept[i];
        let merged = Entry {
            // The service that stamps the start knows it better than a subtraction.
            start: if first.from_other { first.start } else { entry.start },
            length: first.length.max(entry.length),
            listen: if entry.from_spotify { entry.listen } else { first.listen },
            from_spotify: first.from_spotify || entry.from_spotify,
            from_other: first.from_other || entry.from_other,
        };
        kept[i] = merged;
    }
    kept.sort_by_key(|e| e.start);
    kept
}

/// Some services send every credited artist as one name; keep the first, as Spotify's files do.
fn first_artists(listens: &[Listen]) -> Vec<Listen> {
    let mut alone: HashMap<String, usize> = HashMap::new();
    for l in listens.iter().filter(|l| !l.artist.contains(", ")) {
        *alone.entry(l.artist.to_lowercase()).or_default() += 1;
    }
    listens
        .iter()
        .map(|l| match l.artist.split_once(", ") {
            Some((first, _)) if alone.get(&first.to_lowercase()).is_some_and(|n| *n >= KNOWN_ARTIST) => {
                Listen { artist: first.to_string(), ..l.clone() }
            }
            _ => l.clone(),
        })
        .collect()
}

/// `listens` and `live` are oldest first. `covered` is the span of Spotify's own files.
pub fn derive(listens: &[Listen], live: &[Seen], covered: Option<(i64, i64)>) -> Vec<Play> {
    let mut listens = first_artists(listens);
    // Dropped before placing: a second copy would be pushed after the first and look like a replay.
    listens.dedup_by(|later, first| {
        later.end_stamped
            && first.end_stamped
            && later.at - first.at <= SAME_END_MS
            && later.track.eq_ignore_ascii_case(&first.track)
    });
    let entries = merge(place(&listens));
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            // A song cannot have played past the start of the next one, but a reported
            // song did play: services that share a timestamp must not shrink it to nothing.
            let least = if entry.from_spotify { MIN_LENGTH_MS } else { REPORTED_MS.min(entry.length) };
            let gap = entries.get(i + 1).map(|next| next.start - entry.start);
            let ms = gap.map_or(entry.length, |g| entry.length.min(g.max(least)));
            let (started_at, full, listen) = (entry.start, entry.length, entry.listen);

            let in_files = covered.is_some_and(|(from, to)| (from..=to).contains(&started_at));
            let first = live.partition_point(|s| s.started_at < started_at - full - CLOCK_SLACK_MS);
            let seen: i64 = live[first..]
                .iter()
                .take_while(|s| s.started_at <= started_at + full)
                .filter(|s| s.track.to_lowercase() == listen.track.to_lowercase())
                .map(|s| s.ms)
                .sum();
            // If this PC caught only the tail of the song, add the part it missed.
            let watched = seen >= REPORTED_MS.min(full / 2);
            let ms = (ms - seen).max(MIN_LENGTH_MS);

            (!in_files && !watched).then(|| Play {
                started_at,
                ms,
                track: listen.track.clone(),
                artist: listen.artist.clone(),
                album: listen.album.clone(),
                source: Source::Synced,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(at: i64, ms: i64, end_stamped: bool) -> Listen {
        Listen { at, track: "T".into(), artist: "a".into(), album: String::new(), ms, end_stamped }
    }

    fn spans(plays: &[Play]) -> Vec<(i64, i64)> {
        plays.iter().map(|p| (p.started_at, p.ms)).collect()
    }

    #[test]
    fn end_stamps_give_back_the_start_and_cut_skipped_songs() {
        let list = [listen(1_000_000, 200_000, true), listen(1_040_000, 180_000, true)];
        assert_eq!(spans(&derive(&list, &[], None)), vec![(800_000, 200_000), (1_000_000, 40_000)]);
    }

    #[test]
    fn start_stamps_are_cut_by_the_next_play() {
        let list = [listen(1_000_000, 0, false), listen(1_040_000, 0, false)];
        assert_eq!(spans(&derive(&list, &[], None)), vec![(1_000_000, 40_000), (1_040_000, 210_000)]);
    }

    #[test]
    fn a_play_watched_here_is_not_counted_twice_whichever_way_it_is_stamped() {
        let live = [Seen { started_at: 1_000_000, ms: 150_000, track: "t".into() }];
        for stamp in [listen(1_000_000, 200_000, false), listen(1_200_000, 200_000, true), listen(1_200_000, 200_000, false)] {
            assert!(derive(&[stamp], &live, None).is_empty());
        }
        assert_eq!(derive(&[listen(9_000_000, 200_000, true)], &live, None).len(), 1);
    }

    #[test]
    fn one_play_reported_by_two_services_counts_once() {
        // Last.fm stamps the start; Spotify's importer stamps the end, three minutes later.
        let list = [listen(1_000_000, 0, false), listen(1_179_000, 179_000, true), listen(1_180_000, 0, false), listen(1_359_000, 179_000, true)];
        assert_eq!(spans(&derive(&list, &[], None)), vec![(1_000_000, 179_000), (1_180_000, 179_000)]);
    }

    #[test]
    fn a_double_report_one_second_apart_counts_once() {
        let list = [listen(1_000_000, 0, false), listen(1_001_000, 0, false)];
        assert_eq!(spans(&derive(&list, &[], None)), vec![(1_000_000, 210_000)]);
    }

    #[test]
    fn a_song_caught_only_at_the_end_keeps_its_full_length() {
        let live = [Seen { started_at: 1_180_000, ms: 20_000, track: "T".into() }];
        assert_eq!(spans(&derive(&[listen(1_000_000, 200_000, false)], &live, None)), vec![(1_000_000, 180_000)]);
    }

    #[test]
    fn reports_sharing_a_time_still_count() {
        let other = Listen { track: "U".into(), ..listen(1_000_000, 0, false) };
        let plays = derive(&[listen(1_000_000, 0, false), other], &[], None);
        assert_eq!(plays.iter().map(|p| p.ms).collect::<Vec<_>>(), vec![30_000, 210_000]);
    }

    #[test]
    fn joined_artist_names_fold_into_the_known_first_one() {
        let at = |n: i64, artist: &str| Listen { artist: artist.into(), ..listen(n * 1_000_000, 0, false) };
        let list = [at(1, "Beny Jr"), at(2, "Beny Jr"), at(3, "Beny Jr"), at(4, "Beny Jr, Morad"), at(5, "Tyler, The Creator")];
        let names: Vec<_> = derive(&list, &[], None).into_iter().map(|p| p.artist).collect();
        assert_eq!(names[3..], ["Beny Jr".to_string(), "Tyler, The Creator".to_string()]);
    }

    #[test]
    fn spotify_files_take_over_their_period() {
        assert!(derive(&[listen(500_000, 100_000, false)], &[], Some((0, 900_000))).is_empty());
    }
}
