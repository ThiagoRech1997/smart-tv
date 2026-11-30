//! Touchpad do DualSense (PS5) como mouse.
//!
//! O touchpad aparece como um dispositivo de entrada à parte, que o usuário
//! não pode ler (é do grupo `input`). O hidraw do controle, que a Steam usa,
//! é liberado pelas regras steam-devices, então lemos os relatórios crus dele.
//! Vários programas podem ler o mesmo hidraw ao mesmo tempo, então isso não
//! atrapalha a Steam.
//!
//! Formato dos relatórios: `struct dualsense_input_report` do driver
//! hid-playstation do Linux.

use crate::input::PadOut;
use std::io::Read;
use std::path::PathBuf;

const SONY: u16 = 0x054c;
const DUALSENSE: [u16; 2] = [0x0ce6, 0x0df2]; // DualSense, DualSense Edge

/// Pixels por unidade do touchpad (1920 × 1080 unidades).
const SCALE: f32 = 1.2;
/// Unidades de arrasto com dois dedos por "clique" de rolagem.
const SCROLL_STEP: f32 = 60.0;

/// Nós hidraw de DualSense conectados, e se dá para lê-los.
pub fn list() -> Vec<(PathBuf, bool)> {
    let Ok(dir) = std::fs::read_dir("/sys/class/hidraw") else { return vec![] };
    let mut found: Vec<_> = dir
        .flatten()
        .filter(|entry| {
            let uevent = std::fs::read_to_string(entry.path().join("device/uevent")).unwrap_or_default();
            uevent.lines().find_map(|l| l.strip_prefix("HID_ID=")).and_then(parse_hid_id).is_some_and(
                |(vendor, product)| vendor == SONY && DUALSENSE.contains(&product),
            )
        })
        .map(|entry| {
            let path = PathBuf::from("/dev").join(entry.file_name());
            let readable = std::fs::File::open(&path).is_ok();
            (path, readable)
        })
        .collect();
    found.sort();
    found
}

/// `0005:0000054C:00000CE6` → (0x054c, 0x0ce6)
fn parse_hid_id(s: &str) -> Option<(u16, u16)> {
    let mut parts = s.trim().split(':').skip(1);
    let vendor = u32::from_str_radix(parts.next()?, 16).ok()?;
    let product = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((vendor as u16, product as u16))
}

/// Lê o touchpad até o controle desconectar.
pub fn read(path: &PathBuf, emit: impl Fn(PadOut)) {
    let Ok(mut file) = std::fs::File::open(path) else { return };
    let mut buf = [0u8; 128];
    let mut tracker = Tracker::default();
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if let Some(report) = parse(&buf[..n]) {
            for out in tracker.update(&report) {
                emit(out);
            }
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub touches: [Option<(i32, i32)>; 2],
    pub button: bool,
}

/// USB: relatório 0x01 de 64 bytes. Bluetooth: 0x31 de 78 bytes (com um byte
/// a mais no começo). O relatório curto 0x01 do Bluetooth não tem o touchpad.
pub fn parse(buf: &[u8]) -> Option<Report> {
    let data = match (buf.first()?, buf.len()) {
        (0x01, 64) => &buf[1..],
        (0x31, 78) => &buf[2..],
        _ => return None,
    };
    let point = |i: usize| {
        let p = &data[32 + 4 * i..36 + 4 * i];
        let active = p[0] & 0x80 == 0;
        let x = ((p[2] as i32 & 0x0f) << 8) | p[1] as i32;
        let y = ((p[3] as i32) << 4) | (p[2] as i32 >> 4);
        active.then_some((x, y))
    };
    Some(Report { touches: [point(0), point(1)], button: data[9] & 0x02 != 0 })
}

/// Um dedo move o mouse; dois dedos rolam a página; apertar o touchpad clica.
#[derive(Default)]
struct Tracker {
    prev: [Option<(i32, i32)>; 2],
    button: bool,
    acc: (f32, f32),
    scroll: f32,
}

impl Tracker {
    fn update(&mut self, r: &Report) -> Vec<PadOut> {
        let mut out = Vec::new();
        if r.button != self.button {
            self.button = r.button;
            out.push(PadOut::Click(r.button));
        }
        let same_fingers = r.touches.map(|t| t.is_some()) == self.prev.map(|t| t.is_some());
        let deltas: Vec<(i32, i32)> = r
            .touches
            .iter()
            .zip(&self.prev)
            .filter_map(|(cur, prev)| Some((cur.as_ref()?.0 - prev.as_ref()?.0, cur.as_ref()?.1 - prev.as_ref()?.1)))
            .collect();
        if same_fingers {
            match deltas.as_slice() {
                [(dx, dy)] => {
                    self.acc.0 += *dx as f32 * SCALE;
                    self.acc.1 += *dy as f32 * SCALE;
                    let (mx, my) = (self.acc.0.trunc(), self.acc.1.trunc());
                    self.acc.0 -= mx;
                    self.acc.1 -= my;
                    if mx != 0.0 || my != 0.0 {
                        out.push(PadOut::Pointer(mx as i32, my as i32));
                    }
                }
                [(_, dy0), (_, dy1)] => {
                    // Rolagem "natural", como no celular: arrastar para cima desce a página.
                    self.scroll += (dy0 + dy1) as f32 / 2.0;
                    while self.scroll.abs() >= SCROLL_STEP {
                        let dir = self.scroll.signum();
                        self.scroll -= dir * SCROLL_STEP;
                        out.push(PadOut::Scroll(dir as i32));
                    }
                }
                _ => {}
            }
        } else {
            // Dedo encostou ou saiu: recomeça, sem pular o cursor.
            self.acc = (0.0, 0.0);
            self.scroll = 0.0;
        }
        self.prev = r.touches;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb_report(touches: [Option<(i32, i32)>; 2], button: bool) -> Vec<u8> {
        let mut buf = vec![0u8; 64];
        buf[0] = 0x01;
        let data = &mut buf[1..];
        data[9] = if button { 0x02 } else { 0 };
        for (i, t) in touches.iter().enumerate() {
            let p = &mut data[32 + 4 * i..36 + 4 * i];
            match t {
                Some((x, y)) => {
                    p[0] = i as u8;
                    p[1] = (x & 0xff) as u8;
                    p[2] = ((x >> 8) & 0x0f) as u8 | ((y & 0x0f) << 4) as u8;
                    p[3] = (y >> 4) as u8;
                }
                None => p[0] = 0x80,
            }
        }
        buf
    }

    #[test]
    fn parses_usb_and_bluetooth() {
        let usb = usb_report([Some((1919, 1079)), None], true);
        let expected = Report { touches: [Some((1919, 1079)), None], button: true };
        assert_eq!(parse(&usb), Some(expected));

        let mut bt = vec![0x31, 0x00];
        bt.extend_from_slice(&usb[1..]);
        bt.resize(78, 0);
        assert_eq!(parse(&bt), parse(&usb));

        assert_eq!(parse(&[0x01; 10]), None); // relatório curto do Bluetooth
    }

    #[test]
    fn hid_id() {
        assert_eq!(parse_hid_id("0005:0000054C:00000CE6"), Some((0x054c, 0x0ce6)));
        assert_eq!(parse_hid_id("lixo"), None);
    }

    fn feed(t: &mut Tracker, touches: [Option<(i32, i32)>; 2], button: bool) -> Vec<PadOut> {
        t.update(&parse(&usb_report(touches, button)).unwrap())
    }

    #[test]
    fn one_finger_moves_two_fingers_scroll() {
        let mut t = Tracker::default();
        assert!(feed(&mut t, [Some((100, 100)), None], false).is_empty()); // encostou: não pula
        assert_eq!(feed(&mut t, [Some((110, 95)), None], false), vec![PadOut::Pointer(12, -6)]);
        assert!(feed(&mut t, [Some((110, 95)), Some((300, 100))], false).is_empty()); // 2º dedo
        assert!(feed(&mut t, [Some((110, 60)), Some((300, 65))], false).is_empty()); // 35 < 60
        assert_eq!(feed(&mut t, [Some((110, 20)), Some((300, 25))], false), vec![PadOut::Scroll(-1)]);
        assert!(feed(&mut t, [None, None], false).is_empty());
    }

    #[test]
    fn press_clicks() {
        let mut t = Tracker::default();
        assert_eq!(feed(&mut t, [Some((5, 5)), None], true), vec![PadOut::Click(true)]);
        assert_eq!(feed(&mut t, [Some((5, 5)), None], false), vec![PadOut::Click(false)]);
    }
}
