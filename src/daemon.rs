use crate::config::{self, Config, Mode};
use crate::mapping::{Guid, Mapping, Mappings, Origin, guid, guid_hex};
use crate::rumble::{PlayGate, Stats, Throttle};
use crate::translate::{self, Caps, Ev, Logical, Translator, render};
use evdev::raw_stream::RawDevice;
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, FFEffect, FFEffectCode,
    FFEffectData, FFEffectKind, InputEvent, InputId, KeyCode, UInputCode, UinputAbsSetup,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::CString;
use std::io::{self, BufRead, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

macro_rules! log {
    ($($a:tt)*) => { eprintln!($($a)*) };
}

#[derive(Clone)]
pub struct PadInfo {
    pub path: PathBuf,
    pub name: String,
    pub id: String,
    pub guid: String,
    pub mapping: String,
    pub origin: Origin,
}

impl PadInfo {
    pub fn line(&self) -> String {
        format!(
            "{}  {}  {:?}  guid={}  mapping={} ({})",
            self.path.display(),
            self.id,
            self.name,
            self.guid,
            self.origin.as_str(),
            self.mapping
        )
    }
}

type RumbleSlot = (String, Arc<Mutex<Stats>>);

pub struct Shared {
    cfg: Mutex<Config>,
    /// Muda a cada troca de modo; as sessões recriam o pad virtual.
    epoch: AtomicU64,
    pads: Mutex<HashMap<PathBuf, PadInfo>>,
    /// Pads só listados (modo off): sem thread nem fd aberto.
    offlisted: Mutex<HashSet<PathBuf>>,
    /// `pad360 debug on`: loga cada efeito FF (antes/depois da conversão) e cada play.
    debug: AtomicBool,
    /// Ids "vvvv:pppp" hoje na regra udev (vazio = arquivo apagado).
    rule: Mutex<BTreeSet<String>>,
    /// Contadores de FF por pad real (path -> id, estado).
    rumbles: Mutex<HashMap<PathBuf, RumbleSlot>>,
    maps: std::sync::RwLock<Mappings>,
    no_hide: bool,
}

impl Shared {
    fn new(cfg: Config, maps: Mappings, no_hide: bool) -> Shared {
        Shared {
            cfg: Mutex::new(cfg),
            epoch: AtomicU64::new(0),
            pads: Mutex::new(HashMap::new()),
            offlisted: Mutex::new(HashSet::new()),
            debug: AtomicBool::new(false),
            rule: Mutex::new(BTreeSet::new()),
            rumbles: Mutex::new(HashMap::new()),
            maps: std::sync::RwLock::new(maps),
            no_hide,
        }
    }
}

fn raw_caps(dev: &RawDevice) -> Caps {
    let keys = dev
        .supported_keys()
        .map(|s| s.iter().map(|k| k.0).collect())
        .unwrap_or_default();
    let state = dev.get_abs_state().ok();
    let abs = dev
        .supported_absolute_axes()
        .map(|s| {
            s.iter()
                .map(|a| {
                    let i = state.as_ref().map(|st| st[a.0 as usize]);
                    (
                        a.0,
                        i.map_or(0, |i| i.minimum),
                        i.map_or(255, |i| i.maximum),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Caps { keys, abs }
}

fn is_virtual(path: &Path) -> bool {
    let Some(n) = path.file_name() else {
        return false;
    };
    std::fs::canonicalize(Path::new("/sys/class/input").join(n))
        .map(|p| p.starts_with("/sys/devices/virtual"))
        .unwrap_or(false)
}

/// Pad cru que devemos assumir (e não um dos nossos virtuais).
fn inspect(
    path: &Path,
    dev: &RawDevice,
    cfg: &Config,
    maps: &Mappings,
) -> Option<(Caps, PadInfo, Mapping)> {
    let name = dev.name().unwrap_or("").to_string();
    if name == translate::identity(Mode::Xinput).0 || name == translate::identity(Mode::Dinput).0 {
        return None;
    }
    let caps = raw_caps(dev);
    let id = dev.input_id();
    let idstr = format!("{:04x}:{:04x}", id.vendor(), id.product());
    if !caps.is_raw_pad() || cfg.ignore.iter().any(|i| i.eq_ignore_ascii_case(&idstr)) {
        return None;
    }
    if is_virtual(path) && std::env::var_os("PAD360_ALLOW_VIRTUAL").is_none() {
        return None;
    }
    let g: Guid = guid(
        id.bus_type().0,
        id.vendor(),
        id.product(),
        id.version(),
        &name,
    );
    let (mapping, origin) = maps.resolve(&g);
    let info = PadInfo {
        path: path.to_path_buf(),
        name,
        id: idstr,
        guid: guid_hex(&g),
        mapping: mapping.name.clone(),
        origin,
    };
    Some((caps, info, mapping))
}

fn event_nodes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir("/dev/input")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// `pad360 list` sem daemon: varre os nós legíveis.
pub fn local_list() -> Vec<PadInfo> {
    let (cfg, maps) = (Config::load(), Mappings::load());
    event_nodes()
        .into_iter()
        .filter_map(|p| {
            RawDevice::open(&p)
                .ok()
                .and_then(|d| inspect(&p, &d, &cfg, &maps))
                .map(|r| r.1)
        })
        .collect()
}

/// Opens a pad for `pad360 learn`: no grab, non-blocking, plus the resting value of every axis.
pub fn open_for_learn(path: &Path) -> io::Result<(RawDevice, Caps, HashMap<u16, i32>)> {
    let dev = RawDevice::open(path)?;
    set_nonblock(dev.as_raw_fd());
    let caps = raw_caps(&dev);
    let rest = dev
        .get_abs_state()
        .map(|st| {
            caps.abs
                .iter()
                .map(|a| (a.0, st[a.0 as usize].value))
                .collect()
        })
        .unwrap_or_default();
    Ok((dev, caps, rest))
}

fn cstr(p: &Path) -> CString {
    CString::new(p.as_os_str().as_encoded_bytes()).unwrap()
}

fn hide_one(p: &Path) {
    let c = cstr(p);
    unsafe {
        if libc::removexattr(c.as_ptr(), c"system.posix_acl_access".as_ptr()) < 0 {
            let e = io::Error::last_os_error();
            if !matches!(e.raw_os_error(), Some(libc::ENODATA | libc::ENOTSUP)) {
                log!("removexattr {}: {e}", p.display());
            }
        }
        if libc::chown(c.as_ptr(), 0, 0) < 0 || libc::chmod(c.as_ptr(), 0o600) < 0 {
            log!("hide {}: {}", p.display(), io::Error::last_os_error());
        }
    }
}

/// chmod 0600 root:root (sem ACL) no eventN e no jsN irmão. O nó é recriado ao reconectar.
fn hide(event: &Path) {
    hide_one(event);
    let Some(n) = event.file_name() else { return };
    let dir = Path::new("/sys/class/input").join(n).join("device");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.strip_prefix("js")
            .is_some_and(|r| r.parse::<u32>().is_ok())
        {
            hide_one(&Path::new("/dev/input").join(&*name));
        }
    }
}

fn set_nonblock(fd: i32) {
    unsafe {
        let f = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, f | libc::O_NONBLOCK);
    }
}

fn make_virtual(mode: Mode, ff: bool) -> io::Result<VirtualDevice> {
    let (name, vid, pid, ver) = translate::identity(mode);
    let evs = render(mode, &Logical::default());
    let mut keys = AttributeSet::<KeyCode>::new();
    for e in evs.iter().filter(|e| e.0 == translate::EV_KEY) {
        keys.insert(KeyCode(e.1));
    }
    let mut b = VirtualDevice::builder()?
        .name(name)
        .input_id(InputId::new(BusType::BUS_USB, vid, pid, ver))
        .with_keys(&keys)?;
    for e in evs.iter().filter(|e| e.0 == translate::EV_ABS) {
        let (lo, hi, fuzz, flat) = translate::abs_setup(mode, e.1);
        b = b.with_absolute_axis(&UinputAbsSetup::new(
            AbsoluteAxisCode(e.1),
            AbsInfo::new(0, lo, hi, fuzz, flat, 0),
        ))?;
    }
    if ff {
        let mut s = AttributeSet::<FFEffectCode>::new();
        for c in [
            FFEffectCode::FF_RUMBLE,
            FFEffectCode::FF_PERIODIC,
            FFEffectCode::FF_SQUARE,
            FFEffectCode::FF_TRIANGLE,
            FFEffectCode::FF_SINE,
            FFEffectCode::FF_GAIN,
            FFEffectCode::FF_CONSTANT,
        ] {
            s.insert(c);
        }
        b = b.with_ff(&s)?.with_ff_effects_max(16);
    }
    b.build()
}

/// ConstantForce (ex.: NFSU.Vibration) vira rumble num pad que só tem FF_RUMBLE.
/// Vai só para o motor forte (grande, de velocidade variável); o fraco de pads PlayStation só liga/desliga.
/// shortcut: envelope (attack/fade) ignorado; só |level| vira a intensidade.
fn constant_to_rumble(k: &mut FFEffectKind) {
    if let FFEffectKind::Constant { level, .. } = k {
        let m = (i32::from(*level).unsigned_abs() * 2).min(0xFFFF) as u16;
        *k = FFEffectKind::Rumble {
            strong_magnitude: m,
            weak_magnitude: 0,
        };
    }
}

/// Tudo no motor forte: no DualShock o fraco só liga/desliga, e ligado ao máximo achata a vibração.
fn merge_motors(k: &mut FFEffectKind) {
    if let FFEffectKind::Rumble {
        strong_magnitude: s,
        weak_magnitude: w,
    } = k
    {
        *s = (*s).max(*w);
        *w = 0;
    }
}

fn errno(e: &io::Error) -> i32 {
    e.raw_os_error().unwrap_or(libc::EIO)
}

enum End {
    Gone,
    Restart,
}

fn emit_diff(vd: &mut VirtualDevice, prev: &mut Option<Vec<Ev>>, cur: Vec<Ev>) -> io::Result<()> {
    let evs: Vec<InputEvent> = cur
        .iter()
        .enumerate()
        .filter(|(i, e)| prev.as_ref().is_none_or(|p| p[*i] != **e))
        .map(|(_, e)| InputEvent::new(e.0, e.1, e.2))
        .collect();
    *prev = Some(cur);
    if evs.is_empty() {
        Ok(())
    } else {
        vd.emit(&evs)
    }
}

/// Efeito no pad real + último dado enviado (dedupe e limite de taxa dos updates).
struct Fx {
    eff: FFEffect,
    th: Throttle<FFEffectData>,
    gate: PlayGate,
    /// replay.length do último upload (0 = infinito)
    len: u16,
}

fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Aplica ao pad real os updates adiados cujo intervalo já venceu.
fn flush_pending(rb: &Mutex<Stats>, fx: &mut HashMap<i16, Fx>) -> io::Result<()> {
    let now = now_ms();
    for s in fx.values_mut() {
        if s.gate.tick(now, s.len) {
            rb.lock().unwrap().plays_sent += 1;
            if let Err(e) = s.eff.play(1) {
                if errno(&e) == libc::ENODEV {
                    return Err(e);
                }
                log!("FF keepalive failed: {e}");
            }
        }
        if let Some(d) = s.th.tick(now) {
            rb.lock().unwrap().sent += 1;
            if let Err(e) = s.eff.update(d) {
                if errno(&e) == libc::ENODEV {
                    return Err(e);
                }
                log!("FF update failed: {e}");
            }
        }
    }
    Ok(())
}

fn handle_ff(
    sh: &Shared,
    rb: &Mutex<Stats>,
    dev: &mut RawDevice,
    vd: &mut VirtualDevice,
    fx: &mut HashMap<i16, Fx>,
) -> io::Result<()> {
    let evs: Vec<InputEvent> = match vd.fetch_events() {
        Ok(i) => i.collect(),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
        Err(e) => return Err(e),
    };
    for ev in evs {
        match ev.destructure() {
            EventSummary::UInput(e, UInputCode::UI_FF_UPLOAD, _) => {
                let mut up = vd.process_ff_upload(e)?;
                let vid = up.effect_id(); // id virtual do efeito (não o request id)
                let mut data = up.effect();
                let debug = sh.debug.load(Ordering::Relaxed);
                let before = debug.then(|| format!("{:?} len={}ms", data.kind, data.replay.length));
                if !dev
                    .supported_ff()
                    .is_some_and(|s| s.contains(FFEffectCode::FF_CONSTANT))
                {
                    constant_to_rumble(&mut data.kind); // replay e trigger seguem como vieram
                }
                let cfg = sh.cfg.lock().unwrap().clone();
                if cfg.merge_motors {
                    merge_motors(&mut data.kind);
                }
                if matches!(data.kind, FFEffectKind::Rumble { .. }) {
                    rb.lock().unwrap().recv += 1;
                }
                let after = before.as_ref().map(|_| format!("{:?}", data.kind));
                let rumble = matches!(data.kind, FFEffectKind::Rumble { .. });
                let len = data.replay.length;
                let r = match fx.get_mut(&vid) {
                    Some(s) => {
                        s.len = len;
                        match s.th.offer(now_ms(), data) {
                            Some(d) => {
                                rb.lock().unwrap().sent += u64::from(rumble);
                                s.eff.update(d)
                            }
                            None => Ok(()), // igual ao enviado ou adiado: responde sucesso ao virtual
                        }
                    }
                    None => dev.upload_ff_effect(data).map(|eff| {
                        rb.lock().unwrap().sent += u64::from(rumble);
                        fx.insert(
                            vid,
                            Fx {
                                eff,
                                th: Throttle::new(data, now_ms()),
                                gate: PlayGate::default(),
                                len,
                            },
                        );
                    }),
                };
                if let Err(e) = &r {
                    log!("FF upload failed: {e}");
                }
                if let (Some(b), Some(a)) = (before, after) {
                    log!("ff upload v{vid}: {b} -> {a}");
                }
                up.set_retval(r.map_or_else(|e| -errno(&e), |_| 0));
            }
            EventSummary::UInput(e, UInputCode::UI_FF_ERASE, _) => {
                let mut er = vd.process_ff_erase(e)?;
                fx.remove(&(er.effect_id() as i16)); // Drop faz EVIOCRMFF no pad real
                er.set_retval(0);
            }
            EventSummary::ForceFeedback(_, code, value) => {
                if sh.debug.load(Ordering::Relaxed) {
                    log!("ff play v{} = {value}", code.0);
                }
                let r = if code == FFEffectCode::FF_GAIN {
                    dev.set_ff_gain(value as u16)
                } else if let Some(s) = fx.get_mut(&(code.0 as i16)) {
                    if value > 0 {
                        let mut c = rb.lock().unwrap();
                        c.plays_recv += 1;
                        if s.gate.play(now_ms(), s.len) {
                            c.plays_sent += 1;
                            drop(c);
                            s.eff.play(value)
                        } else {
                            Ok(()) // efeito real ainda tocando: o keepalive reinicia perto do fim
                        }
                    } else {
                        s.gate.stop();
                        s.eff.play(value)
                    }
                } else {
                    Ok(())
                };
                if let Err(e) = r {
                    if errno(&e) == libc::ENODEV {
                        return Err(e);
                    }
                    log!("FF failed: {e}");
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn session(
    sh: &Shared,
    rb: &Mutex<Stats>,
    dev: &mut RawDevice,
    tr: &mut Translator,
    ff: bool,
    mode: Mode,
    epoch: u64,
) -> io::Result<End> {
    let mut vd = make_virtual(mode, ff)?;
    set_nonblock(vd.as_raw_fd());
    let mut fx: HashMap<i16, Fx> = HashMap::new();
    let mut prev = None;
    emit_diff(&mut vd, &mut prev, render(mode, &tr.logical()))?;
    loop {
        if sh.epoch.load(Ordering::Relaxed) != epoch {
            return Ok(End::Restart);
        }
        let mut fds = [
            libc::pollfd {
                fd: dev.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: vd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, 50) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Ok(End::Gone);
        }
        if fds[0].revents & libc::POLLIN != 0 {
            match dev.fetch_events() {
                Ok(it) => it.for_each(|e| tr.feed(e.event_type().0, e.code(), e.value())),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if errno(&e) == libc::ENODEV => return Ok(End::Gone),
                Err(e) => return Err(e),
            }
            emit_diff(&mut vd, &mut prev, render(mode, &tr.logical()))?;
        }
        if fds[1].revents & libc::POLLIN != 0 {
            match handle_ff(sh, rb, dev, &mut vd, &mut fx) {
                Err(e) if errno(&e) == libc::ENODEV => return Ok(End::Gone),
                r => r?,
            }
        }
        match flush_pending(rb, &mut fx) {
            Err(e) if errno(&e) == libc::ENODEV => return Ok(End::Gone),
            r => r?,
        }
    }
}

fn pad_thread(sh: Arc<Shared>, mut dev: RawDevice, caps: Caps, mapping: Mapping, info: PadInfo) {
    let mut tr = Translator::new(&caps, &mapping);
    // estado inicial do pad real (botões já apertados, sticks fora do centro)
    if let Ok(st) = dev.get_abs_state() {
        for a in &caps.abs {
            tr.feed(translate::EV_ABS, a.0, st[a.0 as usize].value);
        }
    }
    if let Ok(ks) = dev.get_key_state() {
        for k in &caps.keys {
            tr.feed(translate::EV_KEY, *k, ks.contains(KeyCode(*k)) as i32);
        }
    }
    let rb = Arc::new(Mutex::new(Stats::default()));
    sh.rumbles
        .lock()
        .unwrap()
        .insert(info.path.clone(), (info.id.clone(), rb.clone()));
    let ff = dev
        .supported_ff()
        .is_some_and(|s| s.contains(FFEffectCode::FF_RUMBLE));
    let mut off = false;
    loop {
        let (mode, epoch) = (
            sh.cfg.lock().unwrap().mode,
            sh.epoch.load(Ordering::Relaxed),
        );
        if mode == Mode::Off {
            off = true;
            break;
        }
        match session(&sh, &rb, &mut dev, &mut tr, ff, mode, epoch) {
            Ok(End::Restart) => log!(
                "{}: recreating virtual pad ({})",
                info.id,
                sh.cfg.lock().unwrap().mode.as_str()
            ),
            Ok(End::Gone) => {
                log!("{}: disconnected", info.id);
                break;
            }
            Err(e) => {
                log!("{}: session ended: {e}", info.id);
                break;
            }
        }
    }
    sh.rumbles.lock().unwrap().remove(&info.path);
    if off {
        // fecha o fd (solta o grab; o virtual e os efeitos FF já caíram com a sessão) e devolve as permissões
        drop(dev);
        log!("{}: mode off, raw pad released", info.id);
        if !sh.no_hide {
            restore(&info.path);
        }
        sh.offlisted.lock().unwrap().insert(info.path);
    } else {
        sh.pads.lock().unwrap().remove(&info.path);
    }
}

/// Syspaths a disparar no udev: o input device (pai do eventN), o eventN e os jsN irmãos.
fn syspaths(event: &Path) -> Vec<PathBuf> {
    let Some(n) = event.file_name() else {
        return vec![];
    };
    let class = Path::new("/sys/class/input");
    let dev = class.join(n).join("device");
    let mut v = vec![dev.clone(), class.join(n)];
    for e in std::fs::read_dir(&dev).into_iter().flatten().flatten() {
        let name = e.file_name();
        if name
            .to_string_lossy()
            .strip_prefix("js")
            .is_some_and(|r| r.parse::<u32>().is_ok())
        {
            v.push(class.join(name));
        }
    }
    v
}

fn udevadm(args: &[&str], paths: &[PathBuf]) {
    match std::process::Command::new("udevadm")
        .args(args)
        .args(paths)
        .status()
    {
        Ok(s) if s.success() => {}
        r => log!("udevadm {} {paths:?}: {r:?}", args.join(" ")),
    }
}

/// Reaplica as regras do udev (input 0660 + ACL uaccess) no eventN e no jsN do pad.
/// Só devolve as permissões depois que a regra de esconder foi apagada.
fn restore(event: &Path) {
    udevadm(
        &["trigger", "--action=change", "--settle"],
        &syspaths(event),
    );
}

/// Remove+add sintéticos: Steam/SDL/libinput fecham o fd do pad cru e o add reaplica as regras (agora 0600).
fn recycle(event: &Path) {
    let p = syspaths(event);
    udevadm(&["trigger", "--action=remove"], &p);
    udevadm(&["trigger", "--action=add", "--settle"], &p);
}

/// Sobe de `start` até o diretório do dispositivo USB (tem `authorized` e `idVendor`; as interfaces só têm `authorized`).
fn find_usb_dir(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| d.join("authorized").is_file() && d.join("idVendor").exists())
        .map(Path::to_path_buf)
}

/// Só reconecta dispositivo USB cujas interfaces são todas HID (classe 03): nunca hub, disco
/// (o disco raiz pode ser USB) ou dispositivo composto com outra função.
fn only_hid(dir: &Path) -> bool {
    let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_string()) else {
        return false;
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    let classes: Vec<String> = rd
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{name}:"))
        })
        .filter_map(|e| std::fs::read_to_string(e.path().join("bInterfaceClass")).ok())
        .map(|c| c.trim().to_string())
        .collect();
    !classes.is_empty() && classes.iter().all(|c| c == "03")
}

/// Replug de verdade no kernel (authorized 0 -> 1): todo fd aberto no nó antigo recebe ENODEV e o pad
/// reaparece com nó novo, já 0600 pela regra. `false` (sem USB, ex. Bluetooth): cai no remove/add sintético.
fn replug(event: &Path) -> bool {
    let usb = event.file_name().and_then(|n| {
        std::fs::canonicalize(Path::new("/sys/class/input").join(n).join("device")).ok()
    });
    let Some(dir) = usb
        .as_deref()
        .and_then(find_usb_dir)
        .filter(|d| only_hid(d))
    else {
        log!(
            "{}: replug unavailable; using synthetic remove/add",
            event.display()
        );
        recycle(event);
        return false;
    };
    log!("replug usb {}", dir.display());
    let auth = dir.join("authorized");
    for v in ["0", "1"] {
        if let Err(e) = std::fs::write(&auth, v) {
            log!("replug {}: {e}", auth.display());
            return false;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    true
}

/// Texto da regra: uma linha por vendor:product assumido, depois do 70-uaccess e antes do 73-seat-late.
fn rule_text(ids: &BTreeSet<String>) -> String {
    let mut s =
        String::from("# gerado pelo pad360 (daemon em xinput/dinput); apagado em off e ao sair\n");
    for id in ids {
        let Some((v, p)) = id.split_once(':') else {
            continue;
        };
        s += &format!(
            "SUBSYSTEM==\"input\", KERNEL==\"event*|js*\", ATTRS{{idVendor}}==\"{v}\", ATTRS{{idProduct}}==\"{p}\", GROUP=\"root\", MODE=\"0600\", TAG-=\"uaccess\"\n"
        );
    }
    s
}

/// Grava (ou apaga, se vazio) a regra e recarrega o udev. Sem efeito com PAD360_NO_HIDE.
fn set_rule(sh: &Shared, ids: BTreeSet<String>) {
    if sh.no_hide {
        return;
    }
    let mut cur = sh.rule.lock().unwrap();
    let path = config::udev_rule_path();
    let existed = path.exists();
    if *cur == ids && (existed == !ids.is_empty()) {
        return;
    }
    if ids.is_empty() {
        if let Err(e) = std::fs::remove_file(&path).or_else(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        }) {
            log!("udev rule {}: {e}", path.display());
        }
    } else {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&path, rule_text(&ids)) {
            log!("udev rule {}: {e}", path.display());
        }
    }
    *cur = ids;
    udevadm(&["control", "--reload"], &[]);
}

fn rule_add(sh: &Shared, id: &str) {
    let mut ids = sh.rule.lock().unwrap().clone();
    if ids.insert(id.to_string()) {
        set_rule(sh, ids);
    }
}

/// Ids de todos os pads conhecidos (assumidos ou só listados).
fn known_ids(sh: &Shared) -> BTreeSet<String> {
    sh.pads
        .lock()
        .unwrap()
        .values()
        .map(|p| p.id.clone())
        .collect()
}

static TERM: AtomicBool = AtomicBool::new(false);
extern "C" fn on_term(_: libc::c_int) {
    TERM.store(true, Ordering::Relaxed);
}

/// SIGTERM/SIGINT: apaga a regra e devolve as permissões dos pads.
fn shutdown(sh: &Shared) -> ! {
    log!("pad360: shutting down");
    set_rule(sh, BTreeSet::new());
    if !sh.no_hide {
        for p in sh.pads.lock().unwrap().keys() {
            restore(p);
        }
    }
    std::process::exit(0);
}

fn scan(sh: &Arc<Shared>, known: &mut HashSet<String>) {
    let cfg = sh.cfg.lock().unwrap().clone();
    // pads só listados que sumiram, ou que voltam a ser assumidos fora do off
    let mut leaving = vec![];
    sh.offlisted.lock().unwrap().retain(|p| {
        let keep = cfg.mode == Mode::Off && p.exists();
        if !keep {
            sh.pads.lock().unwrap().remove(p);
            if p.exists() {
                leaving.push(p.clone());
            }
        }
        keep
    });
    // saiu do off: fecha o fd que Steam/SDL abriram no pad cru antes de assumir
    // (o nó novo aparece pelo inotify; o velho é ignorado nesta varredura)
    let mut replugged = HashSet::new();
    if !sh.no_hide {
        for p in leaving {
            if replug(&p) {
                replugged.insert(p);
            }
        }
    }
    for path in event_nodes() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if known.contains(&name)
            || replugged.contains(&path)
            || sh.pads.lock().unwrap().contains_key(&path)
        {
            continue;
        }
        let Ok(mut dev) = RawDevice::open(&path) else {
            continue;
        }; // sem permissão: tenta de novo na próxima varredura
        let Some((caps, info, mapping)) = inspect(&path, &dev, &cfg, &sh.maps.read().unwrap())
        else {
            known.insert(name);
            continue;
        };
        if cfg.mode == Mode::Off {
            log!("pad (off): {}", info.line());
            sh.pads.lock().unwrap().insert(path.clone(), info);
            sh.offlisted.lock().unwrap().insert(path);
            continue; // dev fecha aqui
        }
        rule_add(sh, &info.id); // antes do grab: nós novos já nascem 0600
        if let Err(e) = dev.grab() {
            log!("{}: EVIOCGRAB failed ({e}); skipping", path.display());
            known.insert(name);
            continue;
        }
        set_nonblock(dev.as_raw_fd());
        if !sh.no_hide {
            hide(&path);
        }
        log!("pad: {}", info.line());
        if info.origin == Origin::Fallback {
            log!(
                "warning: {} has no mapping in the database; using the default layout (PS2)",
                info.id
            );
        }
        sh.pads.lock().unwrap().insert(path, info.clone());
        let sh2 = sh.clone();
        std::thread::spawn(move || pad_thread(sh2, dev, caps, mapping, info));
    }
}

/// Lê eventos do inotify e devolve os nomes criados/removidos.
fn drain_inotify(fd: i32) -> Vec<String> {
    let mut buf = [0u8; 4096];
    let mut names = vec![];
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    let mut off = 0usize;
    while n > 0 && off + 16 <= n as usize {
        let len = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
        let raw = &buf[off + 16..(off + 16 + len).min(n as usize)];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        names.push(String::from_utf8_lossy(&raw[..end]).to_string());
        off += 16 + len;
    }
    names
}

fn handle_client(sh: &Shared, mut s: UnixStream) -> io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    io::BufReader::new(&s).read_line(&mut line)?;
    let w: Vec<&str> = line.split_whitespace().collect();
    let reply = match w.as_slice() {
        ["learn-save", ..] => {
            let l = line.trim().strip_prefix("learn-save").unwrap_or("").trim();
            match crate::mapping::save_line(l) {
                Ok(()) => {
                    *sh.maps.write().unwrap() = Mappings::load();
                    "ok: saved".to_string()
                }
                Err(e) => format!("error: {e}"),
            }
        }
        ["reload"] => {
            *sh.maps.write().unwrap() = Mappings::load();
            "ok: reloaded".to_string()
        }
        ["mode"] => sh.cfg.lock().unwrap().mode.as_str().to_string(),
        ["mode", m] => match Mode::parse(m) {
            None => "error: mode must be xinput, dinput or off".to_string(),
            Some(m) => {
                let mut c = sh.cfg.lock().unwrap();
                let mut msg = format!("ok: {}", m.as_str());
                if c.mode != m {
                    c.mode = m;
                    // regra udev antes de acordar as threads/scan (que fazem o trigger e o grab)
                    set_rule(
                        sh,
                        if m == Mode::Off {
                            BTreeSet::new()
                        } else {
                            known_ids(sh)
                        },
                    );
                    if let Err(e) = c.save() {
                        msg += &format!(" (warning: config not saved: {e})");
                    }
                    sh.epoch.fetch_add(1, Ordering::Relaxed);
                }
                msg
            }
        },
        ["list"] => {
            let mut v: Vec<String> = sh.pads.lock().unwrap().values().map(|p| p.line()).collect();
            v.sort();
            if v.is_empty() {
                "no pads".to_string()
            } else {
                v.join("\n")
            }
        }
        ["debug", v @ ("on" | "off")] => {
            sh.debug.store(*v == "on", Ordering::Relaxed);
            format!("ok: debug {v} (see: journalctl -u pad360 -f)")
        }
        ["rumble"] | ["rumble", "reset"] => {
            let reset = w.len() == 2;
            let mut v: Vec<String> = sh
                .rumbles
                .lock()
                .unwrap()
                .iter()
                .map(|(p, (id, r))| {
                    let mut r = r.lock().unwrap();
                    if reset {
                        *r = Stats::default();
                    }
                    format!("{}  {id}  {}", p.display(), r.status())
                })
                .collect();
            v.sort();
            if v.is_empty() {
                "no pads".to_string()
            } else {
                v.join("\n")
            }
        }
        _ => "error: commands: mode [xinput|dinput|off] | list | debug on|off | rumble [reset] | reload | learn-save <line>"
            .to_string(),
    };
    writeln!(s, "{reply}")
}

fn serve(sh: Arc<Shared>) -> io::Result<()> {
    let path = config::socket_path();
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path)?;
    if sh.no_hide {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    } else {
        let c = cstr(&path);
        unsafe {
            let gr = libc::getgrnam(c"input".as_ptr());
            let gid = if gr.is_null() { 0 } else { (*gr).gr_gid };
            libc::chown(c.as_ptr(), 0, gid);
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660))?;
    }
    for c in l.incoming().flatten() {
        if let Err(e) = handle_client(&sh, c) {
            log!("socket: {e}");
        }
    }
    Ok(())
}

pub fn run() -> io::Result<()> {
    let cfg = Config::load();
    log!(
        "pad360: mode {}, merge_motors={}",
        cfg.mode.as_str(),
        cfg.merge_motors
    );
    let sh = Arc::new(Shared::new(cfg, Mappings::load(), config::no_hide()));
    if sh.cfg.lock().unwrap().mode == Mode::Off {
        set_rule(&sh, BTreeSet::new()); // sobra de um daemon que morreu sem limpar
    }
    unsafe {
        libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_term as *const () as libc::sighandler_t);
    }
    let sh2 = sh.clone();
    std::thread::spawn(move || {
        if let Err(e) = serve(sh2) {
            log!("control socket unavailable: {e}");
        }
    });
    let ifd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if ifd < 0
        || unsafe {
            libc::inotify_add_watch(
                ifd,
                c"/dev/input".as_ptr(),
                libc::IN_CREATE | libc::IN_DELETE,
            )
        } < 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut known = HashSet::new();
    let (mut seen, mut idle) = (sh.epoch.load(Ordering::Relaxed), 0);
    loop {
        scan(&sh, &mut known);
        // acorda a cada 500 ms para notar a troca de modo; a cada 10 s tenta de novo nós sem permissão
        loop {
            let mut p = libc::pollfd {
                fd: ifd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ev = unsafe { libc::poll(&mut p, 1, 500) } > 0;
            if TERM.load(Ordering::Relaxed) {
                shutdown(&sh);
            }
            let ep = sh.epoch.load(Ordering::Relaxed);
            idle += 1;
            if ev {
                std::thread::sleep(Duration::from_millis(200)); // udev ajustar permissões
                for n in drain_inotify(ifd) {
                    known.remove(&n);
                }
            }
            if ev || ep != seen || idle >= 20 {
                (seen, idle) = (ep, 0);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::FFEnvelope;
    use std::io::Read;

    #[test]
    fn usb_dir() {
        let t = std::env::temp_dir().join(format!("pad360-usb-{}", std::process::id()));
        let iface = t.join("usb1/1-2/1-2:1.0/input/input5");
        std::fs::create_dir_all(&iface).unwrap();
        let usb = t.join("usb1/1-2");
        for f in [
            usb.join("authorized"),
            usb.join("idVendor"),
            t.join("usb1/1-2/1-2:1.0/authorized"),
        ] {
            std::fs::write(f, "1").unwrap();
        }
        assert_eq!(find_usb_dir(&iface), Some(usb)); // pula a interface (só `authorized`)
        assert_eq!(
            find_usb_dir(&t.join("usb1/1-2/1-2:1.0/input")),
            find_usb_dir(&iface)
        );
        let bt = t.join("bt/hci0/input7");
        std::fs::create_dir_all(&bt).unwrap();
        assert_eq!(find_usb_dir(&bt), None);
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn only_hid_guard() {
        let base = std::env::temp_dir().join(format!("pad360-hid-{}", std::process::id()));
        let dev = base.join("1-2");
        for (i, c) in [("1-2:1.0", "03"), ("1-2:1.1", "03")] {
            std::fs::create_dir_all(dev.join(i)).unwrap();
            std::fs::write(dev.join(i).join("bInterfaceClass"), format!("{c}\n")).unwrap();
        }
        assert!(only_hid(&dev));
        std::fs::create_dir_all(dev.join("1-2:1.2")).unwrap();
        std::fs::write(dev.join("1-2:1.2").join("bInterfaceClass"), "08\n").unwrap(); // mass storage
        assert!(!only_hid(&dev));
        assert!(!only_hid(&base.join("vazio")));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rule() {
        let ids: BTreeSet<String> = ["0810:0001".to_string(), "1234:abcd".to_string()].into();
        let t = rule_text(&ids);
        assert!(t.contains(r#"SUBSYSTEM=="input", KERNEL=="event*|js*", ATTRS{idVendor}=="0810", ATTRS{idProduct}=="0001", GROUP="root", MODE="0600", TAG-="uaccess""#));
        assert_eq!(t.lines().filter(|l| l.starts_with("SUBSYSTEM")).count(), 2);
        assert_eq!(rule_text(&BTreeSet::new()).lines().count(), 1); // só o comentário
    }

    #[test]
    fn constant() {
        for (l, m) in [
            (0, 0),
            (16384, 32768),
            (-16384, 32768),
            (32767, 65534),
            (-32767, 65534),
            (-32768, 65535),
        ] {
            let mut k = FFEffectKind::Constant {
                level: l,
                envelope: FFEnvelope {
                    attack_length: 0,
                    attack_level: 0,
                    fade_length: 0,
                    fade_level: 0,
                },
            };
            constant_to_rumble(&mut k);
            assert!(
                matches!(k, FFEffectKind::Rumble { strong_magnitude: a, weak_magnitude: b } if a == m && b == 0),
                "{l}"
            );
        }
    }

    #[test]
    fn merge() {
        let mut k = FFEffectKind::Rumble {
            strong_magnitude: 100,
            weak_magnitude: 40000,
        };
        merge_motors(&mut k);
        assert!(matches!(
            k,
            FFEffectKind::Rumble {
                strong_magnitude: 40000,
                weak_magnitude: 0
            }
        ));
        let mut k = FFEffectKind::Damper;
        merge_motors(&mut k);
        assert!(matches!(k, FFEffectKind::Damper));
    }

    /// Env shared by the tests below: config and udev rule go to a temp dir, never to /etc or /run.
    fn test_env() -> PathBuf {
        use std::sync::OnceLock;
        static DIR: OnceLock<PathBuf> = OnceLock::new();
        DIR.get_or_init(|| {
            let d = std::env::temp_dir().join(format!("pad360-test-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            unsafe {
                std::env::set_var("PAD360_CONFIG", d.join("config.toml"));
                std::env::set_var("PAD360_UDEV_RULE", d.join("rules/71-pad360.rules"));
                std::env::set_var("PAD360_MAPPINGS", d.join("mappings.txt"));
            }
            d
        })
        .clone()
    }

    fn shared(no_hide: bool) -> Shared {
        test_env();
        Shared::new(Config::default(), Mappings::embedded(), no_hide)
    }

    fn ask(sh: &Shared, cmd: &str) -> String {
        let (a, mut b) = UnixStream::pair().unwrap();
        writeln!(b, "{cmd}").unwrap();
        handle_client(sh, a).unwrap();
        let mut r = String::new();
        b.read_to_string(&mut r).unwrap();
        r.trim_end().to_string()
    }

    fn pad(path: &str, id: &str) -> PadInfo {
        PadInfo {
            path: path.into(),
            name: "USB Gamepad".into(),
            id: id.into(),
            guid: "g".into(),
            mapping: "m".into(),
            origin: Origin::Fallback,
        }
    }

    #[test]
    fn socket_mode_get_set_and_errors() {
        let sh = shared(true);
        assert_eq!(ask(&sh, "mode"), "xinput");
        assert!(ask(&sh, "mode bogus").starts_with("error"));
        assert_eq!(sh.epoch.load(Ordering::Relaxed), 0);
        assert_eq!(ask(&sh, "mode dinput"), "ok: dinput");
        assert_eq!(ask(&sh, "mode"), "dinput");
        assert_eq!(sh.epoch.load(Ordering::Relaxed), 1);
        // same mode again: no new epoch, so sessions are not recreated
        assert_eq!(ask(&sh, "mode dinput"), "ok: dinput");
        assert_eq!(sh.epoch.load(Ordering::Relaxed), 1);
        // the choice is persisted for the next boot
        let saved = std::fs::read_to_string(config::config_path()).unwrap();
        assert!(saved.contains("dinput"), "{saved}");
        assert!(ask(&sh, "frobnicate").starts_with("error: commands"));
    }

    #[test]
    fn socket_learn_save_validates_and_reloads() {
        let sh = shared(true);
        assert!(ask(&sh, "reload").starts_with("ok"));
        assert!(ask(&sh, "learn-save not a mapping").starts_with("error"));
        let g = guid_hex(&guid(3, 0x1234, 0x5678, 0x0100, "Test Pad"));
        let line = format!("{g},Test Pad,a:b0,b:b1,leftx:a0,platform:Linux,");
        assert_eq!(ask(&sh, &format!("learn-save {line}")), "ok: saved");
        let saved = std::fs::read_to_string(config::mappings_path()).unwrap();
        assert!(saved.contains(&line), "{saved}");
        // the daemon now resolves that pad from the user file
        let (_, origin) = sh
            .maps
            .read()
            .unwrap()
            .resolve(&guid(3, 0x1234, 0x5678, 0x0100, "Test Pad"));
        assert_eq!(origin, Origin::Override);
    }

    #[test]
    fn socket_list_debug_and_rumble() {
        let sh = shared(true);
        assert_eq!(ask(&sh, "list"), "no pads");
        assert_eq!(ask(&sh, "rumble"), "no pads");
        sh.pads.lock().unwrap().insert(
            "/dev/input/event9".into(),
            pad("/dev/input/event9", "0810:0001"),
        );
        let l = ask(&sh, "list");
        assert!(l.contains("0810:0001") && l.contains("fallback"), "{l}");
        assert_eq!(known_ids(&sh), BTreeSet::from(["0810:0001".to_string()]));

        assert!(ask(&sh, "debug on").starts_with("ok: debug on"));
        assert!(sh.debug.load(Ordering::Relaxed));
        ask(&sh, "debug off");
        assert!(!sh.debug.load(Ordering::Relaxed));

        let st = Arc::new(Mutex::new(Stats::default()));
        sh.rumbles
            .lock()
            .unwrap()
            .insert("/dev/input/event9".into(), ("0810:0001".into(), st.clone()));
        assert!(ask(&sh, "rumble").contains("0810:0001"));
        assert!(ask(&sh, "rumble reset").contains("0810:0001"));
    }

    #[test]
    fn udev_rule_is_written_and_removed() {
        let sh = shared(false);
        let path = config::udev_rule_path();
        set_rule(&sh, BTreeSet::from(["0810:0001".to_string()]));
        let t = std::fs::read_to_string(&path).unwrap();
        assert!(t.contains("0810") && t.contains("0001"), "{t}");
        // same ids again: nothing to do
        set_rule(&sh, BTreeSet::from(["0810:0001".to_string()]));
        set_rule(&sh, BTreeSet::new());
        assert!(!path.exists());
        // no_hide (unprivileged mode) never touches the rule
        let sh = shared(true);
        set_rule(&sh, BTreeSet::from(["1234:abcd".to_string()]));
        assert!(!path.exists());
    }

    #[test]
    fn inotify_reports_created_and_removed_names() {
        let dir = test_env().join("watch");
        std::fs::create_dir_all(&dir).unwrap();
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        let c = cstr(&dir);
        assert!(
            unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CREATE | libc::IN_DELETE) }
                >= 0
        );
        std::fs::write(dir.join("event77"), "").unwrap();
        std::fs::remove_file(dir.join("event77")).unwrap();
        let names = drain_inotify(fd);
        assert_eq!(names, ["event77", "event77"]);
        assert!(drain_inotify(fd).is_empty());
        unsafe { libc::close(fd) };
    }

    #[test]
    fn pad_info_line_and_local_scan() {
        let l = pad("/dev/input/event3", "0810:0001").line();
        assert!(
            l.starts_with("/dev/input/event3  0810:0001") && l.contains("mapping=fallback"),
            "{l}"
        );
        // reads /dev/input without grabbing anything; the result depends on the machine
        let _ = local_list();
        assert!(event_nodes().windows(2).all(|w| w[0] <= w[1]));
    }
}
