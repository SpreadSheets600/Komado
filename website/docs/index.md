Komado is one app for anime, manga and novels. It finds titles, plays and shows them, remembers where you were, and lets friends watch or read along. It runs on Windows, Linux, macOS and Android, it costs nothing, and its [source code](REPO/) is open.

The name is two Japanese words: *koma*, a panel on a manga page, and *mado*, a window.

## How to read these pages

They are written for two people at once: someone who has never seen a line of code, and someone who wants to know which hash is used and why.

Every page begins in plain words. Where there is more to tell, there is a box you can open. Pages with such boxes have a switch at the top: **The idea** keeps them shut, **All the details** opens them all. A word you do not know is probably in [Words](/docs/words).

<details><summary>This is one of those boxes</summary>

Inside are numbers, names of files and the reasoning behind a decision. Everything in them was read out of the source code of version 1.0.0. When a page and the code disagree, the code is right, and [an issue](REPO/issues) would be kind.

</details>

## The whole of it, in five minutes

**It draws itself.** Komado is not a web page in a frame. It is a program in Rust that tells the graphics card what to draw, down to the last square. That is why it can look the same on a phone and on a television. See [Frames and pictures](/docs/pictures).

**It does not have titles of its own.** What exists, when it aired and what its cover looks like comes from AniList, a public catalogue. What you watch or read comes from *sources*: three are built in, others are extensions that you add. See [Sources and extensions](/docs/sources).

**Extensions run next door.** Most of them were written for Android apps, in another language. Komado starts a second program that can run them and talks to it in lines of text. If an extension crashes, that program goes down and Komado does not. See [The extension host](/docs/host).

**Everything of yours is in one file.** The library, the history and the settings are a database on your own device. There is no Komado account and no Komado server. See [Storage](/docs/storage).

**Friends connect directly.** A party has no server in the middle that knows who is in it. Eight characters are enough for two devices to find each other and to encrypt what they say. See [Parties and sync](/docs/party).

**The clever parts are small.** The voice that reads novels, and the search that understands meaning, are models that run on your device. The second one is 30 MB. See [Reading aloud](/docs/voice) and [Search](/docs/search).

## Where to go from here

| You want to | Read |
| --- | --- |
| Get it running | [Install](/docs/install) |
| Know what it can do | [Everything it does](/docs/features) |
| Understand how it is built | [Architecture](/docs/architecture) |
| Decide whether to trust it | [Security](/docs/security) |
| Learn what a crate does | [Every crate, explained](/docs/crates) |
| Change something | [Map of the code](/docs/modules), then [Building and testing](/docs/building) |
