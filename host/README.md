# Extension host

Runs Mihon (manga) and Aniyomi (anime) extensions for Komado. It is
[SCANCORE](https://github.com/medium-gh/scancore)'s extension host, version 19
(commit 413126a), without its CloudStream and Echo modules. The small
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

See `NOTICE.md` for the licences of the code inside.
