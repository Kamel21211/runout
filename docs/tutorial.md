---
layout: default
title: Runout tutorial - track your Spotify listening history on Windows, Mac and Linux
description: Install Runout, import your full Spotify history, sync phone plays and read every page.
---

# Tutorial

## 1. Install

Get the file for your system from the [latest release](https://github.com/Kamel21211/runout/releases/latest). Nothing is code-signed.

- **Windows:** run the `setup.exe`. If Windows says "Windows protected your PC", choose **More info → Run anyway**. Prefer no installer? Extract the `portable.zip` somewhere permanent and run `Runout.exe`; `install.ps1` adds shortcuts.
- **macOS:** open the `.dmg` and drag Runout to Applications. The first time, right-click it and choose **Open**, or allow it under **System Settings → Privacy & Security**. Allow it to control Spotify when asked.
- **Linux:** install the `.deb` or `.rpm`, or run `chmod +x Runout-*.AppImage` and start it. GNOME needs a tray extension to show the icon; opening Runout again also brings the window back.

The macOS and Linux versions have not yet been tried on real machines. Please report problems.

## 2. Count your first song

1. Play something in Spotify on this PC.
2. The **Now** page shows the song, its position, and how much has been counted.

A play counts as a song once you have heard 30 seconds. Skipping ahead adds nothing. Closing the window keeps Runout counting from the tray; right-click the tray icon and choose **Quit** to stop it.

Tick **Sources → Start at login** so nothing is missed after a restart.

## 3. Import your whole history

1. Open **Sources**, then **Open privacy page**.
2. Tick **Extended streaming history** and request your data.
3. Confirm the email Spotify sends. The files can take up to 30 days.
4. Save the ZIP to Downloads with Runout running. It imports by itself.

You can also use **Sources → Add Spotify files**, or drop the ZIP or JSON files on the window. Imported plays replace estimates for the period they cover. Runout does not read the IP addresses in those files.

## 4. Sync your phone

ListenBrainz is a free, open service run by the MetaBrainz Foundation. **Listens there are public.**

1. [Create a ListenBrainz account](https://listenbrainz.org/login/) and verify your email.
2. [Connect Spotify](https://listenbrainz.org/settings/music-services/details/) and choose to record your listening history.
3. [Copy your user token](https://listenbrainz.org/settings/).
4. Paste it into **Sources → ListenBrainz user token** and press **Connect**.

Treat the token like a password. New plays arrive when ListenBrainz gets them from Spotify, which can take hours. Their minutes are estimates, marked `≈` in the Ledger.

## Last.fm, if you have Pro

Last.fm only lets apps read history for Pro accounts.

1. [Connect Spotify to Last.fm](https://www.last.fm/settings/applications).
2. [Create an API key](https://www.last.fm/api/account/create).
3. In **Sources**, enter your username and the key, then press **Connect**.

The key is stored on your PC. This source is new and has been tested against a stand-in, not yet a real Pro account, so please [report](https://github.com/Kamel21211/runout/issues) what happens.

## CSV files

**Sources → Add Spotify files** also takes a CSV, such as a Last.fm export. It needs columns for time, artist and track (album optional), or the headerless order artist, album, track, time. Times without a zone are read as UTC.

## 5. Read the pages

- **Now:** what is playing, lifetime minutes and totals.
- **Timeline:** one row per day, one mark per play. Hover a mark to see the song.
- **Most played:** switch between 7 days, 28 days, a year and all time.
- **Long run:** minutes by month and by year.
- **Ledger:** search by song, artist or album.
- **Sources:** imports, sync and startup.

## 6. Back up, move or remove

Your history is `Runout/data/history.db` in your home folder (`%USERPROFILE%` on Windows). To back it up or move PCs, quit Runout from the tray and copy the whole `data` folder. It holds your ListenBrainz token, so do not share it.

To remove Runout: untick **Start at login**, quit from the tray, then uninstall the app as usual and delete `Runout/data` from your home folder.

## Troubleshooting

| Problem | Fix |
|---|---|
| "Waiting for Spotify" while music plays | Live tracking follows the Spotify app (also spotifast, Rustify, ncspot on Windows and Linux), not browsers |
| Phone songs missing | Check Spotify is connected on ListenBrainz, then wait |
| Totals look rough | Import the Spotify files for measured minutes |

Still stuck? [Open an issue](https://github.com/Kamel21211/runout/issues). Do not attach `history.db`.
