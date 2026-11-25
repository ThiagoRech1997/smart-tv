//! Smart TV — uma interface de TV ("10-foot UI") para o PC.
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

use eframe::egui;

fn print_help() {
    println!(
        "Smart TV {}\n\n\
         Uso: smart-tv [opções]\n\n\
         Opções:\n  \
           -w, --windowed   abre em janela (ignora a tela cheia do config)\n  \
           -h, --help       mostra esta ajuda\n\n\
         Se o Smart TV já estiver aberto, rodar `smart-tv` de novo funciona como o\n\
         botão Home: fecha o app em execução e volta para a tela inicial.\n\
         Configuração: {}",
        env!("CARGO_PKG_VERSION"),
        config::config_path().display()
    );
}

fn main() -> eframe::Result {
    let mut windowed = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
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
