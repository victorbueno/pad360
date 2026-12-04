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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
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
        ["mode"] | ["mode", _] | ["debug", _] | ["rumble"] | ["rumble", _] => match ask(&args.join(" ")) {
            Ok(r) => {
                print!("{r}");
                i32::from(r.starts_with("erro"))
            }
            Err(e) => {
                eprintln!("daemon indisponível ({}): {e}", config::socket_path().display());
                1
            }
        },
        _ => {
            eprintln!("uso: pad360 daemon | list | mode [xinput|dinput|off] | debug on|off | rumble [reset]");
            2
        }
    };
    std::process::exit(code);
}
