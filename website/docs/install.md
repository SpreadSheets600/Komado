Pick your system, get one file, open it. There is nothing to sign up for.

| System | File | Needs |
| --- | --- | --- |
| Windows, 64-bit | [komado-windows-x64.zip](REPO/releases/latest/download/komado-windows-x64.zip) | Nothing else |
| Linux, 64-bit | [komado-linux-x64.tar.gz](REPO/releases/latest/download/komado-linux-x64.tar.gz) | Vulkan, and libmpv for video |
| macOS, Apple silicon | [komado-macos-arm64.zip](REPO/releases/latest/download/komado-macos-arm64.zip) | mpv for video |
| Android 9 or newer, 64-bit ARM | [komado-android-arm64.apk](REPO/releases/latest/download/komado-android-arm64.apk) | Nothing else |

## Windows

Unzip the file somewhere you can write to, such as your own folder, and open `komado.exe`. The program is not signed with a paid certificate, so SmartScreen asks once. Choose **More info**, then **Run anyway**.

## Linux

Unpack the archive and run `komado` in the folder. For video it looks for mpv's library, which the systems call by different names:

```sh
sudo apt install libmpv2
sudo dnf install mpv-libs
sudo pacman -S mpv
```

Reading, listening and everything else work without it. The window needs a graphics driver with Vulkan, which current Mesa and NVIDIA drivers have.

## macOS

Unzip it, move **Komado** where you keep your apps, then right-click it and choose **Open**. That is needed once, because the app is not notarised by Apple. For video:

```sh
brew install mpv
```

## Android and Android TV

Open the APK on the phone. Android asks whether the app you opened it with may install others: allow it, install, and take the permission back if you like. On a television, copy the file over or use any app that can open one from a link.

## When something is missing

**No picture, only a message about mpv.** The library is not installed, or is from another architecture. Install it as above and open Komado again.

**The window does not open on Linux.** Check that `vulkaninfo` finds a device. In a virtual machine there is often none.

**A source asks for a check.** Some sites want to see a browser first. Komado opens yours, waits until the site is content, and goes on. See [Security](/docs/security#what-about-the-browser-window).

## Later versions

Komado asks GitHub for a newer version shortly after it starts, and says so when there is one. **Update** opens the settings, where you see how far it is, and Komado opens again as the new version. You can turn the question off in the settings. How a program can replace itself while it runs is [a story of its own](/docs/updates).

## Taking it away again

Delete the folder you unpacked, or uninstall the app on Android. The library is kept in the folder where your system keeps data of apps: `%APPDATA%` on Windows, `~/.local/share` on Linux and `~/Library/Application Support` on macOS. Delete the Komado folder in there too if nothing should stay.
