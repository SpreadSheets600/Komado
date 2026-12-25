A program cannot easily overwrite itself while it runs. Komado gets the new version, tests it, moves the old one aside, and can go back.

## What happens when you press "Update"

1. Komado asks GitHub for the newest release of its own repository.
2. It downloads the file for your system.
3. It checks that size and fingerprint are exactly what the release says.
4. It unpacks the file next to the running program.
5. It starts the new program once, only to ask for its version. If it cannot even answer that, nothing is changed.
6. The old files are moved aside and the new ones take their place.
7. Komado starts again as the new version, and clears up.

If any move fails, everything already moved goes back.

```talk
Komado > GitHub: what is your latest release?
GitHub > Komado: `1.0.1`, this file, this size, this `sha256`
Komado > Disk: unpack into `.renew/1.0.1/new`
Komado > New version: `komado --version`
New version > Komado: `1.0.1`
Komado > Disk: old files aside, new files in
Komado > New version: `komado --renewed`
```

## Why moving, and not writing

Copying a file takes time, and if the power goes in the middle you have half a program. *Renaming* a file within one disk is a single step for the system: it happened, or it did not. So everything slow is done first, off to the side, and the part that matters is a handful of renames.

Windows does not let you delete a program that is running, but it does let you rename it. That is why the same plan works there.

<details><summary>What is asked, checked and refused</summary>

- The question goes to `api.github.com/repos/…/releases/latest`, four seconds after the start, so that it does not slow down opening. It can be turned off.
- Only a version that is really higher counts, so an old release cannot be offered as an update.
- A release without a SHA-256 digest is not taken.
- The download is compared with that digest before anything is unpacked.

What this proves is that the file is the one GitHub has. Whoever can publish releases of the project could publish a bad one: the digest protects the way, not the origin.

</details>

## On Android

Android does not let an app replace itself. Komado downloads and checks the APK in the same way and then hands it to the system's installer, which asks you. Android itself makes sure that the new version is signed with the same key as the old one, and refuses it otherwise.

## Tested by doing it

For every change, a machine on each platform opens Komado, offers it a newer version from a small local server and lets it renew itself. A second test fills the library with the release before, opens it with the new one, and fails if a single row differs. See [Building and testing](/docs/building).
