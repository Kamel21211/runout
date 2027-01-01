//! Playing a chosen song. Without a linked account the song is handed to the
//! Spotify app as a search. With one (the user's own developer app, Premium),
//! Runout searches and starts playback through Spotify's Web API.
//! Sign-in happens on Spotify's page (PKCE); Runout never sees a password.

use crate::service::{lock, AppState};
use anyhow::{anyhow, bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

const SETTING: &str = "spotify";
const ACCOUNTS: &str = "https://accounts.spotify.com";
const API: &str = "https://api.spotify.com";
const SCOPES: &str = "user-modify-playback-state user-read-playback-state user-read-recently-played";
const TIMEOUT: Duration = Duration::from_secs(15);
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(180);
/// Renew a little early so a request never travels with a token about to expire.
const EARLY_MS: i64 = 60_000;
const MAX_REPLY_BYTES: u64 = 2 * 1024 * 1024;
const SEARCH_LIMIT: &str = "10";

#[derive(Serialize, Deserialize, Clone)]
struct Account {
    client_id: String,
    access: String,
    refresh: String,
    expires_at: i64,
    /// What the user agreed to; empty for a sign-in saved before it was kept.
    #[serde(default)]
    scope: String,
}

#[derive(Serialize)]
pub struct Found {
    uri: String,
    track: String,
    artist: String,
    album: String,
}

/// Tests point both Spotify hosts at a stand-in.
fn stand_in() -> Option<String> {
    std::env::var("RUNOUT_SPOTIFY_URL").ok()
}

fn accounts() -> String {
    stand_in().unwrap_or_else(|| ACCOUNTS.into())
}

fn api() -> String {
    stand_in().unwrap_or_else(|| API.into())
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn random_text() -> Result<String> {
    let mut bytes = [0u8; 48];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(BASE64URL.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    BASE64URL.encode(Sha256::digest(verifier.as_bytes()))
}

/// Takes the code from `GET /callback?code=..&state=..`, checking it is our own request.
fn code_from(request_line: &str, state: &str) -> Result<String> {
    let path = request_line.split_whitespace().nth(1).unwrap_or_default();
    let query = path.strip_prefix("/callback?").context("not the sign-in reply")?;
    let get = |name: &str| query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
    ensure!(get("state") == Some(state), "the sign-in reply did not match this request");
    if let Some(error) = get("error") {
        bail!("Spotify did not allow it: {error}");
    }
    get("code").map(str::to_string).context("Spotify sent no code")
}

fn answer(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!("<!doctype html><meta charset=utf-8><title>Runout</title><h1>{message}</h1>");
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The browser tab is a courtesy; the sign-in does not depend on it.
    let _ = stream.write_all(reply.as_bytes());
}

fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    listener.set_nonblocking(true)?;
    let started = Instant::now();
    while started.elapsed() < SIGN_IN_TIMEOUT {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_err() || !line.contains("/callback?") {
            answer(&mut stream, "404 Not Found", "Nothing here.");
            continue;
        }
        let code = code_from(&line, state);
        match &code {
            Ok(_) => answer(&mut stream, "200 OK", "Connected. You can close this tab."),
            Err(_) => answer(&mut stream, "400 Bad Request", "Not connected. Try again in Runout."),
        }
        return code;
    }
    bail!("the sign-in was not finished in time")
}

/// Status and JSON body; an empty or non-JSON body reads as null.
fn read(mut response: ureq::http::Response<ureq::Body>) -> Result<(u16, Value)> {
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(MAX_REPLY_BYTES).read_to_string()?;
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn token_request(form: &[(&str, &str)]) -> Result<(u16, Value)> {
    let response = ureq::post(format!("{}/api/token", accounts()))
        .config()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .send_form(form.iter().copied())
        .context("could not reach Spotify")?;
    read(response)
}

/// Spotify may or may not send a new refresh token; keep the old one if not.
fn account_from(client_id: &str, reply: &Value, old_refresh: Option<&str>) -> Result<Account> {
    let text = |name: &str| reply[name].as_str();
    Ok(Account {
        client_id: client_id.into(),
        access: text("access_token").context("Spotify sent no token")?.into(),
        refresh: text("refresh_token").or(old_refresh).context("Spotify sent no refresh token")?.into(),
        expires_at: crate::player::now_ms() + reply["expires_in"].as_i64().unwrap_or(3600) * 1000,
        scope: text("scope").unwrap_or_default().into(),
    })
}

fn load(state: &AppState) -> Result<Option<Account>> {
    let saved = lock(&state.db).setting(SETTING)?;
    Ok(saved.and_then(|json| serde_json::from_str(&json).ok()))
}

fn save(state: &AppState, account: Option<&Account>) -> Result<()> {
    let json = account.map(serde_json::to_string).transpose()?;
    lock(&state.db).set_setting(SETTING, json.as_deref())
}

fn fresh(state: &AppState) -> Result<Account> {
    let account = load(state)?.context("connect Spotify under Sources first")?;
    if account.expires_at - EARLY_MS > crate::player::now_ms() {
        return Ok(account);
    }
    let (status, reply) = token_request(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &account.refresh),
        ("client_id", &account.client_id),
    ])?;
    if reply["error"] == "invalid_grant" {
        save(state, None)?;
        bail!("the sign-in expired; connect Spotify again under Sources");
    }
    ensure!(status == 200, "Spotify refused to renew the sign-in ({status})");
    let mut renewed = account_from(&account.client_id, &reply, Some(&account.refresh))?;
    if renewed.scope.is_empty() {
        renewed.scope = account.scope;
    }
    save(state, Some(&renewed))?;
    Ok(renewed)
}

fn get(token: &str, path: &str) -> Result<(u16, Value)> {
    let response = ureq::get(format!("{}{path}", api()))
        .header("Authorization", format!("Bearer {token}"))
        .config()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .call()
        .context("could not reach Spotify")?;
    read(response)
}

fn put_play(token: &str, uri: &str, device: Option<&str>) -> Result<(u16, Value)> {
    let target = device.map(|id| format!("?device_id={}", encode(id))).unwrap_or_default();
    let body = serde_json::json!({ "uris": [uri] }).to_string();
    let response = ureq::put(format!("{}/v1/me/player/play{target}", api()))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .config()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .send(body)
        .context("could not reach Spotify")?;
    read(response)
}

fn refusal(status: u16, reply: &Value) -> anyhow::Error {
    let said = reply["error"]["message"].as_str().unwrap_or_default();
    match status {
        403 => anyhow!("Spotify refused: playing needs Premium, and your account must be on the app's user list. {said}"),
        429 => anyhow!("Spotify says too many requests; try again in a little while"),
        _ => anyhow!("Spotify answered {status}. {said}"),
    }
}

/// A device that is already active, else this kind of computer, else any.
fn pick_device(devices: &Value) -> Option<String> {
    let usable: Vec<&Value> = devices["devices"]
        .as_array()?
        .iter()
        .filter(|d| d["id"].is_string() && d["is_restricted"] != true)
        .collect();
    usable
        .iter()
        .find(|d| d["is_active"] == true)
        .or_else(|| usable.iter().find(|d| d["type"] == "Computer"))
        .or_else(|| usable.first())
        .and_then(|d| d["id"].as_str().map(str::to_string))
}

fn start(state: &AppState, uri: &str) -> Result<()> {
    ensure!(uri.starts_with("spotify:track:"), "not a song");
    let token = fresh(state)?.access;
    let (mut status, mut reply) = put_play(&token, uri, None)?;
    // 404 means no device is active yet; name one.
    if status == 404 {
        let (_, devices) = get(&token, "/v1/me/player/devices")?;
        let device = pick_device(&devices).context("open Spotify on a device, then press play again")?;
        (status, reply) = put_play(&token, uri, Some(&device))?;
    }
    if !(200..300).contains(&status) {
        return Err(refusal(status, &reply));
    }
    Ok(())
}

fn found(reply: &Value) -> Vec<Found> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    reply["tracks"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["uri"].is_string())
        .map(|t| Found {
            uri: text(&t["uri"]),
            track: text(&t["name"]),
            artist: text(&t["artists"][0]["name"]),
            album: text(&t["album"]["name"]),
        })
        .collect()
}

fn search(state: &AppState, query: &str) -> Result<Vec<Found>> {
    let token = fresh(state)?.access;
    let path = format!("/v1/search?type=track&limit={SEARCH_LIMIT}&q={}", encode(query));
    let (status, reply) = get(&token, &path)?;
    if status != 200 {
        return Err(refusal(status, &reply));
    }
    Ok(found(&reply))
}

fn connect(app: &AppHandle, state: &AppState, client_id: &str) -> Result<()> {
    let client_id = client_id.trim();
    ensure!(
        client_id.len() == 32 && client_id.chars().all(|c| c.is_ascii_alphanumeric()),
        "a Client ID is 32 letters and numbers"
    );
    let (verifier, request_state) = (random_text()?, random_text()?);
    // Spotify accepts any port on a registered loopback address for PKCE.
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
    let url = format!(
        "{}/authorize?response_type=code&client_id={client_id}&redirect_uri={}&scope={}&state={request_state}&code_challenge_method=S256&code_challenge={}",
        accounts(),
        encode(&redirect),
        encode(SCOPES),
        challenge(&verifier),
    );
    if stand_in().is_some() {
        // The stand-in redirects straight back, so no browser is needed.
        std::thread::spawn(move || ureq::get(&url).call().map(drop));
    } else {
        app.opener().open_url(url, None::<&str>)?;
    }
    let code = wait_for_code(&listener, &request_state)?;
    let (status, reply) = token_request(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("client_id", client_id),
        ("code_verifier", &verifier),
    ])?;
    ensure!(status == 200, "Spotify did not accept the sign-in ({status}); check the Client ID");
    save(state, Some(&account_from(client_id, &reply, None)?))
}

/// None when no account is linked.
pub fn permitted(state: &AppState, permission: &str) -> Result<Option<bool>> {
    Ok(load(state)?.map(|account| account.scope.split_whitespace().any(|s| s == permission)))
}

/// Signs in again with the same developer app.
pub fn reconnect(app: &AppHandle, state: &AppState) -> Result<()> {
    let account = load(state)?.context("connect Spotify under Sources first")?;
    connect(app, state, &account.client_id)
}

pub fn recently_played(state: &AppState) -> Result<(u16, Value)> {
    get(&fresh(state)?.access, "/v1/me/player/recently-played?limit=50")
}

type Shared<'a> = State<'a, Arc<AppState>>;

fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[tauri::command(async)]
pub fn spotify_linked(state: Shared) -> Result<bool, String> {
    Ok(load(&state).map_err(text)?.is_some())
}

#[tauri::command(async)]
pub fn connect_spotify(app: AppHandle, state: Shared, client_id: String) -> Result<(), String> {
    connect(&app, &state, &client_id).map_err(text)?;
    // Recording other devices is on from the start; the box on Sources turns it off.
    crate::spotify_sync::enable(&app, &state).map_err(text)
}

#[tauri::command(async)]
pub fn disconnect_spotify(state: Shared) -> Result<(), String> {
    save(&state, None).map_err(text)
}

#[tauri::command(async)]
pub fn search_spotify(state: Shared, query: String) -> Result<Vec<Found>, String> {
    search(&state, query.trim()).map_err(text)
}

#[tauri::command(async)]
pub fn play_uri(state: Shared, uri: String) -> Result<(), String> {
    start(&state, &uri).map_err(text)
}

/// Plays a song from the history. Returns true when it started playing, false
/// when it was only opened in the Spotify app.
#[tauri::command(async)]
pub fn play_song(app: AppHandle, state: Shared, artist: String, track: String) -> Result<bool, String> {
    if load(&state).map_err(text)?.is_some() {
        let plain = |s: &str| s.replace('"', " ");
        let query = format!("track:\"{}\" artist:\"{}\"", plain(&track), plain(&artist));
        let best = search(&state, &query).map_err(text)?;
        if let Some(song) = best.first() {
            start(&state, &song.uri).map_err(text)?;
            return Ok(true);
        }
    }
    let uri = format!("spotify:search:{}", encode(&format!("{artist} {track}")));
    app.opener().open_url(uri, None::<&str>).map_err(|e| format!("could not open Spotify: {e}"))?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_the_rfc_example() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn encodes_everything_but_plain_characters() {
        assert_eq!(encode("a b&c=é"), "a%20b%26c%3D%C3%A9");
    }

    #[test]
    fn accepts_only_its_own_reply() {
        assert_eq!(code_from("GET /callback?code=abc&state=s1 HTTP/1.1", "s1").unwrap(), "abc");
        assert!(code_from("GET /callback?code=abc&state=other HTTP/1.1", "s1").is_err());
        assert!(code_from("GET /callback?error=access_denied&state=s1 HTTP/1.1", "s1").is_err());
        assert!(code_from("GET /favicon.ico HTTP/1.1", "s1").is_err());
    }

    #[test]
    fn prefers_the_active_device_then_a_computer() {
        let list = |active: bool| {
            serde_json::json!({ "devices": [
                { "id": "phone", "type": "Smartphone", "is_active": active, "is_restricted": false },
                { "id": "tv", "type": "TV", "is_active": false, "is_restricted": true },
                { "id": "pc", "type": "Computer", "is_active": false, "is_restricted": false },
            ]})
        };
        assert_eq!(pick_device(&list(true)).as_deref(), Some("phone"));
        assert_eq!(pick_device(&list(false)).as_deref(), Some("pc"));
        assert_eq!(pick_device(&serde_json::json!({ "devices": [] })), None);
    }

    #[test]
    fn keeps_the_refresh_token_when_none_is_sent() {
        let reply = serde_json::json!({ "access_token": "a", "expires_in": 3600 });
        assert_eq!(account_from("c", &reply, Some("old")).unwrap().refresh, "old");
        assert!(account_from("c", &reply, None).is_err());
    }
}
