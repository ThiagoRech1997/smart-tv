//! Abre apps (navegador em modo quiosque, programas nativos, players de mídia)
//! e acompanha o que está em execução para o Smart TV poder fechar e voltar.

use crate::config::{data_dir, AppEntry, Config};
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
}

pub struct BrowserKind {
    pub key: &'static str,
    pub label: &'static str,
    bins: &'static [&'static str],
    firefox: bool,
}

pub const BROWSERS: &[BrowserKind] = &[
    BrowserKind { key: "chrome", label: "Google Chrome", bins: &["google-chrome-stable", "google-chrome"], firefox: false },
    BrowserKind { key: "chromium", label: "Chromium", bins: &["chromium-browser", "chromium"], firefox: false },
    BrowserKind { key: "brave", label: "Brave", bins: &["brave-browser", "brave"], firefox: false },
    BrowserKind { key: "edge", label: "Microsoft Edge", bins: &["microsoft-edge-stable", "microsoft-edge"], firefox: false },
    BrowserKind { key: "firefox", label: "Firefox", bins: &["firefox"], firefox: true },
];

/// (chave no config, nome, executável)
const PLAYERS: &[(&str, &str, &str)] = &[("mpv", "mpv", "mpv"), ("vlc", "VLC", "vlc")];

pub fn which(bin: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(bin)).find(|p| {
        p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    })
}

fn installed(kind: &'static BrowserKind) -> Option<(&'static BrowserKind, PathBuf)> {
    kind.bins.iter().find_map(|b| which(b)).map(|p| (kind, p))
}

/// Navegador preferido; se não estiver instalado, o primeiro disponível.
pub fn find_browser(pref: &str) -> Option<(&'static BrowserKind, PathBuf)> {
    BROWSERS
        .iter()
        .find(|k| k.key == pref)
        .and_then(installed)
        .or_else(|| BROWSERS.iter().find_map(installed))
}

/// Player preferido; `None` significa "usar o player padrão do sistema".
pub fn find_player(pref: &str) -> Option<(&'static str, &'static str, PathBuf)> {
    if pref == "system" {
        return None;
    }
    let found = |&(key, label, bin): &(&'static str, &'static str, &'static str)| which(bin).map(|p| (key, label, p));
    PLAYERS.iter().find(|p| p.0 == pref).and_then(found).or_else(|| PLAYERS.iter().find_map(found))
}

pub fn browser_label(key: &str) -> String {
    if key == "auto" {
        return match find_browser("auto") {
            Some((k, _)) => format!("Automático ({})", k.label),
            None => "Automático (nenhum encontrado)".into(),
        };
    }
    match BROWSERS.iter().find(|k| k.key == key) {
        Some(k) if installed(k).is_some() => k.label.into(),
        Some(k) => format!("{} (não instalado)", k.label),
        None => key.into(),
    }
}

pub fn player_label(key: &str) -> String {
    match key {
        "auto" => match find_player("auto") {
            Some((_, label, _)) => format!("Automático ({label})"),
            None => "Automático (padrão do sistema)".into(),
        },
        "system" => "Padrão do sistema".into(),
        _ => match PLAYERS.iter().find(|p| p.0 == key) {
            Some(&(_, label, bin)) if which(bin).is_some() => label.into(),
            Some(&(_, label, _)) => format!("{label} (não instalado)"),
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
            self.spawn_tracked(cmd, &app.name, color)?;
            return Ok(format!("Abrindo {}…", app.name));
        }

        let url = app
            .url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| format!("“{}” não tem `url` nem `command` no config.toml", app.name))?;
        let (kind, bin) = find_browser(&cfg.browser)
            .ok_or("Nenhum navegador encontrado. Instale o Google Chrome, Chromium ou Firefox.")?;

        // Um perfil por app (como numa TV): faz login uma vez e ele lembra.
        let profile = data_dir().join("profiles").join(format!("{}-{}", kind.key, app.slug()));
        std::fs::create_dir_all(&profile).map_err(|e| format!("Não foi possível criar o perfil: {e}"))?;

        let mut cmd = Command::new(bin);
        if kind.firefox {
            write_firefox_prefs(&profile, app.user_agent.as_deref());
            cmd.arg("--new-instance").arg("--profile").arg(&profile).arg("--kiosk").arg(url);
        } else {
            cmd.arg(format!("--user-data-dir={}", profile.display()))
                .args([
                    "--kiosk",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--hide-crash-restore-bubble",
                    "--autoplay-policy=no-user-gesture-required",
                    "--disable-features=Translate",
                    "--ozone-platform-hint=auto",
                ]);
            if let Some(ua) = app.user_agent.as_deref().filter(|u| !u.is_empty()) {
                cmd.arg(format!("--user-agent={ua}"));
            }
            cmd.arg(url);
        }
        self.spawn_tracked(cmd, &app.name, color)?;
        Ok(format!("Abrindo {} no {}…", app.name, kind.label))
    }

    /// Toca uma lista de arquivos (o primeiro é o escolhido, o resto vira fila).
    pub fn play_media(&self, files: &[PathBuf], cfg: &Config) -> Result<String, String> {
        let first = files.first().ok_or("Nada para tocar")?;
        let name = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let color = Color32::from_rgb(0xE8, 0x5D, 0x3F);
        match find_player(&cfg.media_player) {
            Some(("mpv", _, bin)) => {
                let mut cmd = Command::new(bin);
                cmd.args(["--fs", "--force-window=immediate", "--really-quiet", "--keep-open=no"]).args(files);
                self.spawn_tracked(cmd, &name, color)?;
                Ok(format!("Reproduzindo {name}"))
            }
            Some((_, label, bin)) => {
                let mut cmd = Command::new(bin);
                cmd.args(["--fullscreen", "--play-and-exit"]).args(files);
                self.spawn_tracked(cmd, &name, color)?;
                Ok(format!("Reproduzindo {name} no {label}"))
            }
            None => {
                open_detached(first)?;
                Ok(format!("Abrindo {name} no player padrão (instale o mpv para a melhor experiência)"))
            }
        }
    }

    fn spawn_tracked(&self, mut cmd: Command, name: &str, color: Color32) -> Result<(), String> {
        self.stop(); // como numa TV: um app por vez
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        let mut child = cmd.spawn().map_err(|e| format!("Não foi possível abrir {name}: {e}"))?;
        let pid = child.id();
        *self.running.lock().unwrap() =
            Some(Running { pid, name: name.to_owned(), color, started: Instant::now() });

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

fn write_firefox_prefs(profile: &Path, user_agent: Option<&str>) {
    let mut prefs = String::from(
        "user_pref(\"browser.shell.checkDefaultBrowser\", false);\n\
         user_pref(\"browser.aboutwelcome.enabled\", false);\n\
         user_pref(\"browser.sessionstore.resume_from_crash\", false);\n\
         user_pref(\"media.eme.enabled\", true);\n\
         user_pref(\"media.gmp-widevinecdm.visible\", true);\n\
         user_pref(\"media.gmp-widevinecdm.enabled\", true);\n\
         user_pref(\"media.autoplay.default\", 0);\n",
    );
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
