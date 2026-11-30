//! Smart TV — uma interface de TV ("10-foot UI") para o PC e para o Modo Jogo
//! da Steam (SteamOS/Bazzite).
//!
//! Navegue com as setas do teclado, controle de videogame ou mouse.
//! Apps de streaming abrem em modo quiosque no navegador; vídeos e músicas
//! locais abrem no mpv/VLC; fotos abrem no visualizador embutido.

mod app;
mod config;
mod draw;
mod input;
mod ipc;
mod launcher;
mod media;
mod platform;
mod steam;
mod touchpad;
mod vinput;

use eframe::egui;

fn print_help() {
    println!(
        "Smart TV {}\n\n\
         Uso: smart-tv [opções]\n\n\
         Opções:\n  \
           -w, --windowed    abre em janela (ignora a tela cheia do config)\n  \
           --add-to-steam    adiciona o Smart TV à biblioteca da Steam (com a Steam fechada)\n  \
           --info            mostra o que foi detectado (navegador, player, controles, Steam)\n  \
           -h, --help        mostra esta ajuda\n\n\
         Se o Smart TV já estiver aberto, rodar `smart-tv` de novo funciona como o\n\
         botão Home: fecha o app em execução e volta para a tela inicial.\n\
         Configuração: {}",
        env!("CARGO_PKG_VERSION"),
        config::config_path().display()
    );
}

fn print_info() {
    let (cfg, cfg_error) = config::Config::load();
    let yes_no = |b: bool| if b { "sim" } else { "não" };
    println!("Smart TV {}", env!("CARGO_PKG_VERSION"));
    println!("Configuração:   {}", config::config_path().display());
    if let Some(e) = cfg_error {
        println!("  ⚠ {e}");
    }
    println!("Modo Jogo:      {}", yes_no(platform::in_gamescope()));
    println!(
        "Tela:           WAYLAND_DISPLAY={} DISPLAY={}",
        std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
        std::env::var("DISPLAY").unwrap_or_default()
    );
    println!("Navegador:      {}", launcher::browser_label(&cfg.browser));
    println!("Zoom dos apps:  {:.0}%", cfg.browser_scale * 100.0);
    println!("Player:         {}", launcher::player_label(&cfg.media_player));
    let pads = input::list_gamepads();
    if pads.is_empty() {
        println!("Controles:      nenhum encontrado");
    }
    for pad in pads {
        let state = if pad.used { "usado" } else { "ignorado (a Steam usa o virtual)" };
        println!(
            "Controle:       {} [{:04x}:{:04x}] {} — {state}",
            pad.name,
            pad.vendor,
            pad.product,
            pad.path.display()
        );
    }
    let sites = if !cfg.controller_in_sites {
        "desligado nas configurações".to_string()
    } else if !input::should_translate() {
        "desligado: a Steam está aberta e o Smart TV não foi iniciado por ela (o layout de desktop da Steam cuida disso)".into()
    } else {
        match vinput::status() {
            Ok(()) => "teclado e mouse virtuais (/dev/uinput)".into(),
            Err(e) => format!("indisponível: {e}"),
        }
    };
    println!("Controle sites: {sites}");
    for (path, readable) in touchpad::list() {
        let state = if readable { "pode ser lido" } else { "sem permissão de leitura" };
        let mode = if platform::in_gamescope() { "" } else { " (usado só no Modo Jogo)" };
        println!("Touchpad:       DualSense {} — {state}{mode}", path.display());
    }
    println!("Pela Steam:     {}", yes_no(input::launched_by_steam()));
    let users = steam::user_dirs();
    println!("Contas Steam:   {}", if users.is_empty() { "nenhuma".into() } else { users.len().to_string() });
    println!("Steam aberta:   {}", yes_no(steam::steam_running()));
}

fn main() -> eframe::Result {
    let mut windowed = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            "--info" => {
                print_info();
                return Ok(());
            }
            "--add-to-steam" => match steam::add_to_steam() {
                Ok(msg) => {
                    println!("{msg}");
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("Erro: {e}");
                    std::process::exit(1);
                }
            },
            "-w" | "--windowed" => windowed = true,
            "--home" => {}
            other => {
                eprintln!("Opção desconhecida: {other}\n");
                print_help();
                std::process::exit(2);
            }
        }
    }

    // Instância única: se já existe um Smart TV aberto, pede para ele voltar ao início.
    if ipc::send("home") {
        println!("O Smart TV já está aberto — voltando para a tela inicial.");
        return Ok(());
    }

    // No Modo Jogo o gamescope é feito para janelas X11 (Xwayland). Usamos X11
    // para nós e para os apps abertos daqui. SMART_TV_WAYLAND=1 desliga isso.
    if platform::in_gamescope()
        && std::env::var_os("DISPLAY").is_some()
        && std::env::var_os("SMART_TV_WAYLAND").is_none()
    {
        // SAFETY: ainda não existe nenhuma outra thread neste ponto.
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
    }

    let (cfg, cfg_error) = config::Config::load();
    let fullscreen = cfg.fullscreen && !windowed;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Smart TV")
            .with_app_id("smart-tv")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([800.0, 450.0])
            .with_fullscreen(fullscreen),
        ..Default::default()
    };

    eframe::run_native(
        "smart-tv",
        options,
        Box::new(move |cc| Ok(Box::new(app::SmartTv::new(cc, cfg, cfg_error, fullscreen)))),
    )
}
