Think of a restaurant. The **window** is the dining room: it must always be calm, and nobody there cooks. The **core** is the kitchen, where the slow work happens. The **store** is the pantry, with everything written on labels. The **extension host** is a second kitchen next door with cooks who speak another language. Orders go through a hatch.

Most of what follows from this is one rule: **the dining room never waits for the kitchen.**

## The parts

| Part | Job | Made with |
| --- | --- | --- |
| Window | Draws pages, takes keys and touches | GPUI, on the graphics card |
| Core | Gives everything else its database, network and folders | A shared handle |
| Store | Library, progress, settings | SQLite |
| Pictures | Fetch, shrink, keep and forget covers and pages | `image`, a memory budget |
| Extension host | Runs extensions | A Kotlin program on Java |
| Player | Decodes video | libmpv, on Android Media3 |
| Party | Connects friends | iroh, over QUIC |
| Voice | Reads novels | sherpa-onnx |

There are two processes. The window, the core, the player, the party and the voice are one program of about 39,000 lines of Rust. The extension host is the other, and is only started when an extension is needed.

## Four rules that shape the rest

**Nothing slow on the drawing thread.** A screen with 60 pictures a second leaves 16 milliseconds for each. One slow file would be a visible stutter. So reading files, asking the network and decoding pictures are handed to worker threads, and the window goes on drawing until the answer is there.

**Nothing half-written.** Whatever goes to the disk gets its final name only when it is complete. A crash leaves a file ending in `.part`, never a broken episode that looks whole.

**Strangers stay outside.** Code by other people runs in the other process. Data by other people, such as a list, a link or a message from a guest, is measured and checked where it comes in.

**Rest when nobody is there.** Leave Komado alone, and the waves stop, the pictures leave memory and the extension host goes home.

## One click, from start to end

You press an episode. This is what follows:

```talk
Window > Core: open episode 4 of this title
Core > Store: is it downloaded? Which source did they choose?
Store > Core: not downloaded, source `42`
Core > Extension host: `{"id":7,"method":"hosters","params":{…}}`
Extension host > Source: what servers have this episode?
Source > Extension host: a page, a list, whatever that site does
Extension host > Core: `{"id":7,"result":[…]}`
Core > Player: open this address, start at 12:40
Player > Window: a picture, 24 times a second
Window > Store: they are at 12:45 now
```

If Komado had already guessed that you would press it, the answer was waiting. In the last two minutes of an episode, it asks for the next one.

<details><summary>How the threads are divided</summary>

- **One thread draws.** GPUI calls it the foreground. All state of the pages lives there, so pages need no locks.
- **Blocking work** goes through `blocking::unblock`, a pool that grows with demand and shrinks again. Requests over the network use `ureq`, which is a plain blocking client. For an app with a dozen requests at a time that is simpler than async, and just as fast.
- **Pictures** have a pool of their own, one thread fewer than the processor has cores, so that scrolling through covers cannot starve everything else.
- **The party** needs hundreds of small waits at once, which is what async is for. It runs on `tokio`, on its own threads.
- **Sound** is played in a callback that the system calls every few milliseconds. In there, nothing may allocate or wait.

The result of a job comes back as a message to the foreground, which changes the state and asks for a new frame.

</details>

<details><summary>What "Core" is</summary>

`Core` is a small handle around a shared, counted pointer: `Core(Arc<Inner>)`. Copying it copies a pointer. It holds the store, the HTTP client, the folders and the host's client, and it is passed to whatever needs them. There are no global variables for these, so a test can make a second Core in a temporary folder.

Its HTTP client gives a request 60 seconds in total and 12 to connect. When a server answers 429 or 5xx, or the connection breaks, it tries again after half a second and once more after one and a half.

</details>

<details><summary>Only one Komado</summary>

Two programs on one database would each believe that they are alone. The first Komado holds a lock on a file called `open.lock`. A second one finds it taken, leaves the link it was opened with in the folder, and goes. The system lets go of the lock even after a crash, so nobody is locked out by a ghost. That is also how a `komado://` link in a browser reaches the window that is already open.

</details>

## Why Rust, and why not a web page

Many apps like this one are a website inside a bundled browser. That is quicker to build and costs memory: a browser brings its own processes, its own cache and its own idea of what a video is.

Komado draws by itself, so it decides what is in memory, when a frame is drawn and when nothing is. Rust makes that bearable. The compiler refuses a program that uses memory after it is freed, or that lets two threads change the same thing at once. These are the mistakes that usually make such programs crash.

The price is honest too: every button, menu and text field had to be made.

## Two kinds of extensions, one doorway

Mihon and Aniyomi extensions are Android apps in Kotlin. Mangayomi and LNReader ones are JavaScript. Komado does not know the difference. The host answers the same questions for all of them, such as `search`, `chapters` and `pages`. See [The extension host](/docs/host).

## On Android

The same Rust is compiled into a library, and a thin app loads it. Three things differ. The window comes from a different backend. Video is played by Media3, which uses the phone's own decoders. And the extension host is not a second process but lives in the same app, since Android already has the machine that its code runs on.
