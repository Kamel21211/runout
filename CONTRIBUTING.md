# Contributing

1. Open an issue first for anything larger than a small fix.
2. Run `cargo test` and `cargo clippy` in `src-tauri`; both must be clean.
3. Never commit a `history.db`, a token or real listening data.

## Layout

| Path | What it holds |
|---|---|
| `src-tauri/src` | Rust: live tracking, import, sync, statistics |
| `ui` | The interface |
| `tools` | Test stand-ins for ListenBrainz and a media player |
| `docs` | Website and tutorial |

## Testing without your real data

Set `RUNOUT_HOME` to an empty folder, run `node tools/mock-listenbrainz.js`, set `RUNOUT_LISTENBRAINZ_URL=http://127.0.0.1:8765`, and connect with the test token in that script.
