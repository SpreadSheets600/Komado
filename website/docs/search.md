There are two kinds of search in Komado. One forgives your typing. The other understands what you mean. They have nothing in common but the box you type in.

## Finding a title you cannot spell

Type `frierne` and *Frieren* comes up. [Try it](/#find).

First, everything is made equal. Big letters become small, `é` becomes `e`, and signs disappear. Then each word you typed looks for a partner among the words of a title. A whole word counts more than the beginning of one, and that counts more than something in the middle.

Only when *nothing* fits are mistakes allowed. The number of slips between two words is how many letters you have to add, remove, change or swap to get from one to the other. `frierne` to `frieren` is one: two neighbours swapped.

| Length of the word | Slips allowed |
| --- | --- |
| Up to 3 letters | None |
| 4 to 7 | 1 |
| 8 or more | 2 |

Short words get none, because one slip turns *cat* into *hat*.

<details><summary>Scores</summary>

There are two ways to earn points, and the better one counts. The first looks at everything you typed at once:

| All of it is | Points |
| --- | --- |
| The whole title | 100 |
| The beginning of the title | 60 |
| Somewhere in the title | 20 |

The second goes word by word, and takes the average. If one of your words finds nothing, this way gives nothing.

| One word is | Points |
| --- | --- |
| A whole word of the title | 28 |
| The beginning of one | 24 |
| Inside of one | 16 |
| The beginning of a word that goes with the title, such as a genre | 12 |
| A word of the title, with slips | 8 |

The count of slips is the **Damerau-Levenshtein distance**. It is worked out in a small table with one row per letter of one word and one column per letter of the other. Each cell asks its three neighbours for the cheapest way to get there, and a fourth for swaps.

Making letters equal uses Unicode's NFD form, which stores `é` as `e` and an accent. Then the accents are dropped.

</details>

The search in these pages is the same code. The [app's version](REPO/blob/main/src/read/search.rs) is in Rust, this [site's](REPO/blob/main/website/src/search.ts) in TypeScript, and both have to pass the same examples.

## Finding a scene you half remember

You remember that two people finally met, but not a single word of it. Searching for `they finally meet` finds nothing with those words. Searching by meaning does.

A small model turns every passage into a list of 256 numbers. Passages with a similar meaning get similar numbers. Think of a map on which "ship", "harbour" and "sailor" lie close to each other, and "recipe" is far away, only that this map has 256 directions instead of two. Your question gets a place on the same map, and the nearest passages are the answer.

<details><summary>How the numbers are made</summary>

The model is **potion-base-8M**, 30 MB in size. It is a *static* model, the simplest kind there is:

1. The text is cut into word pieces. *Unhappiness* could become `un`, `happiness`.
2. Each piece has 256 numbers in a table.
3. The rows of all pieces are added up.
4. The sum is scaled to length 1.

That is the whole calculation. There is no network to run, so it is light enough for a phone. The knowledge is in the table, which was distilled from a much larger model.

Closeness is the **cosine** of the angle between two such lists. For lists of length 1, that is multiplying them number by number and adding up. Komado shows the ten best above 0.2.

The price: word order is lost. "The dog bit the man" and "the man bit the dog" are the same place on the map. For finding a scene, that is good enough.

</details>

The model is downloaded once, when you first use it, and checked against its fingerprint. What you search for stays on your device.
