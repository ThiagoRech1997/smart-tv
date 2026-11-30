//! Estado e telas do Smart TV: início, mídia, fotos, configurações e menus.

use crate::config::{self, Config};
use crate::draw::{
    cr, ease_out, lerp_color, lighten, text_on, Draw, Weight, BASE, CARD, DARK_TEXT, MUTED, PANEL, TEXT,
};
use crate::input::{self, Nav};
use crate::launcher::{self, Launcher, Running};
use crate::media::{self, file_uri, Entry, Kind, Library};
use chrono::{Datelike, Timelike};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Rect, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const SCREENSAVER_STEPS: [u32; 5] = [0, 1, 5, 10, 30];
const BROWSER_KEYS: [&str; 6] = ["auto", "chrome", "chromium", "brave", "edge", "firefox"];
const PLAYER_KEYS: [&str; 4] = ["auto", "mpv", "vlc", "system"];
const ZOOM_STEPS: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const POWER_ITEMS: [&str; 5] = ["Suspender", "Reiniciar", "Desligar", "Sair do Smart TV", "Cancelar"];
/// Configurações que mudam com ◀ ▶ são as primeiras `CYCLE_SETTINGS`.
const CYCLE_SETTINGS: usize = 6;
const SETTINGS: [&str; 9] = [
    "Tela cheia",
    "Navegador dos apps",
    "Zoom dos apps",
    "Controle nos apps",
    "Player de mídia",
    "Protetor de tela",
    "Editar apps e configurações",
    "Recarregar configuração",
    "Sobre",
];
const SETTING_HELP: [&str; 9] = [
    "Ocupa a tela inteira, como uma TV de verdade. Atalho: F11.",
    "Os apps de streaming abrem em modo TV (tela cheia, sem barras) neste navegador — instalado \
     normalmente ou como Flatpak, o padrão no Bazzite. Cada app tem um perfil próprio: faça login uma \
     vez e ele lembra. O Google Chrome é o mais compatível com Netflix, Prime Video e Disney+.",
    "Aumenta o tamanho dos sites abertos pelos apps, para ler do sofá numa TV grande. Vale a partir \
     do próximo app aberto.",
    "Com YouTube, Netflix e outros sites abertos, o controle vira teclado e mouse:\n\n\
     D-pad ou analógico esquerdo = setas · ✕/A = Enter · ○/B = Esc · □/X = play/pausa · \
     △/Y = página anterior · analógico direito ou touchpad = mouse · R2 ou apertar o touchpad = \
     clique · L1/R1 ou dois dedos no touchpad = rolar a página.\n\n\
     Select + Start juntos continuam fechando o app e voltando ao início.",
    "Usado para os vídeos e músicas da sua biblioteca. Recomendado: mpv — no Bazzite, instale o \
     Flatpak “mpv” pela loja de apps; no Fedora, sudo dnf install mpv.",
    "Depois de um tempo sem uso, mostra um relógio em movimento para proteger a tela.",
    "Abre o config.toml no editor de texto. Lá você adiciona, remove ou reordena os apps da tela \
     inicial — inclusive programas do PC, como a Steam. Depois, use “Recarregar configuração”.",
    "Lê o config.toml de novo e aplica as mudanças.",
    "Smart TV — interface de TV para o PC, feita em Rust com egui.\n\n\
     Teclado: setas navegam · Enter = OK · Esc = Voltar · Home = Início · F10 = Energia · \
     F11 = Tela cheia · Ctrl+Q = Sair\n\n\
     Controle: A = OK · B ou Select = Voltar · Start = Energia · Select + Start juntos = fecha o app \
     aberto e volta ao início · nos sites, o controle vira teclado e mouse",
];
const TOAST_SECS: f32 = 3.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HomeItem {
    App(usize),
    Library(usize),
    Settings,
    Power,
}

struct HomeRow {
    title: &'static str,
    items: Vec<HomeItem>,
}

enum Icon {
    None,
    Glyph(&'static str),
    Power,
}

struct ItemInfo {
    kicker: &'static str,
    title: String,
    desc: String,
    color: Color32,
    icon: Icon,
    action: &'static str,
}

struct MediaView {
    lib: usize,
    root: PathBuf,
    cwd: PathBuf,
    entries: Vec<Entry>,
    sel: usize,
    stack: Vec<usize>,
    error: Option<String>,
}

impl MediaView {
    fn open(lib: usize, root: PathBuf) -> Self {
        let mut view = Self { lib, cwd: root.clone(), root, entries: vec![], sel: 0, stack: vec![], error: None };
        view.reload();
        view
    }

    fn reload(&mut self) {
        match media::list_dir(&self.cwd) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e.to_string());
            }
        }
        self.sel = self.sel.min(self.entries.len().saturating_sub(1));
    }

    fn enter(&mut self, dir: PathBuf) {
        self.stack.push(self.sel);
        self.cwd = dir;
        self.sel = 0;
        self.reload();
    }

    /// Sobe uma pasta. `false` se já está na raiz da biblioteca.
    fn up(&mut self) -> bool {
        if self.cwd == self.root {
            return false;
        }
        match self.cwd.parent() {
            Some(parent) => self.cwd = parent.to_path_buf(),
            None => return false,
        }
        self.sel = self.stack.pop().unwrap_or(0);
        self.reload();
        true
    }
}

struct PhotoView {
    media: MediaView,
    images: Vec<PathBuf>,
    idx: usize,
    slideshow: bool,
    shown_at: Instant,
}

enum Screen {
    Home,
    Media(MediaView),
    Settings,
    Photo(PhotoView),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Power(usize),
    Running(usize),
}

#[derive(Clone, Copy, Debug)]
enum Hit {
    Home(usize, usize),
    Media(usize),
    Setting(usize),
    Overlay(usize),
    Photo(bool),
}

pub struct SmartTv {
    cfg: Config,
    cfg_error: Option<String>,
    fullscreen: bool,
    /// Rodando no Modo Jogo da Steam (gamescope).
    gamescope: bool,
    /// Teclado e mouse virtuais, usados pelo controle nos sites.
    uinput: Result<(), String>,
    launcher: Launcher,
    nav_rx: Receiver<Nav>,
    libraries: Vec<Library>,
    lib_counts: Vec<Option<usize>>,
    screen: Screen,
    overlay: Overlay,
    home_row: usize,
    home_cols: Vec<usize>,
    settings_sel: usize,
    media_cols: usize,
    hits: Vec<(Rect, Hit)>,
    toast: Option<(String, Instant, f32)>,
    last_input: Instant,
    last_pointer: Instant,
    scroll_acc: Vec2,
    screensaver: bool,
    started: Instant,
    focus_key: String,
    focus_changed: Instant,
    bg: [f32; 3],
    dismissed_pid: Option<u32>,
    frame: u64,
    dev_nav: Vec<Nav>,
    dev_shot: Option<PathBuf>,
    shot_requested: bool,
}

impl SmartTv {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, cfg_error: Option<String>, fullscreen: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        crate::draw::install_fonts(&ctx);
        egui_extras::install_image_loaders(&ctx);
        ctx.set_visuals(egui::Visuals::dark());

        let (tx, nav_rx) = mpsc::channel();
        let launcher = Launcher::new(ctx.clone());
        input::spawn_gamepads(tx.clone(), ctx.clone(), launcher.clone());
        crate::ipc::serve(tx, ctx.clone(), launcher.clone());

        // Criado já na abertura, para o gamescope reconhecê-lo antes do primeiro site.
        let uinput = if cfg.controller_in_sites { crate::vinput::init() } else { crate::vinput::status() };

        let now = Instant::now();
        let mut app = Self {
            toast: cfg_error.clone().map(|e| (e, now, 9.0)),
            uinput,
            cfg,
            cfg_error,
            fullscreen,
            gamescope: crate::platform::in_gamescope(),
            launcher,
            nav_rx,
            libraries: media::libraries(),
            lib_counts: vec![],
            screen: Screen::Home,
            overlay: Overlay::None,
            home_row: 0,
            home_cols: vec![],
            settings_sel: 0,
            media_cols: 6,
            hits: vec![],
            last_input: now,
            last_pointer: now,
            scroll_acc: Vec2::ZERO,
            screensaver: false,
            started: now,
            focus_key: String::new(),
            focus_changed: now,
            bg: [40.0, 44.0, 56.0],
            dismissed_pid: None,
            frame: 0,
            dev_nav: std::env::var("SMART_TV_NAV")
                .map(|s| s.split(',').filter_map(Nav::parse).collect())
                .unwrap_or_default(),
            dev_shot: std::env::var_os("SMART_TV_SCREENSHOT").map(PathBuf::from),
            shot_requested: false,
        };
        app.refresh_counts();
        app
    }

    // ───────────────────────────── estado ─────────────────────────────

    fn running(&self) -> Option<Running> {
        self.launcher.current()
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now(), TOAST_SECS));
    }

    fn refresh_counts(&mut self) {
        self.lib_counts = self.libraries.iter().map(|l| media::list_dir(&l.path).ok().map(|v| v.len())).collect();
    }

    fn go_home(&mut self) -> Screen {
        self.refresh_counts();
        Screen::Home
    }

    fn set_focus_key(&mut self, key: String) {
        if key != self.focus_key {
            self.focus_key = key;
            self.focus_changed = Instant::now();
        }
    }

    fn save_config(&mut self) {
        if self.cfg_error.take().is_some() {
            // O arquivo tinha erro: guarda uma cópia antes de sobrescrever.
            let path = config::config_path();
            let _ = std::fs::copy(&path, path.with_extension("toml.bak"));
        }
        if let Err(e) = self.cfg.save() {
            self.toast(format!("Não foi possível salvar a configuração: {e}"));
        }
    }

    fn reload_config(&mut self, ctx: &egui::Context) {
        let (cfg, err) = Config::load();
        if let Some(e) = err {
            self.cfg_error = Some(e.clone());
            self.toast = Some((e, Instant::now(), 9.0));
            return;
        }
        self.cfg = cfg;
        self.cfg_error = None;
        if self.cfg.fullscreen != self.fullscreen {
            self.fullscreen = self.cfg.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        self.toast(format!("Configuração recarregada · {} apps", self.cfg.apps.len()));
    }

    fn home_rows(&self) -> Vec<HomeRow> {
        let mut rows = Vec::new();
        if !self.cfg.apps.is_empty() {
            rows.push(HomeRow { title: "Aplicativos", items: (0..self.cfg.apps.len()).map(HomeItem::App).collect() });
        }
        rows.push(HomeRow { title: "Sua mídia", items: (0..self.libraries.len()).map(HomeItem::Library).collect() });
        rows.push(HomeRow { title: "Sistema", items: vec![HomeItem::Settings, HomeItem::Power] });
        rows
    }

    fn item_info(&self, item: HomeItem) -> ItemInfo {
        match item {
            HomeItem::App(i) => {
                let app = &self.cfg.apps[i];
                let desc = if app.description.is_empty() {
                    app.url.clone().or_else(|| app.command.clone()).unwrap_or_default()
                } else {
                    app.description.clone()
                };
                ItemInfo {
                    kicker: "APLICATIVO",
                    title: app.name.clone(),
                    desc,
                    color: app.color32(),
                    icon: Icon::None,
                    action: "Abrir",
                }
            }
            HomeItem::Library(i) => {
                let lib = &self.libraries[i];
                let count = match self.lib_counts.get(i).copied().flatten() {
                    None => "pasta não encontrada".to_string(),
                    Some(0) => "vazia".to_string(),
                    Some(1) => "1 item".to_string(),
                    Some(n) => format!("{n} itens"),
                };
                ItemInfo {
                    kicker: "SUA MÍDIA",
                    title: lib.name.into(),
                    desc: format!("{}.\n{}  ·  {count}", lib.desc, media::pretty_path(&lib.path)),
                    color: lib.color,
                    icon: Icon::Glyph(lib.icon),
                    action: "Abrir pasta",
                }
            }
            HomeItem::Settings => ItemInfo {
                kicker: "SISTEMA",
                title: "Configurações".into(),
                desc: "Navegador dos apps, tela cheia, player de mídia, protetor de tela e lista de aplicativos."
                    .into(),
                color: Color32::from_rgb(0x4C, 0x7D, 0xFF),
                icon: Icon::Glyph("⚙"),
                action: "Abrir",
            },
            HomeItem::Power => ItemInfo {
                kicker: "SISTEMA",
                title: "Energia".into(),
                desc: "Suspender, reiniciar ou desligar o computador — ou sair do Smart TV.".into(),
                color: Color32::from_rgb(0xD0, 0x4F, 0x4F),
                icon: Icon::Power,
                action: "Opções",
            },
        }
    }

    // ───────────────────────────── entrada ─────────────────────────────

    fn collect_input(&mut self, ctx: &egui::Context) -> Vec<Nav> {
        let mut navs = Vec::new();
        let mut toggle_fullscreen = false;
        let mut quit = false;
        let (moved, hover, clicked, right_clicked, scroll) = ctx.input(|i| {
            for event in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = event {
                    use egui::Key;
                    match key {
                        Key::ArrowUp => navs.push(Nav::Up),
                        Key::ArrowDown => navs.push(Nav::Down),
                        Key::ArrowLeft => navs.push(Nav::Left),
                        Key::ArrowRight => navs.push(Nav::Right),
                        Key::Enter | Key::Space => navs.push(Nav::Select),
                        Key::Escape | Key::Backspace => navs.push(Nav::Back),
                        Key::Home | Key::F1 => navs.push(Nav::Home),
                        Key::F10 => navs.push(Nav::Menu),
                        Key::F11 => toggle_fullscreen = true,
                        Key::Q if modifiers.ctrl => quit = true,
                        _ => {}
                    }
                }
            }
            (
                i.pointer.delta() != Vec2::ZERO,
                i.pointer.hover_pos(),
                i.pointer.primary_clicked(),
                i.pointer.secondary_clicked(),
                i.smooth_scroll_delta,
            )
        });
        while let Ok(nav) = self.nav_rx.try_recv() {
            navs.push(nav);
        }

        // Mouse: passar por cima foca, clicar seleciona, botão direito volta, roda navega.
        let hit = hover.and_then(|pos| self.hits.iter().rev().find(|(r, _)| r.contains(pos)).map(|&(_, h)| h));
        let mut pointer_activity = moved || clicked || right_clicked || scroll != Vec2::ZERO;
        if moved {
            self.last_pointer = Instant::now();
            if let Some(hit) = hit {
                self.focus_hit(hit);
            }
        }
        if clicked {
            self.last_pointer = Instant::now();
            if let Some(hit) = hit {
                self.focus_hit(hit);
                navs.push(match hit {
                    Hit::Photo(true) => Nav::Right,
                    Hit::Photo(false) => Nav::Left,
                    _ => Nav::Select,
                });
            }
        }
        if right_clicked {
            navs.push(Nav::Back);
        }
        self.scroll_acc += scroll;
        let step = 70.0;
        while self.scroll_acc.y >= step {
            self.scroll_acc.y -= step;
            navs.push(Nav::Up);
        }
        while self.scroll_acc.y <= -step {
            self.scroll_acc.y += step;
            navs.push(Nav::Down);
        }
        while self.scroll_acc.x >= step {
            self.scroll_acc.x -= step;
            navs.push(Nav::Left);
        }
        while self.scroll_acc.x <= -step {
            self.scroll_acc.x += step;
            navs.push(Nav::Right);
        }
        if scroll == Vec2::ZERO {
            self.scroll_acc = Vec2::ZERO;
        }

        if toggle_fullscreen {
            self.fullscreen = !self.fullscreen;
            self.cfg.fullscreen = self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            self.save_config();
        }
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        pointer_activity |= toggle_fullscreen;
        if !navs.is_empty() || pointer_activity {
            self.last_input = Instant::now();
            if self.screensaver {
                // A primeira tecla só acorda a tela.
                self.screensaver = false;
                navs.clear();
            }
        }
        navs
    }

    fn focus_hit(&mut self, hit: Hit) {
        match hit {
            Hit::Home(r, c) => {
                if matches!(self.screen, Screen::Home) && r < self.home_cols.len() {
                    self.home_row = r;
                    self.home_cols[r] = c;
                }
            }
            Hit::Media(i) => {
                if let Screen::Media(m) = &mut self.screen {
                    m.sel = i;
                }
            }
            Hit::Setting(i) => self.settings_sel = i,
            Hit::Overlay(i) => {
                if let Overlay::Power(s) | Overlay::Running(s) = &mut self.overlay {
                    *s = i;
                }
            }
            Hit::Photo(_) => {}
        }
    }

    fn dispatch(&mut self, nav: Nav, ctx: &egui::Context) {
        match nav {
            Nav::Home => {
                if let Some(r) = self.running() {
                    self.dismissed_pid = Some(r.pid);
                }
                self.overlay = Overlay::None;
                if let Screen::Photo(p) = &self.screen {
                    ctx.forget_image(&file_uri(&p.images[p.idx]));
                }
                self.screen = self.go_home();
                return;
            }
            Nav::Menu => {
                self.overlay = match self.overlay {
                    Overlay::Power(_) => Overlay::None,
                    _ => Overlay::Power(0),
                };
                return;
            }
            _ => {}
        }
        match self.overlay {
            Overlay::Power(sel) => return self.nav_power(nav, sel, ctx),
            Overlay::Running(sel) => return self.nav_running(nav, sel),
            Overlay::None => {}
        }
        let screen = std::mem::replace(&mut self.screen, Screen::Home);
        self.screen = match screen {
            Screen::Home => self.nav_home(nav),
            Screen::Media(m) => self.nav_media(m, nav),
            Screen::Settings => self.nav_settings(nav, ctx),
            Screen::Photo(p) => self.nav_photo(p, nav, ctx),
        };
    }

    fn nav_home(&mut self, nav: Nav) -> Screen {
        let rows = self.home_rows();
        self.home_cols.resize(rows.len(), 0);
        let r = self.home_row.min(rows.len() - 1);
        let len = rows[r].items.len();
        let c = self.home_cols[r].min(len - 1);
        match nav {
            Nav::Up if r > 0 => self.home_row = r - 1,
            Nav::Down if r + 1 < rows.len() => self.home_row = r + 1,
            Nav::Left if c > 0 => self.home_cols[r] = c - 1,
            Nav::Right if c + 1 < len => self.home_cols[r] = c + 1,
            Nav::Select => return self.activate(rows[r].items[c]),
            Nav::Back => self.overlay = Overlay::Power(0),
            _ => {}
        }
        Screen::Home
    }

    fn activate(&mut self, item: HomeItem) -> Screen {
        match item {
            HomeItem::App(i) => {
                let app = self.cfg.apps[i].clone();
                match self.launcher.launch_app(&app, &self.cfg) {
                    Ok(msg) => self.toast(msg),
                    Err(e) => self.toast(e),
                }
                Screen::Home
            }
            HomeItem::Library(i) => Screen::Media(MediaView::open(i, self.libraries[i].path.clone())),
            HomeItem::Settings => {
                self.settings_sel = 0;
                Screen::Settings
            }
            HomeItem::Power => {
                self.overlay = Overlay::Power(0);
                Screen::Home
            }
        }
    }

    fn nav_media(&mut self, mut m: MediaView, nav: Nav) -> Screen {
        let n = m.entries.len();
        let cols = self.media_cols.max(1);
        match nav {
            Nav::Left if m.sel % cols > 0 => m.sel -= 1,
            Nav::Right if m.sel + 1 < n && (m.sel + 1) % cols > 0 => m.sel += 1,
            Nav::Up if m.sel >= cols => m.sel -= cols,
            Nav::Down if n > 0 => {
                if m.sel + cols < n {
                    m.sel += cols;
                } else if m.sel / cols < (n - 1) / cols {
                    m.sel = n - 1; // última linha incompleta
                }
            }
            Nav::Select => {
                if let Some(entry) = m.entries.get(m.sel).cloned() {
                    match entry.kind {
                        Kind::Folder => m.enter(entry.path),
                        Kind::Video | Kind::Audio => {
                            // O escolhido + os próximos do mesmo tipo viram uma fila.
                            let queue: Vec<PathBuf> = m.entries[m.sel..]
                                .iter()
                                .filter(|e| e.kind == entry.kind)
                                .map(|e| e.path.clone())
                                .collect();
                            match self.launcher.play_media(&queue, &self.cfg) {
                                Ok(msg) => self.toast(msg),
                                Err(e) => self.toast(e),
                            }
                        }
                        Kind::Image => {
                            let images: Vec<PathBuf> = m
                                .entries
                                .iter()
                                .filter(|e| e.kind == Kind::Image)
                                .map(|e| e.path.clone())
                                .collect();
                            let idx = images.iter().position(|p| *p == entry.path).unwrap_or(0);
                            return Screen::Photo(PhotoView {
                                media: m,
                                images,
                                idx,
                                slideshow: false,
                                shown_at: Instant::now(),
                            });
                        }
                    }
                }
            }
            Nav::Back => {
                if !m.up() {
                    return self.go_home();
                }
            }
            _ => {}
        }
        Screen::Media(m)
    }

    fn nav_photo(&mut self, mut p: PhotoView, nav: Nav, ctx: &egui::Context) -> Screen {
        let n = p.images.len();
        match nav {
            Nav::Left | Nav::Right => {
                ctx.forget_image(&file_uri(&p.images[p.idx]));
                p.idx = if nav == Nav::Left { (p.idx + n - 1) % n } else { (p.idx + 1) % n };
                p.shown_at = Instant::now();
            }
            Nav::Select => {
                p.slideshow = !p.slideshow;
                p.shown_at = Instant::now();
                self.toast(if p.slideshow { "Apresentação de slides ligada" } else { "Apresentação pausada" });
            }
            Nav::Back => {
                ctx.forget_image(&file_uri(&p.images[p.idx]));
                let mut m = p.media;
                if let Some(i) = m.entries.iter().position(|e| e.path == p.images[p.idx]) {
                    m.sel = i;
                }
                return Screen::Media(m);
            }
            _ => {}
        }
        Screen::Photo(p)
    }

    fn nav_settings(&mut self, nav: Nav, ctx: &egui::Context) -> Screen {
        let sel = self.settings_sel;
        match nav {
            Nav::Up => self.settings_sel = sel.saturating_sub(1),
            Nav::Down => self.settings_sel = (sel + 1).min(SETTINGS.len() - 1),
            Nav::Left if sel < CYCLE_SETTINGS => self.change_setting(sel, -1, ctx),
            Nav::Right if sel < CYCLE_SETTINGS => self.change_setting(sel, 1, ctx),
            Nav::Select => match sel {
                s if s < CYCLE_SETTINGS => self.change_setting(sel, 1, ctx),
                6 => {
                    let path = config::config_path();
                    if !path.exists() {
                        self.save_config();
                    }
                    match launcher::open_detached(&path) {
                        Ok(()) => self.toast("config.toml aberto no editor (use Alt+Tab para vê-lo)"),
                        Err(e) => self.toast(e),
                    }
                }
                7 => self.reload_config(ctx),
                _ => {}
            },
            Nav::Back => return self.go_home(),
            _ => {}
        }
        Screen::Settings
    }

    fn change_setting(&mut self, idx: usize, dir: i32, ctx: &egui::Context) {
        fn cycle<'a>(keys: &[&'a str], cur: &str, dir: i32) -> &'a str {
            let i = keys.iter().position(|k| *k == cur).unwrap_or(0) as i32;
            keys[(i + dir).rem_euclid(keys.len() as i32) as usize]
        }
        match idx {
            0 => {
                self.fullscreen = !self.fullscreen;
                self.cfg.fullscreen = self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            1 => self.cfg.browser = cycle(&BROWSER_KEYS, &self.cfg.browser, dir).into(),
            2 => {
                let cur = self.cfg.browser_scale;
                let i = ZOOM_STEPS.iter().position(|z| (z - cur).abs() < 0.01).unwrap_or(0) as i32;
                self.cfg.browser_scale = ZOOM_STEPS[(i + dir).rem_euclid(ZOOM_STEPS.len() as i32) as usize];
            }
            3 => {
                self.cfg.controller_in_sites = !self.cfg.controller_in_sites;
                if self.cfg.controller_in_sites {
                    self.uinput = crate::vinput::init();
                }
            }
            4 => self.cfg.media_player = cycle(&PLAYER_KEYS, &self.cfg.media_player, dir).into(),
            5 => {
                let i = SCREENSAVER_STEPS.iter().position(|&m| m == self.cfg.screensaver_minutes).unwrap_or(2) as i32;
                let n = SCREENSAVER_STEPS.len() as i32;
                self.cfg.screensaver_minutes = SCREENSAVER_STEPS[(i + dir).rem_euclid(n) as usize];
            }
            _ => return,
        }
        self.save_config();
    }

    fn nav_power(&mut self, nav: Nav, sel: usize, ctx: &egui::Context) {
        match nav {
            Nav::Up => self.overlay = Overlay::Power(sel.saturating_sub(1)),
            Nav::Down => self.overlay = Overlay::Power((sel + 1).min(POWER_ITEMS.len() - 1)),
            Nav::Back => self.overlay = Overlay::None,
            Nav::Select => {
                self.overlay = Overlay::None;
                let result = match sel {
                    0 => launcher::run_detached("systemctl", &["suspend"]),
                    1 => launcher::run_detached("systemctl", &["reboot"]),
                    2 => launcher::run_detached("systemctl", &["poweroff"]),
                    3 => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if let Err(e) = result {
                    self.toast(e);
                }
            }
            _ => {}
        }
    }

    fn nav_running(&mut self, nav: Nav, sel: usize) {
        let Some(r) = self.running() else {
            self.overlay = Overlay::None;
            return;
        };
        match nav {
            Nav::Left | Nav::Up => self.overlay = Overlay::Running(0),
            Nav::Right | Nav::Down => self.overlay = Overlay::Running(1),
            Nav::Select if sel == 0 => {
                self.launcher.stop();
                self.dismissed_pid = Some(r.pid);
                self.overlay = Overlay::None;
                self.toast(format!("Fechando {}…", r.name));
            }
            Nav::Select | Nav::Back => {
                self.dismissed_pid = Some(r.pid);
                self.overlay = Overlay::None;
            }
            _ => {}
        }
    }

    /// Lógica que roda todo frame: app em execução, slides, protetor de tela.
    fn tick(&mut self, ctx: &egui::Context) {
        let running = self.running();
        match (&running, self.overlay) {
            (Some(r), Overlay::None) if self.dismissed_pid != Some(r.pid) => self.overlay = Overlay::Running(0),
            (None, Overlay::Running(_)) => self.overlay = Overlay::None,
            _ => {}
        }
        if running.is_none() {
            self.dismissed_pid = None;
        }

        if let Screen::Photo(p) = &mut self.screen {
            if p.slideshow {
                if p.shown_at.elapsed() > Duration::from_secs(6) {
                    ctx.forget_image(&file_uri(&p.images[p.idx]));
                    p.idx = (p.idx + 1) % p.images.len();
                    p.shown_at = Instant::now();
                }
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }

        let slideshow = matches!(&self.screen, Screen::Photo(p) if p.slideshow);
        let minutes = self.cfg.screensaver_minutes as u64;
        if minutes > 0
            && running.is_none()
            && !slideshow
            && !self.screensaver
            && self.last_input.elapsed() > Duration::from_secs(minutes * 60)
        {
            self.screensaver = true;
        }

        if self.toast.as_ref().is_some_and(|(_, t, secs)| t.elapsed().as_secs_f32() > *secs) {
            self.toast = None;
        }
    }

    // ───────────────────────────── desenho ─────────────────────────────

    fn background(&mut self, d: &Draw, ctx: &egui::Context, target: Color32) {
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let goal = [target.r() as f32, target.g() as f32, target.b() as f32];
        let mut moving = false;
        for (cur, goal) in self.bg.iter_mut().zip(goal) {
            let diff = goal - *cur;
            if diff.abs() > 0.5 {
                moving = true;
            }
            *cur += diff * (dt * 5.0).min(1.0);
        }
        if moving {
            ctx.request_repaint();
        }
        let tint = Color32::from_rgb(self.bg[0] as u8, self.bg[1] as u8, self.bg[2] as u8);
        d.p.rect_filled(d.full(), 0.0, BASE);
        d.glow(d.pt(d.w * 0.12, -d.h * 0.12), d.s(1500.0), tint.gamma_multiply(0.5));
        d.glow(d.pt(d.w * 0.95, d.h * 0.02), d.s(900.0), tint.gamma_multiply(0.18));
        d.vgradient(d.rect(0.0, d.h * 0.5, d.w, d.h * 0.5), Color32::TRANSPARENT, Color32::from_black_alpha(110));
    }

    fn top_bar(&self, d: &Draw) {
        let now = chrono::Local::now();
        let greeting = match now.hour() {
            5..=11 => "Bom dia",
            12..=17 => "Boa tarde",
            _ => "Boa noite",
        };
        let g = d.text(d.pt(96.0, 50.0), Align2::LEFT_TOP, greeting, 38.0, Weight::Bold, TEXT);

        if let Some(run) = self.running() {
            let galley = d.p.layout_no_wrap(format!("▶  {}", run.name), d.font(22.0, Weight::Bold), TEXT);
            let pad = vec2(d.s(18.0), d.s(8.0));
            let size = galley.size() + pad * 2.0;
            let pill = Rect::from_min_size(pos2(g.right() + d.s(26.0), g.center().y - size.y / 2.0), size);
            d.p.rect_filled(pill, cr(size.y / 2.0), run.color);
            d.p.galley(pill.min + pad, galley, text_on(run.color));
        }

        let weekdays = ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"];
        let months = [
            "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro",
            "novembro", "dezembro",
        ];
        let date = format!(
            "{}, {} de {}",
            weekdays[now.weekday().num_days_from_sunday() as usize],
            now.day(),
            months[now.month0() as usize]
        );
        d.text(d.pt(d.w - 96.0, 38.0), Align2::RIGHT_TOP, &now.format("%H:%M").to_string(), 54.0, Weight::Bold, TEXT);
        d.text(d.pt(d.w - 96.0, 104.0), Align2::RIGHT_TOP, &date, 24.0, Weight::Light, MUTED);
    }

    fn draw_home(&mut self, d: &Draw, ctx: &egui::Context) {
        let rows = self.home_rows();
        self.home_cols.resize(rows.len(), 0);
        self.home_row = self.home_row.min(rows.len() - 1);
        for (r, row) in rows.iter().enumerate() {
            self.home_cols[r] = self.home_cols[r].min(row.items.len() - 1);
        }
        let (fr, fc) = (self.home_row, self.home_cols[self.home_row]);
        let info = self.item_info(rows[fr].items[fc]);
        self.set_focus_key(format!("home:{fr}:{fc}"));
        self.background(d, ctx, info.color);
        self.top_bar(d);

        // Destaque (hero) do item focado, com fade + deslize ao trocar.
        let t = ease_out(self.focus_changed.elapsed().as_secs_f32() / 0.35);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let dy = (1.0 - t) * 26.0;
        d.text(d.pt(98.0, 196.0 + dy), Align2::LEFT_TOP, info.kicker, 24.0, Weight::Bold, lighten(info.color, 0.45).gamma_multiply(t));
        let title = d.text_box(d.pt(92.0, 226.0 + dy), &info.title, 100.0, Weight::Bold, TEXT.gamma_multiply(t), d.s(1300.0), 1, false);
        let desc_y = (title.bottom() - d.pt(0.0, 0.0).y) / d.k + 6.0;
        let desc = d.text_box(d.pt(98.0, desc_y), &info.desc, 30.0, Weight::Regular, MUTED.gamma_multiply(t), d.s(1000.0), 2, false);
        let chip_y = desc.bottom() + d.s(22.0);
        let x = d.chip(pos2(d.pt(98.0, 0.0).x, chip_y), "OK", info.action, t);
        if fr == 0 && matches!(rows[0].items[0], HomeItem::App(_)) {
            d.chip(pos2(x, chip_y), "Esc", "Energia", t);
        }

        // Fileiras de blocos.
        let overlay_open = self.overlay != Overlay::None;
        let (row_h, top) = (272.0, 566.0);
        let (tile_w, tile_h, gap) = (320.0, 180.0, 34.0);
        let step = tile_w + gap;
        let voff = ctx.animate_value_with_time(Id::unique("home-v"), fr as f32 * row_h, 0.3);
        let clip = d.clipped(d.rect(0.0, top - 34.0, d.w, d.h - top + 34.0));
        let visible = ((d.w - 192.0) / step).floor().max(1.0);
        for (ri, row) in rows.iter().enumerate() {
            let y = top + ri as f32 * row_h - voff;
            if y > d.h + 20.0 || y + row_h < top - row_h {
                continue;
            }
            let alpha = if y < top { (1.0 - (top - y) / (row_h * 0.6)).clamp(0.0, 1.0) } else { 1.0 };
            if alpha <= 0.0 {
                continue;
            }
            let title_color = if ri == fr { TEXT } else { MUTED };
            clip.text(d.pt(98.0, y), Align2::LEFT_TOP, row.title, 28.0, Weight::Bold, title_color.gamma_multiply(alpha));

            let n = row.items.len() as f32;
            let col = self.home_cols[ri] as f32;
            let max_off = (n * step - gap - (d.w - 192.0)).max(0.0);
            let target = ((col - (visible - 2.0)).max(0.0) * step).min(max_off);
            let hoff = ctx.animate_value_with_time(Id::unique(("home-h", ri)), target, 0.25);
            for (ci, &item) in row.items.iter().enumerate() {
                let x = 96.0 + ci as f32 * step - hoff;
                if x > d.w || x + tile_w < -tile_w {
                    continue;
                }
                let rect = d.rect(x, y + 48.0, tile_w, tile_h);
                let focused = ri == fr && ci == self.home_cols[ri] && !overlay_open;
                let f = ctx.animate_bool_with_time(Id::unique(("home-tile", ri, ci)), focused, 0.15);
                let item_info = self.item_info(item);
                self.home_tile(&clip, rect, &item_info, matches!(item, HomeItem::App(_)), f, alpha, ri == fr);
                let visible_rect = rect.intersect(clip.p.clip_rect());
                if visible_rect.is_positive() {
                    self.hits.push((visible_rect, Hit::Home(ri, ci)));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn home_tile(&self, d: &Draw, rect: Rect, info: &ItemInfo, is_app: bool, f: f32, alpha: f32, row_focused: bool) {
        let scale = 1.0 + 0.08 * f;
        let r = Rect::from_center_size(rect.center(), rect.size() * scale);
        let radius = d.s(20.0) * scale;
        d.shadow(r, radius, d.s(22.0 + 26.0 * f), 0.0, d.s(10.0), Color32::from_black_alpha((120.0 * alpha) as u8));
        if f > 0.01 {
            d.shadow(r, radius, d.s(46.0), d.s(2.0), 0.0, info.color.gamma_multiply(0.5 * f * alpha));
        }
        let fill = if is_app { info.color } else { lerp_color(CARD, info.color, 0.30 + 0.25 * f) };
        d.p.rect_filled(r, cr(radius), fill.gamma_multiply(alpha));

        let fg = text_on(fill).gamma_multiply(alpha);
        if is_app {
            d.text_center(r.center(), &info.title, 40.0 * scale, Weight::Bold, fg, r.width() - d.s(28.0));
        } else {
            let icon_pos = pos2(r.center().x, r.top() + r.height() * 0.40);
            match info.icon {
                Icon::Glyph(g) => {
                    d.p.text(icon_pos, Align2::CENTER_CENTER, g, FontId::new(d.s(62.0) * scale, FontFamily::Proportional), fg);
                }
                Icon::Power => d.power_icon(icon_pos, d.s(24.0) * scale, fg),
                Icon::None => {}
            }
            let label_pos = pos2(r.center().x, r.top() + r.height() * 0.77);
            d.text_center(label_pos, &info.title, 28.0 * scale, Weight::Bold, fg, r.width() - d.s(24.0));
        }
        d.focus_ring(r, radius, f * alpha);
        // Escurece levemente o que não está em foco.
        let dim = if row_focused { 0.18 } else { 0.32 } * (1.0 - f) * alpha;
        if dim > 0.0 {
            d.p.rect_filled(r, cr(radius), Color32::from_black_alpha((dim * 255.0) as u8));
        }
    }

    fn draw_media(&mut self, d: &Draw, ctx: &egui::Context, m: &MediaView) {
        let color = self.libraries[m.lib].color;
        let name = self.libraries[m.lib].name;
        self.background(d, ctx, color);
        self.top_bar(d);
        self.set_focus_key(format!("media:{}:{}", m.cwd.display(), m.sel));

        d.text(d.pt(98.0, 156.0), Align2::LEFT_TOP, "SUA MÍDIA", 24.0, Weight::Bold, lighten(color, 0.45));
        d.text(d.pt(94.0, 186.0), Align2::LEFT_TOP, name, 72.0, Weight::Bold, TEXT);
        let mut path = media::pretty_path(&m.cwd);
        let count = match m.entries.len() {
            1 => "1 item".to_string(),
            n => format!("{n} itens"),
        };
        path = format!("{path}  ·  {count}");
        d.text_box(d.pt(98.0, 284.0), &path, 26.0, Weight::Regular, MUTED, d.s(d.w - 192.0), 1, false);

        let top = 360.0;
        let (tile_w, tile_h, gap) = (250.0, 206.0, 30.0);
        let (step_x, step_y) = (tile_w + gap, tile_h + gap);
        let cols = (((d.w - 192.0 + gap) / step_x).floor() as usize).max(1);
        self.media_cols = cols;

        if let Some(err) = &m.error {
            self.empty_state(d, "Não foi possível abrir esta pasta", err);
        } else if m.entries.is_empty() {
            let hint = format!("Coloque vídeos, músicas ou fotos em {}", media::pretty_path(&m.cwd));
            self.empty_state(d, "Nada por aqui ainda", &hint);
        }

        let rows_visible = (((d.h - top - 90.0) / step_y).floor() as usize).max(1);
        let sel_row = m.sel / cols;
        let target = sel_row.saturating_sub(rows_visible - 1) as f32 * step_y;
        let voff = ctx.animate_value_with_time(Id::unique(("media-v", &m.cwd)), target, 0.25);
        let clip_rect = d.rect(0.0, top - 30.0, d.w, d.h - top - 60.0);
        let clip = d.clipped(clip_rect);
        let overlay_open = self.overlay != Overlay::None;
        for (i, entry) in m.entries.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            let y = top + row as f32 * step_y - voff;
            if y + tile_h < top - 60.0 || y > d.h {
                continue;
            }
            let rect = d.rect(98.0 + col as f32 * step_x, y, tile_w, tile_h);
            let f = ctx.animate_bool_with_time(Id::unique(("media-tile", i)), i == m.sel && !overlay_open, 0.12);
            let scale = 1.0 + 0.06 * f;
            let r = Rect::from_center_size(rect.center(), rect.size() * scale);
            let radius = d.s(18.0) * scale;
            clip.shadow(r, radius, d.s(20.0 + 20.0 * f), 0.0, d.s(8.0), Color32::from_black_alpha(110));
            clip.p.rect_filled(r, cr(radius), lerp_color(CARD, color, 0.10 + 0.32 * f));
            clip.p.text(
                pos2(r.center().x, r.top() + r.height() * 0.36),
                Align2::CENTER_CENTER,
                entry.kind.icon(),
                FontId::new(d.s(70.0) * scale, FontFamily::Proportional),
                lighten(entry.kind.color(), 0.15 * f),
            );
            clip.text_box(
                pos2(r.center().x, r.top() + r.height() * 0.64),
                &entry.name,
                21.0 * scale,
                Weight::Regular,
                lerp_color(MUTED, TEXT, 0.5 + 0.5 * f),
                r.width() - d.s(26.0),
                2,
                true,
            );
            clip.focus_ring(r, radius, f);
            self.hits.push((r.intersect(clip_rect), Hit::Media(i)));
        }

        match m.entries.get(m.sel).map(|e| e.kind) {
            Some(kind) => {
                let action = match kind {
                    Kind::Folder => "Abrir pasta",
                    Kind::Image => "Ver foto",
                    Kind::Video | Kind::Audio => "Reproduzir",
                };
                d.hints(&[("OK", action), ("Esc", "Voltar"), ("Home", "Início")]);
            }
            None => d.hints(&[("Esc", "Voltar"), ("Home", "Início")]),
        }
    }

    fn empty_state(&self, d: &Draw, title: &str, detail: &str) {
        let c = d.pt(d.w / 2.0, d.h * 0.58);
        d.text(c, Align2::CENTER_BOTTOM, title, 40.0, Weight::Bold, TEXT);
        d.text_box(pos2(c.x, c.y + d.s(16.0)), detail, 26.0, Weight::Regular, MUTED, d.s(1100.0), 3, true);
    }

    fn draw_photo(&mut self, d: &Draw, ctx: &egui::Context, p: &PhotoView) {
        let full = d.full();
        d.p.rect_filled(full, 0.0, Color32::BLACK);
        let path = &p.images[p.idx];
        self.set_focus_key(format!("photo:{}", path.display()));
        match egui::Image::from_uri(file_uri(path)).load_for_size(ctx, full.size()) {
            Ok(egui::load::TexturePoll::Ready { texture }) => {
                let scale = (full.width() / texture.size.x).min(full.height() / texture.size.y);
                let r = Rect::from_center_size(full.center(), texture.size * scale);
                let a = ease_out(p.shown_at.elapsed().as_secs_f32() / 0.45);
                if a < 1.0 {
                    ctx.request_repaint();
                }
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                d.p.image(texture.id, r, uv, Color32::WHITE.gamma_multiply(a));
            }
            Ok(egui::load::TexturePoll::Pending { .. }) => {
                d.text(full.center(), Align2::CENTER_CENTER, "Carregando…", 34.0, Weight::Regular, MUTED);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(e) => {
                d.text(full.center(), Align2::CENTER_BOTTOM, "Não foi possível abrir esta foto", 36.0, Weight::Bold, TEXT);
                d.text_box(full.center() + vec2(0.0, d.s(14.0)), &e.to_string(), 22.0, Weight::Regular, MUTED, d.s(1200.0), 3, true);
            }
        }

        // Barra de informações: some depois de 3 s sem mexer.
        let idle = self.last_input.elapsed().as_secs_f32();
        let a = if idle < 3.0 { 1.0 } else { (1.0 - (idle - 3.0) / 0.5).max(0.0) };
        if a > 0.0 {
            if a < 1.0 || idle < 3.0 {
                ctx.request_repaint_after(Duration::from_millis(if a < 1.0 { 16 } else { 500 }));
            }
            d.vgradient(d.rect(0.0, d.h - 240.0, d.w, 240.0), Color32::TRANSPARENT, Color32::from_black_alpha((200.0 * a) as u8));
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            d.text_box(d.pt(96.0, d.h - 150.0), &name, 34.0, Weight::Bold, TEXT.gamma_multiply(a), d.s(d.w - 900.0), 1, false);
            let mut sub = format!("{} de {}", p.idx + 1, p.images.len());
            if p.slideshow {
                sub.push_str("  ·  ▶ Apresentação");
            }
            d.text(d.pt(96.0, d.h - 96.0), Align2::LEFT_TOP, &sub, 24.0, Weight::Regular, MUTED.gamma_multiply(a));
            let mut x = d.pt(d.w - 700.0, 0.0).x;
            let y = d.pt(0.0, d.h - 110.0).y;
            for (key, label) in [("◀ ▶", "Navegar"), ("OK", if p.slideshow { "Pausar" } else { "Slides" }), ("Esc", "Voltar")] {
                x = d.chip(pos2(x, y), key, label, a);
            }
        }
        let half = full.width() / 2.0;
        self.hits.push((Rect::from_min_size(full.min, vec2(half, full.height())), Hit::Photo(false)));
        self.hits.push((Rect::from_min_size(full.min + vec2(half, 0.0), vec2(half, full.height())), Hit::Photo(true)));
    }

    fn setting_value(&self, idx: usize) -> String {
        match idx {
            0 => if self.fullscreen { "Ligada" } else { "Desligada" }.into(),
            1 => launcher::browser_label(&self.cfg.browser),
            2 => format!("{:.0}%", self.cfg.browser_scale * 100.0),
            3 => match (self.cfg.controller_in_sites, &self.uinput) {
                (false, _) => "Desligado".into(),
                (true, Ok(())) => "Teclado e mouse".into(),
                (true, Err(_)) => "Indisponível".into(),
            },
            4 => launcher::player_label(&self.cfg.media_player),
            5 => match self.cfg.screensaver_minutes {
                0 => "Desligado".into(),
                1 => "Após 1 minuto".into(),
                m => format!("Após {m} minutos"),
            },
            6 => "config.toml".into(),
            8 => format!("v{}", env!("CARGO_PKG_VERSION")),
            _ => String::new(),
        }
    }

    fn draw_settings(&mut self, d: &Draw, ctx: &egui::Context) {
        let accent = Color32::from_rgb(0x4C, 0x7D, 0xFF);
        self.background(d, ctx, accent);
        self.top_bar(d);
        self.set_focus_key(format!("settings:{}", self.settings_sel));
        d.text(d.pt(98.0, 156.0), Align2::LEFT_TOP, "SISTEMA", 24.0, Weight::Bold, lighten(accent, 0.45));
        d.text(d.pt(94.0, 186.0), Align2::LEFT_TOP, "Configurações", 72.0, Weight::Bold, TEXT);

        let overlay_open = self.overlay != Overlay::None;
        let (x, y0, row_h, gap) = (96.0, 300.0, 66.0, 8.0);
        let w = (d.w * 0.56).min(1100.0);
        for (i, label) in SETTINGS.iter().enumerate() {
            let r = d.rect(x, y0 + i as f32 * (row_h + gap), w, row_h);
            let f = ctx.animate_bool_with_time(Id::unique(("setting", i)), i == self.settings_sel && !overlay_open, 0.12);
            d.p.rect_filled(r, cr(d.s(16.0)), Color32::WHITE.gamma_multiply(0.06 + 0.88 * f));
            let fg = lerp_color(TEXT, DARK_TEXT, f);
            d.text(pos2(r.left() + d.s(28.0), r.center().y), Align2::LEFT_CENTER, label, 29.0, Weight::Regular, fg);
            let mut value = self.setting_value(i);
            if i < CYCLE_SETTINGS && f > 0.5 {
                value = format!("‹  {value}  ›");
            }
            d.text(
                pos2(r.right() - d.s(28.0), r.center().y),
                Align2::RIGHT_CENTER,
                &value,
                26.0,
                Weight::Regular,
                lerp_color(MUTED, Color32::from_rgb(60, 66, 82), f),
            );
            self.hits.push((r, Hit::Setting(i)));
        }

        // Painel de ajuda à direita.
        let px = x + w + 70.0;
        let pw = d.w - px - 96.0;
        if pw > 260.0 {
            let mut help = SETTING_HELP[self.settings_sel].to_string();
            if matches!(self.settings_sel, 6 | 8) {
                help.push_str(&format!("\n\nArquivo: {}", media::pretty_path(&config::config_path())));
            }
            if self.settings_sel == 3
                && let Err(e) = &self.uinput
            {
                help.push_str(&format!("\n\nIndisponível agora: {e}."));
            }
            d.text_box(d.pt(px, y0 + 6.0), &help, 26.0, Weight::Regular, MUTED, d.s(pw), 20, false);
        }
        match self.settings_sel {
            s if s < CYCLE_SETTINGS => d.hints(&[("OK", "Alterar"), ("◀ ▶", "Mudar opção"), ("Esc", "Voltar")]),
            6 => d.hints(&[("OK", "Abrir no editor"), ("Esc", "Voltar")]),
            7 => d.hints(&[("OK", "Recarregar"), ("Esc", "Voltar")]),
            _ => d.hints(&[("Esc", "Voltar")]),
        }
    }

    fn draw_overlay(&mut self, d: &Draw, ctx: &egui::Context) {
        let a = ctx.animate_bool_with_time(Id::unique("overlay"), self.overlay != Overlay::None, 0.18);
        if a <= 0.0 {
            return;
        }
        d.p.rect_filled(d.full(), 0.0, Color32::from_black_alpha((170.0 * a) as u8));
        match self.overlay {
            Overlay::Power(sel) => {
                self.hits.clear();
                self.draw_power(d, ctx, sel);
            }
            Overlay::Running(sel) => {
                if let Some(r) = self.running() {
                    self.hits.clear();
                    self.draw_running(d, ctx, sel, &r);
                }
            }
            Overlay::None => {}
        }
    }

    fn card(&self, d: &Draw, w: f32, h: f32) -> Rect {
        let card = Rect::from_center_size(d.pt(d.w / 2.0, d.h / 2.0), vec2(d.s(w), d.s(h)));
        d.shadow(card, d.s(28.0), d.s(60.0), 0.0, d.s(16.0), Color32::from_black_alpha(160));
        d.p.rect_filled(card, cr(d.s(28.0)), PANEL);
        card
    }

    fn draw_power(&mut self, d: &Draw, ctx: &egui::Context, sel: usize) {
        let (item_h, gap) = (74.0, 10.0);
        let card = self.card(d, 640.0, 140.0 + POWER_ITEMS.len() as f32 * (item_h + gap) + 24.0);
        d.text(card.min + vec2(d.s(40.0), d.s(38.0)), Align2::LEFT_TOP, "Energia", 44.0, Weight::Bold, TEXT);
        for (i, &label) in POWER_ITEMS.iter().enumerate() {
            let label = if i == 3 && self.gamescope { "Voltar para a Steam" } else { label };
            let r = Rect::from_min_size(
                card.min + vec2(d.s(28.0), d.s(128.0 + i as f32 * (item_h + gap))),
                vec2(card.width() - d.s(56.0), d.s(item_h)),
            );
            let f = ctx.animate_bool_with_time(Id::unique(("power", i)), i == sel, 0.1);
            d.p.rect_filled(r, cr(d.s(14.0)), Color32::WHITE.gamma_multiply(0.04 + 0.90 * f));
            let fg = lerp_color(TEXT, DARK_TEXT, f);
            let icon = pos2(r.left() + d.s(44.0), r.center().y);
            match i {
                0 => { d.text(icon, Align2::CENTER_CENTER, "🌙", 30.0, Weight::Regular, fg); },
                1 => { d.text(icon, Align2::CENTER_CENTER, "🔄", 30.0, Weight::Regular, fg); },
                2 => d.power_icon(icon, d.s(13.0), fg),
                3 => { d.text(icon, Align2::CENTER_CENTER, "🚪", 30.0, Weight::Regular, fg); },
                _ => {}
            }
            d.text(pos2(r.left() + d.s(86.0), r.center().y), Align2::LEFT_CENTER, label, 29.0, Weight::Regular, fg);
            self.hits.push((r, Hit::Overlay(i)));
        }
    }

    fn draw_running(&mut self, d: &Draw, ctx: &egui::Context, sel: usize, run: &Running) {
        let card = self.card(d, 1000.0, 430.0);
        let bar = Rect::from_min_size(card.min + vec2(0.0, d.s(40.0)), vec2(d.s(8.0), card.height() - d.s(80.0)));
        d.p.rect_filled(bar, cr(d.s(4.0)), run.color);
        let left = card.left() + d.s(56.0);
        d.text(pos2(left, card.top() + d.s(44.0)), Align2::LEFT_TOP, "EM EXECUÇÃO", 22.0, Weight::Bold, lighten(run.color, 0.45));
        d.text_box(pos2(left, card.top() + d.s(76.0)), &run.name, 60.0, Weight::Bold, TEXT, card.width() - d.s(110.0), 1, false);
        let mins = run.started.elapsed().as_secs() / 60;
        let since = if mins == 0 { "agora mesmo".to_string() } else { format!("há {mins} min") };
        let msg = if self.gamescope && run.pad_mouse {
            format!(
                "Aberto {since}. No app, o analógico direito ou o touchpad movem o mouse e R2 clica. \
                 Para voltar ao Smart TV, aperte Select + Start juntos."
            )
        } else if self.gamescope {
            format!("Aberto {since}. Para voltar ao Smart TV, aperte Select + Start juntos no controle.")
        } else {
            format!(
                "Aberto {since}. Para voltar ao Smart TV, feche o app com Alt+F4 ou aperte Select + Start \
                 juntos no controle."
            )
        };
        d.text_box(pos2(left, card.top() + d.s(166.0)), &msg, 27.0, Weight::Regular, MUTED, card.width() - d.s(110.0), 3, false);

        let labels = [format!("Fechar {}", run.name), "Continuar aqui".to_string()];
        let (bw, bh) = (d.s(400.0), d.s(76.0));
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(left + i as f32 * (bw + d.s(24.0)), card.bottom() - d.s(44.0) - bh),
                vec2(bw, bh),
            );
            let f = ctx.animate_bool_with_time(Id::unique(("running-btn", i)), i == sel, 0.1);
            d.p.rect_filled(r, cr(d.s(16.0)), Color32::WHITE.gamma_multiply(0.07 + 0.88 * f));
            d.text_center(r.center(), label, 27.0, Weight::Bold, lerp_color(TEXT, DARK_TEXT, f), bw - d.s(30.0));
            self.hits.push((r, Hit::Overlay(i)));
        }
    }

    fn draw_toast(&self, d: &Draw, ctx: &egui::Context) {
        let Some((msg, at, secs)) = &self.toast else { return };
        let e = at.elapsed().as_secs_f32();
        let a = ease_out(e / 0.25) * (1.0 - ((e - (secs - 0.4)) / 0.4).clamp(0.0, 1.0));
        ctx.request_repaint();
        let galley = d.p.layout(msg.clone(), d.font(26.0, Weight::Regular), TEXT.gamma_multiply(a), d.s(1300.0));
        let pad = vec2(d.s(34.0), d.s(18.0));
        let size = galley.size() + pad * 2.0;
        let center = d.pt(d.w / 2.0, d.h - 150.0 + (1.0 - a) * 20.0);
        let r = Rect::from_center_size(center, size);
        d.shadow(r, size.y / 2.0, d.s(30.0), 0.0, d.s(8.0), Color32::from_black_alpha((140.0 * a) as u8));
        d.p.rect_filled(r, cr(d.s(22.0)), Color32::from_rgb(34, 40, 58).gamma_multiply(a));
        d.p.galley(r.min + pad, galley, TEXT);
    }

    fn draw_screensaver(&self, d: &Draw) {
        d.p.rect_filled(d.full(), 0.0, Color32::BLACK);
        // Posição muda devagar para não marcar a tela.
        let t = self.started.elapsed().as_secs_f32();
        let c = d.pt(
            d.w / 2.0 + (t * 0.045).sin() * d.w * 0.28,
            d.h / 2.0 + (t * 0.031 + 1.3).sin() * d.h * 0.26,
        );
        let now = chrono::Local::now();
        d.text(c, Align2::CENTER_BOTTOM, &now.format("%H:%M").to_string(), 170.0, Weight::Light, Color32::from_gray(210));
        let date = format!("{:02}/{:02}", now.day(), now.month());
        d.text(c + vec2(0.0, d.s(6.0)), Align2::CENTER_TOP, &date, 34.0, Weight::Light, Color32::from_gray(120));
    }

    /// Ganchos de desenvolvimento: SMART_TV_NAV=down,right,select e
    /// SMART_TV_SCREENSHOT=/caminho.png (tira um print e fecha).
    fn dev_hooks(&mut self, ctx: &egui::Context) {
        if self.frame == 3 && !self.dev_nav.is_empty() {
            for nav in std::mem::take(&mut self.dev_nav) {
                self.dispatch(nav, ctx);
            }
        }
        let Some(path) = self.dev_shot.clone() else { return };
        ctx.request_repaint();
        if !self.shot_requested && self.started.elapsed() > Duration::from_millis(2200) {
            self.shot_requested = true;
            let ctx2 = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    if let Err(e) = buf.save(&path) {
                        eprintln!("screenshot: {e}");
                    }
                }
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx2.request_repaint();
            })));
        }
    }
}

impl eframe::App for SmartTv {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        self.dev_hooks(&ctx);
        for nav in self.collect_input(&ctx) {
            self.dispatch(nav, &ctx);
        }
        self.tick(&ctx);

        let d = Draw::new(ui.painter().clone(), ui.max_rect());
        self.hits.clear();
        if self.screensaver {
            self.draw_screensaver(&d);
        } else {
            let screen = std::mem::replace(&mut self.screen, Screen::Home);
            match &screen {
                Screen::Home => self.draw_home(&d, &ctx),
                Screen::Media(m) => self.draw_media(&d, &ctx, m),
                Screen::Settings => self.draw_settings(&d, &ctx),
                Screen::Photo(p) => self.draw_photo(&d, &ctx, p),
            }
            self.screen = screen;
            self.draw_overlay(&d, &ctx);
            self.draw_toast(&d, &ctx);
        }

        let fade = self.started.elapsed().as_secs_f32() / 0.6;
        if fade < 1.0 {
            d.p.rect_filled(d.full(), 0.0, Color32::BLACK.gamma_multiply(1.0 - ease_out(fade)));
            ctx.request_repaint();
        }
        if self.last_pointer.elapsed() > Duration::from_secs(3) {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        let next = if self.screensaver { Duration::from_millis(50) } else { Duration::from_secs(1) };
        ctx.request_repaint_after(next);
    }
}
