//! Rumble adaptativo: espalha a faixa de magnitudes que o jogo realmente usa em 5 níveis
//! perceptíveis (percentis 20/40/60/80 de um histograma que se adapta). Puro: sem evdev, relógio injetado.

const BINS: usize = 64;
const MAX: u32 = 65535;
const WARMUP: u64 = 50;
const DECAY_EVERY: u32 = 2000;
const IDLE_RESET_S: u64 = 120;
pub const DEFAULT_LEVELS: [u8; 5] = [35, 50, 65, 80, 100];
pub const CLASSES: [&str; 4] = ["curto", "médio", "longo", "contínuo"];

/// 0 curto <200 ms, 1 médio <600, 2 longo <2000, 3 contínuo (0 ou >= 2000).
pub fn class_of(len_ms: u16) -> usize {
    match len_ms {
        0 => 3,
        1..=199 => 0,
        200..=599 => 1,
        600..=1999 => 2,
        _ => 3,
    }
}

pub struct Rumble {
    hist: [u32; BINS],
    since_decay: u32,
    samples: u64,
    last: Option<u64>,
    /// contagem por nível (1..=5) x classe de duração, desde o último reset
    table: [[u64; 4]; 5],
}

impl Default for Rumble {
    fn default() -> Self {
        Rumble { hist: [0; BINS], since_decay: 0, samples: 0, last: None, table: [[0; 4]; 5] }
    }
}

fn bin(v: u32) -> usize {
    ((v - 1) as usize * BINS) / MAX as usize
}

impl Rumble {
    pub fn reset(&mut self) {
        *self = Rumble::default();
    }

    /// Limiares (valores 0..=65535) dos percentis 20/40/60/80, com interpolação dentro da faixa.
    pub fn thresholds(&self) -> [u32; 4] {
        let total: u64 = self.hist.iter().map(|&c| u64::from(c)).sum();
        let mut out = [0; 4];
        for (i, o) in out.iter_mut().enumerate() {
            let target = total as f64 * (i + 1) as f64 / 5.0;
            let mut acc = 0.0;
            for (b, &c) in self.hist.iter().enumerate() {
                let c = f64::from(c);
                if c > 0.0 && acc + c >= target {
                    let lo = (b * MAX as usize / BINS) as f64;
                    let hi = ((b + 1) * MAX as usize / BINS) as f64;
                    *o = (lo + (hi - lo) * (target - acc) / c) as u32;
                    break;
                }
                acc += c;
            }
        }
        out
    }

    fn level(&self, v: u32) -> usize {
        1 + self.thresholds().iter().filter(|&&t| v > t).count()
    }

    /// Entrada: strong/weak de um upload FF_RUMBLE e `replay.length`. Saída: (strong, weak, nível final 1..=5 e classe).
    /// Zero continua zero e não conta. Com menos de 50 amostras repassa como veio.
    pub fn process(&mut self, now_s: u64, strong: u16, weak: u16, len_ms: u16, levels: &[u8; 5]) -> (u16, u16, Option<(usize, usize)>) {
        let v = u32::from(strong.max(weak));
        if v == 0 {
            return (strong, weak, None);
        }
        if self.last.is_some_and(|l| now_s.saturating_sub(l) >= IDLE_RESET_S) {
            self.reset(); // outro jogo
        }
        self.last = Some(now_s);
        self.hist[bin(v)] += 1;
        self.samples += 1;
        self.since_decay += 1;
        if self.since_decay >= DECAY_EVERY {
            self.hist.iter_mut().for_each(|c| *c /= 2);
            self.since_decay = 0;
        }
        if self.samples < WARMUP {
            return (strong, weak, None);
        }
        let class = class_of(len_ms);
        // Duração: só o curto muda a saída (sobe um nível, para pancadas rápidas serem sentidas).
        // Médio/longo/contínuo não mudam nada; a classe fica só no status, para análise.
        let bump = usize::from(class == 0);
        let conv = |m: u16, this: &Self| {
            if m == 0 { 0 } else { (levels[(this.level(u32::from(m)) + bump).min(5) - 1] as u32 * MAX / 100) as u16 }
        };
        let lvl = (self.level(v) + bump).min(5);
        self.table[lvl - 1][class] += 1;
        (conv(strong, self), conv(weak, self), Some((lvl, class)))
    }

    pub fn status(&self) -> String {
        let t = self.thresholds();
        let mut s = format!("amostras={}", self.samples);
        if self.samples < WARMUP {
            s += " (aquecendo)";
        } else {
            let p: Vec<String> = t.iter().map(|&v| format!("{:.1}%", f64::from(v) * 100.0 / f64::from(MAX))).collect();
            s += &format!(" limiares={}", p.join(" "));
        }
        s += &format!("\n  nível {}", CLASSES.map(|c| format!("{c:>9}")).join(""));
        for (i, row) in self.table.iter().enumerate() {
            s += &format!("\n  {:>5} {}", i + 1, row.map(|c| format!("{c:>9}")).join(""));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: [u8; 5] = DEFAULT_LEVELS;
    fn pct(p: u32) -> u16 { (p * MAX / 100) as u16 }
    /// sequência uniforme em 30..49% (len contínuo)
    fn feed(r: &mut Rumble, n: usize, t: u64, len: u16) -> Vec<(u16, Option<(usize, usize)>)> {
        (0..n).map(|i| {
            let v = 19661 + (i as u32 * 7919) % 12452; // 30%..49%
            let o = r.process(t, v as u16, 0, len, &L);
            (o.0, o.2)
        }).collect()
    }

    #[test]
    fn warmup_passes_through() {
        let mut r = Rumble::default();
        for i in 0..49 {
            assert_eq!(r.process(0, 20000 + i, 7, 500, &L), (20000 + i, 7, None));
        }
        assert!(r.process(0, 20000, 0, 500, &L).2.is_some());
    }

    #[test]
    fn five_levels_spread() {
        let mut r = Rumble::default();
        feed(&mut r, 1000, 0, 0);
        let out = feed(&mut r, 1000, 0, 0);
        let mut cnt = [0; 5];
        for (m, lv) in out {
            let lv = lv.unwrap().0;
            cnt[lv - 1] += 1;
            assert_eq!(m, pct(u32::from(L[lv - 1])), "{m}");
        }
        for c in cnt {
            assert!((150..=250).contains(&c), "{cnt:?}");
        }
    }

    #[test]
    fn short_bumps_and_saturates() {
        let mut r = Rumble::default();
        feed(&mut r, 1000, 0, 0);
        let lo = r.process(0, 19700, 0, 100, &L); // nível 1 -> 2
        assert_eq!((lo.2.unwrap().0, lo.0), (2, pct(50)));
        let hi = r.process(0, 32000, 0, 100, &L); // nível 5 satura
        assert_eq!((hi.2.unwrap().0, hi.0), (5, pct(100)));
        assert_eq!(r.process(0, 19700, 0, 0, &L).2.unwrap().0, 1);
    }

    #[test]
    fn zero_stays_zero() {
        let mut r = Rumble::default();
        feed(&mut r, 100, 0, 0);
        assert_eq!(r.process(0, 0, 0, 500, &L), (0, 0, None));
        let o = r.process(0, 30000, 0, 500, &L);
        assert_eq!(o.1, 0);
    }

    #[test]
    fn decay_and_idle_reset() {
        let mut r = Rumble::default();
        feed(&mut r, 1999, 0, 0);
        let before: u32 = r.hist.iter().sum();
        feed(&mut r, 1, 0, 0);
        let after: u32 = r.hist.iter().sum();
        assert!(before > 1900 && after <= 1001, "{before} {after}");
        r.process(100, 30000, 0, 0, &L); // 100 s: ainda não
        assert!(r.samples > 2000);
        r.process(100 + IDLE_RESET_S, 30000, 0, 0, &L);
        assert_eq!(r.samples, 1);
    }
}
