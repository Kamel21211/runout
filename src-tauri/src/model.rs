/// A stretch of listening to one song. Times are Unix milliseconds (UTC).
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub started_at: i64,
    pub ms: i64,
    pub track: String,
    pub artist: String,
    pub album: String,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Watched by this app as it happened.
    Live,
    /// Spotify "Extended streaming history" file.
    Extended,
    /// Spotify "Account data" file (last year only, no album).
    Basic,
    /// Synced from ListenBrainz; its length is estimated.
    Synced,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Live => "live",
            Source::Extended => "extended",
            Source::Basic => "basic",
            Source::Synced => "synced",
        }
    }
}

impl Play {
    /// Spotify's files call songs it can no longer name "Unknown Track". Their
    /// minutes count, but they are not one song or one artist to rank.
    pub fn is_unnamed(&self) -> bool {
        self.artist == "Unknown Artist" || self.track == "Unknown Track"
    }
}

/// Spotify counts a stream after 30 seconds; this app uses the same line.
pub const COUNTED_PLAY_MS: i64 = 30_000;
