mod config;
mod daemon;
mod learn;
mod mapping;
mod rumble;
mod translate;

use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};

fn ask(cmd: &str) -> std::io::Result<String> {
    let mut s = UnixStream::connect(config::socket_path())?;
    writeln!(s, "{cmd}")?;
    let mut r = String::new();
    s.read_to_string(&mut r)?;
    Ok(r)
}

/// Checks what users usually forget and says how to fix it.
fn doctor() -> i32 {
    let mut bad = 0;
    let mut check = |ok: bool, msg: &str, fix: &str| {
        println!(
            "[{}] {msg}{}",
            if ok { " ok " } else { "FAIL" },
            if ok {
                String::new()
            } else {
                format!("\n        -> {fix}")
            }
        );
        bad += i32::from(!ok);
    };
    check(
        std::path::Path::new("/dev/uinput").exists(),
        "/dev/uinput existe",
        "sudo modprobe uinput (the service already does this on start)",
    );
    let mode = ask("mode");
    check(
        mode.is_ok(),
        &format!("daemon responding on {}", config::socket_path().display()),
        "sudo systemctl enable --now pad360; if it is already running, join the input group: sudo usermod -aG input $USER (then log out and in)",
    );
    if let Ok(m) = mode {
        println!("        current mode: {}", m.trim());
        let l = ask("list").unwrap_or_default();
        check(
            !l.trim().is_empty() && !l.starts_with("no pads"),
            "at least one pad detected",
            "plug in the pad; if it has a native driver (Xbox, DualShock/DualSense, Switch), pad360 leaves it alone on purpose",
        );
        print!("{l}");
    }
    bad
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
extern "C" fn on_sigint(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// Reads the pad and the terminal at once, for `learn::run`.
struct Term {
    dev: evdev::raw_stream::RawDevice,
    queue: VecDeque<(u16, u16, i32)>,
}

impl learn::Source for Term {
    fn next(&mut self, wait_ms: i32) -> learn::Input {
        use std::os::fd::AsRawFd;
        if let Some((t, c, v)) = self.queue.pop_front() {
            return learn::Input::Event(t, c, v);
        }
        let mut fds = [
            libc::pollfd {
                fd: self.dev.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: 0,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        unsafe { libc::poll(fds.as_mut_ptr(), 2, wait_ms) };
        if fds[1].revents & libc::POLLIN != 0 {
            let mut l = String::new();
            // EOF on stdin counts as quit
            return learn::Input::Line(
                if std::io::stdin().lock().read_line(&mut l).unwrap_or(0) == 0 {
                    "q".into()
                } else {
                    l
                },
            );
        }
        if fds[0].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
            match self.dev.fetch_events() {
                Ok(it) => self
                    .queue
                    .extend(it.map(|e| (e.event_type().0, e.code(), e.value()))),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => {
                    eprintln!("pad360: lost the pad: {e}");
                    return learn::Input::Line("q".into());
                }
            }
            if let Some((t, c, v)) = self.queue.pop_front() {
                return learn::Input::Event(t, c, v);
            }
        }
        learn::Input::Idle
    }
}

/// Puts the daemon in `off` while learning (so the pad is readable) and restores its mode after.
struct RestoreMode(Option<String>);
impl Drop for RestoreMode {
    fn drop(&mut self) {
        if let Some(m) = self.0.take() {
            let _ = ask(&format!("mode {m}"));
        }
    }
}

fn learn_cmd(want: Option<&str>) -> i32 {
    let prev = ask("mode")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| m != "off");
    if prev.is_some() {
        let _ = ask("mode off");
    }
    let _restore = RestoreMode(prev);
    let mut pads = vec![];
    for _ in 0..30 {
        pads = daemon::local_list();
        if !pads.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let pad = match (pads.as_slice(), want) {
        ([], _) => {
            eprintln!("no pad found. Plug it in, or check `pad360 doctor`.");
            return 1;
        }
        (_, Some(id)) => match pads.iter().find(|p| p.id.eq_ignore_ascii_case(id)) {
            Some(p) => p,
            None => {
                eprintln!(
                    "no pad with id {id}. Found: {}",
                    pads.iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                return 1;
            }
        },
        ([p], None) => p,
        (_, None) => {
            eprintln!("more than one pad: run `pad360 learn <vendor:product>` with one of:");
            pads.iter()
                .for_each(|p| eprintln!("  {}  {}", p.id, p.name));
            return 2;
        }
    };
    let (dev, caps, rest) = match daemon::open_for_learn(&pad.path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("cannot open {}: {e}", pad.path.display());
            return 1;
        }
    };
    println!(
        "Learning {} ({}). Mapping in use today: {}.",
        pad.name,
        pad.id,
        pad.origin.as_str()
    );
    println!(
        "\nBefore you start:\n  1. If your pad has an ANALOG button, turn it ON (its light should come on).\n  2. Press each control when asked, then let go and wait for the next one.\n  3. For the sticks, push straight in the asked direction, then return to center.\n\nKeys: Enter = skip this control | b = go back one | q = quit | Ctrl-C = cancel\n"
    );
    unsafe { libc::signal(libc::SIGINT, on_sigint as *const () as libc::sighandler_t) };
    let mut det = learn::Detector::new(&caps, rest);
    let mut term = Term {
        dev,
        queue: VecDeque::new(),
    };
    let outcome = learn::run(&mut term, &mut det, &mut std::io::stdout(), &|| {
        INTERRUPTED.load(Ordering::Relaxed)
    });
    let learn::Outcome::Done(binds) = outcome else {
        println!("Cancelled, nothing saved.");
        return 1;
    };
    if binds.is_empty() {
        println!("Nothing learned, nothing saved.");
        return 1;
    }
    let line = learn::build_line(&pad.guid, &pad.name, &binds);
    let saved = match ask(&format!("learn-save {line}")) {
        Ok(r) if r.starts_with("ok") => Ok(()),
        Ok(r) => Err(r.trim().to_string()),
        Err(_) => mapping::save_line(&line).map_err(|e| e.to_string()), // no daemon: write the file ourselves
    };
    match saved {
        Ok(()) => {
            println!(
                "\nSaved to {}. Send it to SDL_GameControllerDB or open a pad360 issue so everyone gets it:\n{line}",
                config::mappings_path().display()
            );
            0
        }
        Err(e) => {
            println!(
                "\nCould not save ({e}). Add this line yourself:\necho '{line}' | sudo tee -a {}",
                config::mappings_path().display()
            );
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["daemon"] => match daemon::run() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("pad360: {e}");
                1
            }
        },
        ["list"] => {
            match ask("list") {
                Ok(r) => print!("{r}"),
                Err(_) => {
                    // no daemon: scan locally (readable nodes only)
                    let v = daemon::local_list();
                    if v.is_empty() {
                        println!("no pads");
                    }
                    v.iter().for_each(|p| println!("{}", p.line()));
                }
            }
            0
        }
        ["doctor"] => doctor(),
        ["learn"] => learn_cmd(None),
        ["learn", id] => learn_cmd(Some(id)),
        ["--version"] | ["-V"] => {
            println!("pad360 {}", env!("CARGO_PKG_VERSION"));
            0
        }
        ["mode"] | ["mode", _] | ["debug", _] | ["rumble"] | ["rumble", _] => {
            match ask(&args.join(" ")) {
                Ok(r) => {
                    print!("{r}");
                    i32::from(r.starts_with("error"))
                }
                Err(e) => {
                    eprintln!(
                        "daemon unavailable ({}): {e}",
                        config::socket_path().display()
                    );
                    1
                }
            }
        }
        _ => {
            eprintln!(
                "usage: pad360 list | doctor | learn [vendor:product] | --version | daemon | mode [xinput|dinput|off] | debug on|off | rumble [reset]"
            );
            2
        }
    };
    std::process::exit(code);
}
