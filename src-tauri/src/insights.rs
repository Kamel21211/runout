//! The Insights page: listening clock, song of each month, year against year
//! and milestones. Pure functions over the play list, then the commands.

use crate::model::{Play, COUNTED_PLAY_MS};
use crate::service::{lock, AppState};
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_notification::NotificationExt;

const MINUTE_MS: i64 = 60_000;
const SETTING: &str = "milestone";
const UNNAMED: &str = "Unknown Artist";
const TOP_ARTISTS: usize = 10;
const MOVERS: usize = 5;

/// Minutes marks: every 10k up to 100k, then every 50k.
const FINE_STEP: i64 = 10_000;
const FINE_UNTIL: i64 = 100_000;
const COARSE_STEP: i64 = 50_000;

pub fn next_milestone(after: i64) -> i64 {
    let step = if after < FINE_UNTIL { FINE_STEP } else { COARSE_STEP };
    (after / step + 1) * step
}

/// The highest milestone at or under `minutes`; 0 before the first one.
pub fn last_milestone(minutes: i64) -> i64 {
    let step = if minutes < FINE_UNTIL { FINE_STEP } else { COARSE_STEP };
    minutes / step * step
}

/// Tells the user once when the total passes a new mark. `seen` caches the setting.
/// The first look only remembers where the history already stands.
pub fn announce(app: &AppHandle, state: &AppState, total_ms: i64, seen: &mut Option<i64>) {
    let reached = last_milestone(total_ms / MINUTE_MS);
    if seen.is_none() {
        *seen = lock(&state.db).setting(SETTING).ok().flatten().and_then(|v| v.parse().ok());
    }
    if seen.is_some_and(|mark| reached <= mark) {
        return;
    }
    if seen.is_some() {
        let thousands = reached / 1000;
        let shown = app
            .notification()
            .builder()
            .title(format!("{thousands},000 minutes"))
            .body(format!("You just passed {thousands},000 minutes of music."))
            .show();
        if let Err(e) = shown {
            eprintln!("no notification: {e}");
        }
        let _ = app.emit("milestone", reached);
    }
    if let Err(e) = lock(&state.db).set_setting(SETTING, Some(&reached.to_string())) {
        eprintln!("could not remember the milestone: {e}");
    }
    *seen = Some(reached);
}

#[derive(Serialize)]
pub struct Milestone {
    minutes: i64,
    /// When the history passed it.
    at: i64,
}

/// `plays` must be oldest first.
fn milestones(plays: &[Play]) -> Vec<Milestone> {
    let mut total = 0;
    let mut next = next_milestone(0);
    let mut reached = Vec::new();
    for p in plays {
        total += p.ms;
        while total / MINUTE_MS >= next {
            reached.push(Milestone { minutes: next, at: p.started_at + p.ms });
            next = next_milestone(next);
        }
    }
    reached
}

fn local<Tz: TimeZone>(tz: &Tz, ms: i64) -> Option<DateTime<Tz>> {
    tz.timestamp_millis_opt(ms).single()
}

/// Listening time by weekday (Monday first) and starting hour.
fn clock<Tz: TimeZone>(plays: &[Play], tz: &Tz) -> [[i64; 24]; 7] {
    let mut grid = [[0; 24]; 7];
    for p in plays {
        if let Some(at) = local(tz, p.started_at) {
            grid[at.weekday().num_days_from_monday() as usize][at.hour() as usize] += p.ms;
        }
    }
    grid
}

#[derive(Default, Clone)]
struct Tally<'a> {
    ms: i64,
    plays: u32,
    name: &'a str,
    by: &'a str,
}

impl Tally<'_> {
    fn add(&mut self, ms: i64) {
        self.ms += ms;
        self.plays += u32::from(ms >= COUNTED_PLAY_MS);
    }
}

#[derive(Serialize)]
pub struct MonthSong {
    month: String,
    track: String,
    artist: String,
    plays: u32,
    ms: i64,
}

/// The song played most in each month, newest month first.
fn month_songs<Tz: TimeZone>(plays: &[Play], tz: &Tz) -> Vec<MonthSong> {
    let mut months: BTreeMap<(i32, u32), HashMap<(String, String), Tally>> = BTreeMap::new();
    for p in plays.iter().filter(|p| !p.is_unnamed()) {
        let Some(at) = local(tz, p.started_at) else { continue };
        let songs = months.entry((at.year(), at.month())).or_default();
        let key = (p.artist.to_lowercase(), p.track.to_lowercase());
        songs.entry(key).or_insert(Tally { name: &p.track, by: &p.artist, ..Tally::default() }).add(p.ms);
    }
    months
        .into_iter()
        .rev()
        .filter_map(|((year, month), songs)| {
            let (_, best) = songs
                .into_iter()
                .filter(|(_, t)| t.plays > 0)
                .max_by(|a, b| (a.1.plays, a.1.ms).cmp(&(b.1.plays, b.1.ms)).then_with(|| b.0.cmp(&a.0)))?;
            Some(MonthSong {
                month: format!("{year}-{month:02}"),
                track: best.name.into(),
                artist: best.by.into(),
                plays: best.plays,
                ms: best.ms,
            })
        })
        .collect()
}

#[derive(Serialize)]
pub struct Named {
    name: String,
    ms: i64,
}

#[derive(Serialize)]
pub struct YearSide {
    year: i32,
    ms: i64,
    plays: u32,
    artists: usize,
    top: Vec<Named>,
}

#[derive(Serialize)]
pub struct Mover {
    name: String,
    before_ms: i64,
    after_ms: i64,
}

#[derive(Serialize)]
pub struct Comparison {
    before: YearSide,
    after: YearSide,
    rose: Vec<Mover>,
    dropped: Vec<Mover>,
}

fn artists_in<'a, Tz: TimeZone>(plays: &'a [Play], tz: &Tz, year: i32) -> HashMap<String, Tally<'a>> {
    let mut artists: HashMap<String, Tally> = HashMap::new();
    for p in plays.iter().filter(|p| local(tz, p.started_at).is_some_and(|at| at.year() == year)) {
        artists
            .entry(p.artist.to_lowercase())
            .or_insert(Tally { name: &p.artist, ..Tally::default() })
            .add(p.ms);
    }
    artists
}

fn side(year: i32, artists: &HashMap<String, Tally>) -> YearSide {
    let mut top: Vec<_> = artists.values().filter(|t| t.name != UNNAMED).collect();
    top.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.name.cmp(b.name)));
    YearSide {
        year,
        ms: artists.values().map(|t| t.ms).sum(),
        plays: artists.values().map(|t| t.plays).sum(),
        artists: artists.values().filter(|t| t.name != UNNAMED).count(),
        top: top.iter().take(TOP_ARTISTS).map(|t| Named { name: t.name.into(), ms: t.ms }).collect(),
    }
}

fn compare<Tz: TimeZone>(plays: &[Play], tz: &Tz, before: i32, after: i32) -> Comparison {
    let (old, new) = (artists_in(plays, tz, before), artists_in(plays, tz, after));
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let mut changes: Vec<Mover> = names
        .into_iter()
        .filter(|key| !key.eq_ignore_ascii_case(UNNAMED))
        .map(|key| Mover {
            name: new.get(key).or_else(|| old.get(key)).map_or_else(String::new, |t| t.name.into()),
            before_ms: old.get(key).map_or(0, |t| t.ms),
            after_ms: new.get(key).map_or(0, |t| t.ms),
        })
        .collect();
    changes.sort_by_key(|m| m.before_ms - m.after_ms);
    let split = changes.iter().take_while(|m| m.after_ms > m.before_ms).count();
    let mut falling = changes.split_off(split);
    falling.reverse();
    falling.retain(|m| m.after_ms < m.before_ms);
    changes.truncate(MOVERS);
    falling.truncate(MOVERS);
    Comparison { before: side(before, &old), after: side(after, &new), rose: changes, dropped: falling }
}

#[derive(Serialize)]
pub struct Insights {
    clock: [[i64; 24]; 7],
    month_songs: Vec<MonthSong>,
    milestones: Vec<Milestone>,
    next_milestone: i64,
    total_ms: i64,
    years: Vec<i32>,
}

fn insights<Tz: TimeZone>(plays: &[Play], tz: &Tz) -> Insights {
    let total_ms: i64 = plays.iter().map(|p| p.ms).sum();
    let years: BTreeSet<i32> = plays.iter().filter_map(|p| local(tz, p.started_at)).map(|d| d.year()).collect();
    Insights {
        clock: clock(plays, tz),
        month_songs: month_songs(plays, tz),
        milestones: milestones(plays),
        next_milestone: next_milestone(total_ms / MINUTE_MS),
        total_ms,
        years: years.into_iter().collect(),
    }
}

fn all_plays(state: &AppState) -> Result<Vec<Play>, String> {
    lock(&state.db).plays().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn get_insights(state: State<'_, Arc<AppState>>) -> Result<Insights, String> {
    Ok(insights(&all_plays(&state)?, &Local))
}

#[tauri::command(async)]
pub fn get_comparison(state: State<'_, Arc<AppState>>, before: i32, after: i32) -> Result<Comparison, String> {
    Ok(compare(&all_plays(&state)?, &Local, before, after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use chrono::Utc;

    const DAY: i64 = 86_400_000;
    const YEAR: i64 = 365 * DAY;

    fn play(at: i64, ms: i64, track: &str, artist: &str) -> Play {
        Play { started_at: at, ms, track: track.into(), artist: artist.into(), album: String::new(), source: Source::Live }
    }

    #[test]
    fn milestones_step_by_ten_then_fifty_thousand() {
        let mut marks = vec![next_milestone(0)];
        while marks.len() < 13 {
            marks.push(next_milestone(marks[marks.len() - 1]));
        }
        let thousands: Vec<i64> = marks.iter().map(|m| m / 1000).collect();
        assert_eq!(thousands, [10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 150, 200, 250]);
        assert_eq!(last_milestone(9_999), 0);
        assert_eq!(last_milestone(188_640), 150_000);
        assert_eq!(next_milestone(188_640), 200_000);
    }

    #[test]
    fn milestones_are_dated_by_the_play_that_passes_them() {
        let plays = [play(0, 9_999 * MINUTE_MS, "a", "x"), play(DAY * 10, 10_001 * MINUTE_MS, "a", "x")];
        let reached = milestones(&plays);
        assert_eq!(reached.iter().map(|m| m.minutes).collect::<Vec<_>>(), [10_000, 20_000]);
        assert_eq!(reached[0].at, DAY * 10 + 10_001 * MINUTE_MS);
    }

    #[test]
    fn clock_uses_weekday_and_hour() {
        // 1 January 1970 was a Thursday.
        let grid = clock(&[play(3 * 3_600_000, 1000, "a", "x")], &Utc);
        assert_eq!(grid[3][3], 1000);
    }

    #[test]
    fn each_month_has_its_most_played_song() {
        let plays = [
            play(0, 300_000, "long", "x"),
            play(DAY, 40_000, "often", "x"),
            play(2 * DAY, 40_000, "Often", "X"),
            play(40 * DAY, 40_000, "later", "y"),
        ];
        let songs = month_songs(&plays, &Utc);
        assert_eq!(songs.len(), 2);
        assert_eq!((songs[0].track.as_str(), songs[1].track.as_str(), songs[1].plays), ("later", "often", 2));
    }

    #[test]
    fn unnamed_songs_are_counted_but_not_ranked() {
        let plays = [play(0, 90_000, "Unknown Track", "Unknown Artist"), play(1, 40_000, "a", "x")];
        assert_eq!(month_songs(&plays, &Utc)[0].track, "a");
        let c = compare(&plays, &Utc, 1969, 1970);
        assert_eq!((c.after.ms, c.after.artists, c.after.top.len(), c.rose.len()), (130_000, 1, 1, 1));
    }

    #[test]
    fn comparison_finds_who_rose_and_dropped() {
        let plays = [
            play(0, 90_000, "a", "fading"),
            play(1, 40_000, "a", "steady"),
            play(YEAR, 40_000, "a", "steady"),
            play(YEAR + 1, 80_000, "a", "new"),
        ];
        let c = compare(&plays, &Utc, 1970, 1971);
        assert_eq!((c.before.ms, c.after.ms, c.after.artists), (130_000, 120_000, 2));
        assert_eq!(c.rose.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(c.dropped.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["fading"]);
    }
}
