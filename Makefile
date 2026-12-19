PREFIX ?= /usr
DESTDIR ?=

build: target/release/pad360

# The release tarball ships the binary and no sources, so nothing is rebuilt there.
target/release/pad360: $(wildcard src/*.rs Cargo.toml Cargo.lock)
	cargo build --release --locked

install: target/release/pad360
	install -Dm755 target/release/pad360 $(DESTDIR)$(PREFIX)/bin/pad360
	install -Dm644 dist/pad360.service $(DESTDIR)$(PREFIX)/lib/systemd/system/pad360.service
	install -Dm644 LICENSE $(DESTDIR)$(PREFIX)/share/licenses/pad360/LICENSE
	@echo "Done. Start it with: sudo systemctl enable --now pad360"

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/pad360 $(DESTDIR)$(PREFIX)/lib/systemd/system/pad360.service
	rm -rf $(DESTDIR)$(PREFIX)/share/licenses/pad360

.PHONY: build install uninstall
