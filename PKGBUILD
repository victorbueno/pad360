# Maintainer: Victor Hugo Bueno
pkgname=pad360
pkgver=0.1.0
pkgrel=1
pkgdesc='Daemon that turns generic DirectInput gamepads (PS1/PS2 adapters, DragonRise) into a virtual Xbox 360 pad, with rumble'
arch=(x86_64 aarch64)
url='https://github.com/victorbueno/pad360'
license=(MIT)
makedepends=(cargo)
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=(SKIP)

build() {
  cd "$pkgname-$pkgver"
  cargo build --release --locked
}

check() {
  cd "$pkgname-$pkgver"
  cargo test --release --locked
}

package() {
  cd "$pkgname-$pkgver"
  make DESTDIR="$pkgdir" install
}
