use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Xinput,
    Dinput,
    /// Pad cru entregue ao sistema; o daemon só lista.
    Off,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Xinput => "xinput",
            Mode::Dinput => "dinput",
            Mode::Off => "off",
        }
    }
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "xinput" => Some(Mode::Xinput),
            "dinput" => Some(Mode::Dinput),
            "off" => Some(Mode::Off),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum RumbleMode {
    /// Espalha a faixa usada pelo jogo em 5 níveis (src/rumble.rs).
    Adaptive,
    /// Repassa a magnitude como veio.
    Direct,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,
    /// Pads de 1 motor: em FF_RUMBLE, strong = weak = max(strong, weak).
    pub merge_motors: bool,
    pub rumble: RumbleMode,
    /// Velocidade do motor (%) dos níveis 1..5; o 1 é o mínimo em que o motor gira.
    pub levels: [u8; 5],
    /// "vvvv:pppp" (hex) de pads a ignorar.
    pub ignore: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config { mode: Mode::Xinput, merge_motors: true, rumble: RumbleMode::Adaptive, levels: crate::rumble::DEFAULT_LEVELS, ignore: vec![] }
    }
}

fn env_path(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| default.into())
}

pub fn config_path() -> PathBuf {
    env_path("PAD360_CONFIG", "/etc/pad360/config.toml")
}
pub fn mappings_path() -> PathBuf {
    env_path("PAD360_MAPPINGS", "/etc/pad360/mappings.txt")
}
pub fn socket_path() -> PathBuf {
    env_path("PAD360_SOCKET", "/run/pad360.sock")
}
/// Teste sem root: não faz chown/chmod nos nós nem chown no socket.
pub fn no_hide() -> bool {
    std::env::var_os("PAD360_NO_HIDE").is_some()
}

impl Config {
    pub fn load() -> Config {
        match std::fs::read_to_string(config_path()) {
            Ok(t) => toml::from_str(&t).unwrap_or_else(|e| {
                eprintln!("config inválido ({e}); usando padrão");
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = config_path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, toml::to_string(self).map_err(std::io::Error::other)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_defaults() {
        let c: Config = toml::from_str("mode = \"dinput\"\nignore = [\"0810:0001\"]").unwrap();
        assert_eq!(c.mode, Mode::Dinput);
        assert!(c.merge_motors);
        assert_eq!(c.ignore, ["0810:0001"]);
        assert_eq!(Config::default().mode, Mode::Xinput);
        assert!(toml::to_string(&c).unwrap().contains("mode = \"dinput\""));
        for m in [Mode::Xinput, Mode::Dinput, Mode::Off] {
            assert_eq!(Mode::parse(m.as_str()), Some(m));
            let c = Config { mode: m, ..Config::default() };
            let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
            assert_eq!(back.mode, m);
        }
        assert_eq!(Mode::parse("x"), None);
        assert_eq!(c.rumble, RumbleMode::Adaptive);
        let c: Config = toml::from_str("rumble = \"direct\"\nlevels = [1, 2, 3, 4, 5]").unwrap();
        assert_eq!((c.rumble, c.levels), (RumbleMode::Direct, [1, 2, 3, 4, 5]));
    }
}
