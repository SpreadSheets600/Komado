# Komado

An anime player and manga reader for Linux, Windows, macOS and Android, written in Rust with
[GPUI](https://github.com/zed-industries/gpui). It is a rework of
[SCANCORE](https://github.com/medium-gh/scancore).

*Komado* (小窓) is a small window. The artwork is the interface: each series tints the whole app in
its own colour.

## What it does

- Home with what is airing, trending and popular, from AniList. No account needed.
- Reads manga page by page or as one long strip, and remembers where you were.
- Plays anime with mpv on computers and Media3 on Android: servers, qualities, subtitles, speed,
  skipping openings where the source marks them.
- Uses the extensions people already have: Mihon's for manga, Aniyomi's for anime and Mangayomi's
  JavaScript ones for both. Not those written in Dart, nor scripts that need Mangayomi's own web view
  or video extractors.
- Remembers every source a title is in: switch between them on its page, and when one is down the
  next one that has the chapter or episode is used.
- Works with a keyboard, a mouse or a thumb, from 360 pixels wide.

**Komado comes without sources and names none.** Open *Extensions*, paste the link of a repository
you trust, and install from it. Extensions are programs written by other people.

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
| Anywhere | `/` search, `Esc` back, `Tab` next control |
| Reading | arrows, `Space`, `Home`, `End`, `N` and `P` for chapters |
| Watching | `Space`, arrows, `J` `L` ten seconds, `M` mute, `F` full screen, `N` and `P` for episodes |

## Building

Builds run on GitHub: push a branch and [`ci.yml`](.github/workflows/ci.yml) does the rest. That file
is also the exact recipe, should you want to follow it by hand. [`AGENTS.md`](AGENTS.md) says what is
where.

## Licence

GPL-3.0-or-later, because the extension host in [`host/`](host/README.md) comes from SCANCORE.
Fonts: Space Grotesk and DM Sans (OFL). Icons: Lucide (ISC). `vendor/gpui-mobile` has its
own licences.
