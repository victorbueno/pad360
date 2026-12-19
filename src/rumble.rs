//! Redução de tráfego ao pad real: dedupe/limite de updates e dedupe de plays, mais contadores. Puro: relógio injetado.

/// Intervalo mínimo entre updates reais do mesmo efeito (cada update pode reiniciar o ciclo de pulsos do pad).
pub const MIN_UPDATE_MS: u64 = 100;

/// Contadores por pad (`pad360 rumble`): o que o jogo mandou x o que foi ao pad real.
#[derive(Default)]
pub struct Stats {
    pub recv: u64,
    pub sent: u64,
    pub plays_recv: u64,
    pub plays_sent: u64,
}

impl Stats {
    pub fn status(&self) -> String {
        format!(
            "uploads={} enviados={} plays={} enviados={}",
            self.recv, self.sent, self.plays_recv, self.plays_sent
        )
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
        if self.replay_pending
            && self.playing
            && !self.infinite
            && self.until_ms.saturating_sub(now_ms) <= 100
        {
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
        Throttle {
            sent,
            pending: None,
            last_ms: now_ms,
        }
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
