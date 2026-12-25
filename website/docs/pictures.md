A page of covers is a page of large files. Komado has to show hundreds of them while you scroll, on a phone too, and must not eat all the memory. The way out is to be picky: load what is seen, at the size it is seen, and forget what is not.

## How the window is drawn

The graphics card is very good at one thing: drawing many simple shapes at once. **GPUI** describes a page as such shapes: rectangles, letters, pictures. When something changes, the page is described anew and the card draws it. If nothing changes, nothing is drawn.

GPUI was made for the code editor Zed. On Linux it speaks Vulkan, on macOS Metal and on Windows DirectX 11.

<details><summary>From a state to a frame</summary>

A page in Komado is a Rust struct with its state. Its `render` method returns a tree of elements. GPUI works out sizes and places with flexbox, the same rules that web pages use, and turns the tree into a flat list of shapes, sorted by kind. Letters are drawn once into a large texture and copied from there.

A tree is only made for pages that said they have changed. That is why "not drawn for a while" does not mean "not on the screen", a trap that has cost this project an evening.

</details>

## The life of a cover

```sketch
size 760 330
says A cover is looked for in memory first, then on the disk, and only then downloaded. A download is kept on the disk. From the disk it is shrunk to the size it will have, kept in memory and shown.
choice memory 10 20 180 110 In memory?
choice disk 270 20 180 110 On the disk?
box load 550 35 190 80 Download | and keep it
box shrink 265 220 190 80 Decode, shrink | to the size it has
box* shown 15 220 170 80 Shown | from behind squares
memory > disk : no
disk > load : no
memory > shown : yes
disk > shrink : yes
load > shrink
shrink > shown
```

1. A cover comes near the edge of the screen. Its place shows a plain colour.
2. Is it in memory? Then it is shown.
3. Is it on the disk? Then it is read from there.
4. Otherwise it is downloaded and kept on the disk.
5. It is decoded and shrunk to the size it will have.
6. It arrives from behind squares.

A cover of 2000 by 3000 dots needs 24 MB in memory once it is unpacked, no matter how small its file is. Shown at 200 by 300, it needs a quarter of one. That is the largest saving in the whole app.

<details><summary>The budgets</summary>

| What | Limit |
| --- | --- |
| Artwork in memory | 48 MB |
| Pages of manga in memory | 96 MB, on Android 80 |
| One download | 48 MB |
| Pictures on the disk | 1 GB, can be changed |

When a budget is full, the pictures that were not drawn for longest go first, until a quarter of it is free. Freeing a quarter at once avoids doing it again for each new picture.

</details>

<details><summary>Who is served first</summary>

You scroll quickly through 500 covers. If they were decoded in order, you would wait for 480 you have long passed. So what is on the screen is a **stack**: the newest request is served first. What is fetched ahead, such as the next pages of a chapter, is a **queue**: the oldest first, because that is the order you will read in. The stack always goes before the queue.

</details>

<details><summary>Names on the disk</summary>

The file of a picture is named after the first 16 bytes of the SHA-256 of where it came from. The same address always leads to the same name, so there is no list to keep. While it arrives, its name ends in `.part`. Renaming it is the last step, so a half picture can never be found.

</details>

<details><summary>Pages that are a kilometre tall</summary>

Comics that are read as a strip can come as one picture of 800 by 20,000 dots. Graphics cards refuse textures beyond a certain size. Such a page is cut into pieces 2048 dots high that are drawn below each other without a seam.

</details>

## When you go away

After a while without a touch, pictures that are not on the screen are let go. Then Komado asks the system's memory manager to really give the pages back, which on Linux it would otherwise keep for later. Come back, and everything visible is still there.
