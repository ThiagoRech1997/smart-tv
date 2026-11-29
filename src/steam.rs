//! `smart-tv --add-to-steam`: adiciona o Smart TV à biblioteca da Steam como
//! jogo não-Steam (para aparecer no Modo Jogo), já com capa, banner, logo e ícone.
//!
//! A Steam guarda esses atalhos em `userdata/<id>/config/shortcuts.vdf`, num
//! formato binário próprio (VDF binário). A Steam precisa estar fechada,
//! senão ela sobrescreve o arquivo ao sair.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "Smart TV";

const ART: &[(&str, &[u8])] = &[
    ("p.png", include_bytes!("../assets/steam/capsule.png")), // capa vertical
    (".png", include_bytes!("../assets/steam/wide.png")),     // capa horizontal
    ("_hero.png", include_bytes!("../assets/steam/hero.png")),
    ("_logo.png", include_bytes!("../assets/steam/logo.png")),
    ("_icon.png", include_bytes!("../assets/steam/icon.png")),
];

// ───────────────────────────── VDF binário ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Map(Vec<(Vec<u8>, Vdf)>),
    Str(Vec<u8>),
    Int(i32),
    Float(f32),
    U64(u64),
}

type Items = Vec<(Vec<u8>, Vdf)>;

const T_MAP: u8 = 0x00;
const T_STR: u8 = 0x01;
const T_INT: u8 = 0x02;
const T_FLOAT: u8 = 0x03;
const T_U64: u8 = 0x07;
const T_END: u8 = 0x08;

pub fn parse(buf: &[u8]) -> Result<Items, String> {
    let mut pos = 0;
    parse_map(buf, &mut pos, true)
}

fn take<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let slice = buf.get(*pos..*pos + n).ok_or("arquivo truncado")?;
    *pos += n;
    Ok(slice)
}

fn cstr(buf: &[u8], pos: &mut usize) -> Result<Vec<u8>, String> {
    let len = buf[*pos..].iter().position(|&b| b == 0).ok_or("texto sem terminador")?;
    let s = buf[*pos..*pos + len].to_vec();
    *pos += len + 1;
    Ok(s)
}

fn parse_map(buf: &[u8], pos: &mut usize, root: bool) -> Result<Items, String> {
    let mut items = Vec::new();
    loop {
        let Some(&kind) = buf.get(*pos) else {
            return if root { Ok(items) } else { Err("arquivo truncado".into()) };
        };
        *pos += 1;
        if kind == T_END {
            return Ok(items);
        }
        let key = cstr(buf, pos)?;
        let value = match kind {
            T_MAP => Vdf::Map(parse_map(buf, pos, false)?),
            T_STR => Vdf::Str(cstr(buf, pos)?),
            T_INT => Vdf::Int(i32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())),
            T_FLOAT => Vdf::Float(f32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())),
            T_U64 => Vdf::U64(u64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())),
            other => return Err(format!("tipo de campo desconhecido 0x{other:02x}")),
        };
        items.push((key, value));
    }
}

pub fn serialize(items: &Items) -> Vec<u8> {
    let mut out = Vec::new();
    write_map(&mut out, items);
    out
}

fn write_map(out: &mut Vec<u8>, items: &Items) {
    for (key, value) in items {
        let kind = match value {
            Vdf::Map(_) => T_MAP,
            Vdf::Str(_) => T_STR,
            Vdf::Int(_) => T_INT,
            Vdf::Float(_) => T_FLOAT,
            Vdf::U64(_) => T_U64,
        };
        out.push(kind);
        out.extend_from_slice(key);
        out.push(0);
        match value {
            Vdf::Map(m) => write_map(out, m),
            Vdf::Str(s) => {
                out.extend_from_slice(s);
                out.push(0);
            }
            Vdf::Int(i) => out.extend_from_slice(&i.to_le_bytes()),
            Vdf::Float(f) => out.extend_from_slice(&f.to_le_bytes()),
            Vdf::U64(u) => out.extend_from_slice(&u.to_le_bytes()),
        }
    }
    out.push(T_END);
}

fn field<'a>(fields: &'a Items, name: &str) -> Option<&'a Vdf> {
    fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name.as_bytes())).map(|(_, v)| v)
}

fn set_field(fields: &mut Items, name: &str, value: Vdf) {
    match fields.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(name.as_bytes())) {
        Some((_, v)) => *v = value,
        None => fields.push((name.as_bytes().to_vec(), value)),
    }
}

// ───────────────────────────── atalho ─────────────────────────────

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Mesmo cálculo que a Steam (e o Steam ROM Manager) usam para atalhos
/// não-Steam; é esse número que dá nome aos arquivos de arte.
pub fn shortcut_appid(exe_quoted: &str, name: &str) -> u32 {
    crc32(format!("{exe_quoted}{name}").as_bytes()) | 0x8000_0000
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

/// Cria ou atualiza o atalho "Smart TV" (procura pelo executável ou pelo nome).
pub fn upsert_shortcut(root: &mut Items, exe: &Path, icon: &Path) -> u32 {
    let exe_q = quoted(exe);
    let appid = shortcut_appid(&exe_q, APP_NAME);
    let start_dir = exe.parent().map(quoted).unwrap_or_default();
    let ours: Items = vec![
        (b"appid".to_vec(), Vdf::Int(appid as i32)),
        (b"AppName".to_vec(), Vdf::Str(APP_NAME.into())),
        (b"Exe".to_vec(), Vdf::Str(exe_q.clone().into_bytes())),
        (b"StartDir".to_vec(), Vdf::Str(start_dir.into_bytes())),
        (b"icon".to_vec(), Vdf::Str(icon.display().to_string().into_bytes())),
        (b"LaunchOptions".to_vec(), Vdf::Str(Vec::new())),
        (b"IsHidden".to_vec(), Vdf::Int(0)),
        (b"AllowDesktopConfig".to_vec(), Vdf::Int(1)),
        (b"AllowOverlay".to_vec(), Vdf::Int(1)),
    ];

    if !root.iter().any(|(k, v)| k.eq_ignore_ascii_case(b"shortcuts") && matches!(v, Vdf::Map(_))) {
        root.retain(|(k, _)| !k.eq_ignore_ascii_case(b"shortcuts"));
        root.push((b"shortcuts".to_vec(), Vdf::Map(Vec::new())));
    }
    let Some((_, Vdf::Map(shortcuts))) = root.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(b"shortcuts")) else {
        unreachable!()
    };

    let is_ours = |fields: &Items| {
        field(fields, "Exe") == Some(&Vdf::Str(exe_q.clone().into_bytes()))
            || field(fields, "AppName") == Some(&Vdf::Str(APP_NAME.into()))
    };
    for (_, entry) in shortcuts.iter_mut() {
        if let Vdf::Map(fields) = entry {
            if is_ours(fields) {
                for (k, v) in ours {
                    set_field(fields, std::str::from_utf8(&k).unwrap(), v);
                }
                return appid;
            }
        }
    }

    let mut fields = ours;
    for (k, v) in [
        ("ShortcutPath", Vdf::Str(Vec::new())),
        ("OpenVR", Vdf::Int(0)),
        ("Devkit", Vdf::Int(0)),
        ("DevkitGameID", Vdf::Str(Vec::new())),
        ("DevkitOverrideAppID", Vdf::Int(0)),
        ("LastPlayTime", Vdf::Int(0)),
        ("FlatpakAppID", Vdf::Str(Vec::new())),
        ("tags", Vdf::Map(Vec::new())),
    ] {
        fields.push((k.as_bytes().to_vec(), v));
    }
    let next = shortcuts
        .iter()
        .filter_map(|(k, _)| std::str::from_utf8(k).ok()?.parse::<usize>().ok())
        .max()
        .map_or(0, |n| n + 1);
    shortcuts.push((next.to_string().into_bytes(), Vdf::Map(fields)));
    appid
}

// ───────────────────────────── Steam no disco ─────────────────────────────

/// Pastas `userdata/<id>` de cada conta que já entrou na Steam neste PC.
pub fn user_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return vec![] };
    let roots = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        let Ok(root) = root.canonicalize() else { continue };
        if !seen.insert(root.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root.join("userdata")) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name != "0" && name.chars().all(|c| c.is_ascii_digit()) && entry.path().is_dir() {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    out
}

pub fn steam_running() -> bool {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| {
        std::fs::read_to_string(e.path().join("comm")).is_ok_and(|comm| comm.trim() == "steam")
    })
}

pub fn add_to_steam() -> Result<String, String> {
    if steam_running() {
        return Err("A Steam está aberta. Feche a Steam (ou use o install.sh, que fecha e reabre sozinho) \
                    e rode de novo."
            .into());
    }
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| format!("Não foi possível achar o executável: {e}"))?;
    let users = user_dirs();
    if users.is_empty() {
        return Err("Não achei a pasta de usuário da Steam. Abra a Steam e entre na sua conta pelo menos uma vez.".into());
    }

    let mut report = Vec::new();
    for user in users {
        let config = user.join("config");
        let grid = config.join("grid");
        std::fs::create_dir_all(&grid).map_err(|e| format!("{}: {e}", grid.display()))?;

        let vdf_path = config.join("shortcuts.vdf");
        let mut root = match std::fs::read(&vdf_path) {
            Ok(bytes) => {
                let parsed = parse(&bytes).map_err(|e| format!("{}: {e}", vdf_path.display()))?;
                let _ = std::fs::write(vdf_path.with_extension("vdf.smart-tv.bak"), &bytes);
                parsed
            }
            Err(_) => Vec::new(),
        };

        let appid = shortcut_appid(&quoted(&exe), APP_NAME);
        let icon = grid.join(format!("{appid}_icon.png"));
        let appid = upsert_shortcut(&mut root, &exe, &icon);
        std::fs::write(&vdf_path, serialize(&root)).map_err(|e| format!("{}: {e}", vdf_path.display()))?;
        for (suffix, bytes) in ART {
            let path = grid.join(format!("{appid}{suffix}"));
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        report.push(format!("  conta {} → atalho {appid}", user.file_name().unwrap_or_default().to_string_lossy()));
    }
    Ok(format!(
        "Smart TV adicionado à Steam ({})\n{}\nAbra a Steam: ele aparece na biblioteca, em \"Não-Steam\".",
        exe.display(),
        report.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn create_from_scratch_and_roundtrip() {
        let mut root = Vec::new();
        let exe = Path::new("/home/deck/.local/bin/smart-tv");
        let id = upsert_shortcut(&mut root, exe, Path::new("/tmp/icon.png"));
        assert!(id & 0x8000_0000 != 0);
        let bytes = serialize(&root);
        // Estrutura: \0shortcuts\0 \0"0"\0 ... \x08 \x08 \x08
        assert!(bytes.starts_with(b"\x00shortcuts\x00\x000\x00\x02appid\x00"));
        assert!(bytes.ends_with(&[T_END, T_END, T_END]));
        assert_eq!(parse(&bytes).unwrap(), root);
    }

    #[test]
    fn update_keeps_other_shortcuts_and_does_not_duplicate() {
        let other: Items = vec![
            (b"appid".to_vec(), Vdf::Int(-123)),
            (b"AppName".to_vec(), Vdf::Str(b"Outro Jogo".to_vec())),
            (b"Exe".to_vec(), Vdf::Str(b"\"/usr/bin/jogo\"".to_vec())),
            (b"tags".to_vec(), Vdf::Map(vec![(b"0".to_vec(), Vdf::Str(b"favorito".to_vec()))])),
        ];
        let mut root: Items = vec![(b"shortcuts".to_vec(), Vdf::Map(vec![(b"0".to_vec(), Vdf::Map(other.clone()))]))];
        let exe = Path::new("/opt/smart-tv");
        upsert_shortcut(&mut root, exe, Path::new("/i.png"));
        upsert_shortcut(&mut root, exe, Path::new("/i.png"));
        let reparsed = parse(&serialize(&root)).unwrap();
        let Vdf::Map(shortcuts) = &reparsed[0].1 else { panic!() };
        assert_eq!(shortcuts.len(), 2);
        assert_eq!(shortcuts[0].1, Vdf::Map(other));
        assert_eq!(shortcuts[1].0, b"1".to_vec());
    }
}

#[cfg(test)]
mod real_file {
    /// `SMART_TV_VDF_SAMPLE=/caminho/shortcuts.vdf cargo test -- --ignored`
    #[test]
    #[ignore = "precisa de SMART_TV_VDF_SAMPLE apontando para um shortcuts.vdf real"]
    fn real_file_roundtrip() {
        let path = std::env::var("SMART_TV_VDF_SAMPLE").expect("defina SMART_TV_VDF_SAMPLE");
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(super::serialize(&super::parse(&bytes).unwrap()), bytes);
    }
}
