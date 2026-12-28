//! Reads listening history from ListenBrainz, which records Spotify plays from every device.
//! Uses the account's user token, never a password.

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const ENDPOINT: &str = "https://api.listenbrainz.org";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY_BYTES: u64 = 16 * 1024 * 1024;
/// The most the service returns at once.
const PAGE_SIZE: &str = "1000";

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub user: String,
    pub token: String,
}

/// One play as ListenBrainz holds it. Times are Unix milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Listen {
    pub at: i64,
    pub track: String,
    pub artist: String,
    pub album: String,
    /// Song length; 0 when unknown.
    pub ms: i64,
    /// Plays read from Spotify are stamped when they ended, others when they began.
    pub end_stamped: bool,
}

fn get(token: &str, path: &str, query: &[(&str, &str)]) -> Result<Value> {
    // Tests point this at a local stand-in.
    let base = std::env::var("RUNOUT_LISTENBRAINZ_URL").unwrap_or_else(|_| ENDPOINT.into());
    let mut request = ureq::get(&format!("{base}{path}"))
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .build()
        .header("User-Agent", "Runout/1.0")
        .header("Authorization", &format!("Token {token}"));
    for (name, value) in query {
        request = request.query(*name, *value);
    }
    let mut response = request.call().map_err(|_| anyhow!("Could not reach ListenBrainz. Will try again."))?;
    match response.status().as_u16() {
        401 => bail!("ListenBrainz did not accept the token."),
        404 => bail!("ListenBrainz has no such user."),
        429 => bail!("ListenBrainz asked to slow down. Will try again."),
        _ => {}
    }
    let body = response.body_mut().with_config().limit(MAX_REPLY_BYTES).read_to_string()?;
    // A web page here is the service's browser check; it is waited out, not worked around.
    let json: Value = serde_json::from_str(&body)
        .map_err(|_| anyhow!("ListenBrainz is not answering apps right now. Will try again."))?;
    if let Some(message) = json.get("error").and_then(Value::as_str) {
        bail!("ListenBrainz: {message}");
    }
    Ok(json)
}

fn field(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number(value: &Value, path: &str) -> Option<i64> {
    let found = value.pointer(path)?;
    found.as_i64().or_else(|| found.as_str()?.parse().ok())
}

/// The first credited artist, so names match Spotify's files and this PC.
fn artist(item: &Value) -> String {
    let first = field(item, "/track_metadata/additional_info/artist_names/0");
    if first.is_empty() {
        field(item, "/track_metadata/artist_name")
    } else {
        first
    }
}

fn items(json: &Value) -> Result<&Vec<Value>> {
    json.pointer("/payload/listens")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("ListenBrainz sent an unexpected reply."))
}

pub fn parse_listens(json: &Value) -> Result<Vec<Listen>> {
    Ok(items(json)?
        .iter()
        .filter_map(|item| {
            let info = "/track_metadata/additional_info";
            let track = field(item, "/track_metadata/track_name");
            let artist = artist(item);
            let ms = number(item, &format!("{info}/duration_ms"))
                .or_else(|| number(item, &format!("{info}/duration")).map(|s| s * 1000));
            // Their Spotify importer signs itself "listenbrainz"; their web player also names a player.
            let from_spotify = field(item, &format!("{info}/music_service")) == "spotify.com"
                && field(item, &format!("{info}/submission_client")) == "listenbrainz"
                && field(item, &format!("{info}/media_player")).is_empty();
            let at = number(item, "/listened_at")? * 1000;
            (!track.is_empty() && !artist.is_empty()).then(|| Listen {
                at,
                album: field(item, "/track_metadata/release_name"),
                track,
                artist,
                ms: ms.unwrap_or(0).max(0),
                end_stamped: from_spotify,
            })
        })
        .collect())
}

pub fn parse_playing(json: &Value) -> Result<Option<(String, String)>> {
    Ok(items(json)?
        .first()
        .map(|item| (field(item, "/track_metadata/track_name"), artist(item)))
        .filter(|(track, _)| !track.is_empty()))
}

/// The username a token belongs to.
pub fn validate(token: &str) -> Result<String> {
    let json = get(token, "/1/validate-token", &[])?;
    let user = field(&json, "/user_name");
    if json.get("valid").and_then(Value::as_bool) != Some(true) || user.is_empty() {
        bail!("ListenBrainz did not accept the token.");
    }
    Ok(user)
}

fn user_path(user: &str, what: &str) -> String {
    let encoded: String = user
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("/1/user/{encoded}/{what}")
}

/// Up to a page of listens older than `before_seconds`, newest first.
pub fn listens(account: &Account, before_seconds: i64) -> Result<Vec<Listen>> {
    let before = before_seconds.to_string();
    let query = [("count", PAGE_SIZE), ("max_ts", before.as_str())];
    parse_listens(&get(&account.token, &user_path(&account.user, "listens"), &query)?)
}

/// How many listens the account holds.
pub fn total(account: &Account) -> Result<i64> {
    let json = get(&account.token, &user_path(&account.user, "listen-count"), &[])?;
    number(&json, "/payload/count").ok_or_else(|| anyhow!("ListenBrainz sent an unexpected reply."))
}

/// (track, artist) playing right now on any device.
pub fn playing(account: &Account) -> Result<Option<(String, String)>> {
    parse_playing(&get(&account.token, &user_path(&account.user, "playing-now"), &[])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_spotify_listen() {
        let listens = parse_listens(&json!({"payload": {"listens": [{
            "listened_at": 1_700_000_000,
            "track_metadata": {"track_name": "T", "artist_name": "A, B", "release_name": "Al",
              "additional_info": {"artist_names": ["A", "B"], "duration_ms": 200_000, "music_service": "spotify.com", "submission_client": "listenbrainz"}}
        }]}}))
        .unwrap();
        assert_eq!((listens[0].artist.as_str(), listens[0].ms, listens[0].end_stamped), ("A", 200_000, true));
    }

    #[test]
    fn other_sources_are_stamped_at_the_start() {
        let listens = parse_listens(&json!({"payload": {"listens": [{
            "listened_at": 5,
            "track_metadata": {"track_name": "T", "artist_name": "A", "additional_info": {"duration": 90}}
        }]}}))
        .unwrap();
        assert_eq!((listens[0].ms, listens[0].end_stamped), (90_000, false));
    }

    #[test]
    fn the_web_player_is_not_the_importer() {
        let listens = parse_listens(&json!({"payload": {"listens": [{"listened_at": 5, "track_metadata": {"track_name": "T", "artist_name": "A",
            "additional_info": {"music_service": "spotify.com", "submission_client": "listenbrainz", "media_player": "BrainzPlayer"}}}]}}))
        .unwrap();
        assert!(!listens[0].end_stamped);
    }

    #[test]
    fn usernames_are_encoded() {
        assert_eq!(user_path("a b/c", "listens"), "/1/user/a%20b%2Fc/listens");
    }
}

#[cfg(test)]
mod sample {
    /// Checks parsing against a saved reply from the real service:
    /// `RUNOUT_SAMPLE=reply.json cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_a_real_reply() {
        let text = std::fs::read_to_string(std::env::var("RUNOUT_SAMPLE").unwrap()).unwrap();
        let listens = super::parse_listens(&serde_json::from_str(&text).unwrap()).unwrap();
        let mut ordered = listens.clone();
        ordered.sort_by_key(|l| l.at);
        let plays = crate::synced::derive(&ordered, &[], None);
        println!(
            "listens={} plays={} with_length={} end_stamped={} minutes={}",
            listens.len(),
            plays.len(),
            listens.iter().filter(|l| l.ms > 0).count(),
            listens.iter().filter(|l| l.end_stamped).count(),
            plays.iter().map(|p| p.ms).sum::<i64>() / 60_000
        );
        assert!(!plays.is_empty());
        assert!(plays.iter().all(|p| p.ms > 0 && !p.artist.is_empty()));
    }
}
