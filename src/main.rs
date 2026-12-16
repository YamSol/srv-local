//! `srv-local.exe`: o app de bandeja.
//!
//! - sem argumentos: abre a janela (e fica na bandeja ao fechar);
//! - `--background`: só o ícone na bandeja, e roda o boot. É o que o
//!   Windows chama no login (veja `srvctl autostart`).

// Sem console: o app vive na bandeja do Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

fn main() {
    if let Some(path) = std::env::var_os("SRV_LOCAL_SNAPSHOT") {
        if let Err(err) = app::snapshot(std::path::Path::new(&path)) {
            eprintln!("erro: {err:#}");
            std::process::exit(1);
        }
        return;
    }
    let background = std::env::args().any(|a| a == srv_local::autostart::BACKGROUND_ARG);
    if let Err(err) = app::run(background) {
        srv_local::journal::write(&format!("erro fatal: {err:#}"));
        std::process::exit(1);
    }
}
