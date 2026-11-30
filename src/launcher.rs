//! Abre apps (navegador em modo quiosque, programas nativos, players de mídia)
//! e acompanha o que está em execução para o Smart TV poder fechar e voltar.
//!
//! Navegadores e players podem estar instalados normalmente (no PATH) ou como
//! Flatpak — no Bazzite/SteamOS o Flatpak é o caminho padrão.

use crate::config::{data_dir, AppEntry, Config};
use crate::{input, platform, vinput};
use eframe::egui::{self, Color32};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Running {
    pub pid: u32,
    pub name: String,
    pub color: Color32,
    pub started: Instant,
    /// Site aberto: o controle vira teclado e mouse (ver `input::web_action`).
    pub pad_mouse: bool,
}

/// Como um programa é executado.
#[derive(Clone, Debug)]
pub enum Exec {
    Native(PathBuf),
    Flatpak(&'static str),
}

impl Exec {
    fn command(&self) -> Command {
        match self {
            Exec::Native(path) => Command::new(path),
            Exec::Flatpak(id) => {
                let mut cmd = Command::new("flatpak");
                cmd.args(["run", id]);
                cmd
            }
        }
    }

    pub fn suffix(&self) -> &'static str {
        match self {
            Exec::Native(_) => "",
            Exec::Flatpak(_) => " (Flatpak)",
        }
    }
}

pub struct BrowserKind {
    pub key: &'static str,
    pub label: &'static str,
    bins: &'static [&'static str],
    flatpak: &'static str,
    firefox: bool,
}

pub const BROWSERS: &[BrowserKind] = &[
    BrowserKind {
        key: "chrome",
        label: "Google Chrome",
        bins: &["google-chrome-stable", "google-chrome"],
        flatpak: "com.google.Chrome",
        firefox: false,
    },
    BrowserKind {
        key: "chromium",
        label: "Chromium",
        bins: &["chromium-browser", "chromium"],
        flatpak: "org.chromium.Chromium",
        firefox: false,
    },
    BrowserKind {
        key: "brave",
        label: "Brave",
        bins: &["brave-browser", "brave"],
        flatpak: "com.brave.Browser",
        firefox: false,
    },
    BrowserKind {
        key: "edge",
        label: "Microsoft Edge",
        bins: &["microsoft-edge-stable", "microsoft-edge"],
        flatpak: "com.microsoft.Edge",
        firefox: false,
    },
    BrowserKind {
        key: "firefox",
        label: "Firefox",
        bins: &["firefox"],
        flatpak: "org.mozilla.firefox",
        firefox: true,
    },
];

pub struct PlayerKind {
    pub key: &'static str,
    pub label: &'static str,
    bin: &'static str,
    flatpak: &'static str,
}

const PLAYERS: &[PlayerKind] = &[
    PlayerKind { key: "mpv", label: "mpv", bin: "mpv", flatpak: "io.mpv.Mpv" },
    PlayerKind { key: "vlc", label: "VLC", bin: "vlc", flatpak: "org.videolan.VLC" },
];

pub fn which(bin: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(bin)).find(|p| {
        p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    })
}

/// Instalação nativa primeiro; se não houver, o Flatpak.
fn locate(bins: &[&str], flatpak: &'static str) -> Option<Exec> {
    bins.iter()
        .find_map(|b| which(b))
        .map(Exec::Native)
        .or_else(|| platform::flatpak_installed(flatpak).then_some(Exec::Flatpak(flatpak)))
}

fn browser_exec(kind: &'static BrowserKind) -> Option<(&'static BrowserKind, Exec)> {
    locate(kind.bins, kind.flatpak).map(|e| (kind, e))
}

/// Navegador preferido; se não estiver instalado, o primeiro disponível.
pub fn find_browser(pref: &str) -> Option<(&'static BrowserKind, Exec)> {
    BROWSERS
        .iter()
        .find(|k| k.key == pref)
        .and_then(browser_exec)
        .or_else(|| BROWSERS.iter().find_map(browser_exec))
}

/// Player preferido; `None` significa "usar o player padrão do sistema".
pub fn find_player(pref: &str) -> Option<(&'static PlayerKind, Exec)> {
    if pref == "system" {
        return None;
    }
    let found = |p: &'static PlayerKind| locate(&[p.bin], p.flatpak).map(|e| (p, e));
    PLAYERS.iter().find(|p| p.key == pref).and_then(found).or_else(|| PLAYERS.iter().find_map(found))
}

pub fn browser_label(key: &str) -> String {
    if key == "auto" {
        return match find_browser("auto") {
            Some((k, exec)) => format!("Automático ({}{})", k.label, exec.suffix()),
            None => "Automático (nenhum encontrado)".into(),
        };
    }
    match BROWSERS.iter().find(|k| k.key == key) {
        Some(k) => match browser_exec(k) {
            Some((_, exec)) => format!("{}{}", k.label, exec.suffix()),
            None => format!("{} (não instalado)", k.label),
        },
        None => key.into(),
    }
}

pub fn player_label(key: &str) -> String {
    match key {
        "auto" => match find_player("auto") {
            Some((p, exec)) => format!("Automático ({}{})", p.label, exec.suffix()),
            None => "Automático (padrão do sistema)".into(),
        },
        "system" => "Padrão do sistema".into(),
        _ => match PLAYERS.iter().find(|p| p.key == key) {
            Some(p) => match locate(&[p.bin], p.flatpak) {
                Some(exec) => format!("{}{}", p.label, exec.suffix()),
                None => format!("{} (não instalado)", p.label),
            },
            None => key.into(),
        },
    }
}

#[derive(Clone)]
pub struct Launcher {
    pub running: Arc<Mutex<Option<Running>>>,
    ctx: egui::Context,
}

impl Launcher {
    pub fn new(ctx: egui::Context) -> Self {
        Self { running: Arc::new(Mutex::new(None)), ctx }
    }

    pub fn current(&self) -> Option<Running> {
        self.running.lock().unwrap().clone()
    }

    pub fn launch_app(&self, app: &AppEntry, cfg: &Config) -> Result<String, String> {
        let color = app.color32();

        if let Some(cmdline) = app.command.as_deref().filter(|c| !c.trim().is_empty()) {
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(format!("exec {cmdline}"));
            self.spawn_tracked(cmd, &app.name, color, false)?;
            return Ok(format!("Abrindo {}…", app.name));
        }

        let url = app
            .url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| format!("“{}” não tem `url` nem `command` no config.toml", app.name))?;
        let (kind, exec) = find_browser(&cfg.browser).ok_or(
            "Nenhum navegador encontrado. Instale o Google Chrome ou o Firefox (no Bazzite, pela loja de apps/Flatpak).",
        )?;
        let cmd = browser_command(kind, &exec, app, url, cfg.browser_scale)?;
        let pad_mouse = cfg.controller_in_sites && input::should_translate() && vinput::init().is_ok();
        self.spawn_tracked(cmd, &app.name, color, pad_mouse)?;
        Ok(format!("Abrindo {} no {}{}…", app.name, kind.label, exec.suffix()))
    }

    /// Toca uma lista de arquivos (o primeiro é o escolhido, o resto vira fila).
    pub fn play_media(&self, files: &[PathBuf], cfg: &Config) -> Result<String, String> {
        let first = files.first().ok_or("Nada para tocar")?;
        let name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let color = Color32::from_rgb(0xE8, 0x5D, 0x3F);
        match find_player(&cfg.media_player) {
            Some((player, exec)) => {
                let mut cmd = exec.command();
                if player.key == "mpv" {
                    cmd.args(["--fs", "--force-window=immediate", "--really-quiet", "--keep-open=no"]);
                } else {
                    cmd.args(["--fullscreen", "--play-and-exit"]);
                }
                cmd.args(files);
                self.spawn_tracked(cmd, &name, color, false)?;
                Ok(format!("Reproduzindo {name} no {}{}", player.label, exec.suffix()))
            }
            None => {
                open_detached(first)?;
                Ok(format!("Abrindo {name} no player padrão (instale o mpv para a melhor experiência)"))
            }
        }
    }

    fn spawn_tracked(&self, mut cmd: Command, name: &str, color: Color32, pad_mouse: bool) -> Result<(), String> {
        self.stop(); // como numa TV: um app por vez
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        let mut child = cmd.spawn().map_err(|e| format!("Não foi possível abrir {name}: {e}"))?;
        let pid = child.id();
        *self.running.lock().unwrap() =
            Some(Running { pid, name: name.to_owned(), color, started: Instant::now(), pad_mouse });

        let running = self.running.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            let mut guard = running.lock().unwrap();
            if guard.as_ref().is_some_and(|r| r.pid == pid) {
                *guard = None;
            }
            drop(guard);
            ctx.request_repaint();
        });
        Ok(())
    }

    /// Fecha o app em execução (SIGTERM; SIGKILL no grupo se não fechar em 4 s).
    /// Num Flatpak o processo acompanhado é o `bwrap`, que derruba o app junto.
    pub fn stop(&self) -> bool {
        let Some(pid) = self.running.lock().unwrap().as_ref().map(|r| r.pid) else {
            return false;
        };
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        let running = self.running.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            if running.lock().unwrap().as_ref().is_some_and(|r| r.pid == pid) {
                unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
            }
        });
        true
    }
}

/// Monta o comando do navegador em modo quiosque, com um perfil só para o app.
pub fn browser_command(
    kind: &BrowserKind,
    exec: &Exec,
    app: &AppEntry,
    url: &str,
    scale: f32,
) -> Result<Command, String> {
    // O sandbox do Flatpak só grava em ~/.var/app/<id>, então o perfil fica lá.
    let profiles = match exec {
        Exec::Native(_) => data_dir().join("profiles"),
        Exec::Flatpak(id) => platform::flatpak_data_dir(id).join("smart-tv/profiles"),
    };
    let profile = profiles.join(format!("{}-{}", kind.key, app.slug()));
    std::fs::create_dir_all(&profile).map_err(|e| format!("Não foi possível criar o perfil: {e}"))?;

    let mut cmd = exec.command();
    if kind.firefox {
        write_firefox_prefs(&profile, app.user_agent.as_deref(), scale);
        cmd.arg("--new-instance").arg("--profile").arg(&profile).arg("--kiosk").arg(url);
    } else {
        cmd.arg(format!("--user-data-dir={}", profile.display())).args([
            "--kiosk",
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-crash-restore-bubble",
            "--autoplay-policy=no-user-gesture-required",
            "--disable-features=Translate",
        ]);
        // No gamescope o caminho testado é o X11 (Xwayland); fora dele, o que o sistema preferir.
        cmd.arg(if platform::in_gamescope() { "--ozone-platform=x11" } else { "--ozone-platform-hint=auto" });
        if (scale - 1.0).abs() > 0.01 {
            cmd.arg(format!("--force-device-scale-factor={scale}"));
        }
        if let Some(ua) = app.user_agent.as_deref().filter(|u| !u.is_empty()) {
            cmd.arg(format!("--user-agent={ua}"));
        }
        cmd.arg(url);
    }
    Ok(cmd)
}

fn write_firefox_prefs(profile: &Path, user_agent: Option<&str>, scale: f32) {
    let mut prefs = String::from(
        "user_pref(\"browser.shell.checkDefaultBrowser\", false);\n\
         user_pref(\"browser.aboutwelcome.enabled\", false);\n\
         user_pref(\"browser.sessionstore.resume_from_crash\", false);\n\
         user_pref(\"media.eme.enabled\", true);\n\
         user_pref(\"media.gmp-widevinecdm.visible\", true);\n\
         user_pref(\"media.gmp-widevinecdm.enabled\", true);\n\
         user_pref(\"media.autoplay.default\", 0);\n",
    );
    if (scale - 1.0).abs() > 0.01 {
        prefs.push_str(&format!("user_pref(\"layout.css.devPixelsPerPx\", \"{scale}\");\n"));
    }
    if let Some(ua) = user_agent.filter(|u| !u.is_empty()) {
        let ua = ua.replace('\\', "\\\\").replace('"', "\\\"");
        prefs.push_str(&format!("user_pref(\"general.useragent.override\", \"{ua}\");\n"));
    }
    let _ = std::fs::write(profile.join("user.js"), prefs);
}

fn spawn_and_reap(mut cmd: Command) -> std::io::Result<()> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Abre um arquivo com o programa padrão do sistema (xdg-open).
pub fn open_detached(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(path);
    spawn_and_reap(cmd).map_err(|e| format!("Não foi possível abrir {}: {e}", path.display()))
}

/// Roda um comando do sistema (ex.: `systemctl suspend`) sem esperar.
pub fn run_detached(program: &str, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    spawn_and_reap(cmd).map_err(|e| format!("Falha ao executar {program}: {e}"))
}
