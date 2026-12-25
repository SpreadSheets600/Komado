Everything Komado knows about you is in a folder on your device. Most of it is one file, a **database**.

## Why a database, and not a file

A plain file with settings is fine until the power goes while it is being written. Then you have half a file. **SQLite** solves this. It is not a server but a library inside the program, and it is in nearly every phone and browser. A change is made completely or not at all.

<details><summary>How "completely or not at all" works</summary>

SQLite is set to use a **write-ahead log**. A change is first appended to a second file. Only when all of it is there does a small mark say "this counts". After a crash, SQLite reads the log up to the last mark and forgets the rest. From time to time, the log is worked into the main file.

It has another advantage: whoever reads sees the state before the change and does not have to wait. Komado uses one connection to write and a second one to read in the background, so that opening a library with 2,000 titles does not hold up the window.

</details>

## What is in it

| Table | Holds |
| --- | --- |
| `works` | Titles, with what AniList said about them |
| `progress` | How far you are, for each episode or chapter |
| `bookmarks`, `marks` | Pages and sentences you marked |
| `entries` | The episodes and chapters a source has |
| `links` | Which title belongs to what in which source |
| `categories`, `work_categories` | Your shelves |
| `downloads` | What is kept, and what is still coming |
| `tracks` | What other lists were told |
| `repos`, `extensions` | Where extensions come from, and which are installed |
| `settings` | Everything you chose |
| `cache` | Answers that are good for a while |

<details><summary>Rows and JSON, side by side</summary>

What has to be searched or sorted has its own column, such as `updated_at`. What is only read as a whole, such as the description of a title, is JSON in a column called `body`. A new field in there needs no change to the database, so an older library opens in a newer Komado without a migration for each small thing.

Tables that belong to a title say so to SQLite, with `ON DELETE CASCADE`. When a title goes, its progress and marks cannot be left behind.

</details>

## Undo

Before a change, the rows it will touch are remembered as they are. Undo puts them back. That is simpler and safer than working out the opposite of every action: there is nothing to work out.

## Downloads

```talk
Komado > Source: this file, please
Source > Disk: `episode.part`, piece by piece
Disk > Komado: all there, and the size is right
Komado > Disk: really write it, then call it by its name
```

A file that has its proper name is complete. That rule makes everything else simple. Four downloads run at once, each tries three times, and on Android you can keep them to Wi-Fi.

## Backups

Komado makes a copy by itself every day and keeps the last three. You can also save one yourself and open it on another device. It can read what other apps save too.

A backup leaves out what is a secret or belongs to one device: logins, the PIN, folders. So you can keep it in a cloud, or send it to yourself, without giving away an account. It does contain your history.

## Pictures

Covers and pages are not in the database but are files in the cache folder, up to 1 GB unless you change it. Delete them whenever you like: they come again.
