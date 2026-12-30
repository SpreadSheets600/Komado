Between "play episode 4" and a moving picture lie three questions. Who has it? Which of the offers is best? How does it get onto the screen?

## From an episode to an address

```sketch
size 760 330
says An episode has several servers. Komado asks the best one first, and the next one if it has nothing or is slow. From its videos it picks the quality you want, and gives the address to mpv, which hands finished pictures to the window.
box episode 10 125 116 80 Episode 4
box first 216 10 150 64 Server 1 | your language
box second 216 133 150 64 Server 2
box third 216 256 150 64 Server 3
box* pick 434 10 146 64 1080p | what you want
box mpv 434 190 146 80 mpv | decodes
box window 642 190 110 80 Window | draws
episode > first : first
first > second : slow?
second > third : slow?
first > pick
pick > mpv : its address
mpv > window
```

A source rarely gives you a video. It gives a list of **servers**, and each server has the video in several sizes. Komado sorts the servers by the language and the kind you like and asks the first one. If that has nothing, or says nothing for a second and a half, it asks the next of the same kind as well, and the first good answer wins. A slow server with subtitles never turns into a dubbed one that way. From the videos it gets, it picks the quality you want.

Only addresses are raced, which are a few kilobytes. The video itself comes from one server at a time, so being quick does not cost you data.

## When a video gets stuck

If a video cannot load, or stands still for six seconds, Komado looks for another server that has it in the same language and goes on there from the same place. If there is none, it takes the next video of this server. If the first one moves again in the meantime, it stays. It does this at most twice per episode, not in a party, and not once you have picked a server or a quality yourself.

Only addresses with `http` or `https` are accepted from a source. An extension cannot make the player open a file on your disk.

## The player

Decoding video is a science of its own, so Komado leaves it to **mpv**, a player that has been good at it for many years. On Android it is **Media3**, which uses the phone's decoders and saves the battery.

mpv does not open a window here. It hands over finished pictures, and Komado draws them like any other picture, with its controls on top. That is why subtitles, menus and the waves can lie over a video without tricks.

<details><summary>How mpv is tamed</summary>

- It is loaded while Komado runs, with `libloading`. If the library is missing, only video is missing.
- It is not told to read your own mpv configuration or scripts, and `ytdl` is off. An address from a source can then never start another program.
- Headers for a video, such as the referring page, come from the extension. If one has a line break in it, it is refused. Otherwise it could smuggle a second header in.
- Decoding is done by the graphics card where possible, and the picture copied back. Pictures are at most 1440 lines high.
- It keeps at most 48 MB of video ahead and 8 MB behind.

</details>

<details><summary>What HLS is, and why seeking is hard</summary>

Most streams are not one file but a **playlist**: a text with the addresses of hundreds of pieces, a few seconds each. It is called HLS. The player gets one piece after the other and can change to a smaller size in between.

A video is stored as a few complete pictures, called keyframes, and between them only what changed. To show the picture at 12:40, a player has to start at the keyframe before it. With some versions of FFmpeg, the library mpv uses, a jump inside HLS lands on the keyframe *after* it. In a party that would throw a guest seconds ahead, so Komado notices it and jumps from further back.

</details>

## Skipping the opening

AniSkip is a public collection where people note when openings and endings begin and end. Komado sends the number of the anime and of the episode, and gets the times. They are kept for seven days. Times noted for a cut that is more than fifteen seconds longer or shorter are left out, because they would land somewhere else. If nothing is known, the button does not appear.

## The picture over the seek bar

Point at the bar, and a second mpv wakes up: quiet, small and with the same address. It has no sound, takes the smallest size there is, and lands on the nearest complete picture, because close enough and at once is better than exact and late. It exists only after you point there for the first time, and goes with the video.

## Subtitles

Subtitles may be part of the video or a file of their own. They can have any of the fonts that come with Komado, a size, a colour and an edge, and the settings show them on a picture while you choose. For the player on each platform, the same choice is translated into what it understands.

## Ready before you are

When you open a title, Komado asks for the servers of the episode you would go on with. In the last two minutes of an episode, it asks for those of the next one. If you wait a moment before you press play, or let it run on, the address is already there. Such an answer is kept for ten minutes, because the addresses that sources give often expire.

## Remembering

While it plays, the place is written to the database every five seconds. Close the window, pull the plug, and the title still knows where you were.
