//! `srv-local.exe`: o app de bandeja.
//!
//! - sem argumentos: abre a janela (e fica na bandeja ao fechar);
//! - `--background`: só o ícone na bandeja, e roda o boot. É o que o
//!   Windows chama no login (veja `srvctl autostart`).
//!
//! Instalado pelo `srv-local-Setup.exe` (Velopack), o mesmo executável recebe os
//! ganchos de instalação: liga o autostart ao instalar e desliga ao desinstalar.

// Sem console: o app vive na bandeja do Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

fn main() {
    // Primeira coisa: o Velopack trata os ganchos (e sai) e aplica atualização
    // pendente. Fora de uma instalação do Setup, não faz nada.
    velopack::VelopackApp::build()
        .on_after_install_fast_callback(|_| {
            if let Err(err) =
                srv_local::autostart::app_exe().and_then(|exe| srv_local::autostart::enable(&exe))
            {
                srv_local::journal::write(&format!("instalação: autostart: {err:#}"));
            }
        })
        .on_before_uninstall_fast_callback(|_| {
            if let Err(err) = srv_local::autostart::disable() {
                srv_local::journal::write(&format!("desinstalação: autostart: {err:#}"));
            }
        })
        .run();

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
