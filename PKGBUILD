# Maintainer: Victor Hugo Bueno
pkgname=pad360
pkgver=0.2.0
pkgrel=1
pkgdesc='Daemon that turns generic DirectInput gamepads (PS1/PS2 adapters, DragonRise) into a virtual Xbox 360 pad, with rumble'
arch=(x86_64 aarch64)
url='https://github.com/victorbueno/pad360'
license=(MIT)
depends=(systemd)
makedepends=(cargo)
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=('ca8c40574eb630928d7d77145650a8c9fb8406689081db063de4bd00202e5834')

prepare() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable
  cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable CARGO_TARGET_DIR=target
  cargo build --frozen --release
}

check() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable CARGO_TARGET_DIR=target
  cargo test --frozen --release
}

package() {
  cd "$pkgname-$pkgver"
  install -Dm755 target/release/$pkgname "$pkgdir/usr/bin/$pkgname"
  install -Dm644 dist/$pkgname.service "$pkgdir/usr/lib/systemd/system/$pkgname.service"
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
