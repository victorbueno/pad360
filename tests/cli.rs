//! Runs the real binary. No root and no hardware needed: the daemon starts in `off` mode,
//! which only lists pads and never grabs, hides or creates anything.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pad360-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pad360"))
        .args(args)
        .env("PAD360_SOCKET", dir.join("sock"))
        .env("PAD360_CONFIG", dir.join("config.toml"))
        .env("PAD360_MAPPINGS", dir.join("mappings.txt"))
        .env("PAD360_UDEV_RULE", dir.join("71.rules"))
        .env("PAD360_NO_HIDE", "1")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn version_and_usage() {
    let d = tmp("usage");
    let v = run(&d, &["--version"]);
    assert!(v.status.success());
    assert!(text(&v).starts_with("pad360 "));
    let u = run(&d, &["nonsense"]);
    assert_eq!(u.status.code(), Some(2));
    assert!(text(&u).contains("usage: pad360"));
}

#[test]
fn commands_without_daemon_explain_what_to_do() {
    let d = tmp("nodaemon");
    let m = run(&d, &["mode"]);
    assert_eq!(m.status.code(), Some(1));
    assert!(text(&m).contains("daemon unavailable"));

    let doc = run(&d, &["doctor"]);
    assert_eq!(doc.status.code(), Some(1));
    let t = text(&doc);
    assert!(t.contains("[FAIL] daemon responding on"), "{t}");
    assert!(t.contains("systemctl enable --now pad360"), "{t}");

    // `list` falls back to scanning /dev/input and must not fail
    assert!(run(&d, &["list"]).status.success());
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        // SIGTERM (not kill) so the process exits normally and flushes coverage data
        unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
        let _ = self.0.wait();
    }
}

#[test]
fn daemon_in_off_mode_answers_every_command() {
    if !Path::new("/dev/input").exists() {
        eprintln!("skipped: no /dev/input here");
        return;
    }
    let d = tmp("daemon");
    std::fs::write(d.join("config.toml"), "mode = \"off\"\n").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_pad360"))
        .arg("daemon")
        .env("PAD360_SOCKET", d.join("sock"))
        .env("PAD360_CONFIG", d.join("config.toml"))
        .env("PAD360_MAPPINGS", d.join("mappings.txt"))
        .env("PAD360_UDEV_RULE", d.join("71.rules"))
        .env("PAD360_NO_HIDE", "1")
        .spawn()
        .unwrap();
    let _guard = Daemon(child);
    let t0 = Instant::now();
    while !d.join("sock").exists() {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "daemon never opened its socket"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    assert_eq!(text(&run(&d, &["mode"])).trim(), "off");
    let bad = run(&d, &["mode", "bogus"]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(text(&bad).starts_with("error"));
    assert!(text(&run(&d, &["debug", "on"])).contains("ok: debug on"));
    assert!(text(&run(&d, &["debug", "off"])).contains("ok: debug off"));
    assert!(run(&d, &["list"]).status.success());
    assert!(run(&d, &["rumble"]).status.success());
    assert!(run(&d, &["rumble", "reset"]).status.success());

    // doctor now reaches the daemon; it only fails if this machine has no pad
    let doc = text(&run(&d, &["doctor"]));
    assert!(doc.contains("[ ok ] daemon responding on"), "{doc}");
    assert!(doc.contains("current mode: off"), "{doc}");
}
