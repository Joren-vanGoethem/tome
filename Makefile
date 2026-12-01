# Installs Tome for one user (default) or system-wide (PREFIX=/usr/local).
#
# The installed desktop file names the binary by absolute path: compositor
# sessions such as Hyprland often start without ~/.local/bin on PATH, and a
# launcher then cannot resolve a bare `Exec=tome`.

PREFIX ?= $(HOME)/.local
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
APP_ID := io.github.tome.Tome
BIN := $(BINDIR)/tome
DESKTOP := $(DATADIR)/applications/$(APP_ID).desktop
ICON := $(DATADIR)/icons/hicolor/scalable/apps/$(APP_ID).svg

# Android: needs ANDROID_HOME (SDK + NDK), a JDK and the Rust targets; see
# android/build.sh. ANDROID_ABIS="arm64-v8a x86_64" adds emulator support.
ANDROID_ABIS ?= arm64-v8a
APK := target/android/tome.apk

.PHONY: build install uninstall apk apk-install

build:
	cargo build --release

install:
	@test -x target/release/tome || { echo 'Run make first.' >&2; exit 1; }
	install -Dm755 target/release/tome $(BIN)
	install -Dm644 data/$(APP_ID).svg $(ICON)
	install -d $(dir $(DESKTOP))
	sed 's|^Exec=tome|Exec=$(BIN)|' data/$(APP_ID).desktop > $(DESKTOP)
	chmod 644 $(DESKTOP)
	-update-desktop-database $(dir $(DESKTOP))
	-gtk-update-icon-cache -q -t $(DATADIR)/icons/hicolor

uninstall:
	rm -f $(BIN) $(DESKTOP) $(ICON)

apk:
	ABIS="$(ANDROID_ABIS)" android/build.sh

apk-install: apk
	adb install -r $(APK)
