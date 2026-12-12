# Quiet Clock — developer Makefile (Phase 1 scaffolding)
#
#   make            build the core and validate the contracts
#   make test       run the Rust unit tests
#   make check      validate D-Bus XML + persistence contract + tests
#   make install-extension   copy the extension into the local extensions dir
#
# The real `make install` (daemon + systemd unit + extension) arrives in Phase 6.

SHELL := /bin/bash
UUID    := quiet-clock@quietclock.org
EXT_DIR := $(HOME)/.local/share/gnome-shell/extensions/$(UUID)
EXT_FILES := extension/metadata.json extension/extension.js extension/stylesheet.css

CARGO   := cargo
CARGO_MANIFEST := core/Cargo.toml

.PHONY: all build test check check-dbus fmt lint run-daemon \
        install-extension uninstall-extension clean help

all: build check

help:
	@sed -n '2,9p' Makefile | sed 's/^# \{0,1\}//'

build:
	$(CARGO) build --manifest-path $(CARGO_MANIFEST)

test:
	$(CARGO) test --manifest-path $(CARGO_MANIFEST)

check: check-dbus test
	@echo "OK: core builds/tests and the contracts validate"

check-dbus:
	xmllint --noout dbus/org.quietclock.Core.xml
	python3 tools/check-dbus-xml.py

# Optional: needs rustfmt/clippy, which are not part of a plain distro cargo.
fmt:
	@command -v rustfmt >/dev/null || { echo "cargo fmt unavailable: install the 'rustfmt' package"; exit 2; }
	$(CARGO) fmt --manifest-path $(CARGO_MANIFEST)

lint:
	@command -v clippy-driver >/dev/null || { echo "cargo clippy unavailable: install the 'clippy' package"; exit 2; }
	$(CARGO) clippy --manifest-path $(CARGO_MANIFEST) --all-targets -- -D warnings

run-daemon: build
	./core/target/debug/quiet-clock-daemon

install-extension:
	install -d $(EXT_DIR)
	install -m 644 $(EXT_FILES) $(EXT_DIR)/
	@echo "Installed to $(EXT_DIR)"
	@echo "Enable with: gnome-extensions enable $(UUID)"

uninstall-extension:
	rm -rf $(EXT_DIR)
	@echo "Removed $(EXT_DIR)"

clean:
	$(CARGO) clean --manifest-path $(CARGO_MANIFEST)
