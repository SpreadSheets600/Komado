Everything in Komado is made of squares, like a game from the early nineties. This site uses the same rules and mostly the same formulas, so what you see here is what they do.

## Waves made of three colours

The background is not a picture. For each little square, Komado works out how high the wave is at that place. High means more colour, low means less. There are only three colours and nothing in between. The soft look comes from **dithering**: where the height is halfway between two colours, half of the squares get one and half get the other.

Newspapers did the same with black dots. From far enough away, you see grey.

You can [change the size, the colours and the dithering](/#look) on the front page.

<details><summary>Where the height comes from</summary>

The start is **gradient noise**, the kind Ken Perlin invented. Imagine a grid with an arrow in every corner, pointing in a direction that looks random but is always the same for that corner. At any place, the four arrows around it are mixed. The result rises and falls gently, and never repeats visibly.

Take its absolute value and the valleys become sharp creases. Add the same thing three times and nine times as fine, at 30% and 9% of the strength, and you get folds:

```text
folds(x, y) = |n(x, y)| + 0.3 × |n(3x, 3y)| + 0.09 × |n(9x, 9y)|
```

Then the trick that makes it look like water. The folds are asked where to look for the folds:

```text
push   = folds(x − t, y − 0.6t)
height = (folds(x + push, y + push) − 0.12) / 0.42
```

This is called domain warping. `t` is time, moving at a fiftieth of its speed.

</details>

<details><summary>The table of 64</summary>

To decide which squares round up and which round down, Komado uses a **Bayer matrix**: an 8 by 8 table with the numbers from 0 to 63, spread out so that neighbours are as different as possible. Each square adds the number at its place to its height before it is cut to three levels.

The table does not have to be stored. Its entry at `(x, y)` is found by taking the bits of `x xor y` and of `y`, and weaving them together in reverse.

A random number instead of the table would also work, but would look like sand and flicker when the waves move.

</details>

<details><summary>What it costs</summary>

Squares are 3 pixels wide. The height is only worked out for every fourth one, and guessed in between. The picture is made on a background thread. When nobody touches anything, there is a new one five times a second. When you move the pointer, there are more than twenty, and the wave is pushed down around it. After 30 seconds without a touch, it stands still and costs nothing.

</details>

## One colour, from the cover

Open a title, and buttons, bars and waves take a colour from its cover. There is one colour at a time, on neutral ground. That way the artwork stays the loudest thing on the page.

<details><summary>How a cover votes</summary>

1. The cover is shrunk to 48 by 48 dots.
2. Each dot has a hue, which is a place on the colour wheel. The wheel is divided into 24 slices.
3. Each dot votes for its slice. Strong colours count for more, greys do not count at all.
4. The slice with most votes wins. Its dots are averaged, with their weights.

Hues cannot simply be averaged, because the wheel is round: halfway between 350° and 10° is 0°, not 180°. So each hue becomes a little arrow, the arrows are added up, and the direction of the sum is the answer.

A cover without colours gives a light grey.

</details>

<details><summary>How it stays readable</summary>

A cover may be nearly black, or bright yellow. The colour is moved until it can be read. Contrast is measured as the accessibility guidelines do it, and the lightness changes in small steps until text reaches 4.5 to 1. The waves are checked too: they get weaker until grey text on their strongest colour still passes.

A test goes through every hue on the wheel, on the dark, the light and the black ground, and fails if one of them does not make it.

</details>

## Corners made of steps

There are no circles and no smooth curves. A button's corner is cut in steps of three pixels. Covers arrive from behind squares that vanish one after the other. Large artwork dissolves into the waves below it, square by square.

<details><summary>Dissolving without a list</summary>

Which square goes first? Komado gives each one a number between 0 and 1, worked out from its place. When the picture is 30% there, all squares below 0.3 are gone. No list has to be kept, and it looks the same each time.

</details>

## The cat

Whatever takes long has the cat, which plays on an old console. It is 24 small drawings, and the script that draws them is [in the repository](REPO/blob/main/assets/mascot/draw.py). When Komado is left alone, the cat sleeps.

## Letters

**Jersey 20** for titles and numbers, because it is made of squares. **Bricolage Grotesque** for everything one reads. Novels have more to choose from, among them **Literata**, which was drawn for long reading.
