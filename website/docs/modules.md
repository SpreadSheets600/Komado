Komado's own code is in [`src/`](REPO/tree/main/src), one file for each job. This page says which file to open. To see how they work together, begin with [Architecture](/docs/architecture).

## Where to start reading

| If you like | Start with | Because |
| --- | --- | --- |
| Pictures from formulas | `waves.rs` | 360 lines, and you see the result at once |
| Control and timing | `party/pace.rs` | Small, well tested, and it has to be right |
| Databases | `store.rs` | The tables are at the top |
| Processes and protocols | `host.rs` | How Rust and Kotlin talk |
| Interfaces | `pages/surprise.rs` | A whole screen that fits in your head |

## The frame

| File | Does |
| --- | --- |
| `lib.rs` | Start and end of the program |
| `app.rs` | The window, moving between pages, the colour of the current title |
| `core.rs` | The handle that gives others the store, the network and the folders |
| `overlay.rs` | Menus, small forms and messages over the pages |
| `input.rs` | The text field |
| `links.rs` | `komado://` links, and one Komado at a time |
| `undo.rs` | What can be taken back |
| `lock.rs` | The PIN |

## The look

| File | Does |
| --- | --- |
| `theme.rs` | Every colour, worked out from one. No other file names a colour, except the one for subtitles |
| `pixel.rs` | Stepped corners, blocks, dissolves |
| `ui.rs` | Buttons, cards, shelves |
| `waves.rs` | The background, and the rule that nothing moves when nobody is there |
| `mascot.rs`, `opening.rs` | The cat, and what Komado opens with |
| `art.rs` | Pictures: fetching, shrinking, keeping, forgetting |
| `measure.rs` | How long frames take |

## Finding and keeping titles

| File | Does |
| --- | --- |
| `anilist.rs` | The catalogue, and the budget of questions |
| `anilist_sync.rs`, `trackers.rs` | AniList both ways, and five other lists |
| `search.rs` | By words and by meaning |
| `order.rs` | The order of a series |
| `store.rs` | The database |
| `updates.rs` | Looking for new episodes and chapters |
| `downloads.rs`, `ahead.rs` | Files kept, and the next one made ready |
| `local.rs`, `cbz.rs` | Your own files and comics |
| `backup.rs` | The library as a file, and other apps' backups |
| `marks.rs`, `year.rs` | Marked sentences, and the year looked back at |

## Sources

| File | Does |
| --- | --- |
| `host.rs` | Starts the extension host and talks to it |
| `extensions.rs` | Repositories, installing, matching titles |
| `trial.rs` | Trying a source out |
| `setup.rs` | Your extensions as a link |
| `browser.rs` | Passing a site's check in your browser |

## Playing and reading

| File | Does |
| --- | --- |
| `video.rs` | From an episode to an address |
| `mpv.rs`, `glimpse.rs` | The player, and the picture over the seek bar |
| `subtitles.rs` | How subtitles look |
| `voice.rs`, `aloud.rs` | The voices, and reading from chapter to chapter |
| `playing.rs` | Media keys |
| `presence.rs`, `pipe.rs` | What you have open, on Discord |
| `steer.rs`, `controller.rs` | Arrows, remotes and controllers |

## Together

| File | Does |
| --- | --- |
| `party/mod.rs` | Who is there, and what they are told |
| `party/wire.rs` | How a message is written and read |
| `party/pace.rs` | How players stay in step |
| `party/book.rs` | A chapter everybody reads |
| `party/share.rs` | What the host lends |
| `party/talk.rs` | Voices |

## Screens

Each file in [`src/pages/`](REPO/tree/main/src/pages) is one screen or one dialog, and its name says which: `library.rs`, `player.rs`, `reader.rs`, `novel.rs`, `settings.rs` and so on.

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
