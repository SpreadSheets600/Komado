Thousands of extensions exist for Mihon, Aniyomi, Mangayomi and LNReader. They were written in Kotlin and JavaScript, for Android phones. Komado is written in Rust and runs on computers too. To use them, it brings a translator: a second program, the **extension host**.

## Next door, and not in the house

```sketch
size 760 270
says Komado starts the extension host when an extension is needed and sends it questions. The host asks the site and answers. After 90 seconds without a question it ends, and its memory is free. If it crashes, Komado starts it again.
box komado 10 80 160 90 Komado | goes on drawing
box* host 330 80 176 90 Extension host | Kotlin on Java
oval site 606 80 144 90 A website
komado > host -46 : question 7
host > komado -46 : answer 7
host <> site
text 418 210 ends after 90 seconds|without a question
```

The host is its own process. This has three good effects:

- If an extension crashes or runs forever, Komado does not. It starts the host again and asks once more.
- When no extension was used for 90 seconds, the host ends and all its memory is free again.
- The two can only talk through one narrow channel, so it is always clear what was asked and what was answered.

What it does **not** do is lock extensions in. The host runs with your rights, like every program you start. See [Security](/docs/security#extensions-are-programs).

## How they talk

One line of text is one message. That is all.

```talk
Komado > Host: `{"id":1,"method":"search","params":{"source":"42","query":"alice"}}`
Komado > Host: `{"id":2,"method":"chapters","params":{…}}`
Host > Komado: `{"id":2,"result":[…]}`
Host > Komado: `{"id":1,"result":[…]}`
```

Answers may come in any order. The number `id` says which question they belong to. You can read such a conversation with your own eyes, which helps when something is wrong.

<details><summary>Details of the conversation</summary>

- The channel is the host's standard input and output, which each program has. There is no network port, so no other program can connect to it.
- If you leave a page while it is loading, the waiting question is dropped, and dropping it sends `cancel` with its number. The host then stops the request to the site.
- If the process goes away while questions are open, each is asked once more in a new one. If that fails too, you see the error.
- Methods include `load`, `search`, `details`, `chapters`, `pages`, `episodes`, `hosters`, `hosterVideos`, `text` and `fetchImage`.

</details>

## Running an Android app without Android

A Mihon extension is an APK, the file format of Android apps. Two things are in the way on a computer.

**The code is in the wrong dialect.** Android has its own format, DEX, for the same kind of instructions Java uses. The host converts it back into Java's format, with a tool called dex2jar.

**The surroundings are missing.** The code expects to find Android there: a context, preferences, a web view. The host brings a set of stand-ins that behave like the originals, as far as extensions care. This part comes from the Suwayomi project.

For JavaScript extensions the host has **QuickJS**, a small JavaScript engine, and gives them the few functions they expect, such as `fetch` and one to search in HTML.

<details><summary>What is checked when an extension is loaded</summary>

An APK is signed by whoever built it. The host verifies the signature itself. A file without a valid one is refused. If the repository says which key its extensions are signed with, the SHA-256 fingerprint of the signer has to be that one. An extension from someone else under the same name does not get in.

</details>

<details><summary>Making Java small</summary>

Java programs are known for taking memory generously. The host is started with options for a small helper that often stops and starts:

| Option | Why |
| --- | --- |
| `-Xms16m -Xmx512m` | Start with 16 MB, never take more than 512 |
| `-XX:+UseSerialGC` | The simplest collector of unused memory, with the least baggage |
| `-XX:MaxHeapFreeRatio=25` | Give memory back to the system early |
| `-XX:TieredStopAtLevel=1` | Compile quickly and not perfectly |
| `-XX:+AutoCreateSharedArchive` | Remember loaded classes, so that the next start is faster |
| `-Xss2m` | Deep recursion in scripts needs a deeper stack |

It also comes with its own cut-down Java, so nothing has to be installed.

</details>

## Where it comes from

The host is taken from [SCANCORE](https://github.com/medium-gh/scancore), which is why Komado has the same licence, the GPL. A job on GitHub looks every Monday whether SCANCORE changed and opens an issue if so. [Its folder](REPO/tree/main/host) says what was changed.

On Android the same Kotlin code is a part of the app, and Rust calls it through JNI, the bridge between Java and native code.
