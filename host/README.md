# Extension host

Runs Mihon (manga) and Aniyomi (anime) extensions for Komado. It is
[SCANCORE](https://github.com/medium-gh/scancore)'s extension host, version 19,
as of the commit in `UPSTREAM`, without its CloudStream and Echo modules. The small
`CloudStream.kt` and `Echo.kt` hooks in `core/` stay so the shared files keep
matching upstream; nothing loads them here.

It also runs extensions that are one JavaScript file each, in QuickJS (`Scripts.kt`): Mangayomi's
(`Mangayomi.kt`) and LNReader's novel plugins (`Novels.kt`, with SCANCORE's runtime and bundled
libraries in `core/src/main/resources/novels`).

| Module | What |
| --- | --- |
| `api` | The extension API that extensions are compiled against |
| `compat` | Android API stand-ins for the JVM (Suwayomi's AndroidCompat) |
| `core` | The protocol: one JSON object per line, answered in any order |
| `desktop` | The helper process, bundled with a trimmed Java runtime (`:desktop:runtimeImage`) |
| `android` | The same host inside the Android app, called over JNI |
| `testext` | Test extensions that CI uses against `tests/site` |

## Keeping it current

This copy is Komado's own, and changes where Komado needs it to. What it follows is the API that
extensions are compiled against, and SCANCORE follows that too. Every Monday
`.github/workflows/host.yml` compares `UPSTREAM` with the last commit there that touched `host/`, and
opens an issue once there is a newer one. To bring it in:

1. In a clone of SCANCORE, `git diff $(cat <komado>/host/UPSTREAM) <new commit> -- host` shows what changed.
2. Take over what concerns `api`, `compat`, `core`, `desktop` and `android`, without comments (except in
   `compat`) and without CloudStream and Echo.
3. Write the new commit into `UPSTREAM`. CI runs real extensions of every kind through it.

Should SCANCORE stop, the same changes come from Mihon and Aniyomi, which define the API: `api`, and the
lists of versions in `ApkLoader.kt` and `AndroidLoader.kt`.

See `NOTICE.md` for the licences of the code inside.
