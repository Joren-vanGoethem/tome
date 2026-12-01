<div align="center">

<img src="data/io.github.tome.Tome.svg" width="96" alt="Tome icon">

# Tome

**An audiobook player for Wayland and Hyprland, written in Rust.**

![Tome showing a library and the player bar](docs/screenshot.png)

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

Tome needs no GTK, GStreamer or GNOME services.

## Install

You need Rust 1.95 or later and the ALSA headers (`alsa-lib` on Arch Linux).

```sh
git clone https://github.com/Joren-vanGoethem/tome.git
cd tome
make            # build
make install    # installs to ~/.local
```

For a system-wide install, run `sudo make install PREFIX=/usr/local` after
`make`.

## Control it from anywhere

```sh
tome                       # open the window, or raise the running one
tome play-pause            # also: play, pause, stop
tome next-chapter          # also: previous-chapter
tome seek 30               # relative; negative values rewind
tome speed 1.25            # 0.5–3.5, in 0.05 steps
tome status                # Playing<TAB>book<TAB>chapter<TAB>position/length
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

## License

[GPL-3.0-or-later](LICENSE)
