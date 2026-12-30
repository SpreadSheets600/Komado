Three problems have to be solved for two people to watch together over the internet. They have to **find** each other, nobody else may **listen**, and their players have to stay **in step** although every clock and every connection is a little different.

## A code that is a key

You read `7KQ2-M9XT` to a friend, and they are in. No server was asked who you are.

The trick: the code is not the name of a room on somebody's computer. It is the seed of a key. Both devices do the same long calculation with it and come to the same result. One half of the result is the host's **address**. The other half is a **password** for the door.

```sketch
size 760 330
says Host and guest both turn the same code into the same 64 bytes with Argon2id. The first half is the address the host can be found under, the second half is the password for the door.
oval host 6 14 116 72 Host
oval guest 6 240 116 72 Guest
box* code 226 122 146 80 7KQ2-M9XT | read out loud
box argon 422 122 140 80 Argon2id | slow on purpose
box address 618 40 134 80 32 bytes | the address
box token 618 210 134 80 32 bytes | the password
host > code : makes it
guest > code : types it
code > argon
argon > address
argon > token
```

```talk
Host > Itself: a random code, `7KQ2-M9XT`
Host > Itself: Argon2id makes 64 bytes of it
Host > Network: whoever looks for this public key finds me
Guest > Itself: the same code, the same 64 bytes
Guest > Host: found you, here is the password
Host > Guest: welcome, you are Fox
```

Somebody who guesses codes has to do the long calculation for each guess, and needs a party to be open under it.

<details><summary>The numbers</summary>

- 8 characters from an alphabet of 32 make 32⁸ codes, about 1.1 trillion, or 40 bits. The alphabet leaves out letters that look like digits.
- **Argon2id** turns the code into 64 bytes. It is set to 32 MB of memory and three passes. The memory is the point: a graphics card can count very fast, but cannot give 32 MB to each of thousands of attempts at once.
- Bytes 1 to 32 are the host's secret key. Its public half is the address in the network. Bytes 33 to 64 are the token that a guest shows.
- The salt is a fixed text, `komado party 1`. Usually a salt has to be random, but host and guest have nothing else in common that they could agree on.

40 bits would be too few for something that lasts. A party lasts an evening, and a code cannot be tried without trying it on the network. Even so, whoever has the code can compute the host's key. The code *is* the secret, so share it only with those you want there.

</details>

## Finding each other

At home, your device has no address of its own on the internet. Your router has one, and lets nothing in that was not asked for. If both routers wait for the other to begin, nobody ever does.

**iroh** solves this. Both sides knock at the same time, told by a helper when to do so. Each router thinks its own side started, and lets the answer through. That is called hole punching. Where it fails, a **relay** passes packets on. It cannot read them, because they are encrypted between the two devices.

```sketch
size 760 300
says The host and the guest each sit behind a router. Both knock at the same time, and the direct way opens. If it does not, a relay passes on packets that it cannot read.
box host 10 180 120 80 Host
box left 190 180 110 80 Router
box right 460 180 110 80 Router
box guest 630 180 120 80 Guest
box relay 300 20 160 80 Relay | cannot read it
host <> left
left <> right
right <> guest
left <> relay -20
relay <> right -20
text 380 270 both knock at once
text 212 104 if that fails
```

<details><summary>QUIC, in a paragraph</summary>

QUIC is what modern web pages travel over. It has TLS 1.3 encryption built in, and it carries many independent streams in one connection. If a packet of the video is lost, a chat message does not have to wait for it. It can also send packets that are *not* repeated when lost. That is right for a voice: 20 milliseconds that arrive late are worth nothing. Both sides name the protocol they speak, `komado/party/3`, so versions that do not understand each other part at once.

</details>

## In step

Try it yourself on the [front page](/#together).

**First, the clocks.** Your computer and mine do not agree on what time it is. So the guest asks "what time is it?" and measures how long the answer takes. If it took 80 milliseconds, the answer is about 40 old. Out of ten such questions, the one with the fastest answer is believed, because it had the least time to go wrong. NTP, which sets the clocks of most computers, works the same way.

**Then, the scene.** The host does not say "play!" but "at your 20:15:03.200, we are at 12:40.000, at normal speed". That sentence remains true even if it arrives late.

**Last, the correction.** The guest compares where it is with where it should be.

| Apart by | What happens |
| --- | --- |
| Less than 0.03 s | Nothing |
| Up to 1 s | Plays up to 8% faster or slower |
| More than 1 s | Jumps |

Speed is changed without changing the pitch, and 8% goes unnoticed by nearly everyone. A jump is always noticed, so it comes last.

<details><summary>Why it does not wobble</summary>

A controller that reacts to every measurement shakes. Four things keep it calm:

- The measured distance is smoothed: 85% of the old value and 15% of the new.
- The speed changes at most four times a second.
- The threshold has two edges. Correction begins at 0.03 s and ends only at 0.01 s. With a single edge it would switch on and off around it.
- After a jump, it waits 2.5 seconds before it may jump again, since loading takes time.

It also lands a quarter of a second ahead when it jumps, because starting takes about that long.

The site has the same code in [TypeScript](REPO/blob/main/website/src/pace.ts), and the app in [Rust](REPO/blob/main/src/party/pace.rs).

</details>

**And if someone stalls?** The host hears it. After 1.5 seconds it holds the scene for all until they are back, but never longer than 15 seconds. Who is not on the video does not count, and who comes back counts again once their player has run well for 3 seconds. So their catching up disturbs nobody.

## Who decides

The host does. A guest who presses pause asks for it, the host does it, and tells everybody. So all see the same order of events, even if two people press at once. A guest's own player reacts immediately and does not wait for the answer.

Reading works the same way: whoever turns the page turns it for everybody who follows. To check who said something without taking the others along, hold **Peek** in the bar, or `R` on a keyboard. You go back a page, and letting go brings you to where the others are by then. While you hold it you can go further back: with the arrows or the wheel, or by sliding the finger down.

<details><summary>What a message looks like</summary>

Four bytes say how long it is, then follows JSON, at most 256 KB. A guest can say:

| Message | Means |
| --- | --- |
| `Hello` | Here is the token, and who I was before I lost the connection |
| `Ping` | What time is it? |
| `Did` | I pressed play, pause, seek, speed, next or previous |
| `Ready` | I can play now, or I cannot |
| `Say` | A line for the chat |
| `At` | I am at this place in the chapter |

Everything is checked before it is used. A position must be a real number and not below zero. A speed must be between 0.25 and 4. A line has at most 600 characters. Without the right `Hello`, nothing else is heard.

A ping goes out every 1.5 seconds, and after 12 seconds of silence the other side is taken for gone. Then the guest tries again every 0.7 seconds, and gets its old animal back.

</details>

## The video goes along

Guests do not need the source. The host **lends** what is open: the video, the pages or the text. A guest's player opens an address on its own device, and what it asks for there is fetched from the host. A piece of a stream that several guests ask for is fetched from the source once, and then passed to each of them.

<details><summary>What a guest can ask for, and what not</summary>

The guest's Komado opens a door at `127.0.0.1`, with a random port and a random path of 12 bytes, so that no other program on that device can guess it.

The host gives each thing it lends a short name, such as `3.ts`. Only those names can be asked for. There is no path and no address in a request, so there is nothing to escape from. Playlists are rewritten so that they contain only such names. Login headers for a source stay with the host.

</details>

## Voices

Every 20 milliseconds, the microphone's sound is cleaned, compressed and sent. **Opus** is the codec, which most calls on the internet use. At 48 kbit/s, seven friends need less than a small video.

Packets do not arrive evenly, so a few are collected before they are played: 3 when the line is calm, up to 9 when it is not. This is a jitter buffer. A lost packet can be guessed from the next one, since each carries a rough copy of the one before.

Echo, noise and loudness are handled by `sonora`, a Rust version of what browsers use for calls. When you are silent, nothing is sent.
