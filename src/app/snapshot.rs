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
//! `SRV_LOCAL_SNAPSHOT_VIEW=settings` a página Configurações (`cloudflare` é
//! aceito como apelido antigo).
//! `SRV_LOCAL_SNAPSHOT_UPDATE=<versão>` finge que há essa versão nova.
//!
//! Para desenhar estados sem tocar na API nem no `config.toml`:
//!
//! - `SRV_LOCAL_SNAPSHOT_ZONES=exemplo.com,outro.net=pending` finge um token
//!   conectado que enxerga essas zonas (`=status` marca a zona; `-` finge
//!   um token sem nenhuma zona);
//! - `SRV_LOCAL_SNAPSHOT_DOMAIN=exemplo.com` finge o domínio em uso (`-`:
//!   nenhum domínio escolhido);
//! - `SRV_LOCAL_SNAPSHOT_CLOUDFLARE=off` finge que não há API token (a tela
//!   de conexão).

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use eframe::egui::ColorImage;

use super::Shell;
use super::backend::{AppUpdate, Backend, Fake};
use super::window::{self, Snapshot};
use srv_local::cloudflare::{Account, Zone};

/// Zonas fingidas: `nome[=status],…`.
fn fake_zones(spec: &str) -> Vec<Zone> {
    spec.split(',')
        .map(str::trim)
        .filter(|z| !z.is_empty() && *z != "-")
        .map(|z| {
            let (name, status) = z.split_once('=').unwrap_or((z, "active"));
            Zone {
                id: format!("snapshot-{name}"),
                name: name.to_owned(),
                status: status.to_owned(),
                account: Account {
                    id: "snapshot".into(),
                },
            }
        })
        .collect()
}

pub fn snapshot(path: &Path) -> Result<()> {
    let backend = Backend::start();
    let zones = std::env::var("SRV_LOCAL_SNAPSHOT_ZONES").ok();
    let domain = std::env::var("SRV_LOCAL_SNAPSHOT_DOMAIN").ok();
    let offline = std::env::var("SRV_LOCAL_SNAPSHOT_CLOUDFLARE").is_ok_and(|v| v == "off");
    if zones.is_some() || domain.is_some() || offline {
        {
            let mut s = backend.state();
            s.fake = Some(Fake {
                cloudflare: if offline {
                    Some(false)
                } else {
                    zones.as_ref().map(|_| true)
                },
                domain: domain.map(|d| Some(d).filter(|d| !d.is_empty() && d != "-")),
            });
            if let Some(spec) = &zones {
                let zones = fake_zones(spec);
                s.zones_error = zones
                    .is_empty()
                    .then(|| srv_local::cloudflare::NO_ZONES_HELP.to_owned());
                s.zones = Some(zones);
            }
        }
        backend.refresh();
    }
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
