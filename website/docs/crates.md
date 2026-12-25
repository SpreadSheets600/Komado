A **crate** is what Rust calls a library: code that somebody else wrote, tested and shares. Komado names about forty of them, and those bring others along. Here is what each one does, first in one plain sentence, then in more depth for the ones with a good story.

The full list with versions is in [Cargo.toml](REPO/blob/main/Cargo.toml).

## Drawing

**gpui** draws the window. You describe a page, and it has the graphics card paint it.

<details><summary>How gpui works</summary>

It mixes two styles that usually exclude each other. *Retained*: your state lives on between frames, in objects called entities. *Immediate*: the page is described from scratch each time it changes, as a tree of boxes. The first makes it easy to remember things, the second makes it easy to show them correctly.

Layout follows flexbox, and the method names follow Tailwind, so `div().flex().gap_2()` does what a web developer expects. For the card, everything becomes a few kinds of shapes that are drawn in large batches.

Changes are announced with `cx.notify()`. Forget it, and the screen keeps showing the past. Its version is fixed with `=0.3.0`, since it still changes often.

</details>

**gpui_platform** opens the window on Linux, Windows and macOS. **gpui-mobile** does the same on Android.

**image** opens JPEG, PNG, WebP and GIF, and makes them smaller.

**ttf-parser** looks into font files. Komado asks it what a font is called.

**smallvec** is a list that lives inside its owner while it is short, so that the memory manager is not asked for three elements.

## Network

**ureq** asks for web pages and files. It is a small client that simply waits for the answer.

<details><summary>Why not the famous async one</summary>

The usual choice, `reqwest`, can keep thousands of requests open on a few threads. Komado has perhaps a dozen, and a thread for each costs next to nothing. In return, the code reads from top to bottom, builds faster and is easier to follow when it fails.

</details>

**url** takes addresses apart correctly. Doing that by hand is how many security holes began.

**iroh** connects two devices directly, by public key instead of by address.

<details><summary>How iroh works</summary>

An address such as `203.0.113.7` changes when you move from Wi-Fi to mobile data. A key does not. iroh lets you dial a key, and finds out by itself where that key currently is.

To do so, each side announces under its key where it can be reached. Both connect to a relay first, so that they can talk at once. Then they compare the addresses they see for themselves and send packets to each other at the same moment, until one gets through both routers. From then on, the relay is not needed. All of it is QUIC, encrypted with TLS 1.3, and the key you dialled proves that the right one answered.

</details>

**tokio** lets one thread wait for hundreds of things at once. Only parties need that.

**futures** and **blocking** are for waiting in the rest of the app. `blocking` moves slow work to threads made for it, and gives you something to wait on.

**bytes** passes pieces of data around without copying them.

## Data

**rusqlite** speaks to SQLite, the database. With `bundled`, SQLite itself is compiled in, so it is the same version everywhere.

**serde** and **serde_json** turn Rust values into text and back.

<details><summary>How serde works</summary>

You write `#[derive(Deserialize)]` above a struct. While compiling, serde looks at its fields and writes a function that reads exactly this struct from JSON. Nothing is looked up while the program runs, which is why it is fast. A wrong type in the data is an error at the border, and not a surprise three functions later.

</details>

**flate2** packs and unpacks in the gzip and ZIP way. **base64** writes bytes as letters that survive in a link.

**directories** knows where each system wants an app to keep its files.

## Secrets

**argon2** makes a key from a party's code, slowly and with much memory, so that guessing is expensive.

**sha2** makes fingerprints. The same file always has the same one, and changing one bit changes all of it.

**getrandom** asks the system for random numbers that nobody can predict.

<details><summary>Two kinds of slow</summary>

SHA-256 is made to be fast. That is right for checking a download and wrong for a short secret, because an attacker is fast too. Argon2 is made to be slow, and to need memory. Memory is what makes special hardware expensive: you can put thousands of calculators on a chip, but not thousands times 32 MB.

</details>

## Sound

**cpal** gets sound from the microphone and to the speakers.

**opus** makes a voice small enough to send, by keeping what ears notice.

**sonora** removes echo and noise and evens out the loudness. It is a Rust version of the part of WebRTC that calls in a browser use.

<details><summary>How echo is removed</summary>

Your speakers play your friend's voice, and your microphone hears it. Sent back, your friend would hear themselves. The program knows what it just played, though. It constantly estimates how the room changes that sound, by how much it is delayed and dulled, subtracts the estimate from the microphone's signal, and learns from what is left over.

</details>

**sherpa-onnx** runs the voices that read novels. It brings the ONNX Runtime, which works out neural networks on the processor.

**loqui-g2p** turns English words into signs for sounds, which the voice Kokoro needs.

## Text

**unicode-normalization** takes letters and their accents apart, so that *Pokémon* is found by typing *pokemon*.

**unicode-segmentation** knows where words and sentences end, in more languages than English.

## The computer around it

**libloading** opens a library while the program runs. That is how mpv can be missing without Komado failing to start.

**souvlaki** tells the system what is playing, and hears the media keys on your keyboard.

**gilrs** reads game controllers.

**raw-window-handle** (Windows) and **libc** (Linux) are for the few places where Komado has to ask the system directly.

**winresource** puts the icon into `komado.exe`.

## Android

**android-activity** starts Rust inside an app. **jni** lets Rust and Java call each other. **android_logger** writes to the log that Android has.

## Seeing what goes wrong

**anyhow** carries errors, and lets each step add what it was trying to do. The message then reads "Could not open the chapter: the source did not answer" and not "error 7".

**log** and **env_logger** write down what happens. `RUST_LOG` says how much of it.

## What is not a crate

| Library | Does | Comes as |
| --- | --- | --- |
| mpv | Plays video on computers | Installed on Linux and macOS, included on Windows |
| Media3 | Plays video on Android | Part of the app |
| QuickJS | Runs JavaScript extensions | Part of the extension host |
| dex2jar, apksig | Read Android apps, check their signatures | Part of the extension host |
| Kokoro, Supertonic, potion | The voices, and the search by meaning | Downloaded when you want them |

## What it is not using

No browser engine, no analytics, no advertising and no crash reporter. What was small enough was written here instead of added: the ZIP reader for comics, the waves, the text field, and the comparison of titles.
