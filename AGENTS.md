# Komado

Anime player and manga reader in Rust and GPUI, for Linux, Windows, macOS and Android.

## Builds run on GitHub, never on this machine

Do not run `cargo build`, `cargo check`, `cargo test`, `cargo clippy`, `./gradlew` or any other
compiler locally. Push a branch and let `.github/workflows/ci.yml` do it:

```sh
git push
gh run watch --exit-status        # or: gh run view --log-failed
gh run download -n screenshots    # what the UI looks like
gh workflow run ci.yml --ref <branch> -f quick=true    # only format, lint and test: a minute
```

Only `rustfmt` runs locally (`rustfmt --check src/main.rs src/lib.rs`): it formats, it does not build.

CI builds every platform, runs the tests, and opens the real app under a virtual display to take the
`screenshots` artifact, then does the same on an Android emulator for `android-screenshots`. Look at
those images after any UI change.

## Layout

| Path | What |
| --- | --- |
| `src/app.rs` | Window, navigation, the colour the current title gives the app |
| `src/theme.rs` | Every colour, derived from one accent and how light the app is. No other file names a colour |
| `src/ui.rs` | Shared components (buttons, segmented controls, cards, shelves) |
| `src/pages/` | One file per screen. `home.rs` is Home, Manga and Anime; `welcome.rs` is what someone new sees |
| `src/mascot.rs` | The cat that plays while something loads. Drawn by `assets/mascot/draw.py` |
| `src/art.rs` | Images: disk cache, decoding, memory budget |
| `src/anilist.rs` | Discovery (AniList GraphQL), and the limit on what is asked of AniList |
| `src/anilist_sync.rs` | The library and someone's AniList list, kept alike |
| `src/host.rs` | Client for the extension host |
| `src/extensions.rs` | Extension repositories, installing, title matching |
| `src/trial.rs` | Trying a source out, from the search to a page or a video |
| `src/store.rs` | SQLite: library, progress, settings |
| `src/updates.rs` | Looking for new episodes and chapters |
| `src/downloads.rs` | Episodes and chapters kept on the device |
| `src/trackers.rs` | Lists on AniList, MyAnimeList, Kitsu, MangaUpdates, Shikimori and Bangumi |
| `src/backup.rs` | The library as a file, and other apps' backups |
| `src/browser.rs` | Passing a site's check in the installed browser (desktop). `CheckActivity` on Android |
| `src/overlay.rs` | Menus, small forms and messages over the pages |
| `src/ahead.rs` | The next chapter or episode, got ready while this one is on screen |
| `src/video.rs` | From an episode to an address a player can open |
| `src/mpv.rs` | libmpv, loaded at run time (desktop) |
| `src/android.rs` | Android's entry point, and the bridge to its player |
| `src/end_to_end.rs` | Real extensions through the real host, against `tests/site` (CI only) |
| `host/` | The Kotlin host that runs Mihon, Aniyomi and Mangayomi extensions. From SCANCORE, see its README |
| `android/` | The APK: manifest, icons, Media3 player. A module of the Gradle build in `host/` |
| `vendor/gpui-mobile` | GPUI's Android backend, a pinned submodule |

## Rules

- Komado ships one source, MangaDex, through the public API it has for apps (`assets/sources/mangadex.js`). It
  names no other: people add their own extension repositories.
- Everything asked of AniList goes through `anilist::ask`, with what it costs. AniList allows 30 a minute and
  counts every list in a question and every title saved, not requests.
- Network and file work goes through `blocking::unblock`, never on the UI thread. Single SQLite rows
  are fine where they are needed.
- Every screen has to work at 390 px and at 1440 px wide, and with a keyboard.
- `KOMADO_OPEN=welcome|home|manga|anime|library|calendar|activity|downloads|browse|extensions|settings|title:<anilist id>|resume:<work key>` opens a
  screen directly and
  `KOMADO_SIZE=390x844` sets the window size. `KOMADO_FRAME=own` draws the title bar Windows has, where the
  system would. CI uses all three for screenshots.
- GPL-3.0-or-later, because the host comes from SCANCORE.
