<div align="center">

# runout

### Your whole Spotify history, counted live. Free, open source, no paywall.

Minutes, plays, streaks, top artists, songs and albums, and every single play on a timeline.<br>
A small Windows app that keeps your history on your own PC.

[**⬇ Download the latest version**](https://github.com/Kamel21211/runout/releases/latest) · [Website](https://kamel21211.github.io/runout/) · [Tutorial](docs/tutorial.md) · [♥ Donate](https://github.com/sponsors/Kamel21211)

![Runout showing the song playing now above the lifetime minutes counter](docs/img/now.png)

<sub>Screenshots use invented artists and songs.</sub>

</div>

## Why Runout

- **Free.** Every view is included. No premium tier, no ads, no subscription.
- **All time, not a highlight reel.** Import Spotify's data download and see every year on the account.
- **Live.** The song playing on this PC appears within a second and is counted as you hear it.
- **Phone too.** Plays from other devices sync through ListenBrainz, including ones made while the PC was off.
- **Yours.** History is a SQLite file on your PC. Runout has no server, no sign-up and no tracking.
- **Honest numbers.** Watched and imported plays use measured time. Estimated ones are marked `≈`.

## What you get

| Page | What is on it |
|---|---|
| **Now** | Current song with cover and position, lifetime minutes, songs, artists, albums, today, streaks, skips, biggest day |
| **Timeline** | Every play placed at the hour it happened: 2 weeks, 2 months or a year |
| **Most played** | Top artists, songs and albums for 7 days, 28 days, a year or all time |
| **Long run** | Minutes month by month, and a table by year |
| **Ledger** | Every play, searchable by song, artist or album |
| **Sources** | Spotify file import, ListenBrainz sync, start with Windows |

![Every play on a day by hour timeline](docs/img/timeline.png)
![Top artists sized by how much you played them](docs/img/top.png)
![Minutes month by month and by year](docs/img/years.png)
![Searchable list of every play](docs/img/ledger.png)

## Quick start

1. Download `Runout-windows-x64.zip` from the [latest release](https://github.com/Kamel21211/runout/releases/latest).
2. Extract it to a folder you will keep.
3. Run `Runout.exe`. Play a song.

Windows may say **"Windows protected your PC"** because the app is not code-signed. Choose **More info → Run anyway**, or [build it yourself](#build-from-source).

To bring in your past and your phone, follow the [tutorial](docs/tutorial.md).

## How it gets your history

| Source | Covers | Minutes | Setup |
|---|---|---|---|
| Windows media controls | Plays on this PC while Runout runs | Measured | None |
| Spotify data download | Everything up to the day Spotify made the files | Measured by Spotify | Request the files, up to 30 days' wait |
| [ListenBrainz](https://listenbrainz.org) | Plays from any device after you connect it | Estimated from song length | Free account and token |

## Questions

**Does it need Spotify Premium or a Spotify login?** Runout never asks for your Spotify login.

**Which players work live?** Apps Windows lists as Spotify, spotifast or Rustify. The browser web player is not picked up live. Live counting has so far been confirmed by hand with third-party players, so please [report](https://github.com/Kamel21211/runout/issues) how the official app behaves.

**How soon do phone plays show?** ListenBrainz receives them from Spotify, sometimes hours later.

**Is my history private?** On your PC, yes. ListenBrainz, if you connect it, publishes your listens on your public profile.

**Mac, Linux, Android, iPhone?** Windows 10 and 11 only.

## Build from source

Needs [Rust](https://rustup.rs) on Windows.

```powershell
git clone https://github.com/Kamel21211/runout
cd runout/src-tauri
cargo test
cargo build --release
```

Built with Rust, [Tauri 2](https://tauri.app), SQLite and plain HTML, CSS and JavaScript. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Support

Runout is free. If it is useful to you, [sponsor it](https://github.com/sponsors/Kamel21211), star the repo, or tell a friend who likes their year-end stats.

## Licence

[MIT](LICENSE). Runout is an independent project, not affiliated with or endorsed by Spotify. Spotify is a trademark of Spotify AB.
