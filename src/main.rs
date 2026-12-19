mod config;
mod daemon;
mod mapping;
mod rumble;
mod translate;

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

fn ask(cmd: &str) -> std::io::Result<String> {
    let mut s = UnixStream::connect(config::socket_path())?;
    writeln!(s, "{cmd}")?;
    let mut r = String::new();
    s.read_to_string(&mut r)?;
    Ok(r)
}

/// Verifica o que o usuário costuma esquecer e diz como resolver.
fn doctor() -> i32 {
    let mut bad = 0;
    let mut check = |ok: bool, msg: &str, fix: &str| {
        println!(
            "[{}] {msg}{}",
            if ok { " ok " } else { "FALHA" },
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
        "sudo modprobe uinput (o serviço já faz isso ao iniciar)",
    );
    let mode = ask("mode");
    check(
        mode.is_ok(),
        &format!("daemon respondendo em {}", config::socket_path().display()),
        "sudo systemctl enable --now pad360; se já está ativo, entre no grupo input: sudo usermod -aG input $USER (e faça logout)",
    );
    if let Ok(m) = mode {
        println!("        modo atual: {}", m.trim());
        let l = ask("list").unwrap_or_default();
        check(
            !l.trim().is_empty() && !l.starts_with("nenhum"),
            "pelo menos um pad detectado",
            "plugue o pad; se ele tem driver próprio (Xbox, DualShock/DualSense, Switch), o pad360 não mexe nele de propósito",
        );
        print!("{l}");
    }
    bad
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
                    // sem daemon: varre localmente (só nós legíveis)
                    let v = daemon::local_list();
                    if v.is_empty() {
                        println!("nenhum pad");
                    }
                    v.iter().for_each(|p| println!("{}", p.line()));
                }
            }
            0
        }
        ["doctor"] => doctor(),
        ["--version"] | ["-V"] => {
            println!("pad360 {}", env!("CARGO_PKG_VERSION"));
            0
        }
        ["mode"] | ["mode", _] | ["debug", _] | ["rumble"] | ["rumble", _] => {
            match ask(&args.join(" ")) {
                Ok(r) => {
                    print!("{r}");
                    i32::from(r.starts_with("erro"))
                }
                Err(e) => {
                    eprintln!(
                        "daemon indisponível ({}): {e}",
                        config::socket_path().display()
                    );
                    1
                }
            }
        }
        _ => {
            eprintln!(
                "uso: pad360 list | doctor | --version | daemon | mode [xinput|dinput|off] | debug on|off | rumble [reset]"
            );
            2
        }
    };
    std::process::exit(code);
}
