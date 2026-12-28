//! Optional history source: Last.fm. Needs a username and the user's own API key,
//! never a password. Last.fm only serves this to accounts with Pro.

use crate::listenbrainz::Listen;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const ENDPOINT: &str = "https://ws.audioscrobbler.com/2.0/";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY_BYTES: u64 = 8 * 1024 * 1024;
const PAGE_SIZE: &str = "200";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub user: String,
    pub key: String,
}

#[derive(Debug, Default)]
pub struct Page {
    pub listens: Vec<Listen>,
    /// (track, artist) playing right now on any device.
    pub playing: Option<(String, String)>,
}

fn field(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub fn parse_page(json: &Value) -> Result<Page> {
    if let Some(code) = json.get("error").and_then(Value::as_i64) {
        bail!("Last.fm: {} (code {code})", field(json, "/message"));
    }
    let recent = json.get("recenttracks").ok_or_else(|| anyhow!("Last.fm sent an unexpected reply."))?;
    // A single track arrives as an object instead of a list.
    let tracks = match recent.get("track") {
        Some(Value::Array(list)) => list.clone(),
        Some(one @ Value::Object(_)) => vec![one.clone()],
        _ => Vec::new(),
    };
    let mut page = Page::default();
    for item in &tracks {
        let (track, artist) = (field(item, "/name"), field(item, "/artist/#text"));
        if track.is_empty() || artist.is_empty() {
            continue;
        }
        if field(item, "/@attr/nowplaying") == "true" {
            page.playing = Some((track, artist));
        } else if let Ok(seconds) = field(item, "/date/uts").parse::<i64>() {
            let album = field(item, "/album/#text");
            // Scrobbles are stamped when the song began and carry no length.
            page.listens.push(Listen { at: seconds * 1000, track, artist, album, ms: 0, end_stamped: false });
        }
    }
    Ok(page)
}

/// Up to a page of plays older than `before_seconds`, newest first.
pub fn recent(account: &Account, before_seconds: i64) -> Result<Page> {
    // Tests point this at a local stand-in.
    let endpoint = std::env::var("RUNOUT_LASTFM_URL").unwrap_or_else(|_| ENDPOINT.into());
    let mut response = ureq::get(&endpoint)
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .build()
        .header("User-Agent", "Runout/1.0")
        .query("method", "user.getrecenttracks")
        .query("user", &account.user)
        .query("api_key", &account.key)
        .query("limit", PAGE_SIZE)
        .query("to", before_seconds.to_string())
        .query("format", "json")
        .call()
        // The request address holds the key, so transport errors are not echoed.
        .map_err(|_| anyhow!("Could not reach Last.fm. Will try again."))?;
    let body = response.body_mut().with_config().limit(MAX_REPLY_BYTES).read_to_string()?;
    let json: Value = serde_json::from_str(&body).map_err(|_| anyhow!("Last.fm sent an unreadable reply."))?;
    parse_page(&json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separates_now_playing_from_history() {
        let page = parse_page(&json!({"recenttracks": {"track": [
            {"name": "Live", "artist": {"#text": "A"}, "@attr": {"nowplaying": "true"}},
            {"name": "Old", "artist": {"#text": "A"}, "album": {"#text": "Al"}, "date": {"uts": "1700000000"}}
        ]}}))
        .unwrap();
        assert_eq!(page.playing, Some(("Live".into(), "A".into())));
        assert_eq!((page.listens[0].at, page.listens[0].end_stamped), (1_700_000_000_000, false));
    }

    #[test]
    fn passes_on_why_last_fm_refused() {
        let error = parse_page(&json!({"error": 33, "message": "Pro Required"})).unwrap_err();
        assert_eq!(error.to_string(), "Last.fm: Pro Required (code 33)");
    }
}
