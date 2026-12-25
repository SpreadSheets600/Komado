# Komado 1.0.0

The release after which nobody has to say "it is still early". Three things have to be true: it is smooth with a large
library, everything already there feels finished, and the new parts are worth telling a friend about.

Work goes in seven stages. Each is an issue, a branch and a pull request, green on every platform and looked at in the
screenshots before it is merged.

## 1. Smooth

Measured first, so that "faster" is a number in CI and not a feeling.

| What | Now | 1.0.0 |
| --- | --- | --- |
| Measuring | Nothing is measured | `KOMADO_MEASURE=1` writes how long frames take. CI fills a library with 2,000 titles, scrolls it, plays a video, and prints the middle, the slowest 1% and what was over 16 ms |
| Library while downloading | The whole library is read and sorted on the UI thread up to every 700 ms | Pages that show no download are left alone, progress reaches the others at most once a second, and the library is read in the background |
| Library query | Seven questions for every title | The same questions, answered from an index that holds all they ask for: a fifth faster. One joined pass was tried and was slower |
| Settings | A database query each time one is read, also while drawing | Kept in memory, written through |
| Video on a computer | A new buffer of up to 14 MB for each frame, then a second pass over all its pixels | Left as it is: both happen on a thread of their own, and GPUI does not give a picture's memory back |
| Pictures | Up to 500 decoded at once | As many as there are cores, and what is on screen first |
| Novel moving on by itself | A fixed step on a 16 ms timer | Moves with the screen's own frames and the time that passed, so 120 Hz is smooth and a slow frame does not slow it |

Not in it: video as a texture on the graphics card. GPUI 0.3 offers that on macOS only, and a changed renderer for
Linux and Windows is a project of its own.

## 2. Novels

- **Press a sentence, and the voice goes there.** While a novel is read aloud, a press on any sentence moves the voice to
  it. When nothing reads, a press shows the controls as before.
- **Bookmarks and highlights.** Holding a sentence (or a right click) offers four colours, a note, a bookmark, "read
  aloud from here" and copy. They are shown in the text, listed under Marks, kept in backups, and taken along when two
  entries of one title are joined. A mark remembers its words, not only its place, so it is found again when a source
  changes the chapter.
- **Search in a novel**, over this chapter and all that are kept on the device. Two layers:
  - *Words*: exact, at once, in every language, without anything to download.
  - *Meaning*: "where they first meet the dragon". The embedding idea, in the version that works: a static model
    (potion-base-8M, MIT, 30 MB, downloaded when first wanted). It is a table of words and an average, so a chapter takes
    milliseconds on a phone, needs no other runtime, and nothing leaves the device. It understands English only, and the
    app says so. Results from it come after exact ones and are named as such.

  Why not a large model: ten times the download and seconds for each chapter, for passages of a few sentences where the
  small one is good enough.

## 3. Titles

- **A better way to edit a title.** Today it is three empty fields. In 1.0.0 it is a card that changes while you type:
  covers to choose from (AniList's, those of your sources, your own file), any of the known names with one press, your
  own colour, a note only you see, your lists in the same place, and "as it was" for each field.
- **Undo.** What takes something away does it at once and offers Undo for a few seconds instead of asking first:
  removing from the library, marking as seen, clearing history, deleting marks, lists and bookmarks. Files that were
  downloaded are deleted only once the offer is gone.
- **Better search in the library.** Forgives typing mistakes and missing accents, finds words in any order, knows
  genres, authors, lists and notes, and puts the best match first. Search in Browse starts with what you have.
- **Watch order.** From AniList's relations, followed along the whole series: main story in order, with films and side
  stories where they belong and a mark on where you are. Asked once and kept, within AniList's limits.
- **Filler has its own sign.** A square mark and the word on the episode, recaps as well, and a switch to skip them when
  the next episode starts by itself. Extensions already say it and Komado ignored it. Where they do not,
  Jikan (MyAnimeList) is asked. Jikan did not answer when this was written, so nothing depends on it.

## 4. Living room

- **Media keys and "now playing"** on Linux, Windows and macOS, with cover, title and position: for videos and for
  novels read aloud.
- **Controller**: every screen with the stick or the cross, a clear mark around what is chosen, triggers to skip in a
  video and to turn pages. Buttons are named in the keys list.
- **Android TV**: in the launcher with a banner, usable with only a remote.
- **Pictures over the seek bar**: a small one of the moment under the pointer. A second quiet player makes them, only for
  videos that can be read quickly, and it never slows the one that plays.

## 5. Read together

The party people already know, for manga and novels: same code, chat and voices. Whoever turns the page leads, everybody
sees who is where, and one press brings you back to the others. Pages always come from the
host: two sources cut the same chapter into different pages, and then nobody would be at the same place. "Follow" can be
switched off to read at your own pace.

## 6. Finish

- **A look back at the year** (#55): hours, chapters, the title that took most of them, the busiest day, the longest run,
  as pages made of squares and as a picture to share. Made on the device from what is there already.
- **Darker behind loading**, so the cat and its words can be read over any picture.
- One pass over every screen at 390 and 1440 px, light and dark, by keyboard and controller: empty pages, errors, long
  names.
- **README**: shorter, new pictures of the app as it is now, the new things shown and not only listed.

## 7. Release

- An update from 0.10.0 keeps library, history, marks and downloads. This is tested with a database from 0.10.0.
- All four files are built, tested on Linux, Windows and the Android emulator, and built for macOS.
- **Komado updates itself**: it looks on GitHub when it opens, says so, and one press gets the new version, checks it,
  puts it in and opens it. On Android the system asks once more. Whatever fails leaves the version that was there.
- Notes that say what is new, what to know, and what could not be tested.

## Looked at, and not in 1.0.0

| What | Why |
| --- | --- |
| EPUB files, time left, reporting a problem, upscaling | Not wanted |
| The same library on all devices | Later. Backups and AniList cover some of it |
| Tapping a word for its meaning | Needs a dictionary for each language. Later |
| Video straight on the graphics card | See Smooth |

## What could go wrong

| Risk | What is done about it |
| --- | --- |
| No controller, television or Mac to try it on | Logic is tested in CI, keys on the emulator. The notes say what nobody held in their hands |
| AniList's 30 questions a minute | Orders are asked for once, in few questions, and kept for a week |
| Media keys crate or controller crate does not build somewhere | Each sits behind one file, and a platform can be left without it |
| Marks lose their place when a chapter changes | They are found by their words. If those are gone, the mark stays in the list with its text |
