//! Pure summaries over the play list. The time zone is a parameter so tests are exact.

use crate::model::{Play, COUNTED_PLAY_MS};
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeZone, Timelike};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

const TOP_N: usize = 10;
const DAY_MINUTES: f64 = 1440.0;

#[derive(Serialize)]
pub struct Ranked {
    pub name: String,
    pub by: String,
    pub ms: i64,
    pub plays: u32,
}

#[derive(Serialize, Default)]
pub struct Summary {
    pub ms: i64,
    pub plays: u32,
    pub tracks: usize,
    pub artists: usize,
    pub albums: usize,
    pub skipped: u32,
}

#[derive(Serialize)]
pub struct Dashboard {
    pub all: Summary,
    pub range: Summary,
    pub first_at: Option<i64>,
    pub active_days: usize,
    pub streak: u32,
    pub best_streak: u32,
    pub best_day: Option<(String, i64)>,
    pub top_artists: Vec<Ranked>,
    pub top_tracks: Vec<Ranked>,
    pub top_albums: Vec<Ranked>,
    pub months: Vec<(String, i64)>,
    pub years: Vec<(i32, i64, u32)>,
}

#[derive(Serialize)]
pub struct Segment {
    pub start: f64,
    pub length: f64,
    pub track: String,
    pub artist: String,
    pub color: Option<String>,
}

#[derive(Serialize)]
pub struct DayRow {
    pub date: String,
    pub ms: i64,
    pub segments: Vec<Segment>,
}

fn local<Tz: TimeZone>(tz: &Tz, ms: i64) -> Option<DateTime<Tz>> {
    tz.timestamp_millis_opt(ms).single()
}

/// Services capitalise names differently; they are still one artist or song.
fn folded(a: &str, b: &str) -> (String, String) {
    (a.to_lowercase(), b.to_lowercase())
}

fn summarize(plays: &[&Play]) -> Summary {
    let mut tracks = HashSet::new();
    let mut artists = HashSet::new();
    let mut albums = HashSet::new();
    let mut summary = Summary::default();
    for p in plays {
        summary.ms += p.ms;
        if p.ms >= COUNTED_PLAY_MS {
            summary.plays += 1;
        } else {
            summary.skipped += 1;
        }
        tracks.insert(folded(&p.artist, &p.track));
        artists.insert(p.artist.to_lowercase());
        if !p.album.is_empty() {
            albums.insert(folded(&p.artist, &p.album));
        }
    }
    Summary { tracks: tracks.len(), artists: artists.len(), albums: albums.len(), ..summary }
}

#[derive(Default)]
struct Group<'a> {
    ms: i64,
    plays: u32,
    spellings: BTreeMap<(&'a str, &'a str), u32>,
}

fn rank<'a>(plays: &[&'a Play], key: impl Fn(&'a Play) -> Option<(&'a str, &'a str)>) -> Vec<Ranked> {
    let mut groups: HashMap<(String, String), Group> = HashMap::new();
    for &p in plays.iter().filter(|p| !p.is_unnamed()) {
        let Some(spelling) = key(p) else { continue };
        let group = groups.entry(folded(spelling.0, spelling.1)).or_default();
        group.ms += p.ms;
        group.plays += u32::from(p.ms >= COUNTED_PLAY_MS);
        *group.spellings.entry(spelling).or_default() += 1;
    }
    let mut list: Vec<_> = groups.into_iter().collect();
    list.sort_by(|a, b| b.1.ms.cmp(&a.1.ms).then_with(|| a.0.cmp(&b.0)));
    list.into_iter()
        .take(TOP_N)
        .map(|(_, group)| {
            // Shown the way it is most often written.
            let (name, by) = group.spellings.into_iter().max_by_key(|(_, n)| *n).map(|(s, _)| s).unwrap_or_default();
            Ranked { name: name.into(), by: by.into(), ms: group.ms, plays: group.plays }
        })
        .collect()
}

/// (current, best) runs of consecutive days. A quiet today does not break a streak yet.
fn streaks(days: &BTreeMap<NaiveDate, i64>, today: NaiveDate) -> (u32, u32) {
    let (mut best, mut run) = (0, 0);
    let mut last: Option<NaiveDate> = None;
    for &day in days.keys() {
        run = if last.and_then(|l| l.succ_opt()) == Some(day) { run + 1 } else { 1 };
        best = best.max(run);
        last = Some(day);
    }
    let alive = last.is_some_and(|l| l == today || l.succ_opt() == Some(today));
    (if alive { run } else { 0 }, best)
}

/// `since_days` limits the ranked lists and clocks; None means all time.
pub fn dashboard<Tz: TimeZone>(plays: &[Play], tz: &Tz, now_ms: i64, since_days: Option<u64>) -> Dashboard {
    let today = local(tz, now_ms).map(|d| d.date_naive()).unwrap_or_default();
    let cutoff = since_days.and_then(|n| today.checked_sub_days(Days::new(n.saturating_sub(1))));

    let mut days: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    let mut months: BTreeMap<(i32, u32), i64> = BTreeMap::new();
    let mut years: BTreeMap<i32, (i64, u32)> = BTreeMap::new();
    let mut in_range = Vec::new();

    for p in plays {
        let Some(at) = local(tz, p.started_at) else { continue };
        let date = at.date_naive();
        *days.entry(date).or_default() += p.ms;
        *months.entry((date.year(), date.month())).or_default() += p.ms;
        let year = years.entry(date.year()).or_default();
        year.0 += p.ms;
        year.1 += u32::from(p.ms >= COUNTED_PLAY_MS);
        if cutoff.is_none_or(|c| date >= c) {
            in_range.push(p);
        }
    }

    let every: Vec<&Play> = plays.iter().collect();
    let (streak, best_streak) = streaks(&days, today);
    Dashboard {
        all: summarize(&every),
        range: summarize(&in_range),
        first_at: plays.iter().map(|p| p.started_at).min(),
        active_days: days.len(),
        streak,
        best_streak,
        best_day: days.iter().max_by_key(|(_, ms)| **ms).map(|(d, ms)| (d.to_string(), *ms)),
        top_artists: rank(&in_range, |p| Some((&p.artist, ""))),
        top_tracks: rank(&in_range, |p| Some((&p.track, &p.artist))),
        top_albums: rank(&in_range, |p| (!p.album.is_empty()).then_some((&p.album, &p.artist))),
        months: months.into_iter().map(|((y, m), ms)| (format!("{y}-{m:02}"), ms)).collect(),
        years: years.into_iter().map(|(y, (ms, n))| (y, ms, n)).collect(),
    }
}

/// One row per day, newest first; a play crossing midnight is split across rows.
pub fn strip<Tz: TimeZone>(
    plays: &[Play],
    colors: &HashMap<(String, String), String>,
    tz: &Tz,
    now_ms: i64,
    days: u64,
) -> Vec<DayRow> {
    let today = local(tz, now_ms).map(|d| d.date_naive()).unwrap_or_default();
    let mut rows: Vec<DayRow> = (0..days)
        .filter_map(|n| today.checked_sub_days(Days::new(n)))
        .map(|d| DayRow { date: d.to_string(), ms: 0, segments: Vec::new() })
        .collect();

    for p in plays {
        let Some(at) = local(tz, p.started_at) else { continue };
        let age = (today - at.date_naive()).num_days();
        if age < 0 || age > days as i64 {
            continue;
        }
        let start = f64::from(at.num_seconds_from_midnight()) / 60.0;
        let length = p.ms as f64 / 60_000.0;
        let color = colors.get(&(p.artist.clone(), p.album.clone())).cloned();
        let segment = |start: f64, length: f64| Segment {
            start,
            length,
            track: p.track.clone(),
            artist: p.artist.clone(),
            color: color.clone(),
        };
        if let Some(row) = rows.get_mut(age as usize) {
            row.ms += p.ms;
            row.segments.push(segment(start, length.min(DAY_MINUTES - start)));
        }
        let over = start + length - DAY_MINUTES;
        if over > 0.0 && age >= 1 {
            if let Some(row) = rows.get_mut(age as usize - 1) {
                row.segments.push(segment(0.0, over));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use chrono::Utc;

    const DAY: i64 = 86_400_000;

    fn play(at: i64, ms: i64, artist: &str) -> Play {
        Play { started_at: at, ms, track: "t".into(), artist: artist.into(), album: "al".into(), source: Source::Live }
    }

    #[test]
    fn totals_ranks_and_streaks() {
        let now = 20 * DAY + 1000;
        let plays = [
            play(10 * DAY, 60_000, "old"),
            play(11 * DAY, 60_000, "old"),
            play(12 * DAY, 60_000, "old"),
            play(19 * DAY, 10_000, "new"),
            play(20 * DAY, 90_000, "new"),
        ];
        let d = dashboard(&plays, &Utc, now, Some(7));
        assert_eq!((d.all.ms, d.all.plays, d.all.skipped), (280_000, 4, 1));
        assert_eq!((d.range.ms, d.range.artists), (100_000, 1));
        assert_eq!((d.streak, d.best_streak, d.active_days), (2, 3, 5));
        assert_eq!(d.top_artists[0].name, "new");
    }

    #[test]
    fn capital_letters_do_not_split_an_artist() {
        let plays = [play(DAY, 60_000, "Abyusif"), play(DAY + 1, 60_000, "abyusif"), play(DAY + 2, 60_000, "abyusif")];
        let d = dashboard(&plays, &Utc, 2 * DAY, None);
        assert_eq!((d.all.artists, d.top_artists.len()), (1, 1));
        assert_eq!((d.top_artists[0].name.as_str(), d.top_artists[0].plays), ("abyusif", 3));
    }

    #[test]
    fn strip_splits_at_midnight() {
        let plays = [play(DAY - 60_000, 180_000, "a")];
        let rows = strip(&plays, &HashMap::new(), &Utc, DAY + 1, 2);
        assert_eq!(rows[1].segments[0].length, 1.0);
        assert_eq!(rows[0].segments[0].length, 2.0);
    }

    #[test]
    fn empty_history_is_fine() {
        let d = dashboard(&[], &Utc, DAY, None);
        assert_eq!((d.all.ms, d.streak, d.first_at), (0, 0, None));
    }
}
