Komado's own code is in [`src/`](REPO/tree/main/src), one folder for each part of the app and one file for each job. This page says which file to open. To see how they work together, begin with [Architecture](/docs/architecture).

## Where to start reading

| If you like | Start with | Because |
| --- | --- | --- |
| Pictures from formulas | `look/waves.rs` | 360 lines, and you see the result at once |
| Control and timing | `party/pace.rs` | Small, well tested, and it has to be right |
| Databases | `library/store/mod.rs` | The tables are at the top |
| Processes and protocols | `sources/host.rs` | How Rust and Kotlin talk |
| Interfaces | `pages/surprise.rs` | A whole screen that fits in your head |

## The frame

| File | Does |
| --- | --- |
| `lib.rs` | Start and end of the program |
| `app/` | The window, moving between pages, the colour of the current title |
| `core.rs` | The handle that gives others the store, the network and the folders |
| `look/overlay.rs` | Menus, small forms and messages over the pages |
| `input/field.rs` | The text field |
| `system/links.rs` | `komado://` links, and one Komado at a time |
| `library/undo.rs` | What can be taken back |
| `system/lock.rs` | The PIN |

## The look

| File | Does |
| --- | --- |
| `look/theme.rs` | Every colour, worked out from one. No other file names a colour, except the one for subtitles |
| `look/pixel.rs` | Stepped corners, blocks, dissolves |
| `look/ui.rs` | Buttons, cards, shelves |
| `look/waves.rs` | The background, and the rule that nothing moves when nobody is there |
| `look/mascot.rs`, `look/opening.rs` | The cat, and what Komado opens with |
| `look/art.rs` | Pictures: fetching, shrinking, keeping, forgetting |
| `system/measure.rs` | How long frames take |

## Finding and keeping titles

| File | Does |
| --- | --- |
| `lists/anilist.rs` | The catalogue, and the budget of questions |
| `lists/anilist_sync.rs`, `lists/trackers.rs` | AniList both ways, and five other lists |
| `read/search.rs` | By words and by meaning |
| `library/order.rs` | The order of a series |
| `library/store/` | The database |
| `library/updates.rs` | Looking for new episodes and chapters |
| `library/downloads.rs`, `sources/ahead.rs` | Files kept, and the next one made ready |
| `library/local.rs`, `library/cbz.rs` | Your own files and comics |
| `library/backup.rs` | The library as a file, and other apps' backups |
| `read/marks.rs`, `library/year.rs` | Marked sentences, and the year looked back at |

## Sources

| File | Does |
| --- | --- |
| `sources/host.rs` | Starts the extension host and talks to it |
| `sources/extensions.rs` | Repositories, installing, matching titles |
| `sources/trial.rs` | Trying a source out |
| `sources/setup.rs` | Your extensions as a link |
| `sources/browser.rs` | Passing a site's check in your browser |

## Playing and reading

| File | Does |
| --- | --- |
| `watch/video.rs` | From an episode to an address |
| `watch/mpv.rs`, `watch/glimpse.rs` | The player, and the picture over the seek bar |
| `watch/subtitles.rs` | How subtitles look |
| `read/voice.rs`, `read/aloud.rs` | The voices, and reading from chapter to chapter |
| `watch/playing.rs` | Media keys |
| `system/presence.rs`, `system/pipe.rs` | What you have open, on Discord |
| `input/steer.rs`, `input/controller.rs` | Arrows, remotes and controllers |

## Together

| File | Does |
| --- | --- |
| `party/mod.rs` | Who is there |
| `party/host.rs`, `party/guest.rs` | The two ends of the line |
| `party/wire.rs` | How a message is written and read |
| `party/pace.rs` | How players stay in step |
| `party/book.rs` | A chapter everybody reads |
| `party/share.rs`, `party/pieces.rs` | What the host lends, and pieces of a stream fetched once for everybody |
| `party/talk.rs` | Voices |

## Screens

Each file in [`src/pages/`](REPO/tree/main/src/pages) is one screen or one dialog, and its name says which: `library.rs`, `calendar.rs`, `extensions.rs` and so on. The largest are folders: `player/`, `reader/`, `novel/`, `title/` and `settings/`, where `mod.rs` holds the page and the other files what it draws.

## Everything else

| Folder | Has |
| --- | --- |
| `host/` | The extension host, in Kotlin |
| `android/` | The Android app around the Rust library, and its video player |
| `vendor/gpui-mobile` | The Android side of GPUI |
| `assets/` | Fonts, icons, the cat, and the three sources that are built in |
| `tests/` | The scripts that open the real app and look at it, and the pretend servers they use |
| `website/` | What you are reading |

## A style you will notice

There are no comments. The idea is that a name that needs a comment is the wrong name, and that a reason belongs in the commit that made the change. `git blame` on a strange line leads to it.
