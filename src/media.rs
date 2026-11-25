//! Biblioteca de mídia local: pastas de Vídeos, Músicas, Fotos e Downloads.

use eframe::egui::Color32;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Video,
    Audio,
    Image,
}

impl Kind {
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Folder => "📁",
            Kind::Video => "🎬",
            Kind::Audio => "🎵",
            Kind::Image => "🖼",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Kind::Folder => Color32::from_rgb(0xF2, 0xC1, 0x4E),
            Kind::Video => Color32::from_rgb(0xFF, 0x7A, 0x59),
            Kind::Audio => Color32::from_rgb(0x3D, 0xDC, 0x97),
            Kind::Image => Color32::from_rgb(0x5A, 0xA9, 0xFF),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
}

const VIDEO: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "3gp", "ogv",
];
const AUDIO: &[&str] = &["mp3", "flac", "ogg", "opus", "m4a", "aac", "wav", "wma", "aiff", "ape"];
// Precisa bater com as features do crate `image` no Cargo.toml.
const IMAGE: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let ext = ext.as_str();
    if VIDEO.contains(&ext) {
        Some(Kind::Video)
    } else if AUDIO.contains(&ext) {
        Some(Kind::Audio)
    } else if IMAGE.contains(&ext) {
        Some(Kind::Image)
    } else {
        None
    }
}

/// Lista pastas e arquivos de mídia (pastas primeiro, depois por nome).
pub fn list_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let kind = if path.is_dir() {
            Kind::Folder
        } else if let Some(kind) = kind_of(&path) {
            kind
        } else {
            continue;
        };
        out.push(Entry { path, name, kind });
    }
    out.sort_by(|a, b| {
        (a.kind != Kind::Folder)
            .cmp(&(b.kind != Kind::Folder))
            .then_with(|| sort_key(&a.name).cmp(&sort_key(&b.name)))
    });
    Ok(out)
}

/// Ordena ignorando maiúsculas e acentos ("Férias" fica antes de "Formatura").
fn sort_key(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

pub struct Library {
    pub name: &'static str,
    pub icon: &'static str,
    pub desc: &'static str,
    pub path: PathBuf,
    pub color: Color32,
}

pub fn libraries() -> Vec<Library> {
    let home = dirs::home_dir().unwrap_or_default();
    vec![
        Library {
            name: "Vídeos",
            icon: "🎬",
            desc: "Filmes e vídeos do seu computador",
            path: dirs::video_dir().unwrap_or_else(|| home.join("Videos")),
            color: Color32::from_rgb(0xE8, 0x5D, 0x3F),
        },
        Library {
            name: "Músicas",
            icon: "🎵",
            desc: "Sua coleção de músicas",
            path: dirs::audio_dir().unwrap_or_else(|| home.join("Music")),
            color: Color32::from_rgb(0x2E, 0xB8, 0x8A),
        },
        Library {
            name: "Fotos",
            icon: "🖼",
            desc: "Suas fotos na tela grande, com apresentação de slides",
            path: dirs::picture_dir().unwrap_or_else(|| home.join("Pictures")),
            color: Color32::from_rgb(0x3F, 0x8C, 0xE8),
        },
        Library {
            name: "Downloads",
            icon: "📥",
            desc: "Mídia que você baixou",
            path: dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
            color: Color32::from_rgb(0x9B, 0x6B, 0xE0),
        },
    ]
}

/// `/home/fulano/Vídeos` -> `~/Vídeos`
pub fn pretty_path(path: &Path) -> String {
    match dirs::home_dir().and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rel) if rel.as_os_str().is_empty() => "~".into(),
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

pub fn file_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}
