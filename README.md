<p align="center"><img src="assets/readme/banner.gif" alt="Komado. Anime, manga and novels. One window for all of it." width="100%"></p>

<p align="center">
  <a href="https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-windows-x64.zip"><img src="assets/readme/windows.png" alt="Download for Windows" width="23%"></a>
  <a href="https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-linux-x64.tar.gz"><img src="assets/readme/linux.png" alt="Download for Linux" width="23%"></a>
  <a href="https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-macos-arm64.zip"><img src="assets/readme/macos.png" alt="Download for macOS" width="23%"></a>
  <a href="https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-android-arm64.apk"><img src="assets/readme/android.png" alt="Download for Android" width="23%"></a>
</p>

<p align="center"><a href="https://komado.spreadsheets600.workers.dev">Website</a> · <a href="https://komado.spreadsheets600.workers.dev/docs">Docs</a> · <a href="https://komado.spreadsheets600.workers.dev/docs/architecture">How it works</a></p>

![Home on a computer, and a title on a phone](assets/readme/home.webp)

*Koma* is a panel on a manga page. *Mado* is a window. Komado is both: one app for what you watch and what you
read, written in Rust with [GPUI](https://github.com/zed-industries/gpui).

## Every title brings its own colour

![The app turning green, orange, blue and yellow as titles are opened](assets/readme/colours.webp)

Open something, and buttons, bars and the waves behind them take their colour from its cover.

## What it does, as a manga page

![Eight panels: a video with subtitles, a novel, a manga, friends reading the same page, a novel searched, the library, a year looked back at, a title at random and the calendar](assets/readme/comic.webp)

- **Watch** with subtitles in any font and colour. Openings are skipped, filler has its own sign, and the bar shows the
  picture you would land on.
- **Read** manga by the page, in pairs or as one long strip, and novels on the paper and in the letters you like.
- **Listen** to novels. A voice on your own device reads them, with the screen off too. Press a sentence and it goes on
  from there.
- **Find it again**: mark a sentence, or search a whole novel, by its words or by what you mean: "they finally meet"
  leads to scenes like that.
- **Together**: start a party, give friends its code, and watch the same moment or turn the same page. You hear and
  write to each other. It goes straight from your device to theirs, and there is no account.
- **Keep** a library that knows where you were and in which order a series goes. It stays alike with your **AniList**, in
  both directions, and tells five other sites too.
- **Lean back**: arrows, a remote or a controller lead through every screen, also on Android TV.
- **Look back** at your year, day by day, and keep it as a picture.
- **Roll the dice** when nothing comes to mind: `Ctrl R` picks an anime, a manga or a novel.

## The same app in your pocket

![Library, title, manga, novel and a year looked back at on phones](assets/readme/pocket.webp)

## Where titles come from

**MangaDex** works from the start, and so do the books of **Project Gutenberg** and the free cartoons and films of the
**Internet Archive**. For the rest, Komado runs the extensions you know from Mihon, Aniyomi, Mangayomi and LNReader:
add the repositories you trust. **Extensions** can try all of them without installing any, and puts the ones that work
best first. Drag yours into the order they are asked in, and **share** them: whoever opens your link sees what is in it,
and has the same repositories and extensions one press later. Your own videos and CBZ files work too.

## Get it

| | |
| --- | --- |
| [**Windows**](https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-windows-x64.zip) | Unzip it and open `komado.exe`. It is not signed, so SmartScreen asks once |
| [**Linux**](https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-linux-x64.tar.gz) | Needs Vulkan, and `libmpv2` (or `mpv-libs`, or `mpv`) for video |
| [**macOS**](https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-macos-arm64.zip) | Apple silicon. `brew install mpv` for video, then right-click and Open |
| [**Android**](https://github.com/SpreadSheets600/Komado/releases/latest/download/komado-android-arm64.apk) | 9 or newer, 64-bit ARM |

Komado says when there is a new version, and one press puts it in. What changed is in the
[releases](https://github.com/SpreadSheets600/Komado/releases). Press `?` in the app for its keys; backups, a PIN and
everything else are in the settings, which have a search.

## Build it

GitHub does: push a branch, and [`ci.yml`](.github/workflows/ci.yml) builds all four, and tests those for computers.
[`AGENTS.md`](AGENTS.md) says what is where.

## Thanks

GPL-3.0-or-later. The extension host comes from [SCANCORE](https://github.com/medium-gh/scancore), titles and
artwork from AniList, most icons from pixelarticons (MIT). Fonts: Jersey 20, Bricolage Grotesque, Comic Neue,
PT Serif, Courier Prime and Literata (OFL). Novels are read by
[Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) (Apache-2.0), which learns how words sound from
[loqui-g2p](https://github.com/Awakened-Labs/loqui) (MIT), and by
[Supertonic 3](https://huggingface.co/Supertone/supertonic-3) (OpenRAIL-M), both through
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache-2.0). What a search means is told by
[potion-base-8M](https://huggingface.co/minishlab/potion-base-8M) (MIT). Friends find each other through
[iroh](https://www.iroh.computer) and hear each other through Opus. The cat is [ours](assets/mascot/draw.py).

In the pictures: [Pepper & Carrot](https://www.peppercarrot.com) by David Revoy (CC BY 4.0),
[Sintel](https://durian.blender.org) © Blender Foundation (CC BY 3.0), and *Alice's Adventures in Wonderland*.
Everything else shown belongs to its owners.

<p align="center"><img src="assets/readme/asleep.gif" alt="The cat, asleep. Leave Komado alone, and nothing moves and memory goes back." width="100%"></p>
