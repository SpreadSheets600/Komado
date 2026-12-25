A chapter goes in as letters and comes out as sound, on your device, without the internet. On the way it is cut, translated, spoken and lined up.

## The four steps

```talk
Chapter > Sentences: cut where a person would take a breath
Sentences > Sounds: "though" becomes `ðˈoʊ`
Sounds > Waveform: a neural network speaks
Waveform > Speaker: with a pause that fits
```

**Sentences.** Cutting at every full stop is wrong: "Mr. Darcy" is one breath. Komado uses the Unicode rules for sentences and then splits what is longer than 260 letters. What stands between quotation marks can be spoken by a second voice.

**Sounds.** English is not written as it is spoken. *Though*, *tough* and *through* share letters and little else. So words are first turned into **phonemes**, signs for sounds. A dictionary knows most words. The words around it decide between two ways to say *read*. For names and invented words, a tiny network makes a guess.

**Waveform.** The network gets the phonemes and a voice, and answers with 24,000 or more numbers for each second: how far the membrane of the speaker should be moved out.

**Pauses.** After a comma it goes on quickly, after a paragraph it waits longer. The four pauses are 0.12, 0.45, 0.8 and 1.1 seconds. Without them, even a good voice sounds like someone reading a shopping list.

## Two voices to choose from

| | Kokoro | Supertonic 3 |
| --- | --- | --- |
| Size | About 360 MB | About 145 MB |
| Voices | 13 | 10 |
| Languages | English | 31 |
| Used by default on | Computers | Android |

They are downloaded when you first want them, and never without a press. Their addresses, sizes and SHA-256 fingerprints are written into Komado. If a file is off by one bit, it is not used.

<details><summary>What a neural network is doing here</summary>

It is a very long formula with millions of numbers in it that somebody found by training: they had it speak, compared the result with recordings, and nudged every number a tiny bit in the better direction, for days. Komado does none of that. It takes the finished numbers and works the formula out, forward, once per sentence.

The files are in the ONNX format, which describes such formulas in a way that many programs can read. `sherpa-onnx` works them out on the processor. A graphics card is not needed.

</details>

<details><summary>Staying ahead of the listener</summary>

Speaking a sentence takes a moment, so Komado prepares about 25 seconds in advance and then rests, to spare the battery. If you press another sentence, what was prepared is thrown away and it begins there.

Each piece of sound remembers which sentence it belongs to. That is how the right one is lit, and how the page follows. At the end of a chapter it takes the next one, whichever page of the app is open, and a sleep timer can stop it.

The speed goes from 0.8 to 1.75. The network itself speaks faster, instead of the sound being squeezed, so it stays natural.

</details>

## Why not a service

There are better voices on the internet. They would cost money for every chapter, would stop when the company does, and would know what you read at night. This one works on a plane.
