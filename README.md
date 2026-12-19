<p align="center"><img src="assets/banner.png" alt="pad360: any generic gamepad becomes an Xbox 360 pad on Linux" width="100%"></p>
<p align="center">
  <a href="https://github.com/victorbueno/pad360/actions/workflows/ci.yml"><img src="https://github.com/victorbueno/pad360/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/victorbueno/pad360/actions/workflows/ci.yml"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fvictorbueno%2Fpad360%2Fbadges%2Fcoverage.json" alt="coverage"></a>
  <a href="https://github.com/victorbueno/pad360/releases/latest"><img src="https://img.shields.io/github/v/release/victorbueno/pad360" alt="latest release"></a>
  <a href="https://github.com/victorbueno/pad360/commits/main"><img src="https://img.shields.io/github/last-commit/victorbueno/pad360" alt="last commit"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/victorbueno/pad360" alt="license MIT"></a>
</p>

# pad360: use any generic gamepad as an Xbox 360 controller on Linux

**pad360 is a small Linux daemon that turns generic DirectInput/HID gamepads (PS1/PS2 pads on USB adapters, DragonRise, "USB Gamepad", Twin USB and similar no-name pads) into a virtual Xbox 360 controller, with working rumble (force feedback).** Steam, Proton, Wine, SDL and native games then see a standard XInput pad with the right button layout, no per-game configuration.

> 🇧🇷 [Leia em português](README.pt-BR.md)

## The problem this solves

- **Gamepad not detected in Steam, Proton or Wine.** Cheap USB adapters show up as a raw joystick with a wrong or unknown layout.
- **Buttons swapped** (L1/R1 and L2/R2 in the wrong places, Cross/Circle mixed up, D-pad acting as an axis).
- **Triggers (L2/R2) not working** or stuck as one axis.
- **No vibration** on PS1/PS2 pads through USB adapters.
- **Every game wants its own mapping.** pad360 maps the pad once, at the system level.

## Install

First, get the version of the [latest release](https://github.com/victorbueno/pad360/releases/latest) once (the commands below use `$V`):

```bash
V=$(curl -fsSL https://api.github.com/repos/victorbueno/pad360/releases/latest | sed -n 's/.*"tag_name": "v\(.*\)".*/\1/p'); echo "$V"
```

Then pick your distro. All packages are static, x86_64 or aarch64 (ARM), and need no dependencies.

### Arch Linux, Omarchy, Manjaro, EndeavourOS

```bash
git clone https://github.com/victorbueno/pad360 && cd pad360
makepkg -si          # builds from source with cargo
sudo systemctl enable --now pad360
```

An AUR package (`pad360-bin`) is planned.

### Debian, Ubuntu, Linux Mint, Pop!_OS, Raspberry Pi OS

```bash
A=$(dpkg --print-architecture)   # amd64 or arm64
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360_${V}_$A.deb
sudo apt install ./pad360_${V}_$A.deb
sudo systemctl enable --now pad360
```

### Fedora, RHEL, Rocky, AlmaLinux

```bash
A=$(uname -m)                    # x86_64 or aarch64
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-1.$A.rpm
sudo dnf install ./pad360-$V-1.$A.rpm
sudo systemctl enable --now pad360
```

### openSUSE

```bash
A=$(uname -m)
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-1.$A.rpm
sudo zypper --no-gpg-checks install ./pad360-$V-1.$A.rpm
sudo systemctl enable --now pad360
```

### Any other distro (NixOS, Gentoo, Void, Alpine...)

```bash
A=$(uname -m)
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-linux-$A.tar.gz
tar xzf pad360-$V-linux-$A.tar.gz && cd pad360-$V-linux-$A
sudo make install
sudo systemctl enable --now pad360
```

Without systemd (Alpine, Void, Artix): run `sudo pad360 daemon` from your init system (OpenRC, runit, s6). The `uinput` module must be loaded: `sudo modprobe uinput`.

### Build from source (any distro)

```bash
git clone https://github.com/victorbueno/pad360 && cd pad360
sudo make install                 # needs Rust (cargo)
sudo systemctl enable --now pad360
```

### Check it works

```bash
pad360 doctor    # checks uinput, the daemon and the pads; tells you how to fix each failure
```

Plug the pad and play. Checksums of every release file are in `SHA256SUMS`. Requirements: Linux with the `uinput` module (every mainstream kernel).

## How it works (conventions, no setup)

| Convention | What pad360 does by default |
|---|---|
| **Which pads** | Every joystick-like evdev device **without a dedicated kernel driver**. Xbox, DualShock/DualSense and Switch pads are left alone on purpose. |
| **Mapping** | Looked up in the community [SDL GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) (embedded), using the same GUID SDL computes. Unknown pads get a standard layout. |
| **Mode** | `xinput`: a virtual wired Xbox 360 pad (`045e:028e`). |
| **Raw pad** | Hidden while pad360 owns it, so games do not see two controllers. |
| **Rumble** | Forwarded to the real pad; one-motor pads get the stronger of the two motors. |
| **Hotplug** | Plug and unplug at any time. One virtual pad per real pad. |
| **Config file** | None needed. Optional: `/etc/pad360/config.toml`. |

### Modes

Switch at runtime, no restart: `pad360 mode xinput|dinput|off`.

| Mode | Use it for |
|---|---|
| `xinput` (default) | Modern games, Steam, Proton, SDL. |
| `dinput` | Old games that only read DirectInput and need L2/R2 as buttons. |
| `off` | Raw pad, as if pad360 did not exist. For games with their own controller mods. |

### Commands

```text
pad360 list              detected pads, GUID and which mapping was used
pad360 doctor            checks uinput, the daemon and the pads; prints the fix for each failure
pad360 learn [id]        teach pad360 a pad that is unknown or mapped wrong (press each button when asked)
pad360 mode [mode]       show or change the mode
pad360 rumble [reset]    rumble counters per pad (updates and plays received vs. sent)
pad360 debug on|off      log every force-feedback effect
pad360 --version
```

### Optional config: `/etc/pad360/config.toml`

```toml
mode = "xinput"        # xinput | dinput | off
merge_motors = true    # one-motor pads: strong = weak = max(strong, weak)
ignore = ["0810:0001"] # vendor:product (hex) of pads pad360 must not touch
```

Your own SDL mapping lines go in `/etc/pad360/mappings.txt` (same format as `gamecontrollerdb.txt`) and win over the embedded database.

## FAQ

**Does pad360 work with PS1/PS2 controllers on a USB adapter?**

Yes, that is the main target (for example `0810:0001`, "Twin USB Gamepad", "Dual PSX Adaptor"), including vibration.

**Does it work with Steam and Proton?**

Yes. Steam sees a real Xbox 360 pad. If you also enabled Steam Input for generic controllers, disable it for the raw pad to avoid a duplicate.

**Is it safe? Why does it run as root?**

Creating virtual devices (`/dev/uinput`) and hiding the raw pad needs root. The control socket `/run/pad360.sock` is `root:input` `0660`.

**Does it work on Wayland / Hyprland / X11?**

Yes. It works below the display server, on evdev and uinput.

**Does it work with Bluetooth pads?**

Any pad that shows up as an evdev joystick without a dedicated driver does. Pads with a driver (DualShock, DualSense, Xbox, Switch Pro) already work natively and are skipped.

**How is it different from xboxdrv, antimicrox or Steam Input?**

xboxdrv is unmaintained and needs manual config per pad. antimicrox and Steam Input remap inside one app. pad360 is system-wide, automatic (uses the SDL database) and forwards rumble.

## Teach pad360 your pad (`pad360 learn`)

If your pad is not in the database, or its buttons come out swapped, record the mapping yourself. It takes about a minute and needs no root:

```bash
pad360 learn            # or: pad360 learn 0810:0001 when several pads are plugged in
```

pad360 asks for each control in turn (A, B, X, Y, shoulders, triggers, Back, Start, stick clicks, D-pad, both sticks). Press it, or press Enter to skip one. At the end it saves the mapping, applies it, and puts everything back as it was. Run `pad360 list` to see `mapping=...` for the pad. The mapping is also printed so you can share it: open a [mapping issue](https://github.com/victorbueno/pad360/issues/new?template=mapping.yml) with it and everyone with the same pad gets it.

## Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `pad360 doctor` says daemon not responding | `sudo systemctl enable --now pad360`. If it is running, add yourself to the `input` group: `sudo usermod -aG input $USER`, then log out and in. |
| `/dev/uinput` missing | `sudo modprobe uinput`. The service runs it on every start. |
| Pad not listed | It has a native driver (Xbox, DualShock, DualSense, Switch), is in `ignore`, or is not an evdev joystick. Check `pad360 list` and `dmesg`. |
| Game still sees two controllers | The pad is in `mode = "off"`, or Steam Input is also remapping it. Run `pad360 mode xinput`. |
| L2/R2 act as one axis in a DirectInput game | Wine/Windows behaviour for Xbox pads. Use `pad360 mode dinput` for that game. |
| Buttons swapped, or an unknown pad | Run `pad360 learn` and press each control when asked. It writes the right mapping for you. |
| Vibration too weak, or stutters | PlayStation adapters have a single on/off-like motor. `pad360 rumble` shows the traffic; `merge_motors = true` (default) puts all force on the strong motor. |
| Pad stays hidden after `systemctl stop pad360` | Replug it, or switch to `pad360 mode off` before stopping. |

## Status and roadmap

- [x] Discovery, SDL mapping, `xinput`/`dinput`/`off` modes, rumble with traffic dedupe, hotplug, `doctor`.
- [x] `pad360 learn`: map an unknown pad button by button and save the SDL line.
- [ ] AUR package, and an own USB PID for `dinput` mode (today `1209:0001`, a test PID).

## Development

```bash
cargo test              # unit + CLI tests, no hardware or root needed
cargo llvm-cov --summary-only   # coverage (needs cargo-llvm-cov)
PAD360_NO_HIDE=1 PAD360_SOCKET=$XDG_RUNTIME_DIR/pad360.sock PAD360_CONFIG=/tmp/c.toml pad360 daemon   # no root
```

The coverage badge counts what runs without hardware. The paths that talk to a real pad (force-feedback translation, `uinput` device creation, hiding the raw node) need a physical device, so they are verified by hand on real pads and not by CI.

## Contributing

Everyone can help, and most of it needs no Rust. See [CONTRIBUTING.md](CONTRIBUTING.md) for the details.

| You have... | Do this |
|---|---|
| A pad that works | Open a [pad report](https://github.com/victorbueno/pad360/issues/new?template=pad-report.yml) so it is listed as supported. |
| A pad with swapped or missing buttons | Run `pad360 learn`, then open a [mapping issue](https://github.com/victorbueno/pad360/issues/new?template=mapping.yml) with the line it prints, or send it as a PR to `data/overrides.txt`. |
| A bug | Open a [bug report](https://github.com/victorbueno/pad360/issues/new?template=bug.yml) with the output of `pad360 doctor`. |
| A distro we do not cover | Package it (AUR, Nix, Alpine, Gentoo, Void, COPR, PPA...) and tell us. |
| Another init system | Add an OpenRC, runit or s6 service file under `dist/`. |
| Other hardware (Bluetooth, ARM boards) | Test it and report what happened, good or bad. |
| Another language | Translate the README as `README.<lang>.md`. |
| Rust skills | Pick a `good first issue`, or `pad360 learn` from the roadmap. |
| A star or a share | It helps people with the same adapter find the project. |

## License

MIT. Embedded `gamecontrollerdb.txt` is from [SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) (zlib license).

