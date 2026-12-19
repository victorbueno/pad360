//! `pad360 learn`: turns what the user presses into a gamecontrollerdb line.
//! This file is the pure part (event -> SDL source, line building); the terminal loop is in `main.rs`.
use crate::mapping::Dest;
use crate::translate::{ABS_HAT0X, ABS_HAT3Y, Caps, EV_ABS, EV_KEY, Index};
use std::collections::HashMap;

/// What the user did on the pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Button(u32),
    /// `up`: moved toward the maximum. `rest_low`/`rest_high`: it rests at one end (a trigger).
    Axis {
        idx: u32,
        up: bool,
        rest_low: bool,
        rest_high: bool,
    },
    Hat {
        idx: u32,
        mask: u8,
    },
}

pub struct Detector {
    idx: Index,
    rest: HashMap<u16, i32>,
    hat: HashMap<u32, (i32, i32)>,
}

impl Detector {
    /// `rest`: axis values before the user touches anything.
    pub fn new(caps: &Caps, rest: HashMap<u16, i32>) -> Detector {
        Detector {
            idx: Index::new(caps),
            rest,
            hat: HashMap::new(),
        }
    }

    pub fn feed(&mut self, ty: u16, code: u16, value: i32) -> Option<Hit> {
        if ty == EV_KEY {
            return (value == 1).then(|| self.idx.btn.get(&code).map(|&i| Hit::Button(i)))?;
        }
        if ty != EV_ABS {
            return None;
        }
        if let Some(&(i, lo, hi)) = self.idx.axis.get(&code) {
            let range = (hi - lo).max(1);
            let rest = *self.rest.get(&code).unwrap_or(&((lo + hi) / 2));
            let moved = value - rest;
            if moved.abs() * 100 < range * 40 {
                return None; // noise or a small push
            }
            return Some(Hit::Axis {
                idx: i,
                up: moved > 0,
                rest_low: rest <= lo + range / 4,
                rest_high: rest >= hi - range / 4,
            });
        }
        if (ABS_HAT0X..=ABS_HAT3Y).contains(&code) {
            let &(h, is_y) = self.idx.hat.get(&code)?;
            let e = self.hat.entry(h).or_default();
            if is_y {
                e.1 = value
            } else {
                e.0 = value
            }
            let mask = match *e {
                (_, -1) => 1,
                (1, _) => 2,
                (_, 1) => 4,
                (-1, _) => 8,
                _ => return None,
            };
            return Some(Hit::Hat { idx: h, mask });
        }
        None
    }
}

/// The SDL source string ("b3", "+a2", "a1~", "h0.4") for what was pressed, or `None` if it makes no sense for `dest`.
pub fn src_string(dest: Dest, hit: Hit) -> Option<String> {
    use Dest::*;
    let sign = |up: bool| if up { '+' } else { '-' };
    match (dest, hit) {
        (_, Hit::Button(i)) if !dest.is_stick() => Some(format!("b{i}")),
        (LeftX | LeftY | RightX | RightY, Hit::Axis { idx, up, .. }) => {
            Some(format!("a{idx}{}", if up { "" } else { "~" }))
        }
        (
            LeftTrigger | RightTrigger,
            Hit::Axis {
                idx,
                up,
                rest_low,
                rest_high,
            },
        ) => Some(match (up, rest_low, rest_high) {
            (true, true, _) => format!("a{idx}"),
            (false, _, true) => format!("a{idx}~"),
            _ => format!("{}a{idx}", sign(up)),
        }),
        (DpUp | DpDown | DpLeft | DpRight, Hit::Hat { idx, mask }) => {
            Some(format!("h{idx}.{mask}"))
        }
        (_, Hit::Axis { idx, up, .. }) if !dest.is_stick() => Some(format!("{}a{idx}", sign(up))),
        _ => None,
    }
}

/// Controls in the order they are asked, with the text shown to the user.
pub const PROMPTS: [(Dest, &str); 20] = [
    (
        Dest::Back,
        "the SELECT / BACK button (small, left of center)",
    ),
    (Dest::Start, "the START button (small, right of center)"),
    (
        Dest::A,
        "the BOTTOM face button (Xbox A, PlayStation Cross)",
    ),
    (
        Dest::B,
        "the RIGHT face button (Xbox B, PlayStation Circle)",
    ),
    (Dest::X, "the LEFT face button (Xbox X, PlayStation Square)"),
    (
        Dest::Y,
        "the TOP face button (Xbox Y, PlayStation Triangle)",
    ),
    (Dest::LeftShoulder, "the upper LEFT shoulder button (L1)"),
    (Dest::RightShoulder, "the upper RIGHT shoulder button (R1)"),
    (Dest::LeftTrigger, "the lower LEFT trigger (L2)"),
    (Dest::RightTrigger, "the lower RIGHT trigger (R2)"),
    (
        Dest::LeftStick,
        "the LEFT stick, pressed down like a button (L3)",
    ),
    (
        Dest::RightStick,
        "the RIGHT stick, pressed down like a button (R3)",
    ),
    (Dest::DpUp, "the D-pad UP"),
    (Dest::DpDown, "the D-pad DOWN"),
    (Dest::DpLeft, "the D-pad LEFT"),
    (Dest::DpRight, "the D-pad RIGHT"),
    (
        Dest::LeftX,
        "the LEFT stick: push it all the way to the RIGHT",
    ),
    (Dest::LeftY, "the LEFT stick: push it all the way DOWN"),
    (
        Dest::RightX,
        "the RIGHT stick: push it all the way to the RIGHT",
    ),
    (Dest::RightY, "the RIGHT stick: push it all the way DOWN"),
];

pub enum Input {
    Event(u16, u16, i32),
    /// A line typed on the terminal: empty = skip this control, "q" = quit.
    Line(String),
    Idle,
}

pub trait Source {
    fn next(&mut self, wait_ms: i32) -> Input;
}

pub enum Outcome {
    Done(Vec<(Dest, String)>),
    Aborted,
}

/// Axis number of a learned source such as `a0`, `+a3`, `a2~`.
fn axis_idx(s: &str) -> Option<u32> {
    s.trim_start_matches(['+', '-'])
        .strip_prefix('a')?
        .trim_end_matches('~')
        .parse()
        .ok()
}

/// Asks for each control in turn and collects what the user presses.
pub fn run(
    src: &mut dyn Source,
    det: &mut Detector,
    out: &mut dyn std::io::Write,
    stop: &dyn Fn() -> bool,
) -> Outcome {
    // one slot per control, so "b" can go back and redo the previous one
    let mut got: Vec<Option<String>> = vec![None; PROMPTS.len()];
    let mut n = 0;
    while n < PROMPTS.len() {
        let (dest, text) = PROMPTS[n];
        let _ = writeln!(out, "[{}/{}] Press {text}", n + 1, PROMPTS.len());
        loop {
            if stop() {
                return Outcome::Aborted;
            }
            match src.next(200) {
                Input::Idle => {}
                Input::Line(l) if l.trim() == "q" => return Outcome::Aborted,
                Input::Line(l) if l.trim() == "b" => {
                    if n == 0 {
                        let _ = writeln!(out, "  already at the first control");
                        continue;
                    }
                    n -= 1;
                    got[n] = None;
                    let _ = writeln!(out, "  back to the previous control");
                    break;
                }
                Input::Line(_) => {
                    let _ = writeln!(out, "  skipped");
                    n += 1;
                    break;
                }
                Input::Event(ty, code, value) => {
                    let Some(hit) = det.feed(ty, code, value) else {
                        continue;
                    };
                    // a stick still held from the previous step keeps moving its old axis: wait for a new one
                    if let (true, Hit::Axis { idx, .. }) = (dest.is_stick(), hit)
                        && got.iter().flatten().any(|o| axis_idx(o) == Some(idx))
                    {
                        continue;
                    }
                    let Some(s) = src_string(dest, hit) else {
                        let _ = writeln!(out, "  that input does not fit here, try again");
                        continue;
                    };
                    if let Some(i) = got.iter().position(|o| o.as_deref() == Some(&s)) {
                        let _ = writeln!(
                            out,
                            "  already used for {}, try another",
                            PROMPTS[i].0.name()
                        );
                        continue;
                    }
                    let _ = writeln!(out, "  ok: {s}");
                    got[n] = Some(s);
                    n += 1;
                    // let go of it: keep feeding the detector until the pad is quiet, so hat state stays right
                    while let Input::Event(t, c, v) = src.next(300) {
                        det.feed(t, c, v);
                    }
                    break;
                }
            }
        }
    }
    let binds = PROMPTS
        .iter()
        .zip(got)
        .filter_map(|(&(d, _), s)| s.map(|s| (d, s)))
        .collect();
    Outcome::Done(binds)
}

pub fn build_line(guid_hex: &str, name: &str, binds: &[(Dest, String)]) -> String {
    let fields: Vec<String> = binds
        .iter()
        .map(|(d, s)| format!("{}:{s}", d.name()))
        .collect();
    format!(
        "{guid_hex},{},{},platform:Linux,",
        name.replace(',', " ").trim(),
        fields.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{guid, guid_hex, parse_fields, parse_line};
    use crate::translate::Translator;

    fn caps() -> Caps {
        Caps {
            keys: vec![0x120, 0x121, 0x122],
            abs: vec![
                (0, 0, 255),
                (1, 0, 255),
                (2, 0, 255),
                (0x10, -1, 1),
                (0x11, -1, 1),
            ],
        }
    }

    fn det() -> Detector {
        Detector::new(&caps(), HashMap::from([(0, 128), (1, 128), (2, 0)]))
    }

    #[test]
    fn detects_buttons_axes_and_hats() {
        let mut d = det();
        assert_eq!(d.feed(EV_KEY, 0x121, 0), None, "release is not a press");
        assert_eq!(d.feed(EV_KEY, 0x121, 1), Some(Hit::Button(1)));
        assert_eq!(d.feed(EV_KEY, 0x999, 1), None, "unknown code");
        assert_eq!(d.feed(EV_ABS, 0, 150), None, "small push is ignored");
        assert_eq!(
            d.feed(EV_ABS, 0, 255),
            Some(Hit::Axis {
                idx: 0,
                up: true,
                rest_low: false,
                rest_high: false
            })
        );
        assert!(matches!(
            d.feed(EV_ABS, 1, 0),
            Some(Hit::Axis {
                idx: 1,
                up: false,
                ..
            })
        ));
        assert_eq!(d.feed(EV_ABS, 0x11, 1), Some(Hit::Hat { idx: 0, mask: 4 }));
        assert_eq!(d.feed(EV_ABS, 0x11, 0), None, "centered hat");
        assert_eq!(d.feed(EV_ABS, 0x10, -1), Some(Hit::Hat { idx: 0, mask: 8 }));
        assert_eq!(d.feed(EV_ABS, 0x11, -1), Some(Hit::Hat { idx: 0, mask: 1 }));
    }

    #[test]
    fn source_strings_per_control_kind() {
        let up = |idx, rest_low, rest_high| Hit::Axis {
            idx,
            up: true,
            rest_low,
            rest_high,
        };
        let dn = |idx, rest_low, rest_high| Hit::Axis {
            idx,
            up: false,
            rest_low,
            rest_high,
        };
        assert_eq!(src_string(Dest::A, Hit::Button(2)).as_deref(), Some("b2"));
        assert_eq!(
            src_string(Dest::Start, up(3, false, false)).as_deref(),
            Some("+a3")
        );
        // triggers: rests low -> full range; rests high -> inverted; rests in the middle -> half
        assert_eq!(
            src_string(Dest::LeftTrigger, up(2, true, false)).as_deref(),
            Some("a2")
        );
        assert_eq!(
            src_string(Dest::LeftTrigger, dn(2, false, true)).as_deref(),
            Some("a2~")
        );
        assert_eq!(
            src_string(Dest::RightTrigger, dn(2, false, false)).as_deref(),
            Some("-a2")
        );
        assert_eq!(
            src_string(Dest::LeftTrigger, Hit::Button(6)).as_deref(),
            Some("b6")
        );
        // sticks need an axis; "down" that decreases the value is inverted
        assert_eq!(
            src_string(Dest::LeftX, up(0, false, false)).as_deref(),
            Some("a0")
        );
        assert_eq!(
            src_string(Dest::LeftY, dn(1, false, false)).as_deref(),
            Some("a1~")
        );
        assert_eq!(src_string(Dest::LeftX, Hit::Button(0)), None);
        // d-pad: hat, button, or axis halves
        assert_eq!(
            src_string(Dest::DpDown, Hit::Hat { idx: 0, mask: 4 }).as_deref(),
            Some("h0.4")
        );
        assert_eq!(
            src_string(Dest::DpLeft, dn(0, false, false)).as_deref(),
            Some("-a0")
        );
        assert_eq!(src_string(Dest::A, Hit::Hat { idx: 0, mask: 1 }), None);
    }

    struct Script(std::collections::VecDeque<Input>);
    impl Source for Script {
        fn next(&mut self, _: i32) -> Input {
            self.0.pop_front().unwrap_or(Input::Line("q".into()))
        }
    }

    #[test]
    fn run_collects_skips_rejects_duplicates_and_quits() {
        use Input::*;
        // A: button 1. B: repeats button 1 (rejected), then button 2. X: Enter (skipped). Y: quit.
        let mut s = Script(
            [
                Line(String::new()), // Back: skip
                Line(String::new()), // Start: skip
                Event(EV_KEY, 0x121, 1),
                Event(EV_KEY, 0x121, 0),
                Idle,                    // A (the release is consumed while settling)
                Event(EV_KEY, 0x121, 1), // B again: duplicate
                Event(EV_KEY, 0x122, 1), // B: another button
                Idle,
                Line(String::new()), // X: skip
            ]
            .into(),
        );
        let mut out = vec![];
        let r = run(&mut s, &mut det(), &mut out, &|| false);
        let text = String::from_utf8(out).unwrap();
        assert!(matches!(r, Outcome::Aborted), "{text}");
        assert!(text.contains("already used for a"), "{text}");
        assert!(text.contains("skipped"), "{text}");
        assert!(text.contains("[6/20] Press the TOP"), "{text}");

        // run to the end: every control answered with the same script shape
        let mut ev = vec![Line(String::new()), Line(String::new())];
        for i in 0..2u16 {
            ev.push(Event(EV_KEY, 0x121 + i, 1));
            ev.push(Event(EV_KEY, 0x121 + i, 0));
            ev.push(Idle);
        }
        ev.extend((0..PROMPTS.len() - 4).map(|_| Line(String::new())));
        let r = run(&mut Script(ev.into()), &mut det(), &mut vec![], &|| false);
        let Outcome::Done(b) = r else {
            panic!("expected Done")
        };
        assert_eq!(
            b,
            [(Dest::A, "b1".to_string()), (Dest::B, "b2".to_string())]
        );

        // Ctrl-C
        let r = run(
            &mut Script(Default::default()),
            &mut det(),
            &mut vec![],
            &|| true,
        );
        assert!(matches!(r, Outcome::Aborted));
    }

    #[test]
    fn back_redoes_the_previous_control() {
        use Input::*;
        let ev = vec![
            Line(String::new()),     // Back: skip
            Line(String::new()),     // Start: skip
            Event(EV_KEY, 0x121, 1), // A = b1
            Event(EV_KEY, 0x121, 0),
            Idle,
            Line("b".into()),        // go back to A
            Event(EV_KEY, 0x122, 1), // A = b2 instead
            Event(EV_KEY, 0x122, 0),
            Idle,
        ];
        let mut ev: std::collections::VecDeque<_> = ev.into();
        ev.extend((0..PROMPTS.len() - 1).map(|_| Line(String::new())));
        let mut out = vec![];
        let r = run(&mut Script(ev), &mut det(), &mut out, &|| false);
        let Outcome::Done(b) = r else {
            panic!("expected Done")
        };
        assert_eq!(b, [(Dest::A, "b2".to_string())]);
    }

    #[test]
    fn stick_ignores_an_axis_already_used() {
        use Input::*;
        let mut ev: std::collections::VecDeque<_> = vec![
            Event(EV_ABS, 0, 255), // left X right
            Event(EV_ABS, 0, 128),
            Idle,
            Event(EV_ABS, 0, 255), // still held while pushing down: ignored
            Event(EV_ABS, 1, 255), // left Y down
            Event(EV_ABS, 1, 128),
            Idle,
        ]
        .into();
        ev.extend((0..2).map(|_| Line(String::new())));
        let mut det = det();
        // skip the 16 controls before the left stick
        let mut script: std::collections::VecDeque<_> =
            (0..16).map(|_| Line(String::new())).collect();
        script.append(&mut ev);
        let mut out = vec![];
        let r = run(&mut Script(script), &mut det, &mut out, &|| false);
        let Outcome::Done(b) = r else {
            panic!("expected Done")
        };
        assert_eq!(
            b,
            [
                (Dest::LeftX, "a0".to_string()),
                (Dest::LeftY, "a1".to_string())
            ]
        );
        assert!(!String::from_utf8(out).unwrap().contains("already used"));
    }

    #[test]
    fn learned_line_round_trips_through_the_parser_and_translator() {
        let mut d = det();
        let hits = [
            (Dest::A, d.feed(EV_KEY, 0x121, 1).unwrap()),
            (Dest::B, d.feed(EV_KEY, 0x122, 1).unwrap()),
            (Dest::LeftTrigger, d.feed(EV_ABS, 2, 255).unwrap()),
            (Dest::DpUp, d.feed(EV_ABS, 0x11, -1).unwrap()),
            (Dest::LeftX, d.feed(EV_ABS, 0, 255).unwrap()),
        ];
        let binds: Vec<(Dest, String)> = hits
            .iter()
            .map(|&(de, h)| (de, src_string(de, h).unwrap()))
            .collect();
        let g = guid(3, 0x0810, 0x0001, 0x0110, "Odd, Pad");
        let line = build_line(&guid_hex(&g), "Odd, Pad", &binds);
        assert!(
            line.ends_with(",platform:Linux,") && !line.contains("Odd, Pad"),
            "{line}"
        );
        let (pg, m) = parse_line(&line).expect("db parser accepts the line");
        assert_eq!(pg, g);
        assert_eq!(m.binds.len(), 5);
        // the daemon's translator, given the learned mapping, reacts to the same presses
        let mut t = Translator::new(&caps(), &m);
        t.feed(EV_KEY, 0x121, 1);
        t.feed(EV_ABS, 2, 255);
        let l = t.logical();
        assert_eq!((l.get(Dest::A), l.get(Dest::B)), (1, 0));
        assert_eq!(l.get(Dest::LeftTrigger), 255);
        let _ = parse_fields; // same entry point the db parser uses
    }
}
