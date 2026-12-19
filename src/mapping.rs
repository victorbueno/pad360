//! GUID do SDL no Linux e parser/resolução do gamecontrollerdb.
use std::collections::HashMap;

pub type Guid = [u8; 16];

const DB: &str = include_str!("../data/gamecontrollerdb.txt");
const OVERRIDES: &str = include_str!("../data/overrides.txt");
/// Adaptador PS2 mais comum.
const FALLBACK: &str = "y:b0,b:b1,a:b2,x:b3,leftshoulder:b4,rightshoulder:b5,lefttrigger:b6,righttrigger:b7,back:b8,start:b9,leftstick:b10,rightstick:b11,leftx:a0,lefty:a1,rightx:a3,righty:a2,dpad:h0";

/// CRC-16/ARC (init 0), o `SDL_crc16`.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        let mut r = (crc as u8) ^ b;
        let mut c: u16 = 0;
        for _ in 0..8 {
            c = (if (c ^ r as u16) & 1 != 0 { 0xA001 } else { 0 }) ^ (c >> 1);
            r >>= 1;
        }
        crc = c ^ (crc >> 8);
    }
    crc
}

pub fn guid(bus: u16, vendor: u16, product: u16, version: u16, name: &str) -> Guid {
    let crc = if name.is_empty() {
        0
    } else {
        crc16(name.as_bytes())
    };
    let mut g = [0u8; 16];
    for (i, v) in [bus, crc, vendor, 0, product, 0, version]
        .iter()
        .enumerate()
    {
        g[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
    }
    g // bytes 14/15: driver_signature/driver_data = 0 no evdev
}

pub fn guid_hex(g: &Guid) -> String {
    g.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_guid(s: &str) -> Option<Guid> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut g = [0u8; 16];
    for i in 0..16 {
        g[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    A,
    B,
    X,
    Y,
    Back,
    Guide,
    Start,
    LeftStick,
    RightStick,
    LeftShoulder,
    RightShoulder,
    DpUp,
    DpDown,
    DpLeft,
    DpRight,
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}
pub const NDEST: usize = 21;

impl Dest {
    fn from_name(s: &str) -> Option<Dest> {
        use Dest::*;
        Some(match s {
            "a" => A,
            "b" => B,
            "x" => X,
            "y" => Y,
            "back" => Back,
            "guide" => Guide,
            "start" => Start,
            "leftstick" => LeftStick,
            "rightstick" => RightStick,
            "leftshoulder" => LeftShoulder,
            "rightshoulder" => RightShoulder,
            "dpup" => DpUp,
            "dpdown" => DpDown,
            "dpleft" => DpLeft,
            "dpright" => DpRight,
            "leftx" => LeftX,
            "lefty" => LeftY,
            "rightx" => RightX,
            "righty" => RightY,
            "lefttrigger" => LeftTrigger,
            "righttrigger" => RightTrigger,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        use Dest::*;
        match self {
            A => "a",
            B => "b",
            X => "x",
            Y => "y",
            Back => "back",
            Guide => "guide",
            Start => "start",
            LeftStick => "leftstick",
            RightStick => "rightstick",
            LeftShoulder => "leftshoulder",
            RightShoulder => "rightshoulder",
            DpUp => "dpup",
            DpDown => "dpdown",
            DpLeft => "dpleft",
            DpRight => "dpright",
            LeftX => "leftx",
            LeftY => "lefty",
            RightX => "rightx",
            RightY => "righty",
            LeftTrigger => "lefttrigger",
            RightTrigger => "righttrigger",
        }
    }
    pub fn is_stick(self) -> bool {
        matches!(
            self,
            Dest::LeftX | Dest::LeftY | Dest::RightX | Dest::RightY
        )
    }
    pub fn is_trigger(self) -> bool {
        matches!(self, Dest::LeftTrigger | Dest::RightTrigger)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Full,
    Pos,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    Button(u32),
    Axis { idx: u32, half: Half, inv: bool },
    Hat { idx: u32, mask: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bind {
    pub dest: Dest,
    /// `+leftx:`/`-leftx:` -> 1/-1; 0 sem modificador.
    pub sign: i8,
    pub src: Src,
}

#[derive(Clone, Debug)]
pub struct Mapping {
    pub name: String,
    pub binds: Vec<Bind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Override,
    Db,
    Fallback,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Override => "override",
            Origin::Db => "db",
            Origin::Fallback => "fallback",
        }
    }
}

fn parse_src(s: &str) -> Option<Src> {
    let (half, s) = match s.as_bytes().first()? {
        b'+' => (Half::Pos, &s[1..]),
        b'-' => (Half::Neg, &s[1..]),
        _ => (Half::Full, s),
    };
    let (inv, s) = match s.strip_suffix('~') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let rest = s.get(1..)?;
    match s.as_bytes()[0] {
        b'b' => Some(Src::Button(rest.parse().ok()?)),
        b'a' => Some(Src::Axis {
            idx: rest.parse().ok()?,
            half,
            inv,
        }),
        b'h' => {
            let (h, m) = rest.split_once('.')?;
            Some(Src::Hat {
                idx: h.parse().ok()?,
                mask: m.parse().ok()?,
            })
        }
        _ => None,
    }
}

/// `fields`: "a:b2,b:b1,...". Campos desconhecidos (misc1, paddles, platform...) são ignorados.
pub fn parse_fields(name: &str, fields: &str) -> Mapping {
    let mut binds = Vec::new();
    for f in fields.split(',') {
        let Some((k, v)) = f.split_once(':') else {
            continue;
        };
        if k == "dpad" {
            // atalho nosso: "dpad:hN" = os 4 sentidos do hat N
            if let Some(idx) = v.strip_prefix('h').and_then(|n| n.parse().ok()) {
                for (d, mask) in [
                    (Dest::DpUp, 1),
                    (Dest::DpRight, 2),
                    (Dest::DpDown, 4),
                    (Dest::DpLeft, 8),
                ] {
                    binds.push(Bind {
                        dest: d,
                        sign: 0,
                        src: Src::Hat { idx, mask },
                    });
                }
            }
            continue;
        }
        let Some(src) = parse_src(v) else { continue };
        let (sign, k) = match k.as_bytes().first() {
            Some(b'+') => (1, &k[1..]),
            Some(b'-') => (-1, &k[1..]),
            _ => (0, k),
        };
        if let Some(dest) = Dest::from_name(k) {
            binds.push(Bind { dest, sign, src });
        }
    }
    Mapping {
        name: name.to_string(),
        binds,
    }
}

/// Linha do db; só `platform:Linux` e driver_signature 0.
pub fn parse_line(line: &str) -> Option<(Guid, Mapping)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let mut it = line.splitn(3, ',');
    let g = parse_guid(it.next()?)?;
    let name = it.next()?;
    let rest = it.next()?;
    if g[14] != 0 || !rest.split(',').any(|f| f == "platform:Linux") {
        return None;
    }
    Some((g, parse_fields(name, rest)))
}

/// Appends one learned line to the user mappings file. Only well-formed Linux lines are accepted.
pub fn save_line(line: &str) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};
    if line.contains('\n') || parse_line(line).is_none() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "not a valid gamecontrollerdb line for Linux",
        ));
    }
    let path = crate::config::mappings_path();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{}", line.trim())
}

fn parse_db(text: &str) -> HashMap<Guid, Mapping> {
    text.lines().filter_map(parse_line).collect() // última linha do mesmo GUID vence
}

pub struct Mappings {
    /// Em ordem de prioridade.
    sources: Vec<HashMap<Guid, Mapping>>,
}

impl Mappings {
    pub fn embedded() -> Mappings {
        Mappings {
            sources: vec![parse_db(OVERRIDES), parse_db(DB)],
        }
    }

    /// /etc/pad360/mappings.txt > overrides embutido > db embutido.
    pub fn load() -> Mappings {
        let mut m = Mappings::embedded();
        if let Ok(t) = std::fs::read_to_string(crate::config::mappings_path()) {
            m.sources.insert(0, parse_db(&t));
        }
        m
    }

    /// Casamento: exato; sem crc; sem crc e version. A fonte de maior prioridade vence.
    pub fn resolve(&self, g: &Guid) -> (Mapping, Origin) {
        let mut nocrc = *g;
        nocrc[2..4].fill(0);
        let mut nover = nocrc;
        nover[12..14].fill(0);
        let nsrc = self.sources.len();
        for (i, src) in self.sources.iter().enumerate() {
            for k in [g, &nocrc, &nover] {
                if let Some(m) = src.get(k) {
                    // a última fonte é o db; as anteriores, overrides
                    return (
                        m.clone(),
                        if i + 1 == nsrc {
                            Origin::Db
                        } else {
                            Origin::Override
                        },
                    );
                }
            }
        }
        (parse_fields("fallback", FALLBACK), Origin::Fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_guid() {
        assert_eq!(crc16(b"123456789"), 0xBB3D);
        let g = guid(3, 0x0810, 1, 0x0110, "");
        assert_eq!(guid_hex(&g), "03000000100800000100000010010000");
        let g = guid(3, 0x0810, 1, 0x0110, " USB Gamepad          ");
        assert_ne!(&g[2..4], &[0, 0]);
        assert_eq!(
            &g[4..],
            &parse_guid("03000000100800000100000010010000").unwrap()[4..]
        );
    }

    #[test]
    fn parse_modifiers() {
        let m = parse_fields(
            "t",
            "a:b2,dpup:-a1,dpdown:+a1,lefttrigger:a3~,righttrigger:+a4~,dpleft:h0.8,+leftx:b5,misc1:b9,guide:,dpad:h1",
        );
        let has = |d, s| m.binds.iter().any(|b| b.dest == d && b.src == s);
        assert!(has(Dest::A, Src::Button(2)));
        assert!(has(
            Dest::DpUp,
            Src::Axis {
                idx: 1,
                half: Half::Neg,
                inv: false
            }
        ));
        assert!(has(
            Dest::DpDown,
            Src::Axis {
                idx: 1,
                half: Half::Pos,
                inv: false
            }
        ));
        assert!(has(
            Dest::LeftTrigger,
            Src::Axis {
                idx: 3,
                half: Half::Full,
                inv: true
            }
        ));
        assert!(has(
            Dest::RightTrigger,
            Src::Axis {
                idx: 4,
                half: Half::Pos,
                inv: true
            }
        ));
        assert!(has(Dest::DpLeft, Src::Hat { idx: 0, mask: 8 }));
        assert!(m.binds.iter().any(|b| b.dest == Dest::LeftX && b.sign == 1));
        assert!(has(Dest::DpRight, Src::Hat { idx: 1, mask: 2 }));
        assert_eq!(m.binds.len(), 11);
        // o fallback também usa dpad:h0
        let (f, o) = Mappings { sources: vec![] }.resolve(&[0; 16]);
        assert_eq!((o, f.binds.len()), (Origin::Fallback, 12 + 4 + 4));
    }

    #[test]
    fn db_lines() {
        assert!(parse_line("# c").is_none());
        assert!(parse_line("03000000100800000100000010010000,X,a:b0,platform:Windows,").is_none());
        // driver_signature != 0 (hidapi)
        assert!(parse_line("03000000100800000100000010016800,X,a:b0,platform:Linux,").is_none());
        assert!(parse_line("03000000100800000100000010010000,X,a:b0,platform:Linux,").is_some());
    }

    #[test]
    fn match_stages_and_priority() {
        let mut m = Mappings {
            sources: vec![
                parse_db("03000000aaaa00001111000000000000,Over,a:b1,platform:Linux,\n"),
                parse_db("03000000222200003333000000000000,Db,a:b0,platform:Linux,\n"),
            ],
        };
        // sem crc e sem version
        let g = guid(3, 0x2222, 0x3333, 0x0110, "nome");
        assert_eq!(m.resolve(&g).1, Origin::Db);
        let g = guid(3, 0xaaaa, 0x1111, 0x0001, "nome");
        assert_eq!(m.resolve(&g).1, Origin::Override);
        let g = guid(3, 0x9999, 0x1111, 0x0001, "nome");
        let (map, o) = m.resolve(&g);
        assert_eq!((o, map.name.as_str()), (Origin::Fallback, "fallback"));
        m.sources.clear();
        assert_eq!(m.resolve(&g).1, Origin::Fallback);
    }
}
