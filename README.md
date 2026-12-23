# Komado

An anime player and a reader of comics and novels for Linux, Windows, macOS and Android, written in Rust with
[GPUI](https://github.com/zed-industries/gpui). It is a rework of
[SCANCORE](https://github.com/medium-gh/scancore).

*Komado* (小窓) is a small window. The artwork is the interface: each series tints the whole app in
its own colour.

## What it does

- **Finding something**: what is airing, trending and popular, from AniList, without an account. A
  calendar of the week's episodes. One search for shows, comics and novels, or through every source.
- **Comics** page by page, two at a time or as one long strip, with zoom, cropped borders, moving on
  by itself, and brightness and warmth for the evening.
- **Novels** in a typeface for books, with your size, spacing, width and paper.
- **Shows** with mpv on computers and Media3 on Android: servers, qualities, original or dubbed,
  subtitles, speed, and skipping openings and endings (AniSkip). On Android also gestures and picture
  in picture.
- **Library** with lists of your own, sorting and filters, new episodes and chapters with a
  notification, history, and an incognito mode.
- **Downloads** of episodes and chapters, by hand, as they come out, or a few ahead of you.
- **Extensions** people already have: Mihon's for comics, Aniyomi's for shows, Mangayomi's JavaScript
  ones for all and LNReader's for novels. Not those written in Dart, nor scripts that need
  Mangayomi's own web view or video extractors.
- **Several sources a title**: switch between them on its page, and when one is down the next one
  that has the chapter or episode is used.
- **AniList, both ways**: your list comes into the library, and what you finish or add here goes
  there. It asks for little enough to stay well inside AniList's limit of 30 a minute.
- **Trackers**: AniList, MyAnimeList, Kitsu, MangaUpdates, Shikimori and Bangumi. AniList,
  MyAnimeList and Shikimori ask for a client ID of your own, made in your account there with
  `http://127.0.0.1:52817/` as its redirect address. AniList takes a token as well.
- **Backups**, also those of Mihon and Aniyomi, and the same library on several devices through a
  WebDAV server or a folder something else keeps in step.
- Dark, black or light, in the colour of the artwork or in one you choose.
- Works with a keyboard, a mouse or a thumb, from 360 pixels wide.

**Comics from MangaDex work from the start**, and can be removed like any extension. Komado comes
with no other source and names none: open *Extensions*, paste the link of a repository you trust,
and install from it. Extensions are programs written by other people.

## Getting it

Every push builds all four. Open the newest green run under
[Actions](https://github.com/SpreadSheets600/komado/actions/workflows/ci.yml) and download
`komado-<system>` from its artifacts.

| System | Notes |
| --- | --- |
| Linux | Needs a Vulkan driver, and libmpv for video (`libmpv2`, `mpv-libs` or `mpv`) |
| Windows | libmpv is included. The exe is not signed, so SmartScreen asks once |
| macOS | Apple silicon. Video needs `brew install mpv`. The app is not notarised: right-click, Open |
| Android | 9 or newer, 64-bit ARM. Updates install over the old version, except over builds from before 23 December 2026: uninstall those first |

## Keys

| | |
| --- | --- |
| Anywhere | `/` search, `Esc` back, `Tab` next control, `?` all of the keys |
| Reading | arrows, `Space`, `Home`, `End`, `N` and `P` for chapters, `+` `-` size, `A` move on by itself, `S` settings |
| Watching | `Space`, arrows, `J` `L` ten seconds, `M` mute, `F` full screen, `N` and `P` for episodes |

## Building

Builds run on GitHub: push a branch and [`ci.yml`](.github/workflows/ci.yml) does the rest. That file
is also the exact recipe, should you want to follow it by hand. [`AGENTS.md`](AGENTS.md) says what is
where.

## Licence

GPL-3.0-or-later, because the extension host in [`host/`](host/README.md) comes from SCANCORE.
Fonts: Space Grotesk, DM Sans and Literata (OFL). Icons: Lucide (ISC). `vendor/gpui-mobile` has its
own licences.
