//! Teclado e mouse virtuais (uinput).
//!
//! A maioria dos sites (Netflix, Prime Video...) ignora controles, e o YouTube
//! TV espera as setas do teclado. Com um site aberto, o Smart TV converte o
//! controle em teclas e mouse por este dispositivo virtual.
//!
//! Precisa de escrita no /dev/uinput. No Bazzite/SteamOS, as regras da Steam
//! (steam-devices) já liberam para o usuário da sessão.

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode, RelativeAxisCode};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Aperta e solta uma tecla.
    Key(KeyCode),
    /// Alt + tecla (ex.: Alt+← = página anterior).
    AltKey(KeyCode),
    /// Botão do mouse apertado (true) ou solto (false).
    Button(KeyCode, bool),
    Move(i32, i32),
    /// Rolagem em "cliques" da roda: positivo sobe, negativo desce.
    Wheel(i32),
}

static DEVICE: OnceLock<Result<Mutex<VirtualDevice>, String>> = OnceLock::new();

/// Cria o dispositivo (só na primeira chamada). Vale chamar antes de abrir o
/// site, para o gamescope/compositor já ter reconhecido o dispositivo.
pub fn init() -> Result<(), String> {
    match DEVICE.get_or_init(|| create().map(Mutex::new).map_err(|e| describe(&e))) {
        Ok(_) => Ok(()),
        Err(e) => Err(e.clone()),
    }
}

/// O dispositivo pode ser criado? (para o `--info` e as Configurações)
pub fn status() -> Result<(), String> {
    if let Some(result) = DEVICE.get() {
        return result.as_ref().map(|_| ()).map_err(Clone::clone);
    }
    std::fs::OpenOptions::new().write(true).open("/dev/uinput").map(|_| ()).map_err(|e| describe(&e))
}

pub fn send(action: Action) {
    let Some(Ok(dev)) = DEVICE.get() else { return };
    let mut dev = dev.lock().unwrap();
    for frame in frames(action) {
        if let Err(e) = dev.emit(&frame) {
            eprintln!("smart-tv: falha ao enviar evento virtual: {e}");
            return;
        }
    }
}

fn describe(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "sem permissão no /dev/uinput (instale as regras steam-devices)".into(),
        std::io::ErrorKind::NotFound => "o /dev/uinput não existe (módulo uinput do kernel)".into(),
        _ => format!("/dev/uinput: {e}"),
    }
}

fn create() -> std::io::Result<VirtualDevice> {
    // Teclado completo (ESC..F12 + navegação): o udev o marca como teclado e
    // o compositor o aceita. Sem KEY_POWER, para não virar botão de desligar.
    let mut keys: AttributeSet<KeyCode> = (1..=88).chain(102..=111).map(KeyCode::new).collect();
    for b in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE] {
        keys.insert(b);
    }
    let axes: AttributeSet<RelativeAxisCode> = [
        RelativeAxisCode::REL_X,
        RelativeAxisCode::REL_Y,
        RelativeAxisCode::REL_WHEEL,
        RelativeAxisCode::REL_HWHEEL,
    ]
    .into_iter()
    .collect();
    VirtualDevice::builder()?
        .name("Smart TV teclado e mouse virtual")
        .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x5354, 0x0001, 1))
        .with_keys(&keys)?
        .with_relative_axes(&axes)?
        .build()
}

fn key(code: KeyCode, down: bool) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, down as i32)
}

fn rel(code: RelativeAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::RELATIVE.0, code.0, value)
}

/// Eventos de cada ação, em quadros (cada quadro termina num SYN_REPORT).
fn frames(action: Action) -> Vec<Vec<InputEvent>> {
    match action {
        Action::Key(k) => vec![vec![key(k, true)], vec![key(k, false)]],
        Action::AltKey(k) => vec![
            vec![key(KeyCode::KEY_LEFTALT, true)],
            vec![key(k, true)],
            vec![key(k, false)],
            vec![key(KeyCode::KEY_LEFTALT, false)],
        ],
        Action::Button(b, down) => vec![vec![key(b, down)]],
        Action::Move(dx, dy) => {
            let mut frame = Vec::new();
            if dx != 0 {
                frame.push(rel(RelativeAxisCode::REL_X, dx));
            }
            if dy != 0 {
                frame.push(rel(RelativeAxisCode::REL_Y, dy));
            }
            if frame.is_empty() { vec![] } else { vec![frame] }
        }
        Action::Wheel(n) if n != 0 => vec![vec![rel(RelativeAxisCode::REL_WHEEL, n)]],
        Action::Wheel(_) => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(action: Action) -> Vec<Vec<(u16, u16, i32)>> {
        frames(action)
            .into_iter()
            .map(|f| f.into_iter().map(|e| (e.event_type().0, e.code(), e.value())).collect())
            .collect()
    }

    #[test]
    fn key_press_and_release() {
        let enter = KeyCode::KEY_ENTER.0;
        assert_eq!(codes(Action::Key(KeyCode::KEY_ENTER)), vec![vec![(1, enter, 1)], vec![(1, enter, 0)]]);
    }

    #[test]
    fn alt_left_holds_alt_around_the_key() {
        let (alt, left) = (KeyCode::KEY_LEFTALT.0, KeyCode::KEY_LEFT.0);
        assert_eq!(
            codes(Action::AltKey(KeyCode::KEY_LEFT)),
            vec![vec![(1, alt, 1)], vec![(1, left, 1)], vec![(1, left, 0)], vec![(1, alt, 0)]]
        );
    }

    #[test]
    fn motion_and_wheel() {
        assert_eq!(codes(Action::Move(3, -2)), vec![vec![(2, 0, 3), (2, 1, -2)]]);
        assert_eq!(codes(Action::Move(0, 5)), vec![vec![(2, 1, 5)]]);
        assert!(codes(Action::Move(0, 0)).is_empty());
        assert_eq!(codes(Action::Wheel(-1)), vec![vec![(2, 8, -1)]]);
        assert!(codes(Action::Wheel(0)).is_empty());
    }

    /// Cria o dispositivo de verdade e confere que o udev o reconhece.
    /// `cargo test -- --ignored virtual_device` (precisa de /dev/uinput).
    #[test]
    #[ignore]
    fn virtual_device() {
        let mut dev = create().expect("criar dispositivo");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let syspath = dev.get_syspath().unwrap();
        println!("{}", syspath.display());
        // Movimento nulo na prática (+1 e -1): só confere que a escrita funciona.
        dev.emit(&[rel(RelativeAxisCode::REL_X, 1)]).unwrap();
        dev.emit(&[rel(RelativeAxisCode::REL_X, -1)]).unwrap();
    }
}
