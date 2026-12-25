Komado is built by GitHub, not on the computers of those who write it. Push a branch, and machines with Linux, Windows and macOS build the app, open it and take pictures of it.

## Why not at home

A full build needs Rust, Java, the Android tools and three operating systems. Nobody has all of that in the same version. On GitHub, everybody does. The price is waiting a while for an answer.

## What happens after a push

| Step | Does |
| --- | --- |
| Check | Formatting, the linter, and the tests of single functions |
| Host | Builds the extension host with its own small Java |
| Desktop | Builds for Linux, Windows and macOS, packs each, and opens it |
| Try | Uses the real app with real extensions, on a screen that does not exist |
| Android | Builds and signs the APK |
| Emulator | Opens it on an Android phone made of software |

At the end you can download what was built, and dozens of screenshots.

## Tests that use the app like a person

A test of a function can pass while the button that calls it is off the screen. So most of Komado's tests open the program.

- **End to end.** A small website runs next to the app. Real extensions ask it for titles, chapters and videos, through the real host.
- **A party.** Two Komados join each other and have to fall into step.
- **An update.** The app is offered a newer version and has to replace itself.
- **An old library.** The last release fills a database. The new one opens it, and each row must be the same.
- **Speed.** A library of 2,000 titles, a video and a novel, with the time of each frame measured.
- **Pictures.** Every screen, at the size of a phone and of a desktop. A person looks at them.

<details><summary>A screen that does not exist</summary>

Servers have no monitor. **Xvfb** pretends to be one and keeps the picture in memory. A graphics card is missing as well, so Mesa's software driver plays Vulkan on the processor. The app does not notice either, it is only slower. A tool presses keys and moves the pointer, and another saves what the "monitor" shows.

</details>

<details><summary>Doors for testing</summary>

A few environment variables take the app straight to a place:

| Variable | Does |
| --- | --- |
| `KOMADO_OPEN=library` | Opens that page. `title:<id>` opens a title, `resume:<key>` goes on where you were |
| `KOMADO_SIZE=390x844` | The size of the window |
| `KOMADO_PARTY=start:<code>` | Starts a party. `join:<code>` joins one |
| `KOMADO_MEASURE=1` | Logs how long frames take |
| `KOMADO_ANILIST=<url>` | Asks another server instead of AniList |
| `KOMADO_RELEASES=<url>` | Looks for new versions there |

</details>

## Changing something

1. Fork the repository and make a branch.
2. Read [AGENTS.md](REPO/blob/main/AGENTS.md). It is short and has the rules, and the traps others fell into.
3. Format with `rustfmt`, which is the one thing that runs at home.
4. Push and open a pull request. Look at the screenshots.

Want it quicker? Start the workflow by hand with `quick`, and it only formats, lints and tests:

```sh
gh workflow run ci.yml --ref my-branch -f quick=true
```

## This site

It is in [`website/`](REPO/tree/main/website) and builds at home in under a second, with [Bun](https://bun.sh):

```sh
cd website
bun run dev
```

Pages are Markdown in `website/docs`. There is no framework: a script of 200 lines turns them into HTML, and stops if a link leads nowhere.
