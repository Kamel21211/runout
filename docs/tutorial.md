---
layout: default
title: Runout tutorial - track your Spotify listening history on Windows
description: Install Runout, import your full Spotify history, sync phone plays and read every page.
---

# Tutorial

## 1. Install

1. Download `Runout-windows-x64.zip` from the [latest release](https://github.com/Kamel21211/runout/releases/latest).
2. Extract it to a folder you will keep, such as `Documents\Runout app`.
3. Double-click `Runout.exe`. If Windows says "Windows protected your PC", choose **More info → Run anyway**. The app is not code-signed.
4. Optional: add Desktop and Start menu shortcuts by running this in PowerShell, inside that folder:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

Runout needs Microsoft's WebView2 runtime. Windows 11 includes it; on Windows 10, [install it](https://developer.microsoft.com/microsoft-edge/webview2/) if the window stays empty.

## 2. Count your first song

1. Play something in Spotify on this PC.
2. The **Now** page shows the song, its position, and how much has been counted.

A play counts as a song once you have heard 30 seconds. Skipping ahead adds nothing. Closing the window keeps Runout counting from the tray; right-click the tray icon and choose **Quit** to stop it.

Tick **Sources → Start with Windows** so nothing is missed after a restart.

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

## 5. Read the pages

- **Now:** what is playing, lifetime minutes and totals.
- **Timeline:** one row per day, one mark per play. Hover a mark to see the song.
- **Most played:** switch between 7 days, 28 days, a year and all time.
- **Long run:** minutes by month and by year.
- **Ledger:** search by song, artist or album.
- **Sources:** imports, sync and startup.

## 6. Back up, move or remove

Your history is `%USERPROFILE%\Runout\data\history.db`. To back it up or move PCs, quit Runout from the tray and copy the whole `data` folder. It holds your ListenBrainz token, so do not share it.

To remove Runout: untick **Start with Windows**, quit from the tray, then delete the app folder, its shortcuts and `%USERPROFILE%\Runout\data`.

## Troubleshooting

| Problem | Fix |
|---|---|
| "Waiting for Spotify" while music plays | Live tracking follows Spotify, spotifast and Rustify, not browsers |
| Phone songs missing | Check Spotify is connected on ListenBrainz, then wait |
| Totals look rough | Import the Spotify files for measured minutes |

Still stuck? [Open an issue](https://github.com/Kamel21211/runout/issues). Do not attach `history.db`.
