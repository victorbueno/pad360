//! Rumble adaptativo: espalha a faixa de magnitudes que o jogo realmente usa em 5 níveis
//! perceptíveis (percentis 20/40/60/80 de um histograma que se adapta). Puro: sem evdev, relógio injetado.

const BINS: usize = 64;
const MAX: u32 = 65535;
const WARMUP: u64 = 50;
const DECAY_EVERY: u32 = 2000;
const IDLE_RESET_S: u64 = 120;
/// Perfil por nível: [forte%, fraco%]. No forte de pads PlayStation a magnitude só muda a cadência dos pulsos.
pub const DEFAULT_LEVELS: [[u8; 2]; 5] = [[0, 100], [35, 0], [60, 0], [85, 0], [100, 100]];
/// Intervalo mínimo entre updates reais do mesmo efeito (cada update pode reiniciar o ciclo de pulsos do pad).
pub const MIN_UPDATE_MS: u64 = 100;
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
    /// uploads FF_RUMBLE recebidos do jogo x enviados de fato ao pad real
    pub recv: u64,
    pub sent: u64,
    /// plays (value>0) recebidos do jogo x enviados ao pad real
    pub plays_recv: u64,
    pub plays_sent: u64,
}

impl Default for Rumble {
    fn default() -> Self {
        Rumble { hist: [0; BINS], since_decay: 0, samples: 0, last: None, table: [[0; 4]; 5], recv: 0, sent: 0, plays_recv: 0, plays_sent: 0 }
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
    pub fn process(&mut self, now_s: u64, strong: u16, weak: u16, len_ms: u16, levels: &[[u8; 2]; 5]) -> (u16, u16, Option<(usize, usize)>) {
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
        let lvl = (self.level(v) + bump).min(5);
        self.table[lvl - 1][class] += 1;
        let [s, w] = levels[lvl - 1].map(|p| (u32::from(p) * MAX / 100) as u16);
        (s, w, Some((lvl, class)))
    }

    pub fn status(&self) -> String {
        let t = self.thresholds();
        let mut s = format!(
            "amostras={} uploads={} enviados={} plays={} enviados={}",
            self.samples, self.recv, self.sent, self.plays_recv, self.plays_sent
        );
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

/// Dedupe de plays de um efeito: o jogo reinicia o efeito quase a cada frame e cada play reinicia o ciclo de
/// pulsos no pad. Só reenvia quando o efeito real ia acabar (keepalive). Puro: relógio em ms injetado.
#[derive(Default)]
pub struct PlayGate {
    playing: bool,
    infinite: bool,
    until_ms: u64,
    replay_pending: bool,
}

impl PlayGate {
    fn start(&mut self, now_ms: u64, len_ms: u16) {
        (self.playing, self.infinite, self.replay_pending) = (true, len_ms == 0, false);
        self.until_ms = now_ms + u64::from(len_ms);
    }

    /// Play (value>0) do jogo. `true`: mandar o play ao pad agora.
    pub fn play(&mut self, now_ms: u64, len_ms: u16) -> bool {
        if self.playing && (self.infinite || self.until_ms.saturating_sub(now_ms) > 150) {
            self.replay_pending = true;
            return false;
        }
        self.start(now_ms, len_ms);
        true
    }

    /// Chamar a cada tick: `true` quando um replay adiado precisa ir ao pad (o efeito ia acabar).
    pub fn tick(&mut self, now_ms: u64, len_ms: u16) -> bool {
        if self.replay_pending && self.playing && !self.infinite && self.until_ms.saturating_sub(now_ms) <= 100 {
            self.start(now_ms, len_ms);
            return true;
        }
        false
    }

    /// Stop (value=0): sempre imediato; limpa o estado.
    pub fn stop(&mut self) {
        *self = PlayGate::default();
    }
}

/// Dedupe + limite de taxa dos updates de um efeito. Puro: relógio em ms injetado.
pub struct Throttle<T> {
    sent: T,
    pending: Option<T>,
    last_ms: u64,
}

impl<T: PartialEq + Clone> Throttle<T> {
    /// `sent`: o dado que acabou de ir ao pad real (primeiro upload).
    pub fn new(sent: T, now_ms: u64) -> Self {
        Throttle { sent, pending: None, last_ms: now_ms }
    }

    /// Novo upload do jogo. `Some(d)`: mandar `d` ao pad agora; `None`: igual ao enviado ou adiado.
    pub fn offer(&mut self, now_ms: u64, new: T) -> Option<T> {
        if new == self.sent {
            self.pending = None; // o pad já está nesse estado
            return None;
        }
        self.pending = Some(new);
        self.tick(now_ms)
    }

    /// Entrega o pendente quando o intervalo venceu.
    pub fn tick(&mut self, now_ms: u64) -> Option<T> {
        if now_ms.saturating_sub(self.last_ms) < MIN_UPDATE_MS {
            return None;
        }
        let d = self.pending.take()?;
        self.last_ms = now_ms;
        self.sent = d.clone();
        Some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Out = ((u16, u16), Option<(usize, usize)>);
    const L: [[u8; 2]; 5] = DEFAULT_LEVELS;
    fn pct(p: u8) -> u16 { (u32::from(p) * MAX / 100) as u16 }
    fn prof(l: usize) -> (u16, u16) { (pct(L[l - 1][0]), pct(L[l - 1][1])) }
    /// sequência uniforme em 30..49% (len contínuo)
    fn feed(r: &mut Rumble, n: usize, t: u64, len: u16) -> Vec<Out> {
        (0..n).map(|i| {
            let v = 19661 + (i as u32 * 7919) % 12452; // 30%..49%
            let o = r.process(t, v as u16, 0, len, &L);
            ((o.0, o.1), o.2)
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
            assert_eq!(m, prof(lv), "{m:?}");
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
        assert_eq!((lo.2.unwrap().0, (lo.0, lo.1)), (2, prof(2)));
        let hi = r.process(0, 32000, 0, 100, &L); // nível 5 satura
        assert_eq!((hi.2.unwrap().0, (hi.0, hi.1)), (5, prof(5)));
        assert_eq!(r.process(0, 19700, 0, 0, &L).2.unwrap().0, 1);
    }

    #[test]
    fn zero_stays_zero() {
        let mut r = Rumble::default();
        feed(&mut r, 100, 0, 0);
        assert_eq!(r.process(0, 0, 0, 500, &L), (0, 0, None));
        let o = r.process(0, 30000, 0, 500, &L);
        assert_eq!((o.0, o.1), prof(o.2.unwrap().0));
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

    #[test]
    fn throttle_dedupes_and_delays() {
        let mut t = Throttle::new(1, 0);
        assert_eq!(t.offer(10, 1), None); // igual ao enviado
        assert_eq!(t.offer(20, 2), None); // dentro de 100 ms: pendente
        assert_eq!(t.offer(30, 3), None); // substitui o pendente
        assert_eq!(t.tick(99), None);
        assert_eq!(t.tick(100), Some(3));
        assert_eq!(t.tick(300), None);
        assert_eq!(t.offer(150, 3), None); // igual ao último enviado
        assert_eq!(t.offer(250, 4), Some(4)); // intervalo vencido: sai na hora
        t.offer(260, 5);
        assert_eq!(t.offer(270, 4), None); // voltou ao enviado: pendente cancelado
        assert_eq!(t.tick(1000), None);
    }

    #[test]
    fn play_gate() {
        let mut g = PlayGate::default();
        assert!(g.play(0, 500));
        for t in (4..300).step_by(4) {
            assert!(!g.play(t, 500), "{t}"); // dentro da janela: não reenvia
            assert!(!g.tick(t, 500));
        }
        assert!(!g.tick(399, 500)); // faltam 101 ms
        assert!(g.tick(400, 500)); // keepalive perto do fim (replay_pending foi marcado)
        assert!(!g.tick(450, 500)); // já reenviado; nada pendente
        assert!(!g.play(460, 500));
        g.stop();
        assert!(g.play(470, 500)); // depois do stop sai na hora
        // sem replay pedido não há keepalive
        let mut g = PlayGate::default();
        assert!(g.play(0, 500));
        assert!(!g.tick(450, 500));
        // play perto do fim sai na hora
        assert!(g.play(400, 500));
    }

    #[test]
    fn play_gate_infinite() {
        let mut g = PlayGate::default();
        assert!(g.play(0, 0));
        for t in [10, 1000, 100_000] {
            assert!(!g.play(t, 0));
            assert!(!g.tick(t + 1, 0));
        }
        g.stop();
        assert!(g.play(200_000, 0));
    }
}
