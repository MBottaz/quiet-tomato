# Quiet Clock — developer Makefile (Phase 1 scaffolding, Phase 3 daemon, Phase 4 D-Bus,
# Phase 5 extension UI, Phase 6 settings/packaging)
#
#   make            build the core and validate the contracts
#   make test       run the Rust unit, daemon lifecycle and D-Bus tests
#   make check      validate D-Bus XML + extension logic + tests
#   make demo       drive the real daemon with gdbus on a private bus
#   make run-daemon          run the daemon on your session bus
#   make install             install and enable the daemon + extension
#   make uninstall           remove both and the runtime data directory
#   make install-extension   copy the extension into the local extensions dir
#   make install-daemon      install the daemon binary + systemd user unit
#
# `make install` needs the daemon unit and the extension in place; on Wayland a
# brand-new extension directory is only picked up after one logout/login.

SHELL := /bin/bash
UUID    := quiet-clock@quietclock.org
EXT_DIR := $(HOME)/.local/share/gnome-shell/extensions/$(UUID)
EXT_FILES := extension/metadata.json extension/extension.js extension/prefs.js \
             extension/logic.js extension/stylesheet.css
DATA_DIR := $(if $(XDG_DATA_HOME),$(XDG_DATA_HOME),$(HOME)/.local/share)/quiet-clock

CARGO   := cargo
CARGO_MANIFEST := core/Cargo.toml
RELEASE_BIN := core/target/release/quiet-clock-daemon
BIN_DIR := $(HOME)/.local/bin
USER_UNIT_DIR := $(HOME)/.config/systemd/user

.PHONY: all build test check check-dbus check-extension demo fmt lint run-daemon \
        install uninstall install-extension uninstall-extension install-daemon \
        uninstall-daemon clean help

all: build check

help:
	@sed -n '1,15p' Makefile | sed 's/^# \{0,1\}//'

build:
	$(CARGO) build --manifest-path $(CARGO_MANIFEST)

test:
	$(CARGO) test --manifest-path $(CARGO_MANIFEST)

check: check-dbus check-extension test
	@echo "OK: core builds/tests, the contracts and the extension logic validate"

check-dbus:
	xmllint --noout dbus/org.quietclock.Core.xml
	python3 tools/check-dbus-xml.py

# Pure UI logic only: no Shell, no D-Bus, no display needed.
check-extension:
	gjs -m tools/test-extension-logic.js

# Self-contained showcase: private session bus, throwaway data dir, real daemon.
demo: build
	./tools/demo.sh

# Optional: needs rustfmt/clippy, which are not part of a plain distro cargo.
fmt:
	@command -v rustfmt >/dev/null || { echo "cargo fmt unavailable: install the 'rustfmt' package"; exit 2; }
	$(CARGO) fmt --manifest-path $(CARGO_MANIFEST)

lint:
	@command -v clippy-driver >/dev/null || { echo "cargo clippy unavailable: install the 'clippy' package"; exit 2; }
	$(CARGO) clippy --manifest-path $(CARGO_MANIFEST) --all-targets -- -D warnings

run-daemon: build
	./core/target/debug/quiet-clock-daemon

install: install-daemon install-extension
	-systemctl --user enable --now quiet-clock.service
	-gnome-extensions enable $(UUID)
	@echo
	@echo "Installed. The daemon was restarted if it was already running."
	@echo "On Wayland a new extension directory (or changed extension JavaScript/CSS)"
	@echo "is only picked up after one logout/login; after that the top bar shows the"
	@echo "timer and Settings works."
	@echo "Uninstall with: make uninstall"

uninstall: uninstall-extension uninstall-daemon
	rm -rf $(DATA_DIR)
	@echo "Removed the extension, the daemon and $(DATA_DIR)"

install-daemon:
	$(CARGO) build --release --manifest-path $(CARGO_MANIFEST)
	install -Dm755 $(RELEASE_BIN) $(BIN_DIR)/quiet-clock-daemon
	install -Dm644 core/systemd/quiet-clock.service $(USER_UNIT_DIR)/quiet-clock.service
	systemctl --user daemon-reload
	-systemctl --user try-restart quiet-clock.service
	@echo "Installed $(BIN_DIR)/quiet-clock-daemon and $(USER_UNIT_DIR)/quiet-clock.service"
	@echo "An already-running service was restarted with the new binary."
	@echo "Enable with: systemctl --user enable --now quiet-clock.service"

uninstall-daemon:
	-systemctl --user disable --now quiet-clock.service
	rm -f $(USER_UNIT_DIR)/quiet-clock.service $(BIN_DIR)/quiet-clock-daemon
	-systemctl --user daemon-reload
	@echo "Removed the daemon binary and user unit (data dir untouched)"

install-extension:
	install -d $(EXT_DIR)
	install -m 644 $(EXT_FILES) $(EXT_DIR)/
	@echo "Installed to $(EXT_DIR)"
	@echo "Enable with: gnome-extensions enable $(UUID)"
	@echo "If it was already enabled, log out/in on Wayland to load changed JavaScript/CSS."
	@echo "Settings: right click the top bar → Settings (durations, Reset, daemon controls)."

uninstall-extension:
	rm -rf $(EXT_DIR)
	@echo "Removed $(EXT_DIR)"

clean:
	$(CARGO) clean --manifest-path $(CARGO_MANIFEST)
