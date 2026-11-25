//! Instância única + "botão Home" global.
//!
//! O Smart TV escuta num socket Unix. Rodar `smart-tv` de novo (por exemplo,
//! por um atalho de teclado do sistema) manda "home": o app em execução é
//! fechado e a tela inicial volta para a frente.

use crate::input::Nav;
use crate::launcher::Launcher;
use eframe::egui;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let uid = unsafe { libc::getuid() };
    dir.join(format!("smart-tv-{uid}.sock"))
}

/// Envia uma mensagem para a instância aberta. `false` se não há nenhuma.
pub fn send(msg: &str) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream.write_all(format!("{msg}\n").as_bytes()).is_ok()
}

pub fn serve(tx: Sender<Nav>, ctx: egui::Context, launcher: Launcher) {
    let path = socket_path();
    let _ = std::fs::remove_file(&path); // socket velho de uma execução anterior
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("smart-tv: não foi possível criar {}: {e}", path.display());
            return;
        }
    };
    let _ = std::thread::Builder::new().name("ipc".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            if line.trim() == "home" {
                launcher.stop();
                let _ = tx.send(Nav::Home);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    });
}
