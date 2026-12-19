//! Evento cru -> estado lógico (estilo Xbox) -> eventos do pad virtual (xinput/dinput).
use crate::config::Mode;
use crate::mapping::{Dest, Half, Mapping, NDEST, Src};
use std::collections::HashMap;

pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const BTN_JOYSTICK: u16 = 0x120;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT3Y: u16 = 0x17;

pub type Ev = (u16, u16, i32); // (tipo, código, valor)

/// Capacidades do pad real, em ordem crescente de código.
#[derive(Clone, Debug, Default)]
pub struct Caps {
    pub keys: Vec<u16>,
    /// (código, min, max)
    pub abs: Vec<(u16, i32, i32)>,
}

impl Caps {
    /// Joystick sem driver de gamepad dedicado: BTN_JOYSTICK..=0x12f, nada em 0x130..=0x13e, tem ABS.
    pub fn is_raw_pad(&self) -> bool {
        self.keys.iter().any(|k| (BTN_JOYSTICK..=0x12f).contains(k))
            && !self.keys.iter().any(|k| (0x130..=0x13e).contains(k))
            && !self.abs.is_empty()
    }
}

/// Estado lógico: botões 0/1, sticks -32768..32767, gatilhos 0..255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logical(pub [i32; NDEST]);

impl Default for Logical {
    fn default() -> Self {
        Logical([0; NDEST])
    }
}

impl Logical {
    pub fn get(&self, d: Dest) -> i32 {
        self.0[d as usize]
    }
    fn hat(&self) -> (i32, i32) {
        (
            self.get(Dest::DpRight) - self.get(Dest::DpLeft),
            self.get(Dest::DpDown) - self.get(Dest::DpUp),
        )
    }
}

enum Sig {
    Dig(bool),
    Ana(f64), // 0..1 dentro da faixa da fonte
}

/// Mapa código evdev -> índice SDL (botões `bN`, eixos `aN`, hats `hN`), como o SDL3 no Linux.
pub struct Index {
    pub btn: HashMap<u16, u32>,
    /// código -> (índice, min, max)
    pub axis: HashMap<u16, (u32, i32, i32)>,
    /// código -> (índice do hat, é o eixo Y)
    pub hat: HashMap<u16, (u32, bool)>,
}

impl Index {
    pub fn new(caps: &Caps) -> Index {
        let mut btn = HashMap::new();
        let ordered = caps
            .keys
            .iter()
            .filter(|&&k| k >= BTN_JOYSTICK)
            .chain(caps.keys.iter().filter(|&&k| k < BTN_JOYSTICK));
        for (i, &k) in ordered.enumerate() {
            btn.insert(k, i as u32);
        }
        let is_hat = |c: u16| (ABS_HAT0X..=ABS_HAT3Y).contains(&c);
        let mut axis = HashMap::new();
        for (i, &(c, lo, hi)) in caps.abs.iter().filter(|a| !is_hat(a.0)).enumerate() {
            axis.insert(c, (i as u32, lo, hi));
        }
        let mut hat = HashMap::new();
        let mut n = 0;
        for h in 0..4u16 {
            let (cx, cy) = (ABS_HAT0X + 2 * h, ABS_HAT0X + 2 * h + 1);
            if caps.abs.iter().any(|a| a.0 == cx || a.0 == cy) {
                hat.insert(cx, (n, false));
                hat.insert(cy, (n, true));
                n += 1;
            }
        }
        Index { btn, axis, hat }
    }
}

pub struct Translator {
    binds: Vec<crate::mapping::Bind>,
    btn: HashMap<u16, u32>,
    axis: HashMap<u16, (u32, i32, i32)>,
    hat: HashMap<u16, (u32, bool)>,
    btn_s: HashMap<u32, bool>,
    axis_s: HashMap<u32, f64>, // normalizado -1..1
    hat_s: HashMap<u32, (i32, i32)>,
}

impl Translator {
    /// Índices como o SDL3 no Linux.
    pub fn new(caps: &Caps, map: &Mapping) -> Translator {
        let Index { btn, axis, hat } = Index::new(caps);
        Translator {
            binds: map.binds.clone(),
            btn,
            axis,
            hat,
            btn_s: HashMap::new(),
            axis_s: HashMap::new(),
            hat_s: HashMap::new(),
        }
    }

    pub fn feed(&mut self, ty: u16, code: u16, value: i32) {
        if ty == EV_KEY {
            if let Some(&i) = self.btn.get(&code) {
                self.btn_s.insert(i, value != 0);
            }
        } else if ty == EV_ABS {
            if let Some(&(i, lo, hi)) = self.axis.get(&code) {
                // centro = (min+max+1)/2: 128 em 0..255 (prototipo), 0 em simétricos
                let c = (lo + hi + 1) / 2;
                let d = if value < c { c - lo } else { hi - c };
                let n = if d == 0 {
                    0.0
                } else {
                    ((value - c) as f64 / d as f64).clamp(-1.0, 1.0)
                };
                self.axis_s.insert(i, n);
            } else if let Some(&(h, is_y)) = self.hat.get(&code) {
                let e = self.hat_s.entry(h).or_default();
                if is_y { e.1 = value } else { e.0 = value }
            }
        }
    }

    fn sig(&self, s: Src) -> Sig {
        match s {
            Src::Button(i) => Sig::Dig(self.btn_s.get(&i).copied().unwrap_or(false)),
            Src::Hat { idx, mask } => {
                let (x, y) = self.hat_s.get(&idx).copied().unwrap_or((0, 0));
                let m = (y < 0) as u8
                    | (((x > 0) as u8) << 1)
                    | (((y > 0) as u8) << 2)
                    | (((x < 0) as u8) << 3);
                Sig::Dig(m & mask != 0)
            }
            Src::Axis { idx, half, inv } => {
                let mut n = self.axis_s.get(&idx).copied().unwrap_or(0.0);
                if inv {
                    n = -n;
                }
                Sig::Ana(match half {
                    Half::Full => (n + 1.0) / 2.0,
                    Half::Pos => n.max(0.0),
                    Half::Neg => (-n).max(0.0),
                })
            }
        }
    }

    pub fn logical(&self) -> Logical {
        let mut l = Logical::default();
        for b in &self.binds {
            let s = self.sig(b.src);
            let slot = &mut l.0[b.dest as usize];
            if b.dest.is_trigger() {
                let v = match s {
                    Sig::Dig(p) => {
                        if p {
                            255
                        } else {
                            0
                        }
                    }
                    Sig::Ana(t) => (t * 255.0).round() as i32,
                };
                *slot = (*slot).max(v);
            } else if b.dest.is_stick() {
                let v = match s {
                    Sig::Dig(p) => {
                        if !p {
                            0
                        } else if b.sign < 0 {
                            -32768
                        } else {
                            32767
                        }
                    }
                    // shortcut: com sinal no destino e fonte analógica usa só a metade (gatilho -> meio stick), sem recentrar
                    Sig::Ana(t) if b.sign != 0 => (b.sign as f64 * t * 32767.0).round() as i32,
                    Sig::Ana(t) => {
                        let x = t * 2.0 - 1.0;
                        (if x < 0.0 { x * 32768.0 } else { x * 32767.0 }).round() as i32
                    }
                };
                *slot = (*slot + v).clamp(-32768, 32767);
            } else {
                let p = match s {
                    Sig::Dig(p) => p,
                    Sig::Ana(t) => t > 0.5,
                };
                *slot |= p as i32;
            }
        }
        l
    }
}

const XIN_KEYS: [(Dest, u16); 11] = [
    (Dest::A, 0x130),
    (Dest::B, 0x131),
    (Dest::X, 0x133),
    (Dest::Y, 0x134),
    (Dest::LeftShoulder, 0x136),
    (Dest::RightShoulder, 0x137),
    (Dest::Back, 0x13a),
    (Dest::Start, 0x13b),
    (Dest::Guide, 0x13c),
    (Dest::LeftStick, 0x13d),
    (Dest::RightStick, 0x13e),
];
/// Índice fixo do modo dinput (BTN_TRIGGER + i); 6/7 são os gatilhos.
const DIN_KEYS: [Dest; 12] = [
    Dest::Y,
    Dest::B,
    Dest::A,
    Dest::X,
    Dest::LeftShoulder,
    Dest::RightShoulder,
    Dest::LeftTrigger,
    Dest::RightTrigger,
    Dest::Back,
    Dest::Start,
    Dest::LeftStick,
    Dest::RightStick,
];
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RY: u16 = 4;
const ABS_RZ: u16 = 5;

fn to_u8(s: i32) -> i32 {
    if s < 0 {
        128 + s / 256
    } else {
        128 + (s as f64 * 127.0 / 32767.0).round() as i32
    }
}

/// Estado completo do pad virtual, em ordem fixa (todas as teclas e eixos do modo).
pub fn render(mode: Mode, l: &Logical) -> Vec<Ev> {
    let mut v = Vec::new();
    let (hx, hy) = l.hat();
    match mode {
        Mode::Xinput => {
            for (d, c) in XIN_KEYS {
                v.push((EV_KEY, c, l.get(d)));
            }
            for (c, d) in [
                (ABS_X, Dest::LeftX),
                (ABS_Y, Dest::LeftY),
                (ABS_RX, Dest::RightX),
                (ABS_RY, Dest::RightY),
                (ABS_Z, Dest::LeftTrigger),
                (ABS_RZ, Dest::RightTrigger),
            ] {
                v.push((EV_ABS, c, l.get(d)));
            }
        }
        Mode::Off => unreachable!("off não tem pad virtual"),
        Mode::Dinput => {
            for (i, d) in DIN_KEYS.iter().enumerate() {
                let on = if d.is_trigger() {
                    l.get(*d) >= 128
                } else {
                    l.get(*d) != 0
                };
                v.push((EV_KEY, BTN_JOYSTICK + i as u16, on as i32));
            }
            for (c, d) in [
                (ABS_X, Dest::LeftX),
                (ABS_Y, Dest::LeftY),
                (ABS_Z, Dest::RightY),
                (ABS_RZ, Dest::RightX),
            ] {
                v.push((EV_ABS, c, to_u8(l.get(d))));
            }
        }
    }
    v.push((EV_ABS, ABS_HAT0X, hx));
    v.push((EV_ABS, ABS_HAT0X + 1, hy));
    v
}

/// (min, max, fuzz, flat) do eixo no modo.
pub fn abs_setup(mode: Mode, code: u16) -> (i32, i32, i32, i32) {
    match (mode, code) {
        (_, ABS_HAT0X | 0x11) => (-1, 1, 0, 0),
        (Mode::Xinput, ABS_Z | ABS_RZ) | (Mode::Dinput | Mode::Off, _) => (0, 255, 0, 0),
        (Mode::Xinput, _) => (-32768, 32767, 16, 128),
    }
}

pub fn identity(mode: Mode) -> (&'static str, u16, u16, u16) {
    match mode {
        Mode::Xinput => ("Microsoft X-Box 360 pad", 0x045e, 0x028e, 0x0110),
        // shortcut: 1209:0001 é o par de teste do pid.codes; precisa de PID próprio antes de publicar
        Mode::Dinput => ("pad360 DirectInput", 0x1209, 0x0001, 0x0100),
        Mode::Off => unreachable!("off não tem pad virtual"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Mappings, guid, parse_fields};

    fn ref_caps() -> Caps {
        Caps {
            keys: (0x120..=0x12b).collect(),
            abs: vec![
                (0, 0, 255),
                (1, 0, 255),
                (2, 0, 255),
                (5, 0, 255),
                (0x10, -1, 1),
                (0x11, -1, 1),
            ],
        }
    }

    fn tr_for(caps: &Caps, line: &str) -> Translator {
        Translator::new(caps, &parse_fields("t", line))
    }

    #[test]
    fn classify() {
        assert!(ref_caps().is_raw_pad());
        let mut c = ref_caps();
        c.keys.push(0x130);
        assert!(!c.is_raw_pad());
        let mut c = ref_caps();
        c.abs.clear();
        assert!(!c.is_raw_pad());
        assert!(
            !Caps {
                keys: vec![0x110, 0x130],
                abs: vec![(0, 0, 1)]
            }
            .is_raw_pad()
        );
    }

    #[test]
    fn index_order_sdl3() {
        // botões: >= BTN_JOYSTICK primeiro, depois os baixos; eixos sem hats; hats sequenciais
        let caps = Caps {
            keys: vec![0x110, 0x120, 0x121, 0x130],
            abs: vec![
                (0, 0, 255),
                (2, 0, 255),
                (0x10, -1, 1),
                (0x11, -1, 1),
                (0x12, -1, 1),
                (0x13, -1, 1),
                (0x16, -1, 1),
                (0x17, -1, 1),
            ],
        };
        let mut t = tr_for(
            &caps,
            "a:b0,b:b1,x:b2,y:b3,leftx:a0,lefty:a1,dpup:h0.1,dpleft:h1.8,dpdown:h2.4",
        );
        for (c, d) in [
            (0x120, Dest::A),
            (0x121, Dest::B),
            (0x130, Dest::X),
            (0x110, Dest::Y),
        ] {
            let mut t2 = tr_for(&caps, "a:b0,b:b1,x:b2,y:b3");
            t2.feed(EV_KEY, c, 1);
            assert_eq!(t2.logical().get(d), 1, "{c:#x}");
            assert_eq!(t2.logical().0.iter().sum::<i32>(), 1);
        }
        t.feed(EV_ABS, 2, 255); // segundo eixo = a1
        assert_eq!(t.logical().get(Dest::LeftY), 32767);
        t.feed(EV_ABS, 0x13, -1); // hat1 y=-1
        t.feed(EV_ABS, 0x12, -1); // hat1 x=-1 -> esquerda (8)
        t.feed(EV_ABS, 0x17, 1); // hat2 y=1 -> baixo
        let l = t.logical();
        assert_eq!(
            (l.get(Dest::DpLeft), l.get(Dest::DpDown), l.get(Dest::DpUp)),
            (1, 1, 0)
        );
    }

    #[test]
    fn modifiers_runtime() {
        let caps = Caps {
            keys: vec![0x120],
            abs: vec![(0, 0, 255), (1, 0, 255), (2, 0, 255)],
        };
        let mut t = tr_for(
            &caps,
            "dpup:-a1,dpdown:+a1,lefttrigger:a2~,leftx:a0,righttrigger:+a2",
        );
        t.feed(EV_ABS, 1, 0);
        assert_eq!(
            (t.logical().get(Dest::DpUp), t.logical().get(Dest::DpDown)),
            (1, 0)
        );
        t.feed(EV_ABS, 1, 255);
        assert_eq!(
            (t.logical().get(Dest::DpUp), t.logical().get(Dest::DpDown)),
            (0, 1)
        );
        t.feed(EV_ABS, 2, 255); // invertido: 255 -> gatilho 0; +a2 -> metade positiva cheia
        assert_eq!(
            (
                t.logical().get(Dest::LeftTrigger),
                t.logical().get(Dest::RightTrigger)
            ),
            (0, 255)
        );
        t.feed(EV_ABS, 2, 0);
        assert_eq!(t.logical().get(Dest::LeftTrigger), 255);
        t.feed(EV_ABS, 0, 0);
        assert_eq!(t.logical().get(Dest::LeftX), -32768);
        t.feed(EV_ABS, 0, 128);
        assert_eq!(t.logical().get(Dest::LeftX), 0);
        t.feed(EV_ABS, 0, 255);
        assert_eq!(t.logical().get(Dest::LeftX), 32767);
    }

    /// Pad real de referência 0810:0001, verificado em hardware.
    #[test]
    fn reference_pad_0810_0001() {
        let g = guid(3, 0x0810, 1, 0x0110, " USB Gamepad          ");
        let (m, origin) = Mappings::embedded().resolve(&g);
        assert_eq!(origin, crate::mapping::Origin::Override);
        let caps = ref_caps();
        let expect = [
            Dest::Y,
            Dest::B,
            Dest::A,
            Dest::X,
            Dest::LeftShoulder,
            Dest::RightShoulder,
            Dest::LeftTrigger,
            Dest::RightTrigger,
            Dest::Back,
            Dest::Start,
            Dest::LeftStick,
            Dest::RightStick,
        ];
        for (i, d) in expect.iter().enumerate() {
            let mut t = Translator::new(&caps, &m);
            t.feed(EV_KEY, 0x120 + i as u16, 1);
            let l = t.logical();
            let want = if d.is_trigger() { 255 } else { 1 };
            assert_eq!(l.get(*d), want, "b{i}");
            assert_eq!(l.0.iter().filter(|&&v| v != 0).count(), 1, "b{i}");
        }
        let mut t = Translator::new(&caps, &m);
        t.feed(EV_ABS, 5, 0); // ABS_RZ -> rightx
        t.feed(EV_ABS, 2, 255); // ABS_Z -> righty
        t.feed(EV_ABS, 0, 0);
        t.feed(EV_ABS, 1, 255);
        t.feed(EV_ABS, 0x10, 1);
        t.feed(EV_ABS, 0x11, -1);
        let l = t.logical();
        assert_eq!((l.get(Dest::RightX), l.get(Dest::RightY)), (-32768, 32767));
        assert_eq!((l.get(Dest::LeftX), l.get(Dest::LeftY)), (-32768, 32767));
        assert_eq!((l.get(Dest::DpRight), l.get(Dest::DpUp)), (1, 1));
    }

    fn lg(f: impl FnOnce(&mut Logical)) -> Logical {
        let mut l = Logical::default();
        f(&mut l);
        l
    }
    fn find(v: &[Ev], ty: u16, c: u16) -> i32 {
        v.iter().find(|e| e.0 == ty && e.1 == c).unwrap().2
    }

    #[test]
    fn render_xinput() {
        let l = lg(|l| {
            l.0[Dest::A as usize] = 1;
            l.0[Dest::LeftX as usize] = -32768;
            l.0[Dest::LeftTrigger as usize] = 255;
            l.0[Dest::DpLeft as usize] = 1;
            l.0[Dest::DpDown as usize] = 1;
        });
        let v = render(Mode::Xinput, &l);
        assert_eq!(find(&v, EV_KEY, 0x130), 1);
        assert_eq!(find(&v, EV_KEY, 0x131), 0);
        assert_eq!(find(&v, EV_ABS, 0), -32768);
        assert_eq!(find(&v, EV_ABS, 2), 255);
        assert_eq!((find(&v, EV_ABS, 0x10), find(&v, EV_ABS, 0x11)), (-1, 1));
        assert!(
            v.iter()
                .all(|e| !(e.0 == EV_KEY && (0x120..0x12c).contains(&e.1)))
        );
    }

    #[test]
    fn render_dinput() {
        let l = lg(|l| {
            l.0[Dest::Y as usize] = 1;
            l.0[Dest::RightTrigger as usize] = 127;
            l.0[Dest::LeftTrigger as usize] = 128;
            l.0[Dest::RightX as usize] = -32768;
            l.0[Dest::RightY as usize] = 32767;
        });
        let v = render(Mode::Dinput, &l);
        assert_eq!(v.iter().filter(|e| e.0 == EV_KEY).count(), 12);
        assert!(
            v.iter()
                .filter(|e| e.0 == EV_KEY)
                .all(|e| (0x120..=0x12b).contains(&e.1))
        );
        assert_eq!(find(&v, EV_KEY, 0x120), 1);
        assert_eq!(find(&v, EV_KEY, 0x126), 1); // LT
        assert_eq!(find(&v, EV_KEY, 0x127), 0); // RT abaixo de 50%
        assert_eq!((find(&v, EV_ABS, 5), find(&v, EV_ABS, 2)), (0, 255)); // RZ=right X, Z=right Y
        assert_eq!(find(&v, EV_ABS, 0), 128);
        assert_eq!(to_u8(-1), 128);
    }
}
