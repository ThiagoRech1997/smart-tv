//! Detecção do ambiente: Modo Jogo da Steam (gamescope) e apps Flatpak.

use std::path::PathBuf;

/// Rodando dentro do gamescope, ou seja, no Modo Jogo da Steam (SteamOS/Bazzite).
pub fn in_gamescope() -> bool {
    std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_lowercase().contains("gamescope"))
}

/// Um app Flatpak está instalado (no sistema ou no usuário)?
pub fn flatpak_installed(app_id: &str) -> bool {
    let mut roots = vec![PathBuf::from("/var/lib/flatpak/app")];
    if let Some(data) = dirs::data_dir() {
        roots.push(data.join("flatpak/app"));
    }
    roots.iter().any(|root| root.join(app_id).join("current/active").exists())
        && crate::launcher::which("flatpak").is_some()
}

/// Pasta de dados de um Flatpak (`~/.var/app/<id>/data`). É o único lugar da
/// home que o sandbox de navegadores como o Chrome consegue gravar.
pub fn flatpak_data_dir(app_id: &str) -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".var/app").join(app_id).join("data")
}
