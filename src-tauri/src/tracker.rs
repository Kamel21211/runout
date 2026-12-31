//! Pure state machine: turns once-a-second player observations into plays.

use crate::model::{Play, Source, COUNTED_PLAY_MS};

/// A longer gap between observations means the PC slept; it is not listening.
const MAX_TICK_MS: i64 = 5_000;
/// Resuming after this long a pause starts a new entry on the timeline.
const RESUME_SPLIT_MS: i64 = 30 * 60_000;
/// Plays shorter than this are not stored at all.
const MIN_STORED_MS: i64 = 1_000;
const RESTART_WINDOW_MS: i64 = 6_000;
const RESUME_AFTER_RESTART_MS: i64 = 60_000;

#[derive(Clone, Debug)]
pub struct Observation {
    pub now_ms: i64,
    pub track: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub track: String,
    pub artist: String,
    pub album: String,
    pub started_at: i64,
    pub listened_ms: i64,
    seen_at: i64,
    heard_at: i64,
    was_playing: bool,
    position_ms: i64,
}

impl Session {
    fn begin(obs: &Observation) -> Self {
        Session {
            track: obs.track.clone(),
            artist: obs.artist.clone(),
            album: obs.album.clone(),
            started_at: obs.now_ms,
            listened_ms: 0,
            seen_at: obs.now_ms,
            heard_at: obs.now_ms,
            was_playing: obs.playing,
            position_ms: obs.position_ms,
        }
    }

    /// Picks up a play saved moments ago, so reopening the app mid-song keeps one entry.
    pub fn resume(play: &Play, now_ms: i64) -> Option<Self> {
        (now_ms - (play.started_at + play.ms) <= RESUME_AFTER_RESTART_MS).then(|| Session {
            track: play.track.clone(),
            artist: play.artist.clone(),
            album: play.album.clone(),
            started_at: play.started_at,
            listened_ms: play.ms,
            seen_at: now_ms,
            heard_at: now_ms,
            was_playing: false,
            position_ms: 0,
        })
    }

    fn advanced(&self, obs: &Observation) -> Self {
        let delta = obs.now_ms - self.seen_at;
        let counts = self.was_playing && (0..=MAX_TICK_MS).contains(&delta);
        let listened_ms = self.listened_ms + if counts { delta } else { 0 };
        // Until something has been heard, the start moves with the clock.
        let started_at = if listened_ms == 0 { obs.now_ms } else { self.started_at };
        Session {
            started_at,
            listened_ms,
            seen_at: obs.now_ms,
            heard_at: if counts || obs.playing { obs.now_ms } else { self.heard_at },
            was_playing: obs.playing,
            position_ms: obs.position_ms,
            // Spotify can report the album a moment after the title.
            album: if obs.album.is_empty() || !self.is_same_song(obs) { self.album.clone() } else { obs.album.clone() },
            ..self.clone()
        }
    }

    fn is_same_song(&self, obs: &Observation) -> bool {
        self.track == obs.track && self.artist == obs.artist
    }

    /// Repeat-one, "previous" or a drag back: the same song went back to its start
    /// after enough of it was heard to count, so this is another play of it.
    fn restarted(&self, obs: &Observation) -> bool {
        obs.duration_ms > 0
            && self.listened_ms >= COUNTED_PLAY_MS.min(obs.duration_ms / 2)
            && obs.position_ms < RESTART_WINDOW_MS
            && self.position_ms > obs.position_ms + RESTART_WINDOW_MS
    }

    fn resumed_after_break(&self, obs: &Observation) -> bool {
        obs.playing
            && self.listened_ms >= MIN_STORED_MS
            && obs.now_ms - self.heard_at > RESUME_SPLIT_MS
    }

    pub fn to_play(&self) -> Option<Play> {
        (self.listened_ms >= MIN_STORED_MS).then(|| Play {
            started_at: self.started_at,
            ms: self.listened_ms,
            track: self.track.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            source: Source::Live,
        })
    }
}

/// Returns the next session and the plays that need saving (latest values).
pub fn step(previous: Option<&Session>, obs: Option<&Observation>) -> (Option<Session>, Vec<Play>) {
    // Ads carry no artist.
    let obs = obs.filter(|o| !o.track.is_empty() && !o.artist.is_empty());
    let Some(obs) = obs else {
        return (None, previous.and_then(Session::to_play).into_iter().collect());
    };
    let Some(previous) = previous else {
        return (Some(Session::begin(obs)), Vec::new());
    };

    let ends_previous = !previous.is_same_song(obs)
        || previous.restarted(obs)
        || previous.resumed_after_break(obs);
    if ends_previous {
        // Credit the final second to the song that was playing it.
        let tail = Observation { playing: false, ..obs.clone() };
        let finished = previous.advanced(&tail);
        return (Some(Session::begin(obs)), finished.to_play().into_iter().collect());
    }
    let next = previous.advanced(obs);
    let writes = next.to_play().into_iter().collect();
    (Some(next), writes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(secs: i64, track: &str, playing: bool, pos: i64) -> Observation {
        Observation {
            now_ms: secs * 1000,
            track: track.into(),
            artist: "A".into(),
            album: "B".into(),
            playing,
            position_ms: pos * 1000,
            duration_ms: 100_000,
        }
    }

    fn run(list: &[Option<Observation>]) -> Vec<Play> {
        let mut session = None;
        let mut saved = std::collections::BTreeMap::new();
        for o in list {
            let (next, writes) = step(session.as_ref(), o.as_ref());
            session = next;
            for p in writes {
                saved.insert(p.started_at, p);
            }
        }
        saved.into_values().collect()
    }

    #[test]
    fn counts_only_time_spent_playing() {
        let mut list: Vec<_> = (0..=10).map(|s| Some(obs(s, "x", true, s))).collect();
        list.push(Some(obs(11, "x", false, 11)));
        list.extend((12..40).map(|s| Some(obs(s, "x", false, 11))));
        list.push(None);
        let plays = run(&list);
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].ms, 11_000);
    }

    #[test]
    fn song_change_closes_the_previous_play() {
        let list = [
            Some(obs(0, "x", true, 0)),
            Some(obs(1, "x", true, 1)),
            Some(obs(2, "y", true, 0)),
            Some(obs(3, "y", true, 1)),
        ];
        let plays = run(&list);
        assert_eq!(plays.iter().map(|p| p.ms).collect::<Vec<_>>(), vec![2000, 1000]);
    }

    #[test]
    fn sleep_gap_is_not_listening() {
        let list = [
            Some(obs(0, "x", true, 0)),
            Some(obs(2, "x", true, 2)),
            Some(obs(900, "x", true, 3)),
        ];
        assert_eq!(run(&list)[0].ms, 2000);
    }

    #[test]
    fn repeat_one_makes_two_plays() {
        let mut list: Vec<_> = (0..=98).map(|s| Some(obs(s, "x", true, s))).collect();
        list.extend((0..=40).map(|s| Some(obs(99 + s, "x", true, s))));
        assert_eq!(run(&list).len(), 2);
    }

    #[test]
    fn going_back_to_the_start_midway_makes_two_plays() {
        let mut list: Vec<_> = (0..=60).map(|s| Some(obs(s, "x", true, s))).collect();
        list.extend((0..=40).map(|s| Some(obs(61 + s, "x", true, s))));
        assert_eq!(run(&list).iter().map(|p| p.ms).collect::<Vec<_>>(), vec![61_000, 40_000]);
    }

    #[test]
    fn going_back_within_the_first_half_minute_stays_one_play() {
        let mut list: Vec<_> = (0..=20).map(|s| Some(obs(s, "x", true, s))).collect();
        list.extend((0..=40).map(|s| Some(obs(21 + s, "x", true, s))));
        assert_eq!(run(&list).len(), 1);
    }

    #[test]
    fn long_pause_splits_the_entry() {
        let list = [
            Some(obs(0, "x", true, 0)),
            Some(obs(2, "x", false, 2)),
            Some(obs(4000, "x", true, 2)),
            Some(obs(4002, "x", true, 4)),
        ];
        assert_eq!(run(&list).len(), 2);
    }

    #[test]
    fn reopening_mid_song_keeps_one_entry() {
        let saved = run(&[Some(obs(0, "x", true, 0)), Some(obs(5, "x", true, 5))]).remove(0);
        let session = Session::resume(&saved, 20_000);
        let (next, _) = step(session.as_ref(), Some(&obs(20, "x", true, 20)));
        let (_, writes) = step(next.as_ref(), Some(&obs(22, "x", true, 22)));
        assert_eq!((writes[0].started_at, writes[0].ms), (saved.started_at, 7_000));
        assert!(Session::resume(&saved, 600_000).is_none());
    }

    #[test]
    fn ads_are_ignored() {
        let ad = Observation { artist: String::new(), ..obs(0, "Advertisement", true, 0) };
        let later = Observation { now_ms: 4000, ..ad.clone() };
        assert!(run(&[Some(ad), Some(later), None]).is_empty());
    }
}
