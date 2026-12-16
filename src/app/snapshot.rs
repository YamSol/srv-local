//! Snapshot da janela em PNG, sem bandeja e fora da tela.
//!
//! Serve para conferir o visual sem abrir janela na frente de quem usa o PC e
//! para gerar as imagens da documentação:
//!
//! ```powershell
//! $env:SRV_LOCAL_SNAPSHOT = "docs\img\painel.png"; srv-local.exe
//! ```
//!
//! `SRV_LOCAL_SNAPSHOT_SELECT=<instância>` escolhe a instância selecionada e
//! `SRV_LOCAL_SNAPSHOT_VIEW=new` mostra o formulário de criação e
//! `SRV_LOCAL_SNAPSHOT_VIEW=cloudflare` a conexão com a Cloudflare.
//! `SRV_LOCAL_SNAPSHOT_UPDATE=<versão>` finge que há essa versão nova.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use eframe::egui::ColorImage;

use super::Shell;
use super::backend::{AppUpdate, Backend};
use super::window::{self, Snapshot};

pub fn snapshot(path: &Path) -> Result<()> {
    let backend = Backend::start();
    // Espera a primeira leitura do Docker para a imagem sair com dados.
    let deadline = Instant::now() + Duration::from_secs(20);
    while backend.state().last_refresh.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Ok(version) = std::env::var("SRV_LOCAL_SNAPSHOT_UPDATE") {
        backend.state().app_update = AppUpdate::Available {
            version,
            info: Box::default(),
        };
    }
    let (_tx, commands) = std::sync::mpsc::channel();
    let shell = Rc::new(Shell {
        backend,
        tray: None,
        commands,
        quit: Cell::new(false),
    });
    let snap = Snapshot {
        path: path.to_path_buf(),
        select: std::env::var("SRV_LOCAL_SNAPSHOT_SELECT").ok(),
        view: std::env::var("SRV_LOCAL_SNAPSHOT_VIEW").unwrap_or_default(),
    };
    // Abre duas vezes seguidas, como a bandeja faz ao reabrir o painel.
    let rounds: u32 = std::env::var("SRV_LOCAL_SNAPSHOT_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    for round in 0..rounds {
        let mut snap = snap.clone();
        if round > 0 {
            snap.path = snap.path.with_extension(format!("{round}.png"));
        }
        eprintln!("snapshot {} → {}", round + 1, snap.path.display());
        window::open(&shell, Some(snap)).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    Ok(())
}

pub fn save_png(path: &Path, image: &ColorImage) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file =
        std::fs::File::create(path).with_context(|| format!("criando {}", path.display()))?;
    let [w, h] = image.resolution();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}
