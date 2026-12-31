//! Linux: players announce themselves over D-Bus (MPRIS).

use super::{choose, is_spotify_player, load_art, Control, Controls, Repeat, Snapshot};
use anyhow::{Context, Result};
use std::collections::HashMap;
use zbus::blocking::{fdo::DBusProxy, Connection};
use zbus::zvariant::{OwnedValue, Value};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

type Properties = HashMap<String, OwnedValue>;

#[derive(Default)]
pub struct Backend {
    connection: Option<Connection>,
    art_url: String,
    cached: Option<(String, Vec<u8>)>,
}

fn inner<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    match value {
        Value::Value(boxed) => inner(boxed),
        other => other,
    }
}

fn text(value: &Value) -> String {
    match inner(value) {
        Value::Str(s) => s.as_str().to_string(),
        // Artists arrive as a list; the first credited one matches Spotify's files.
        Value::Array(list) => list.iter().next().map(text).unwrap_or_default(),
        _ => String::new(),
    }
}

fn number(value: &Value) -> i64 {
    match inner(value) {
        Value::I64(n) => *n,
        Value::U64(n) => i64::try_from(*n).unwrap_or(0),
        Value::I32(n) => i64::from(*n),
        Value::U32(n) => i64::from(*n),
        _ => 0,
    }
}

fn metadata(value: &Value) -> HashMap<String, String> {
    let mut found = HashMap::new();
    if let Value::Dict(dict) = inner(value) {
        for (key, item) in dict.iter() {
            let key = text(key);
            let item = if key == "mpris:length" { number(item).to_string() } else { text(item) };
            found.insert(key, item);
        }
    }
    found
}

fn properties(connection: &Connection, name: &str) -> Result<Properties> {
    let reply = connection.call_method(Some(name), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(PLAYER,))?;
    Ok(reply.body().deserialize()?)
}

fn snapshot(properties: &Properties) -> (Snapshot, String) {
    let get = |name: &str| properties.get(name).map(|v| &**v);
    let mut data = get("Metadata").map(metadata).unwrap_or_default();
    let duration_ms = data.get("mpris:length").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0) / 1000;
    let mut take = |name: &str| data.remove(name).unwrap_or_default();
    let art = take("mpris:artUrl");
    let repeat = get("LoopStatus").map(text).and_then(|status| match status.as_str() {
        "None" => Some(Repeat::Off),
        "Playlist" => Some(Repeat::All),
        "Track" => Some(Repeat::One),
        _ => None,
    });
    let shuffle = get("Shuffle").and_then(|v| match inner(v) {
        Value::Bool(on) => Some(*on),
        _ => None,
    });
    let seek = matches!(get("CanSeek").map(inner), Some(Value::Bool(true)));
    let song = Snapshot {
        controls: Controls { repeat, shuffle, seek, repeat_one: true },
        track: take("xesam:title"),
        artist: take("xesam:artist"),
        album: take("xesam:album"),
        playing: get("PlaybackStatus").map(text).as_deref() == Some("Playing"),
        position_ms: get("Position").map(number).unwrap_or(0) / 1000,
        duration_ms,
    };
    (song, art)
}

impl Backend {
    pub fn read(&mut self, last: &mut String) -> Result<Option<Snapshot>> {
        if self.connection.is_none() {
            self.connection = Some(Connection::session()?);
        }
        let Some(connection) = &self.connection else { return Ok(None) };
        let mut found = Vec::new();
        let mut players = Vec::new();
        for name in DBusProxy::new(connection)?.list_names()? {
            let name = name.as_str();
            let lower = name.to_ascii_lowercase();
            if !name.starts_with(PREFIX) || !is_spotify_player(&lower) {
                continue;
            }
            // A player that is closing may not answer; skip it.
            if let Ok(all) = properties(connection, name) {
                let (song, art) = snapshot(&all);
                players.push((lower, song.playing));
                found.push((song, art));
            }
        }
        let Some(index) = choose(&players, last) else { return Ok(None) };
        last.clone_from(&players[index].0);
        Ok(found.into_iter().nth(index).map(|(song, art)| {
            self.art_url = art;
            song
        }))
    }

    pub fn control(&mut self, control: Control, last: &mut String) -> Result<()> {
        let current = self.read(last)?.context("Spotify is not open on this computer")?;
        let connection = self.connection.as_ref().context("no session bus")?;
        // `read` just stored the followed player's lower-cased bus name.
        let name = DBusProxy::new(connection)?
            .list_names()?
            .into_iter()
            .find(|name| name.as_str().to_ascii_lowercase() == *last)
            .context("the player has closed")?;
        let name = name.as_str();
        let call = |method: &str| connection.call_method(Some(name), PATH, Some(PLAYER), method, &());
        let set = |property: &str, value: Value| {
            let body = (PLAYER, property, value);
            connection.call_method(Some(name), PATH, Some("org.freedesktop.DBus.Properties"), "Set", &body)
        };
        match control {
            Control::Toggle => call("PlayPause")?,
            Control::Next => call("Next")?,
            Control::Previous => call("Previous")?,
            Control::Shuffle(on) => set("Shuffle", Value::from(on))?,
            Control::Repeat(repeat) => set(
                "LoopStatus",
                Value::from(match repeat {
                    Repeat::Off => "None",
                    Repeat::All => "Playlist",
                    Repeat::One => "Track",
                }),
            )?,
            // Seek is relative and in microseconds.
            Control::Seek(ms) => {
                let offset = (ms.max(0) - current.position_ms) * 1000;
                connection.call_method(Some(name), PATH, Some(PLAYER), "Seek", &(offset,))?
            }
        };
        Ok(())
    }

    pub fn art(&mut self) -> Result<Vec<u8>> {
        if let Some((url, bytes)) = &self.cached {
            if *url == self.art_url {
                return Ok(bytes.clone());
            }
        }
        let bytes = load_art(&self.art_url)?;
        self.cached = Some((self.art_url.clone(), bytes.clone()));
        Ok(bytes)
    }
}
