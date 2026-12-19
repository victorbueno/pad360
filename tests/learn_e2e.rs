//! `pad360 learn` against a virtual pad made with uinput. Skipped where /dev/uinput is not writable (CI).
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode, UinputAbsSetup,
};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

const KEY0: u16 = 0x120;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RZ: u16 = 5;
const HAT_X: u16 = 0x10;
const HAT_Y: u16 = 0x11;

fn pad() -> Option<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    (KEY0..KEY0 + 12).for_each(|k| keys.insert(KeyCode(k)));
    let mut b = VirtualDevice::builder()
        .ok()?
        .name("pad360 e2e pad")
        .input_id(InputId::new(BusType::BUS_USB, 0x1234, 0x5678, 0x0100))
        .with_keys(&keys)
        .ok()?;
    for (c, v, lo, hi) in [
        (ABS_X, 128, 0, 255),
        (ABS_Y, 128, 0, 255),
        (ABS_Z, 128, 0, 255),
        (ABS_RX, 0, 0, 255),
        (ABS_RZ, 128, 0, 255),
        (HAT_X, 0, -1, 1),
        (HAT_Y, 0, -1, 1),
    ] {
        b = b
            .with_absolute_axis(&UinputAbsSetup::new(
                evdev::AbsoluteAxisCode(c),
                AbsInfo::new(v, lo, hi, 0, 0, 0),
            ))
            .ok()?;
    }
    b.build().ok()
}

fn send(d: &mut VirtualDevice, ty: EventType, code: u16, v: i32) {
    d.emit(&[InputEvent::new(ty.0, code, v)]).unwrap();
}

/// Press/push then release, like a human.
fn tap(d: &mut VirtualDevice, step: usize) {
    std::thread::sleep(Duration::from_millis(150));
    // the prompts start with Back and Start; the table below is in A B X Y... order
    let step = match step {
        0 => 8,
        1 => 9,
        2..=9 => step - 2,
        _ => step,
    };
    let (ty, code, on, off) = match step {
        0..=5 => (EventType::KEY, KEY0 + step as u16, 1, 0), // A B X Y LB RB
        6 => (EventType::ABSOLUTE, ABS_RX, 255, 0),          // LT on an axis resting at 0
        7..=11 => (EventType::KEY, KEY0 + step as u16, 1, 0), // RT Back Start L3 R3
        12 => (EventType::ABSOLUTE, HAT_Y, -1, 0),
        13 => (EventType::ABSOLUTE, HAT_Y, 1, 0),
        14 => (EventType::ABSOLUTE, HAT_X, -1, 0),
        15 => (EventType::ABSOLUTE, HAT_X, 1, 0),
        16 => (EventType::ABSOLUTE, ABS_X, 255, 128),
        17 => (EventType::ABSOLUTE, ABS_Y, 0, 128), // "down" that lowers the value: inverted
        18 => (EventType::ABSOLUTE, ABS_Z, 255, 128),
        _ => (EventType::ABSOLUTE, ABS_RZ, 255, 128),
    };
    send(d, ty, code, on);
    std::thread::sleep(Duration::from_millis(60));
    send(d, ty, code, off);
}

#[test]
fn learn_records_every_control_and_saves_a_working_mapping() {
    let Some(mut dev) = pad() else {
        eprintln!("skipped: /dev/uinput not available");
        return;
    };
    std::thread::sleep(Duration::from_millis(700));
    let dir = std::env::temp_dir().join(format!("pad360-learn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pad360"))
        .args(["learn", "1234:5678"]) // explicit id: a real pad may be plugged in too
        .env("PAD360_ALLOW_VIRTUAL", "1")
        .env("PAD360_SOCKET", dir.join("none.sock")) // no daemon: learn writes the file itself
        .env("PAD360_MAPPINGS", dir.join("mappings.txt"))
        .env("PAD360_CONFIG", dir.join("c.toml"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = String::new();
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        if let Some(n) = line
            .strip_prefix('[')
            .and_then(|l| l.split('/').next())
            .and_then(|n| n.parse::<usize>().ok())
        {
            tap(&mut dev, n - 1);
        }
        out += &line;
        out.push('\n');
    }
    assert!(child.wait().unwrap().success(), "{out}");
    let saved = std::fs::read_to_string(dir.join("mappings.txt")).unwrap();
    for want in [
        "a:b0",
        "b:b1",
        "righttrigger:b7",
        "lefttrigger:a3",
        "dpup:h0.1",
        "dpright:h0.2",
        "leftx:a0",
        "lefty:a1~",
        "rightx:a2",
        "righty:a4",
        ",platform:Linux,",
    ] {
        assert!(saved.contains(want), "missing {want} in {saved}\n{out}");
    }
}
