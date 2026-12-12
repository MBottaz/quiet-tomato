# Quiet Clock — developer Makefile (Phase 1 scaffolding, Phase 3 daemon, Phase 4 D-Bus,
# Phase 5 extension UI)
#
#   make            build the core and validate the contracts
#   make test       run the Rust unit, daemon lifecycle and D-Bus tests
#   make check      validate D-Bus XML + extension logic + tests
#   make demo       drive the real daemon with gdbus on a private bus
#   make run-daemon          run the daemon on your session bus
#   make install-extension   copy the extension into the local extensions dir
#   make install-daemon      install the daemon binary + systemd user unit
#
# The full `make install` (extension + daemon + data dir) arrives in Phase 6.

SHELL := /bin/bash
UUID    := quiet-clock@quietclock.org
EXT_DIR := $(HOME)/.local/share/gnome-shell/extensions/$(UUID)
EXT_FILES := extension/metadata.json extension/extension.js extension/prefs.js \
             extension/logic.js extension/stylesheet.css

CARGO   := cargo
CARGO_MANIFEST := core/Cargo.toml
RELEASE_BIN := core/target/release/quiet-clock-daemon
BIN_DIR := $(HOME)/.local/bin
USER_UNIT_DIR := $(HOME)/.config/systemd/user

.PHONY: all build test check check-dbus check-extension demo fmt lint run-daemon \
        install-extension uninstall-extension install-daemon uninstall-daemon \
        clean help

all: build check

help:
	@sed -n '2,11p' Makefile | sed 's/^# \{0,1\}//'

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

install-daemon:
	$(CARGO) build --release --manifest-path $(CARGO_MANIFEST)
	install -Dm755 $(RELEASE_BIN) $(BIN_DIR)/quiet-clock-daemon
	install -Dm644 core/systemd/quiet-clock.service $(USER_UNIT_DIR)/quiet-clock.service
	systemctl --user daemon-reload
	@echo "Installed $(BIN_DIR)/quiet-clock-daemon and $(USER_UNIT_DIR)/quiet-clock.service"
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
	@echo "The Settings window is still the Phase 5 placeholder; Phase 6 replaces it."

uninstall-extension:
	rm -rf $(EXT_DIR)
	@echo "Removed $(EXT_DIR)"

clean:
	$(CARGO) clean --manifest-path $(CARGO_MANIFEST)
