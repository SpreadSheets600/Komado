Every word that needs explaining, in one or two plain sentences.

## About the app

**Source.** A place where titles can be opened, such as MangaDex.

**Extension.** A small program that teaches Komado to ask one source.

**Repository.** A list of extensions at an address. Programmers also use the word for the folder with a project's code.

**Host.** Two things here. In a party, the person who started it. Otherwise the *extension host*, the program that runs extensions.

**Filler.** An episode that was not in the original story.

## About programs

**Process.** A running program with its own memory. If one crashes, others go on.

**Thread.** One of several things that a program does at the same time.

**Library.** Code that others wrote for programs to use. Rust calls it a **crate**.

**Compiler.** Turns what people write into what a processor understands, and in Rust's case refuses a lot of mistakes.

**API.** The questions one program allows others to ask.

**JSON.** A way to write data as text: `{"title": "Sintel", "year": 2010}`.

**Protocol.** What two programs agreed on about how they talk.

**Cache.** Things kept close by because they will probably be needed again. It can be thrown away without harm.

**Database.** A file, or a program, that keeps data in tables and does not lose half of a change.

**Rendering.** Turning a description into a picture.

**Frame.** One picture of a moving screen.

**GPU.** The graphics card. It does simple things to millions of dots at once.

**CI.** A machine that builds and tests each change by itself.

## About networks

**Server.** A computer that answers others.

**Latency.** How long something is on its way.

**Peer to peer.** Two devices that talk directly, without a server that hears it.

**Router.** The box that connects your home to the internet. From outside, only it can be seen.

**Hole punching.** A way for two devices behind routers to reach each other: both knock at the same moment.

**Relay.** A server that passes on packets when that fails. It sees that something is passed on, and not what.

**QUIC.** A modern way to send data over the internet, always encrypted.

**TLS.** The encryption behind the lock in your browser.

**HLS.** A video in many small pieces, with a list of them.

**Rate limit.** How often you may ask before a server says no.

## About secrets

**Encryption.** Making data unreadable for all who do not have the key.

**Hash.** A fingerprint of data. The same data gives the same hash, and nobody can get from the hash back to the data. **SHA-256** is one.

**Salt.** Random bytes added before hashing, so that two people with the same password do not have the same hash.

**Argon2.** A hash that is slow on purpose, to make guessing expensive.

**Signature.** Proof that somebody with a certain key approved exactly this file.

**Token.** A long random text that proves who you are, like a cloakroom ticket.

## About sound and pictures

**Codec.** A way to make sound or video small, and to unpack it again. **Opus** is one for sound.

**Jitter buffer.** A few packets kept back, so that sound goes on evenly when they arrive unevenly.

**Keyframe.** A picture in a video that is stored whole. Those after it only say what changed.

**Dithering.** Mixing dots of few colours so that they look like more.

**Noise.** Randomness that is smooth: neighbours are similar. Clouds and waves are made of it.

## About models

**Model.** A formula with many numbers, which were found by training on examples.

**Embedding.** A list of numbers that stands for the meaning of a text. Similar meanings have similar numbers.

**Phoneme.** A sound that makes a difference between two words.

**ONNX.** A file format for models that many programs can read.
