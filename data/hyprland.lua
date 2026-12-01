-- Tome on Hyprland with the Lua config (window rule tested on 0.57.2).
-- Copy this into ~/.config/hypr/user.lua or a file under user.d/, then run
-- `hyprctl reload`. data/hyprland.conf holds the same rules for the classic
-- hyprlang config.

-- Hyprland starts without ~/.local/bin on PATH, so name the binary in full.
local tome = os.getenv("HOME") .. "/.local/bin/tome"

-- Float Tome at a comfortable size (delete this rule to tile it).
hl.window_rule({
    name   = "tome-float",
    match  = { class = "^io\\.github\\.tome\\.Tome$" },
    float  = true,
    size   = "1100 700",
    center = true,
})

-- Open or raise Tome.
hl.bind("SUPER + B", hl.dsp.exec_cmd(tome))

-- Media keys. `playerctl next` sends MPRIS Next, which Tome treats as a
-- skip forward (two quick taps change the chapter); `tome next-chapter`
-- changes the chapter at once.
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd(tome .. " play-pause"), { locked = true })
hl.bind("XF86AudioNext", hl.dsp.exec_cmd(tome .. " next-chapter"), { locked = true })
hl.bind("XF86AudioPrev", hl.dsp.exec_cmd(tome .. " previous-chapter"), { locked = true })

-- Skip by seconds.
hl.bind("SUPER + bracketright", hl.dsp.exec_cmd(tome .. " seek 30"), { locked = true })
hl.bind("SUPER + bracketleft", hl.dsp.exec_cmd(tome .. " seek -15"), { locked = true })
