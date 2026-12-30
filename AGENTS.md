# Komado

Anime player, and manga and novel reader, in Rust and GPUI, for Linux, Windows, macOS and Android.

## Builds run on GitHub, never on this machine

Do not run `cargo build`, `cargo check`, `cargo test`, `cargo clippy`, `./gradlew` or any other
compiler locally. Push a branch and let `.github/workflows/ci.yml` do it:

```sh
git push
gh run watch --exit-status        # or: gh run view --log-failed
gh workflow run ci.yml --ref <branch> -f quick=true    # only format, lint and test: a minute
gh workflow run ci.yml --ref <branch> -f files=true    # only the four files of a release, untested
gh workflow run ci.yml --ref <branch> -f pictures=<run id>    # screenshots for the README, with that run's app
```

Only `rustfmt` runs locally (`rustfmt --check src/main.rs src/lib.rs`): it formats, it does not build.

The website is the exception: `cd website && bun run check` takes a second, `bun run dev` shows it, and
`bun run deploy` puts it online.

CI builds every platform, runs the tests, and uses the real app under a virtual display. When that fails, what it
saw is in the artifact `seen`. Nothing opens the APK, so a change on Android is tried on a phone. After a change to the
UI, open the app of that run and look at it.

## Layout

| Path | What |
| --- | --- |
| `src/app/` | Window, navigation, the colour the current title gives the app. `chrome.rs` is the sidebar and the bars, `small.rs` the small window |
| `src/look/theme.rs` | Every colour, derived from one accent and how light the app is. No other file names a colour |
| `src/look/ui.rs` | Shared components (buttons, segmented controls, cards, shelves) |
| `src/look/pixel.rs` | What makes it look like Komado: stepped corners, blocks, dissolves |
| `src/pages/` | One file per screen. `home.rs` is Home, Manga, Novels and Anime; `surprise.rs` is a title at random; `welcome.rs` is what someone new sees. The largest are folders: `mod.rs` holds the page and what it knows, the others what it draws and what hands do to it |
| `src/look/waves.rs` | The dithered waves behind every page, and the rule that nothing moves when nobody is there |
| `src/look/opening.rs` | What Komado opens with |
| `assets/readme/` | `shoot.sh` takes screenshots of a filled Komado (the job `pictures`), `draw.py` makes the README's pictures of them, and the one Komado has on a television |
| `src/look/mascot.rs` | The cat that plays while something loads. Drawn by `assets/mascot/draw.py` |
| `src/system/measure.rs` | How long frames take, with `KOMADO_MEASURE` |
| `src/look/art.rs` | Images: disk cache, decoding, how much memory they take, and what goes once nobody is there |
| `src/lists/anilist.rs` | Discovery (AniList GraphQL), and the limit on what is asked of AniList |
| `src/lists/anilist_sync.rs` | The library and someone's AniList list, kept alike |
| `src/sources/host.rs` | Client for the extension host |
| `src/sources/extensions.rs` | Extension repositories, installing, title matching |
| `src/sources/setup.rs` | Someone's repositories and extensions as a link, and what is in one. `backup.rs` puts them back with it too |
| `src/system/links.rs` | `komado://` links on a computer: telling the system, and passing one to the Komado that is open. `LinkActivity` on Android |
| `src/sources/trial.rs` | Trying a source out, from the search to a page or a video, also without installing it |
| `src/library/store/` | SQLite: `mod.rs` has the tables, and each other file what is asked of some of them |
| `src/read/voice.rs` | The voices novels are read with: two models and their files, who reads, and a chapter in sentences |
| `src/pages/chat.rs` | What people in a party write to each other. It is kept in memory, and gone with the party |
| `src/read/marks.rs` | Sentences someone marked in a novel, found again when the chapter changed |
| `src/read/search.rs` | Searching novels, by words and by meaning, and the small model for the second |
| `src/pages/find.rs` | The dialog that searches a novel and lists its marks |
| `src/library/order.rs` | The order a series is watched or read in, from what AniList says belongs together |
| `src/library/year.rs`, `src/pages/year.rs` | A year of someone's history: its numbers, its days, and the picture they can keep |
| `src/library/undo.rs` | What can be taken back: a change to titles, a mark, downloads that went |
| `src/pages/entry.rs`, `src/pages/looks.rs` | The dialog of a title: its place on someone's list, and the name, cover, colour and note they give it |
| `src/read/aloud.rs` | Reading a novel aloud, from chapter to chapter, whichever page is open |
| `src/party/` | Being together: `mod.rs` who is there, `host.rs` and `guest.rs` the two ends of the line, `code.rs` the code people join with, `show.rs` the video that is on, `chat.rs` what is written, `pace.rs` how players stay in step, `book.rs` a chapter everybody reads and who is where, `share.rs` videos, pages and text from the host to the guests, `pieces.rs` pieces of a stream fetched once for all of them, `talk.rs` the voices |
| `src/pages/company.rs` | Reading with a party, for both readers: who leads, who follows, and the bar with everybody in it |
| `src/library/updates.rs` | Looking for new episodes and chapters |
| `src/system/release.rs` | Komado renewing itself from its newest release: looking, getting, putting in, and what is left after |
| `src/library/downloads.rs` | Episodes and chapters kept on the device |
| `src/lists/trackers.rs` | Lists on AniList, MyAnimeList, Kitsu, MangaUpdates, Shikimori and Bangumi |
| `src/library/backup.rs` | The library as a file, and other apps' backups |
| `src/library/local.rs` | Series kept as folders and files on the device, and chapters saved as CBZ |
| `src/library/cbz.rs` | Reading and writing ZIP archives, as much as comics need |
| `src/system/lock.rs` | The PIN that Komado can ask for |
| `src/sources/browser.rs` | Passing a site's check in the installed browser (desktop). `CheckActivity` on Android |
| `src/look/overlay.rs` | Menus, small forms and messages over the pages |
| `src/sources/ahead.rs` | The next chapter or episode, got ready while this one is on screen |
| `src/watch/video.rs` | From an episode to an address a player can open |
| `src/watch/subtitles.rs` | How subtitles look, for both players, and the fonts they come in. The only other file with colours |
| `src/input/steer.rs` | Moving from control to control with the arrows, a remote or a controller |
| `src/input/controller.rs` | Game controllers, told to the window as keys (desktop) |
| `src/watch/playing.rs` | What plays, told to the system, and its media keys (desktop) |
| `src/system/presence.rs` | What is open, told to the Discord on the same device: through `src/system/pipe.rs` on a computer, `Discord.kt` on Android |
| `src/watch/glimpse.rs` | The picture over the seek bar: a second, quiet mpv, only there once someone points at it (desktop) |
| `src/watch/mpv.rs` | libmpv, loaded at run time (desktop) |
| `src/system/android.rs` | Android's entry point, and the bridge to its player |
| `src/end_to_end.rs` | Real extensions through the real host, against `tests/site` (CI only) |
| `host/` | The Kotlin host that runs Mihon, Aniyomi, Mangayomi and LNReader extensions. From SCANCORE, see its README for how it stays current: `host.yml` opens an issue when theirs changed |
| `android/` | The APK: manifest, icons, Media3 player. A module of the Gradle build in `host/` |
| `vendor/gpui-mobile` | GPUI's Android backend, a pinned submodule |
| `android/gpui-mobile.patch` | What Komado changes in it, applied by CI: the volume buttons, controllers, and the keyboard on the screen |
| `website/` | The website and its docs, on Cloudflare. `docs/` is the text, `pages.ts` its order, `src/home.html` the front page, `build.ts` makes `dist` and fails on a dead link |

## Design

Everything is made of squares, like an old game: this is the brand, and nothing new departs from it.

- No circles and no smooth curves. What is pressed or holds other things has corners cut in steps
  (`pixel::stepped`, `block`, `framed`). Pictures have nearly square ones (`RADIUS`).
- Pictures arrive from behind squares (`veil`). What waits
  twinkles, what counts fills blocks, and what takes long has the cat.
- Behind every page are the waves of `waves.rs`, and nothing else. They rest once nobody is there, and
  whatever else moves by itself asks `waves::awake` first.
- Artwork ends in squares and settles into the waves under it (`dissolve`, then `ui::settling`).
- Icons are drawn on a grid of twelve and shown at 24 or 12 px. One that pixelarticons lacks goes into
  `assets/pixels/icons.py`.
- Titles and numerals are in Jersey 20, everything one reads in Bricolage Grotesque.
- One colour, from the artwork, on neutral ground.
- Pages are in the middle of the window: `ui::gutters`, or `ui::column` for pages of lines.
- Changing something with several fields opens a dialog. Menus are for one choice.

## Rules

- A link never adds anything by itself: extensions are programs, so someone sees what is in it and agrees first.
- Komado ships three sources (`assets/sources/`): MangaDex, Project Gutenberg, and VidRift for anime. It names no
  other, and none that shows what it has no right to: people add their own extension repositories.
- A source someone chose for a title stays (`store.stays`): nothing falls back to another one, also not when it fails.
- Everything asked of AniList goes through `anilist::ask`, with what it costs. AniList allows 30 a minute and
  counts every list in a question and every title saved, not requests.
- Network and file work goes through `blocking::unblock`, never on the UI thread. Single SQLite rows
  are fine where they are needed.
- Every screen has to work at 390 px and at 1440 px wide, and with a keyboard.
- `KOMADO_OPEN=welcome|home|surprise|manga|novels|anime|library|calendar|activity|year|downloads|browse|extensions|settings|opening|title:<anilist id>|resume:<work key>` opens a
  screen directly (`settings:watching` a part of the settings, `settings:subtitles` and `settings:connect` a dialog) and
  `KOMADO_SIZE=390x844` sets the window size. `KOMADO_FRAME=own` draws the title bar Windows has, where the
  system would. `KOMADO_PARTY=start:<code>|join:<code>|open` opens a party. CI uses all four.
- `KOMADO_MEASURE=1` logs how long it takes to put a frame together, every five seconds. `tests/measure.sh` does it in
  CI with 2,000 titles, a video and a novel, and its numbers are in the log of that step.
- `tests/update.sh` fills the library of the release before with titles, history and a download, opens it with this
  Komado, and fails when a row is not the same.
- `KOMADO_RELEASES=<url>` is asked for the newest release instead of GitHub (on Android `setprop
  debug.komado.releases <url>`), and `KOMADO_OPEN=settings:update` takes it in. `tests/renew.py` does this in CI on
  every platform.
- A Komado renews itself with the program of the next one. So every release keeps the names of its four files, the
  folder `komado` or `Komado.app` in them, and `--version` and `--renewed`.
- `tests/site/anilist.py <port>` stands in for AniList, and `KOMADO_ANILIST=http://127.0.0.1:<port>` makes Komado
  ask it. Two-way sync is tested against it, never against someone's account.
- What changes how Komado works also changes its page in `website/docs`. The website's waves, colours, search and party
  demo are ports of `waves.rs`, `theme.rs`, `search.rs` and `party/pace.rs`, and follow them.
- No comments and no docstrings, in any language: names and structure say what code does, and commits why. The
  exceptions are notices of copyright, and `host/compat`, which stays as its authors left it.
- Never name or credit a coding assistant, or any other tool a change was made with. That goes for code, commits,
  branches, pull requests, issues, releases and the README, unless the owner asks for it.
- Tests are for what loses data, lets someone in, or reads a format others wrote. Looks are for a person.
- GPL-3.0-or-later, because the host comes from SCANCORE.

## Traps

- `occlude()` inside something with `on_hover` tells it that the pointer has left. The hidden sidebar went away
  under its own button. The same goes for `hover`: the title bar has what blocks the pointer behind it.
- A page that scrolls down needs `restrict_scroll_to_axis()`, or it takes sideways movement for its own. Rows
  that move sideways are made with `ui::sideways`.
- A page nobody touches is not drawn, so "not drawn for long" does not mean "not on screen". `art::let_go` draws
  everything once before it drops pictures.
- Clear squares of the waves keep the colour of the first shade: the graphics card mixes neighbours, and black
  would show as an outline.
- mpv with an older FFmpeg lands past the moment it seeks to in HLS, on the next keyframe. `Follower::early`
  makes it start from further back.
- Android's Back arrives as Escape.
- The app's version is in `Cargo.toml` and in `Cargo.lock`, and builds are `--locked`.
