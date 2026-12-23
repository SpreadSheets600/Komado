# Komado

An anime player and manga reader for Linux, Windows, macOS and Android, written in Rust with
[GPUI](https://github.com/zed-industries/gpui). It is a rework of
[SCANCORE](https://github.com/medium-gh/scancore).

*Komado* (小窓) is a small window. The artwork is the interface: each series tints the whole app in
its own colour.

## What it does

- **Finding something**: what is airing, trending and popular, from AniList, without an account. A
  calendar of the week's episodes. One search for anime and manga, or through every source.
  Searches can be kept.
- **Manga** page by page, two at a time, or as one long strip that runs on into the next chapter,
  with bookmarks and notes, zoom, cropped borders, wide pages in halves, moving on by itself, and
  brightness, warmth or black paper for the evening.
- **Anime** with mpv on computers and Media3 on Android: servers, qualities, original or dubbed,
  subtitles, speed, and skipping openings and endings (AniSkip). The next episode follows by itself, in
  the voice and with the subtitles chosen before. A small window over the others on computers, gestures
  and picture in picture on Android, and another player if you like one more.
- **Library** with lists of your own, sorting and filters, new episodes and chapters with a
  notification, history, and an incognito mode. Several titles or chapters can be chosen at once, and one
  look finds what is in it twice or no longer answers.
- **Your own files**: a folder of series, as CBZ files, pictures or videos. Downloaded chapters can be
  saved as CBZ files too.
- **Downloads** of episodes and chapters, by hand, as they come out, or a few ahead of you.
- **Extensions** people already have: Mihon's for manga, Aniyomi's for anime and Mangayomi's
  JavaScript ones for both. Not those written in Dart, nor scripts that need Mangayomi's own web view
  or video extractors. One press tries them all with a title you name or a random one, from the search
  to the first page or the video.
- **Several sources a title**: switch between them on its page, and when one is down the next one
  that has the chapter or episode is used.
- **AniList, both ways**: your list comes into the library, and what you finish or add here goes
  there. It asks for little enough to stay well inside AniList's limit of 30 a minute.
- **Trackers**: AniList, MyAnimeList, Kitsu, MangaUpdates, Shikimori and Bangumi. AniList,
  MyAnimeList and Shikimori ask for a client ID of your own, made in your account there with
  `http://127.0.0.1:52817/` as its redirect address. AniList takes a token as well.
- **Backups** to a file of your own, also from those of Mihon and Aniyomi or a list exported from
  MyAnimeList, and a copy of each of the
  last three days by itself. A PIN keeps others out, if you want one.
- Dark, black or light, in the colour of the artwork or in one you choose.
- Works with a keyboard, a mouse or a thumb, from 360 pixels wide.

**Manga from MangaDex works from the start**, and can be removed like any extension. Komado comes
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
| Anywhere | `/` search, `Ctrl B` or `⌘ B` fold the sidebar, `Esc` back, `Tab` next control, `?` all of the keys |
| Reading | arrows, `Space`, `Home`, `End`, `N` and `P` for chapters, `+` `-` size, `A` move on by itself, `S` settings |
| Watching | `Space`, arrows, `J` `L` ten seconds, `M` mute, `F` full screen, `N` and `P` for episodes |

## Building

Builds run on GitHub: push a branch and [`ci.yml`](.github/workflows/ci.yml) does the rest. That file
is also the exact recipe, should you want to follow it by hand. [`AGENTS.md`](AGENTS.md) says what is
where.

## Licence

GPL-3.0-or-later, because the extension host in [`host/`](host/README.md) comes from SCANCORE.
Fonts: Jersey 20 and Bricolage Grotesque (OFL), with their line heights evened out. The cat at the
keyboard is drawn by [`assets/mascot/draw.py`](assets/mascot/draw.py), the pictures behind pages and some
icons by the scripts in [`assets/pixels`](assets/pixels). The other icons: pixelarticons (MIT).
`vendor/gpui-mobile` has its own licences.
