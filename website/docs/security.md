This page says what Komado protects, how, and where its protection ends. The last part is the most important one.

## In short

- **No account, no server, no statistics.** Nobody collects anything, because there is nobody to collect it.
- **What is downloaded to be run is checked first.** Updates, extensions and models have to match a fingerprint or a signature.
- **A link never adds anything by itself.** You see what is in it, and agree.
- **Parties are encrypted** from device to device.
- **Extensions are programs.** They can do what you can do on your device. That is the one big thing to be careful about.

## Who hears what

| Who | What they hear | When |
| --- | --- | --- |
| AniList | Searches, titles you open. Your list, if you connect one | While you browse |
| Your sources | What you open from them | When you open it |
| AniSkip | Number of the anime and the episode | When a video starts |
| GitHub | That someone asks for the newest version | At the start, can be turned off |
| Repositories you added | That someone asks for their list | When it is renewed |
| Hugging Face | That someone gets a voice or the search model | When you press download |
| Other lists | How far you are | If you connect them |
| Discord | What you have open: the title, episode or chapter, cover and how far a video is. You choose which of these | If you turn it on. Not while you are incognito |
| iroh's helpers | That two devices look for each other | During a party |
| Friends | What you watch or read, your voice and messages | During a party |

All of them see your internet address, like any website you visit. A VPN covers Komado like any other program.

## Extensions are programs

An extension is code by a stranger that runs in the host process, **with your rights**. Being a process of its own keeps its crashes away from Komado. It does not keep an evil one away from your files. Komado does what can be done before that point:

| Check | Stops |
| --- | --- |
| Repositories only over HTTPS | Someone on the way changing the list |
| The signature of each APK is verified | A file that was changed after it was built |
| The signer must be the one the repository names | A file from someone else under the same name |
| Names of packages may only contain safe characters | A name like `../../` that would write elsewhere |
| Lists up to 32 MB, files up to 64 MB | Filling your disk or memory |
| Links only show, and wait for your yes | A website adding something to your Komado |

None of these tells you whether the author is honest. Add repositories you would also install a program from.

## Data from strangers

Everything that comes from outside is seen as wrong until it is shown to be right. A few examples:

- **Addresses for the player** have to begin with `http` or `https`, so a source cannot open a file on your disk.
- **Headers for a video** must not contain line breaks, which would allow a second header to be smuggled in.
- **A setup link** may only unpack to 256 KB, so that a small link cannot grow into gigabytes.
- **Archives** such as CBZ have a limit for each file in them.
- **Messages in a party** have a limit in length, and numbers in them have to make sense.
- **SQL** is never put together from text. Values are handed over separately, so a title called `'); DROP TABLE` is just a strange title.

## Parties

The code is the key: whoever has it can come in while the party is open. The connection is encrypted with TLS 1.3 between the devices, also when a relay passes it on. A guest can only ask for things the host lends, by short names, and never for a path or an address. [How it works](/docs/party)

Friends in a party do learn your internet address, because a direct connection needs one.

## What about the browser window

Some sites want to see a real browser before they answer. Komado then opens the Chrome, Chromium, Edge or Brave you have installed, **with a profile of its own**. It does not see your logins, history or bookmarks. When the site is content, Komado takes the cookies of that one site and closes the window. After five minutes it closes in any case.

On Android, it is a page inside the app that does the same.

## Updates

A new version is only taken if its size and SHA-256 are what GitHub says, and if it can start. On Android it must also be signed with the same key. [How it works](/docs/updates)

## The PIN

A PIN keeps curious people out who have your unlocked device in their hands. After five wrong tries it waits 30 seconds.

<details><summary>How it is stored, and what it is worth</summary>

The PIN itself is not stored. Komado keeps a random salt of 16 bytes and the result of SHA-256, applied 50,000 times. That makes each guess a little slower. For a PIN of four digits, though, there are only 10,000 guesses, and someone who copies the database can try them all in a short time.

They would not need to, because **the database is not encrypted**. The PIN is a door in the app, not a safe.

</details>

## What is not protected

Better to know it:

- **The library is not encrypted.** Whoever can read your files can read your history. If that worries you, encrypt the disk. Android does that by itself.
- **Logins to lists are stored as plain text** in that database. They are left out of backups. If you lose a device, revoke the access on the website of the list.
- **An extension you installed can do harm.** See above.
- **Files for Windows and macOS are not signed** with a certificate that costs money. Your system says so once. The digest on the release page lets you check that the file is the one GitHub has.
- **Whoever controls the project's releases controls the updates.** The check proves that the file arrived whole, and not who made it.

## Found a hole?

Please do not describe it in public first. [Open an issue](REPO/issues/new) that only says there is something to talk about, without the details, and you will be told where to send them.

## This site

It has no cookies, no analytics and loads nothing from other servers. It keeps the colour and the brightness you choose in your browser. A picture you try on the front page does not leave it. The headers it is sent with [forbid everything else](REPO/blob/main/website/public/_headers).
