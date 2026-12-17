//! Instalação e atualização do próprio srv-local, pelo [Velopack](https://velopack.io).
//!
//! O `srv-local-Setup.exe` da release instala por usuário em
//! `%LOCALAPPDATA%\SrvLocal` (sem admin), cria atalhos e o desinstalador. Daqui o
//! app consulta a última release do GitHub, baixa a versão nova (delta quando dá) e
//! reinicia nela. Rodando fora de uma instalação do Setup (por exemplo
//! `cargo run`), tudo isso só responde [`Check::NotInstalled`].

use anyhow::{Context, Result};
use velopack::sources::HttpSource;
use velopack::{UpdateCheck, UpdateManager};

pub use velopack::UpdateInfo;

/// De onde vêm as atualizações: os arquivos da última release do GitHub.
///
/// Pelo endereço de download e não pela API: a API do GitHub limita quem não
/// se autentica a 60 consultas por hora por IP, e o download não tem esse
/// limite. A última release traz o `releases.win.json` e os pacotes da versão
/// (completo e delta), que é tudo o que o Velopack baixa.
pub const FEED_URL: &str = "https://github.com/YamSol/srv-local/releases/latest/download";

/// Resultado de uma consulta.
#[derive(Debug, Clone)]
pub enum Check {
    /// Não foi instalado pelo Setup: não há o que atualizar.
    NotInstalled,
    /// Já está na versão mais nova.
    UpToDate { current: String },
    /// Há versão nova.
    Available {
        current: String,
        version: String,
        info: Box<UpdateInfo>,
    },
}

fn manager() -> Result<Option<UpdateManager>> {
    let source = HttpSource::new(FEED_URL);
    match UpdateManager::new(source, None, None) {
        Ok(um) => Ok(Some(um)),
        Err(velopack::Error::NotInstalled(_)) => Ok(None),
        Err(err) => Err(err).context("iniciando o atualizador"),
    }
}

/// Versão instalada pelo Setup, se houver.
pub fn installed_version() -> Option<String> {
    manager()
        .ok()
        .flatten()
        .map(|um| um.get_current_version_as_string())
}

/// Consulta as releases do GitHub.
pub fn check() -> Result<Check> {
    let Some(um) = manager()? else {
        return Ok(Check::NotInstalled);
    };
    let current = um.get_current_version_as_string();
    match um
        .check_for_updates()
        .context("consultando as releases do GitHub")?
    {
        UpdateCheck::UpdateAvailable(info) => Ok(Check::Available {
            current,
            version: info.TargetFullRelease.Version.clone(),
            info,
        }),
        UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty => {
            Ok(Check::UpToDate { current })
        }
    }
}

/// Baixa a versão nova, fecha este processo e reabre o app nela.
///
/// Com `background`, o app volta só na bandeja. Não retorna se der certo.
/// Os containers não param: o app só os gerencia.
pub fn install(info: &UpdateInfo, background: bool) -> Result<()> {
    let um = manager()?.context("o srv-local não foi instalado pelo Setup")?;
    um.download_updates(info, None)
        .context("baixando a atualização")?;
    let args: Vec<&str> = if background {
        vec![crate::autostart::BACKGROUND_ARG]
    } else {
        Vec::new()
    };
    um.apply_updates_and_restart_with_args(&info.TargetFullRelease, args)
        .context("aplicando a atualização")?;
    Ok(())
}
