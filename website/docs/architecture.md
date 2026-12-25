Think of a restaurant. The **window** is the dining room: it must always be calm, and nobody there cooks. The **core** is the kitchen, where the slow work happens. The **store** is the pantry, with everything written on labels. The **extension host** is a second kitchen next door with cooks who speak another language. Orders go through a hatch.

Most of what follows from this is one rule: **the dining room never waits for the kitchen.**

## The parts

```sketch
size 760 470
says The parts of Komado. One program in Rust holds the window, the core, the store, the pictures, the player, the party and the voice. The core talks to all of them. The extension host is a second program in Kotlin, and one line of JSON per message goes between it and the core.
frame 6 36 500 428 Komado, one program in Rust
frame 576 36 178 428 The extension host
box* window 160 60 190 72 Window | draws, takes keys
box core 176 206 158 72 Core | the kitchen
drum store 22 196 94 92 Store | SQLite
box pictures 370 60 124 72 Pictures | covers, pages
box player 26 366 136 72 Player | libmpv
box party 188 366 136 72 Party | iroh
box voice 350 366 136 72 Voice | sherpa-onnx
box host 592 206 146 72 Doorway | same questions
box others 592 366 146 72 Extensions | by other people
window <> core : what you did
core <> store
core > pictures
core > player
core > party
core > voice
core <> host
text 424 280 one line of JSON|per message
host <> others
```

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

```sketch
size 760 580
says What happens when you press an episode. If it is downloaded, the file on your disk goes to the player. If not, the source you chose is asked through the extension host, which gives an address, and that goes to the player. The player saves the place every five seconds.
oval you 10 30 150 80 You press | episode 4
choice have 226 10 208 120 Downloaded?
box file 566 34 176 72 A file | on your disk
box source 242 190 176 72 Your source | the one you chose
box host 242 310 176 72 Extension host | asks the site
box address 242 430 176 72 An address | and where you were
box* player 566 430 176 72 Player | a moving picture
drum store 20 412 140 96 Store | your place
you > have
have > file : yes
have > source : no
source > host
host > address
address > player
file > player
player > store -76 : every 5 seconds
```

The same as a conversation:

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

```sketch
size 760 330
says One thread draws and owns all pages. It hands jobs to a pool for files and network, to a pool for pictures and to the party, and gets the answers as messages. The sound callback only gets samples and never waits.
box* draw 110 20 540 76 The drawing thread | owns every page, never waits
box work 10 230 170 80 Blocking pool | files, network
box pictures 200 230 170 80 Picture pool | cores minus one
box party 390 230 170 80 Party | tokio, async
box sound 580 230 170 80 Sound | a callback
draw <> work : jobs
draw <> pictures : pictures
draw <> party : messages
draw > sound : samples
```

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

```sketch
size 760 300
says Kotlin extensions in an APK go through dex2jar, JavaScript extensions go through QuickJS. Both end at one doorway that answers search, chapters and pages, and behind it the core does not know the difference.
box kotlin 10 30 184 80 Kotlin APKs | Mihon, Aniyomi
box script 10 190 184 80 JavaScript | Mangayomi, LNReader
box dex 246 30 150 80 dex2jar | Android to Java
box quick 246 190 150 80 QuickJS | a small engine
box* door 452 90 156 120 One doorway | search | chapters | pages
box core 672 110 82 80 Core
kotlin > dex
script > quick
dex > door
quick > door
door <> core
```

Mihon and Aniyomi extensions are Android apps in Kotlin. Mangayomi and LNReader ones are JavaScript. Komado does not know the difference. The host answers the same questions for all of them, such as `search`, `chapters` and `pages`. See [The extension host](/docs/host).

## On Android

```sketch
size 760 400
says The same Rust runs on both. On a computer it draws with GPUI's own backends, plays with libmpv and starts the extension host as a second process. On Android it draws with a different backend, plays with Media3, and the extension host is in the same app.
frame 6 36 226 358 On a computer
frame 528 36 226 358 On Android
box* rust 286 160 188 100 The same Rust | pages, library,| party, search
box window 24 60 190 80 GPUI | Vulkan, Metal, DirectX
box mpv 24 170 190 80 libmpv
box second 24 280 190 80 Extension host | a second process
box mobile 546 60 190 80 gpui-mobile | another window
box media 546 170 190 80 Media3 | the phone's decoders
box same 546 280 190 80 Extension host | in the same app
rust > window
rust > mpv
rust > second
rust > mobile
rust > media
rust > same
```

The same Rust is compiled into a library, and a thin app loads it. Three things differ. The window comes from a different backend. Video is played by Media3, which uses the phone's own decoders. And the extension host is not a second process but lives in the same app, since Android already has the machine that its code runs on.
