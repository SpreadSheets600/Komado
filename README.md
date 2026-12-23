<p align="center"><img src="assets/readme/banner.gif" alt="Komado: watch anime, read manga" width="100%"></p>

<p align="center">
  One app for anime, manga and novels, on Linux, Windows, macOS and Android.<br>
  Written in Rust with <a href="https://github.com/zed-industries/gpui">GPUI</a>. It takes the colour of whatever you open.
</p>

![Home](assets/readme/home.webp)

| | |
| --- | --- |
| ![A title at random](assets/readme/surprise.webp) | ![The library](assets/readme/library.webp) |

## What it does

- **Reads** manga by the page, in pairs or as one long strip.
- **Reads** novels too, on paper, in the letters and the light you like.
- **Watches** anime, with subtitles in any font and colour you like, and skips the openings.
- **Remembers** where you were, and keeps your library and your **AniList** alike in both directions. Five
  other sites are told too.
- **Looks** for new episodes and chapters, and downloads them if you want.
- **Surprises** you when nothing comes to mind: `Ctrl R` picks an anime, a manga or a novel.
- **Runs** the extensions you know from Mihon, Aniyomi, Mangayomi and LNReader. MangaDex works from the start;
  add repositories you trust for the rest.
- **Rests** when you do. Leave it alone, and nothing moves and memory is given back.

Your own CBZ files and videos, backups, a PIN and everything else are in the settings, which have a search.
Press `?` for the keys.

## Get it

Open the newest green run under
[Actions](https://github.com/SpreadSheets600/komado/actions/workflows/ci.yml) and take `komado-<system>` from
its artifacts.

| | |
| --- | --- |
| **Windows** | Everything is included. It is not signed, so SmartScreen asks once |
| **Linux** | Needs Vulkan, and `libmpv2` (or `mpv-libs`, or `mpv`) for video |
| **macOS** | Apple silicon. `brew install mpv` for video, then right-click and Open |
| **Android** | 9 or newer, 64-bit ARM |

## Build it

GitHub does: push a branch, and [`ci.yml`](.github/workflows/ci.yml) builds and tests all four.
[`AGENTS.md`](AGENTS.md) says what is where.

## Thanks

GPL-3.0-or-later. The extension host comes from [SCANCORE](https://github.com/medium-gh/scancore), titles and
artwork from AniList, most icons from pixelarticons (MIT). Fonts: Jersey 20, Bricolage Grotesque, Comic Neue,
PT Serif, Courier Prime and Literata (OFL). The cat is [ours](assets/mascot/draw.py).
