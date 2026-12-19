PREFIX ?= /usr
DESTDIR ?=

build:
	cargo build --release --locked

install: build
	install -Dm755 target/release/pad360 $(DESTDIR)$(PREFIX)/bin/pad360
	install -Dm644 dist/pad360.service $(DESTDIR)$(PREFIX)/lib/systemd/system/pad360.service
	install -Dm644 LICENSE $(DESTDIR)$(PREFIX)/share/licenses/pad360/LICENSE
	@echo "Done. Start it with: sudo systemctl enable --now pad360"

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/pad360 $(DESTDIR)$(PREFIX)/lib/systemd/system/pad360.service
	rm -rf $(DESTDIR)$(PREFIX)/share/licenses/pad360

.PHONY: build install uninstall
