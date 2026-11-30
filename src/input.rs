//! Comandos de navegação e suporte a controles (gamepads) via evdev.
//!
//! Os controles são lidos direto de /dev/input, então funcionam mesmo quando
//! outro app (ex.: o navegador em modo quiosque) está em primeiro plano. Assim
//! Select + Start consegue fechar o app e voltar para o Smart TV.
//!
//! No Modo Jogo, a Steam fica com o controle físico e cria um controle
//! virtual. Para não ler cada botão duas vezes, seguimos a mesma lista de
//! dispositivos ignorados que a Steam passa para os jogos (variáveis do SDL).
//!
//! Com um site aberto, o controle vira teclado e mouse (ver `web_action`).

use crate::launcher::Launcher;
use crate::vinput::{self, Action};
use crate::{platform, touchpad};
use eframe::egui;
use evdev::{AbsoluteAxisCode, Device, EventSummary, KeyCode};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
    Home,
    Menu,
}

impl Nav {
    pub fn parse(s: &str) -> Option<Nav> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "up" => Nav::Up,
            "down" => Nav::Down,
            "left" => Nav::Left,
            "right" => Nav::Right,
            "select" | "ok" => Nav::Select,
            "back" => Nav::Back,
            "home" => Nav::Home,
            "menu" => Nav::Menu,
            _ => return None,
        })
    }
}

const REPEAT_DELAY: Duration = Duration::from_millis(420);
const REPEAT_RATE: Duration = Duration::from_millis(110);
const SCROLL_DELAY: Duration = Duration::from_millis(300);
const SCROLL_RATE: Duration = Duration::from_millis(70);
/// Intervalo de atualização do mouse pelo analógico (~125 Hz).
const POINTER_TICK: Duration = Duration::from_millis(8);
/// Velocidade do mouse com o analógico direito no máximo, em pixels/s.
const POINTER_SPEED: f32 = 1600.0;
const POINTER_DEADZONE: f32 = 0.15;

/// O que um controle produziu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadOut {
    /// D-pad / analógico esquerdo, A, B, Select + Start (Home), Guide.
    Nav(Nav),
    /// Select ou Start apertados sozinhos (Voltar / Energia no Smart TV).
    Alone(Nav),
    /// Analógico direito ou touchpad.
    Pointer(i32, i32),
    /// R2 ou apertar o touchpad.
    Click(bool),
    /// L1 (+1, sobe) / R1 (-1, desce) ou dois dedos no touchpad.
    Scroll(i32),
    /// □ / X
    PlayPause,
    /// △ / Y
    PageBack,
}

/// Num site, o controle vira teclado e mouse:
/// setas, ✕ = Enter, ○ = Esc, □ = espaço (play/pausa), △ = Alt+← (página
/// anterior), analógico direito/touchpad = mouse, R2 = clique, L1/R1 = rolar.
/// Select ou Start sozinhos não fazem nada: podem ser o clique do touchpad
/// no layout padrão da Steam.
pub fn web_action(out: PadOut) -> Option<Action> {
    Some(match out {
        PadOut::Nav(Nav::Up) => Action::Key(KeyCode::KEY_UP),
        PadOut::Nav(Nav::Down) => Action::Key(KeyCode::KEY_DOWN),
        PadOut::Nav(Nav::Left) => Action::Key(KeyCode::KEY_LEFT),
        PadOut::Nav(Nav::Right) => Action::Key(KeyCode::KEY_RIGHT),
        PadOut::Nav(Nav::Select) => Action::Key(KeyCode::KEY_ENTER),
        PadOut::Nav(Nav::Back) => Action::Key(KeyCode::KEY_ESC),
        PadOut::Pointer(dx, dy) => Action::Move(dx, dy),
        PadOut::Click(down) => Action::Button(KeyCode::BTN_LEFT, down),
        PadOut::Scroll(n) => Action::Wheel(n),
        PadOut::PlayPause => Action::Key(KeyCode::KEY_SPACE),
        PadOut::PageBack => Action::AltKey(KeyCode::KEY_LEFT),
        PadOut::Nav(Nav::Home | Nav::Menu) | PadOut::Alone(_) => return None,
    })
}

/// O Smart TV foi aberto pela Steam (Modo Jogo ou atalho na biblioteca)?
pub fn launched_by_steam() -> bool {
    platform::in_gamescope()
        || ["SteamGameId", "SDL_GAMECONTROLLER_IGNORE_DEVICES", "SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT"]
            .iter()
            .any(|v| std::env::var_os(v).is_some())
}

/// Converter o controle em teclado e mouse nos sites? Fora da Steam e com ela
/// aberta, o layout de desktop da Steam já faz isso, e seria em dobro.
pub fn should_translate() -> bool {
    launched_by_steam() || !crate::steam::steam_running()
}

/// Filtro de dispositivos que a Steam passa para os jogos:
/// `SDL_GAMECONTROLLER_IGNORE_DEVICES` (ignorar estes) ou
/// `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` (ignorar todos, menos estes).
/// Formato: `0x28de/0x1205,0x045e/0x028e`.
#[derive(Default, Debug)]
pub struct DeviceFilter {
    ignore: HashSet<(u16, u16)>,
    only: Option<HashSet<(u16, u16)>>,
}

impl DeviceFilter {
    pub fn from_env() -> Self {
        let read = |var: &str| std::env::var(var).ok().map(|v| parse_id_list(&v));
        Self {
            ignore: read("SDL_GAMECONTROLLER_IGNORE_DEVICES").unwrap_or_default(),
            only: read("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT").filter(|s| !s.is_empty()),
        }
    }

    pub fn allows(&self, vendor: u16, product: u16) -> bool {
        let id = (vendor, product);
        !self.ignore.contains(&id) && self.only.as_ref().is_none_or(|only| only.contains(&id))
    }
}

fn parse_id_list(s: &str) -> HashSet<(u16, u16)> {
    let hex = |v: &str| u16::from_str_radix(v.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok();
    s.split(',')
        .filter_map(|pair| {
            let (v, p) = pair.split_once('/')?;
            Some((hex(v)?, hex(p)?))
        })
        .collect()
}

pub struct PadInfo {
    pub path: PathBuf,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub used: bool,
}

/// Controles conectados agora (para o `smart-tv --info`).
pub fn list_gamepads() -> Vec<PadInfo> {
    let filter = DeviceFilter::from_env();
    evdev::enumerate()
        .filter(|(_, dev)| is_gamepad(dev))
        .map(|(path, dev)| {
            let id = dev.input_id();
            PadInfo {
                path,
                name: dev.name().unwrap_or("?").to_owned(),
                vendor: id.vendor(),
                product: id.product(),
                used: filter.allows(id.vendor(), id.product()),
            }
        })
        .collect()
}

/// Procura controles a cada 3 s (suporta conectar/desconectar com o app aberto).
pub fn spawn_gamepads(tx: Sender<Nav>, ctx: egui::Context, launcher: Launcher) {
    let filter = DeviceFilter::from_env();
    // O touchpad lido pelo hidraw só vale no Modo Jogo: no desktop, o
    // compositor pode já usá-lo como mouse.
    let touchpads = platform::in_gamescope();
    let active = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let emit = move |out: PadOut| {
        if out == PadOut::Click(false) {
            // Soltar o clique sempre passa: R2 pode estar apertado quando o app fecha.
            vinput::send(Action::Button(KeyCode::BTN_LEFT, false));
        }
        if out == PadOut::Nav(Nav::Home) {
            if launcher.stop() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        } else if let Some(running) = launcher.current()
            && !ctx.input(|i| i.focused)
        {
            // Outro app está na frente (ex.: Netflix): o controle é dele.
            // Num site, viramos teclado e mouse.
            if running.pad_mouse
                && let Some(action) = web_action(out)
            {
                vinput::send(action);
            }
            return;
        }
        let (PadOut::Nav(nav) | PadOut::Alone(nav)) = out else { return };
        let _ = tx.send(nav);
        ctx.request_repaint();
    };
    let emit = Arc::new(emit);
    let _ = std::thread::Builder::new().name("gamepad-scan".into()).spawn(move || {
        loop {
            for (path, dev) in evdev::enumerate() {
                let id = dev.input_id();
                if !is_gamepad(&dev)
                    || !filter.allows(id.vendor(), id.product())
                    || !active.lock().unwrap().insert(path.clone())
                {
                    continue;
                }
                let (emit, active) = (emit.clone(), active.clone());
                let _ = std::thread::Builder::new().name("gamepad".into()).spawn(move || {
                    read_device(dev, &*emit);
                    active.lock().unwrap().remove(&path);
                });
            }
            for (path, readable) in if touchpads { touchpad::list() } else { vec![] } {
                if !readable || !active.lock().unwrap().insert(path.clone()) {
                    continue;
                }
                let (emit, active) = (emit.clone(), active.clone());
                let _ = std::thread::Builder::new().name("touchpad".into()).spawn(move || {
                    touchpad::read(&path, &*emit);
                    active.lock().unwrap().remove(&path);
                });
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

fn is_gamepad(dev: &Device) -> bool {
    dev.supported_keys().is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH))
}

/// Faixas dos eixos do controle (o virtual da Steam usa -32768..32767; o
/// DualSense, 0..255).
#[derive(Clone, Copy)]
struct Axes {
    x: (i32, i32),
    y: (i32, i32),
    rx: (i32, i32),
    ry: (i32, i32),
    z: (i32, i32),
    rz: (i32, i32),
    /// Só tratamos Z/RZ como gatilhos se houver RX: em controles genéricos
    /// (DirectInput), Z/RZ costumam ser o analógico direito.
    analog_triggers: bool,
}

impl Axes {
    fn of(dev: &Device) -> Self {
        let mut axes = Axes {
            x: (0, 255),
            y: (0, 255),
            rx: (0, 255),
            ry: (0, 255),
            z: (0, 255),
            rz: (0, 255),
            analog_triggers: false,
        };
        let (mut has_rx, mut has_rz) = (false, false);
        if let Ok(infos) = dev.get_absinfo() {
            for (code, info) in infos {
                let range = (info.minimum(), info.maximum());
                match code {
                    AbsoluteAxisCode::ABS_X => axes.x = range,
                    AbsoluteAxisCode::ABS_Y => axes.y = range,
                    AbsoluteAxisCode::ABS_RX => (axes.rx, has_rx) = (range, true),
                    AbsoluteAxisCode::ABS_RY => axes.ry = range,
                    AbsoluteAxisCode::ABS_Z => axes.z = range,
                    AbsoluteAxisCode::ABS_RZ => (axes.rz, has_rz) = (range, true),
                    _ => {}
                }
            }
        }
        axes.analog_triggers = has_rx && has_rz;
        axes
    }
}

fn read_device(mut dev: Device, emit: &impl Fn(PadOut)) {
    let mut pad = PadState::new(Axes::of(&dev), dev.input_id().vendor());
    let fd = dev.as_raw_fd();
    loop {
        let timeout = match pad.deadline() {
            // Arredonda para cima, para não acordar antes da hora.
            Some(t) => t.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as i32,
            None => -1,
        };
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if ready == 0 {
            pad.on_timer(Instant::now(), emit);
            continue;
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return; // desconectado
        }
        let events: Vec<_> = match dev.fetch_events() {
            Ok(events) => events.collect(),
            Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(_) => return,
        };
        for ev in events {
            pad.handle(ev.destructure(), Instant::now(), emit);
        }
    }
}

struct PadState {
    axes: Axes,
    /// Sony e Nintendo seguem a posição dos botões (BTN_WEST = □); os
    /// controles estilo Xbox, como o virtual da Steam, usam BTN_X (= BTN_NORTH) para o X.
    positional: bool,
    hat: [i32; 2],
    stick: [i32; 2],
    dpad: [bool; 4], // cima, baixo, esquerda, direita
    held: Option<Nav>,
    next_repeat: Option<Instant>,
    combo: Combo,
    /// Analógico direito, de -1 a 1.
    right: [f32; 2],
    pointer_at: Option<Instant>,
    pointer_acc: [f32; 2],
    trigger: bool,
    tr2: bool,
    click: bool,
    scroll: i32,
    next_scroll: Option<Instant>,
}

impl PadState {
    fn new(axes: Axes, vendor: u16) -> Self {
        Self {
            axes,
            positional: matches!(vendor, 0x054c | 0x057e),
            hat: [0; 2],
            stick: [0; 2],
            dpad: [false; 4],
            held: None,
            next_repeat: None,
            combo: Combo::default(),
            right: [0.0; 2],
            pointer_at: None,
            pointer_acc: [0.0; 2],
            trigger: false,
            tr2: false,
            click: false,
            scroll: 0,
            next_scroll: None,
        }
    }

    fn deadline(&self) -> Option<Instant> {
        [self.next_repeat, self.next_scroll, self.pointer_at.map(|t| t + POINTER_TICK)].into_iter().flatten().min()
    }

    fn on_timer(&mut self, now: Instant, emit: &impl Fn(PadOut)) {
        // Direção segurada: repete, como o controle remoto de uma TV.
        if let (Some(nav), Some(t)) = (self.held, self.next_repeat)
            && now >= t
        {
            emit(PadOut::Nav(nav));
            self.next_repeat = Some(now + REPEAT_RATE);
        }
        if let Some(t) = self.next_scroll
            && now >= t
        {
            emit(PadOut::Scroll(self.scroll));
            self.next_scroll = Some(now + SCROLL_RATE);
        }
        if let Some(last) = self.pointer_at
            && now >= last + POINTER_TICK
        {
            let dt = (now - last).as_secs_f32().min(0.05);
            let (vx, vy) = pointer_velocity(self.right[0], self.right[1]);
            self.pointer_acc[0] += vx * dt;
            self.pointer_acc[1] += vy * dt;
            let (dx, dy) = (self.pointer_acc[0].trunc(), self.pointer_acc[1].trunc());
            self.pointer_acc[0] -= dx;
            self.pointer_acc[1] -= dy;
            if dx != 0.0 || dy != 0.0 {
                emit(PadOut::Pointer(dx as i32, dy as i32));
            }
            self.pointer_at = Some(now);
        }
    }

    fn set_click(&mut self, emit: &impl Fn(PadOut)) {
        let click = self.trigger || self.tr2;
        if click != self.click {
            self.click = click;
            emit(PadOut::Click(click));
        }
    }

    fn set_scroll(&mut self, dir: i32, now: Instant, emit: &impl Fn(PadOut)) {
        self.scroll = dir;
        self.next_scroll = (dir != 0).then_some(now + SCROLL_DELAY);
        if dir != 0 {
            emit(PadOut::Scroll(dir));
        }
    }

    fn handle(&mut self, ev: EventSummary, now: Instant, emit: &impl Fn(PadOut)) {
        let (square, triangle) =
            if self.positional { (KeyCode::BTN_WEST, KeyCode::BTN_NORTH) } else { (KeyCode::BTN_NORTH, KeyCode::BTN_WEST) };
        match ev {
            EventSummary::Key(_, code, value) => {
                let dpad_index = match code {
                    KeyCode::BTN_DPAD_UP => Some(0),
                    KeyCode::BTN_DPAD_DOWN => Some(1),
                    KeyCode::BTN_DPAD_LEFT => Some(2),
                    KeyCode::BTN_DPAD_RIGHT => Some(3),
                    _ => None,
                };
                if let Some(i) = dpad_index {
                    self.dpad[i] = value != 0;
                } else {
                    let pressed = value == 1;
                    let out = match code {
                        KeyCode::BTN_SELECT | KeyCode::BTN_START if value == 1 => {
                            self.combo.press(code == KeyCode::BTN_SELECT).map(PadOut::Nav)
                        }
                        KeyCode::BTN_SELECT | KeyCode::BTN_START if value == 0 => {
                            self.combo.release(code == KeyCode::BTN_SELECT).map(PadOut::Alone)
                        }
                        KeyCode::BTN_TR2 if value != 2 => {
                            self.tr2 = pressed;
                            self.set_click(emit);
                            None
                        }
                        KeyCode::BTN_TL if value != 2 => {
                            self.set_scroll(if pressed { 1 } else { 0 }, now, emit);
                            None
                        }
                        KeyCode::BTN_TR if value != 2 => {
                            self.set_scroll(if pressed { -1 } else { 0 }, now, emit);
                            None
                        }
                        c if pressed && c == square => Some(PadOut::PlayPause),
                        c if pressed && c == triangle => Some(PadOut::PageBack),
                        c if pressed => button_nav(c).map(PadOut::Nav),
                        _ => None,
                    };
                    if let Some(out) = out {
                        emit(out);
                    }
                    return;
                }
            }
            EventSummary::AbsoluteAxis(_, code, value) => match code {
                AbsoluteAxisCode::ABS_HAT0X => self.hat[0] = value.signum(),
                AbsoluteAxisCode::ABS_HAT0Y => self.hat[1] = value.signum(),
                AbsoluteAxisCode::ABS_X => self.stick[0] = stick_dir(value, self.axes.x, self.stick[0]),
                AbsoluteAxisCode::ABS_Y => self.stick[1] = stick_dir(value, self.axes.y, self.stick[1]),
                AbsoluteAxisCode::ABS_RX | AbsoluteAxisCode::ABS_RY => {
                    let (i, range) = if code == AbsoluteAxisCode::ABS_RX { (0, self.axes.rx) } else { (1, self.axes.ry) };
                    self.right[i] = normalize(value, range);
                    let moving = pointer_velocity(self.right[0], self.right[1]) != (0.0, 0.0);
                    if moving && self.pointer_at.is_none() {
                        self.pointer_at = Some(now);
                    } else if !moving {
                        self.pointer_at = None;
                        self.pointer_acc = [0.0; 2];
                    }
                    return;
                }
                AbsoluteAxisCode::ABS_RZ if self.axes.analog_triggers => {
                    let (min, max) = self.axes.rz;
                    let t = (value - min) as f32 / (max - min).max(1) as f32;
                    // Histerese: aperta acima de 60%, solta abaixo de 35%.
                    self.trigger = if self.trigger { t > 0.35 } else { t > 0.6 };
                    self.set_click(emit);
                    return;
                }
                _ => return,
            },
            _ => return,
        }

        let [up, down, left, right] = self.dpad;
        let dir = axis_nav(right as i32 - left as i32, down as i32 - up as i32)
            .or_else(|| axis_nav(self.hat[0], self.hat[1]))
            .or_else(|| axis_nav(self.stick[0], self.stick[1]));
        if dir != self.held {
            self.held = dir;
            self.next_repeat = dir.map(|_| now + REPEAT_DELAY);
            if let Some(nav) = dir {
                emit(PadOut::Nav(nav));
            }
        }
    }
}

/// Select e Start sozinhos agem ao soltar (Voltar / Energia); apertados
/// juntos viram Home. Assim o atalho não dispara as ações individuais.
#[derive(Default)]
struct Combo {
    select: bool,
    start: bool,
    used: bool,
}

impl Combo {
    fn press(&mut self, is_select: bool) -> Option<Nav> {
        if is_select { self.select = true } else { self.start = true }
        if self.select && self.start && !self.used {
            self.used = true;
            return Some(Nav::Home);
        }
        None
    }

    fn release(&mut self, is_select: bool) -> Option<Nav> {
        if is_select { self.select = false } else { self.start = false }
        let single = (!self.used).then_some(if is_select { Nav::Back } else { Nav::Menu });
        if !self.select && !self.start {
            self.used = false;
        }
        single
    }
}

/// Analógico (-1..1) → velocidade do mouse em pixels/s, com zona morta e
/// curva quadrática (preciso devagar, rápido no fim do curso).
fn pointer_velocity(x: f32, y: f32) -> (f32, f32) {
    let r = (x * x + y * y).sqrt();
    if r < POINTER_DEADZONE {
        return (0.0, 0.0);
    }
    let k = ((r - POINTER_DEADZONE) / (1.0 - POINTER_DEADZONE)).min(1.0);
    let speed = POINTER_SPEED * k * k;
    (x / r * speed, y / r * speed)
}

fn normalize(value: i32, (min, max): (i32, i32)) -> f32 {
    let half = (max - min) as f32 / 2.0;
    if half <= 0.0 {
        return 0.0;
    }
    ((value as f32 - (min as f32 + half)) / half).clamp(-1.0, 1.0)
}

fn axis_nav(x: i32, y: i32) -> Option<Nav> {
    match (x, y) {
        (_, y) if y < 0 => Some(Nav::Up),
        (_, y) if y > 0 => Some(Nav::Down),
        (x, _) if x < 0 => Some(Nav::Left),
        (x, _) if x > 0 => Some(Nav::Right),
        _ => None,
    }
}

/// Converte o analógico em -1/0/1 com histerese (evita "tremedeira" no centro).
fn stick_dir(value: i32, (min, max): (i32, i32), prev: i32) -> i32 {
    let half = (max - min) as f32 / 2.0;
    if half <= 0.0 {
        return 0;
    }
    let n = (value as f32 - (min as f32 + half)) / half;
    if n.abs() > 0.6 {
        n.signum() as i32
    } else if n.abs() < 0.3 {
        0
    } else {
        prev
    }
}

fn button_nav(code: KeyCode) -> Option<Nav> {
    Some(match code {
        KeyCode::BTN_SOUTH => Nav::Select, // A / ✕
        KeyCode::BTN_EAST => Nav::Back,    // B / ○
        KeyCode::BTN_MODE => Nav::Home,    // Guide / PS / Xbox (fora do Modo Jogo)
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_ignore_list() {
        let ids = parse_id_list("0x28DE/0x1205,0x045e/0x028e, bad ,0x1/");
        assert_eq!(ids, HashSet::from([(0x28de, 0x1205), (0x045e, 0x028e)]));

        let filter = DeviceFilter { ignore: ids, only: None };
        assert!(!filter.allows(0x045e, 0x028e));
        assert!(filter.allows(0x28de, 0x11ff)); // controle virtual da Steam

        let only = DeviceFilter { ignore: HashSet::new(), only: Some(HashSet::from([(0x28de, 0x11ff)])) };
        assert!(only.allows(0x28de, 0x11ff));
        assert!(!only.allows(0x045e, 0x028e));
    }

    #[test]
    fn select_start_combo() {
        let mut c = Combo::default();
        // Sozinhos: agem ao soltar.
        assert_eq!(c.press(true), None);
        assert_eq!(c.release(true), Some(Nav::Back));
        assert_eq!(c.press(false), None);
        assert_eq!(c.release(false), Some(Nav::Menu));
        // Juntos: Home uma vez, e soltar não dispara Voltar/Energia.
        assert_eq!(c.press(true), None);
        assert_eq!(c.press(false), Some(Nav::Home));
        assert_eq!(c.release(false), None);
        assert_eq!(c.release(true), None);
        // Volta ao normal depois.
        assert_eq!(c.press(true), None);
        assert_eq!(c.release(true), Some(Nav::Back));
    }

    use evdev::{EventType, InputEvent};
    use std::cell::RefCell;

    const STEAM_AXES: Axes = Axes {
        x: (-32768, 32767),
        y: (-32768, 32767),
        rx: (-32768, 32767),
        ry: (-32768, 32767),
        z: (0, 255),
        rz: (0, 255),
        analog_triggers: true,
    };

    /// Alimenta o controle com eventos e devolve o que ele produziu.
    struct Pad {
        state: PadState,
        out: RefCell<Vec<PadOut>>,
        now: Instant,
    }

    impl Pad {
        fn new(vendor: u16) -> Self {
            Self { state: PadState::new(STEAM_AXES, vendor), out: RefCell::default(), now: Instant::now() }
        }
        fn send(&mut self, ty: EventType, code: u16, value: i32) -> Vec<PadOut> {
            let ev = InputEvent::new(ty.0, code, value).destructure();
            self.state.handle(ev, self.now, &|o| self.out.borrow_mut().push(o));
            self.out.take()
        }
        fn key(&mut self, code: KeyCode, value: i32) -> Vec<PadOut> {
            self.send(EventType::KEY, code.0, value)
        }
        fn abs(&mut self, code: AbsoluteAxisCode, value: i32) -> Vec<PadOut> {
            self.send(EventType::ABSOLUTE, code.0, value)
        }
        fn wait(&mut self, ms: u64) -> Vec<PadOut> {
            self.now += Duration::from_millis(ms);
            self.state.on_timer(self.now, &|o| self.out.borrow_mut().push(o));
            self.out.take()
        }
    }

    #[test]
    fn face_buttons_follow_the_controller_layout() {
        // Controle virtual da Steam (estilo Xbox): BTN_NORTH (= BTN_X) é o X/□.
        let mut steam = Pad::new(0x28de);
        assert_eq!(steam.key(KeyCode::BTN_NORTH, 1), vec![PadOut::PlayPause]);
        assert_eq!(steam.key(KeyCode::BTN_WEST, 1), vec![PadOut::PageBack]);
        assert_eq!(steam.key(KeyCode::BTN_SOUTH, 1), vec![PadOut::Nav(Nav::Select)]);
        assert_eq!(steam.key(KeyCode::BTN_SOUTH, 0), vec![]);
        // DualSense direto (driver hid-playstation): BTN_WEST é o □.
        let mut sony = Pad::new(0x054c);
        assert_eq!(sony.key(KeyCode::BTN_WEST, 1), vec![PadOut::PlayPause]);
        assert_eq!(sony.key(KeyCode::BTN_NORTH, 1), vec![PadOut::PageBack]);
    }

    #[test]
    fn select_alone_is_not_a_nav_in_sites() {
        let mut pad = Pad::new(0x28de);
        assert_eq!(pad.key(KeyCode::BTN_SELECT, 1), vec![]);
        assert_eq!(pad.key(KeyCode::BTN_SELECT, 0), vec![PadOut::Alone(Nav::Back)]);
        assert_eq!(web_action(PadOut::Alone(Nav::Back)), None);
        assert_eq!(web_action(PadOut::Nav(Nav::Back)), Some(Action::Key(KeyCode::KEY_ESC)));
    }

    #[test]
    fn trigger_clicks_once_with_hysteresis() {
        let mut pad = Pad::new(0x28de);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RZ, 100), vec![]);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RZ, 200), vec![PadOut::Click(true)]);
        assert_eq!(pad.key(KeyCode::BTN_TR2, 1), vec![]); // digital junto: sem clique duplo
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RZ, 120), vec![]); // ainda acima de 35%
        assert_eq!(pad.key(KeyCode::BTN_TR2, 0), vec![]);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RZ, 10), vec![PadOut::Click(false)]);
    }

    #[test]
    fn shoulder_buttons_scroll_and_repeat() {
        let mut pad = Pad::new(0x28de);
        assert_eq!(pad.key(KeyCode::BTN_TR, 1), vec![PadOut::Scroll(-1)]);
        assert_eq!(pad.wait(200), vec![]);
        assert_eq!(pad.wait(150), vec![PadOut::Scroll(-1)]);
        assert_eq!(pad.wait(80), vec![PadOut::Scroll(-1)]);
        assert_eq!(pad.key(KeyCode::BTN_TR, 0), vec![]);
        assert_eq!(pad.wait(500), vec![]);
        assert_eq!(pad.key(KeyCode::BTN_TL, 1), vec![PadOut::Scroll(1)]);
    }

    #[test]
    fn right_stick_moves_the_pointer() {
        let mut pad = Pad::new(0x28de);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RX, 3000), vec![]); // zona morta
        assert_eq!(pad.state.deadline(), None);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RX, 32767), vec![]);
        // 1600 px/s × 10 ms = 16 px para a direita.
        assert_eq!(pad.wait(10), vec![PadOut::Pointer(16, 0)]);
        assert_eq!(pad.abs(AbsoluteAxisCode::ABS_RX, 0), vec![]);
        assert_eq!(pad.state.deadline(), None);
        assert_eq!(pad.wait(10), vec![]);
    }

    #[test]
    fn dpad_becomes_arrow_keys() {
        let mut pad = Pad::new(0x28de);
        let out = pad.abs(AbsoluteAxisCode::ABS_HAT0Y, 1);
        assert_eq!(out, vec![PadOut::Nav(Nav::Down)]);
        assert_eq!(web_action(out[0]), Some(Action::Key(KeyCode::KEY_DOWN)));
        assert_eq!(pad.wait(430), vec![PadOut::Nav(Nav::Down)]); // segurado: repete
    }

    #[test]
    fn pointer_curve() {
        assert_eq!(pointer_velocity(0.1, 0.0), (0.0, 0.0));
        assert_eq!(pointer_velocity(1.0, 0.0), (POINTER_SPEED, 0.0));
        let (vx, _) = pointer_velocity(0.575, 0.0); // meio do curso útil
        assert!((vx - POINTER_SPEED / 4.0).abs() < 1.0);
    }
}
