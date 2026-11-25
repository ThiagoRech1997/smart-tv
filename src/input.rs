//! Comandos de navegação e suporte a controles (gamepads) via evdev.
//!
//! Os controles são lidos direto de /dev/input, então funcionam mesmo quando
//! outro app (ex.: o navegador em modo quiosque) está em primeiro plano. Assim
//! o botão Home do controle consegue fechar o app e voltar para o Smart TV.

use crate::launcher::Launcher;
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

/// Procura controles a cada 3 s (suporta conectar/desconectar com o app aberto).
pub fn spawn_gamepads(tx: Sender<Nav>, ctx: egui::Context, launcher: Launcher) {
    let active = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let _ = std::thread::Builder::new().name("gamepad-scan".into()).spawn(move || {
        loop {
            for (path, dev) in evdev::enumerate() {
                if !is_gamepad(&dev) || !active.lock().unwrap().insert(path.clone()) {
                    continue;
                }
                let (tx, ctx, launcher, active) = (tx.clone(), ctx.clone(), launcher.clone(), active.clone());
                let _ = std::thread::Builder::new().name("gamepad".into()).spawn(move || {
                    let emit = |nav: Nav| {
                        if nav == Nav::Home && launcher.stop() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        }
                        let _ = tx.send(nav);
                        ctx.request_repaint();
                    };
                    read_device(dev, emit);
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

fn read_device(mut dev: Device, emit: impl Fn(Nav)) {
    let mut ranges = [(0, 255); 2];
    if let Ok(infos) = dev.get_absinfo() {
        for (code, info) in infos {
            if code == AbsoluteAxisCode::ABS_X {
                ranges[0] = (info.minimum(), info.maximum());
            } else if code == AbsoluteAxisCode::ABS_Y {
                ranges[1] = (info.minimum(), info.maximum());
            }
        }
    }
    let fd = dev.as_raw_fd();
    let mut pad = PadState::default();
    loop {
        let timeout = match pad.next_repeat {
            Some(t) => t.saturating_duration_since(Instant::now()).as_millis() as i32,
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
            // Direção segurada: repete, como o controle remoto de uma TV.
            if let Some(nav) = pad.held {
                emit(nav);
                pad.next_repeat = Some(Instant::now() + REPEAT_RATE);
            }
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
            pad.handle(ev.destructure(), &ranges, &emit);
        }
    }
}

#[derive(Default)]
struct PadState {
    hat: [i32; 2],
    stick: [i32; 2],
    dpad: [bool; 4], // cima, baixo, esquerda, direita
    held: Option<Nav>,
    next_repeat: Option<Instant>,
}

impl PadState {
    fn handle(&mut self, ev: EventSummary, ranges: &[(i32, i32); 2], emit: &impl Fn(Nav)) {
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
                    if value == 1 {
                        if let Some(nav) = button_nav(code) {
                            emit(nav);
                        }
                    }
                    return;
                }
            }
            EventSummary::AbsoluteAxis(_, code, value) => match code {
                AbsoluteAxisCode::ABS_HAT0X => self.hat[0] = value.signum(),
                AbsoluteAxisCode::ABS_HAT0Y => self.hat[1] = value.signum(),
                AbsoluteAxisCode::ABS_X => self.stick[0] = stick_dir(value, ranges[0], self.stick[0]),
                AbsoluteAxisCode::ABS_Y => self.stick[1] = stick_dir(value, ranges[1], self.stick[1]),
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
            self.next_repeat = dir.map(|_| Instant::now() + REPEAT_DELAY);
            if let Some(nav) = dir {
                emit(nav);
            }
        }
    }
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
        KeyCode::BTN_SELECT => Nav::Back,  // Select / Share
        KeyCode::BTN_MODE => Nav::Home,    // Guide / PS / Xbox
        KeyCode::BTN_START => Nav::Menu,   // Start / Options
        _ => return None,
    })
}
