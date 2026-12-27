A **source** is a place where titles can be opened. AniList tells Komado that a manga exists, a source has its pages. An **extension** is a small program that teaches Komado how to ask one source.

## What is there from the start

| Source | Has | How Komado asks |
| --- | --- | --- |
| MangaDex | Manga | The interface it offers to apps |
| Project Gutenberg | Books whose copyright has ended | The same |
| VidRift | Anime | Its player, with Kitsu for the list |

These three are part of the program. Komado names no others, and recommends none.

If a source moves to a new address, open its settings from **Extensions** or **Browse** and update **Site address**. Leave it empty to go back to the default. For VidRift, **Embed address** and **Catalog address** can be changed the same way.

## Adding more

Extensions come from **repositories**: an address with a list of what is in it. Open **Extensions**, add the address of a repository you trust, and choose from its list. Komado runs the kinds made for four other apps:

| Made for | Usually has | Written in |
| --- | --- | --- |
| Mihon | Manga | Kotlin, packed as an Android app |
| Aniyomi | Anime | Kotlin, packed as an Android app |
| Mangayomi | Both | JavaScript |
| LNReader | Novels | JavaScript |

> **Extensions are programs.** They run on your device with your rights, like anything else you install. Komado checks that a file is the one its repository promised. It cannot check that the people behind the repository mean well. Add only what you trust, and read [Security](/docs/security#extensions-are-programs) before you add much.

You are responsible for having the right to watch or read what you open through a source you added.

## Trying before installing

**Extensions** can test all sources of a repository without installing any. It searches for a title, opens it, asks for its chapters or episodes and tries to get the first page or video. Then it says one of four things: *works*, *works in part*, *wants a check* or *does not work*. The ones that work come first.

<details><summary>What a test does, step by step</summary>

The steps are search, details, episodes or chapters, and at last a video, pages or text. Each source has 90 seconds in total. The extension is loaded from a temporary place, and is gone afterwards. Six run at the same time on a computer and three on Android, because each of them holds memory in the extension host.

</details>

## How a title finds its source

AniList and a source rarely spell a title the same way. Komado searches the source with the names it knows and compares each answer with them. A close match is taken, a poor one is not, and you can always choose by hand. **A source you chose for a title stays**: Komado never moves to another one behind your back, not even when it fails.

<details><summary>What "close" means</summary>

Both titles are cut into pairs of letters: *naruto* becomes `na ar ru ut to`. Twice the number of shared pairs, divided by the number of all pairs, is a value between 0 and 1. It is called the Dice coefficient. Above 0.9, Komado stops looking. From 0.6 on, the best answer is accepted.

With no source chosen, the built-in one that fits has four seconds for itself. After that, the others race, and the first good answer wins.

</details>

## Sharing a setup

Your repositories and extensions fit in one link that begins with `komado://setup/`. Whoever opens it sees a list of what is in it, and nothing is added until they agree. Addresses that contain a password or a key are left out of the link.

<details><summary>What is in the link</summary>

A small JSON text, compressed with gzip and written in base64url, so that it survives in an address. When it is opened, it may unpack to at most 256 KB, 40 repositories and 400 extensions. That stops a short link from blowing up into gigabytes.

</details>

## Your own files

Choose a folder, and each folder in it becomes a series. Komado reads MP4, MKV, WebM, M4V, MOV, AVI and TS videos, CBZ and ZIP comics, and folders of JPEG, PNG, WebP or GIF pictures.
