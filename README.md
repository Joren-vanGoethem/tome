<div align="center">

<img src="data/io.github.tome.Tome.svg" width="96" alt="Tome icon">

# Tome

**An audiobook player for Wayland, Hyprland and Android, written in Rust.**

![Tome showing a library and the player bar](docs/library.png)

</div>

## Features

- 📚 **Library** — point Tome at your audiobook folders; it groups files into
  books by album tag and reads covers, chapters, authors and readers.
- 🎧 **Formats** — mp3, m4a/m4b, flac, ogg, opus and wav, with chapters from
  m4b, ID3 and Vorbis tags.
- 🔖 **Remembers where you were** — per book, with its own playback speed
  (0.5–3.5×, pitch preserved).
- 🌙 **Sleep timer** — with fade-out, end-of-chapter mode and optional
  suspend or power-off.
- ✏️ **Fix metadata** — correct a book's author and reader in the app; rescans
  keep your changes and your files stay untouched.
- ⌨️ **Desktop friendly** — MPRIS for media keys, `playerctl` and waybar, a
  control CLI, and no sleep while a book plays.
- 📱 **Android too** — the same app on your phone, playing on with the screen
  off, with lock-screen, notification and headset controls.
- 🏠 **Network sharing** — your computer shares its library on the home
  network; your phone streams from it, or downloads books for the road.

Tome needs no GTK, GStreamer or GNOME services.

## Install on Linux

You need Rust 1.95 or later and the ALSA headers (`alsa-lib` on Arch Linux).

```sh
git clone https://github.com/Joren-vanGoethem/tome.git
cd tome
make            # build
make install    # installs to ~/.local
```

For a system-wide install, run `sudo make install PREFIX=/usr/local` after
`make`.

## Android

<img src="docs/android.png" width="280" align="right" alt="Tome on an Android phone">

Tome runs on Android 8.0 and later. Download `tome.apk` from the
[latest release](https://github.com/Joren-vanGoethem/tome/releases/latest)
and open it on your phone, allowing installs from your browser or file
manager when Android asks.

On first launch:

1. Allow Tome to read your audio files.
2. Tap **Select Folder** and pick the folder with your audiobooks, such as
   `Audiobooks` in your phone's storage.
3. Optional: tap **Allow Access to All Files** in the folder picker, so Tome
   also shows cover images stored next to your audio files.

The back gesture leaves Tome playing in the background. Tome keeps its library
in its own app storage and never changes your audio files.

To build the APK yourself, install the Android SDK with the NDK, a JDK 17 and
two Rust targets:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
export ANDROID_HOME=~/Android/Sdk      # wherever your SDK lives
make apk                               # target/android/tome.apk
make apk-install                       # install over adb
```

`make apk ANDROID_ABIS="arm64-v8a x86_64"` adds emulator support. The build
uses no Gradle; [`android/build.sh`](android/build.sh) lists every step.

<br clear="right">

## Share your library with your phone

Tome on Linux can share its library on your local network, and Tome on your
phone (or another computer) plays from it. No file sharing or mounting is
needed.

1. On the computer, open **Preferences**, turn on **Network Sharing**, and
   note the address and access key it shows.
2. On the phone, tap **Connect to a Computer…** on the welcome page or in
   **Preferences**. Pick your computer from the list, or type its address,
   then enter the access key.

Shared books stream with seeking and appear in your phone's library with their
covers. Tome syncs new and removed books, and your listening progress, when it
starts and when you return to it. Whichever device listened last wins, so you
can pause a book on the computer and continue it on the phone. While a shared
book plays, the phone also sends its progress every two minutes and on pause.

To listen away from home, open a book's menu and turn on **Available
Offline**. Tome downloads the book to the phone and plays the download when the
computer can't be reached.

To share without keeping the window open, run `tome serve`, for example from a
systemd user service:

```ini
# ~/.config/systemd/user/tome-share.service
[Unit]
Description=Share the Tome library on the local network

[Service]
ExecStart=%h/.local/bin/tome serve

[Install]
WantedBy=default.target
```

```sh
systemctl --user enable --now tome-share
```

If your computer runs a firewall, allow TCP port 7878 (streaming) and UDP port
7879 (finding the computer). Anyone on your network who knows the access key
can listen; **New Access Key** in Preferences locks out every device that uses
the old key.

## Control it from anywhere

```sh
tome                       # open the window, or raise the running one
tome play-pause            # also: play, pause, stop
tome next-chapter          # also: previous-chapter
tome seek 30               # relative; negative values rewind
tome speed 1.25            # 0.5–3.5, in 0.05 steps
tome status                # Playing<TAB>book<TAB>chapter<TAB>position/length
tome serve                 # share the library without opening the window
```

## Hyprland

The window class is `io.github.tome.Tome` and the MPRIS player name is `tome`.
Ready-made snippets live in [`data/hyprland.lua`](data/hyprland.lua) and
[`data/hyprland.conf`](data/hyprland.conf):

```lua
local tome = os.getenv("HOME") .. "/.local/bin/tome"

hl.window_rule({
    name   = "tome-float",
    match  = { class = "^io\\.github\\.tome\\.Tome$" },
    float  = true,
    size   = "1100 700",
    center = true,
})
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd(tome .. " play-pause"), { locked = true })
hl.bind("XF86AudioNext", hl.dsp.exec_cmd(tome .. " next-chapter"), { locked = true })
```

Hyprland often starts without `~/.local/bin` on `PATH`, so the snippets and
the installed desktop file call Tome by its full path.

## Where Tome keeps its data

| What | Where |
| --- | --- |
| Library | `~/.local/share/tome/tome.db` |
| Settings | `~/.config/tome/settings.json` |
| Covers and offline copies | `~/.cache/tome/` |

On Android, all three live in Tome's private app storage.

## License

[GPL-3.0-or-later](LICENSE)
