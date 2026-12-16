//! Onde ficam as instâncias e os arquivos do próprio app.
//!
//! A pasta de instâncias é escolhida nesta ordem:
//! 1. variável de ambiente `SRV_LOCAL_ROOT`;
//! 2. `root` em `%APPDATA%\srv-local\config.toml`;
//! 3. uma pasta `instances/` subindo a partir do executável ou da pasta atual
//!    (cobre o `cargo run` dentro do repositório).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const APP_NAME: &str = "srv-local";
pub const ROOT_ENV: &str = "SRV_LOCAL_ROOT";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Pasta com uma subpasta por instância.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
}

impl Config {
    /// `%APPDATA%\srv-local\config.toml`.
    pub fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("sem pasta de configuração do usuário")?
            .join(APP_NAME)
            .join("config.toml"))
    }

    /// Lê a configuração; se o arquivo não existe, devolve a padrão.
    pub fn load() -> Result<Self> {
        Self::load_from(&Self::path()?)
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("em {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("lendo {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path()?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)
            .with_context(|| format!("gravando {}", path.display()))
    }
}

/// `%LOCALAPPDATA%\srv-local`: logs e estado que não vão para o git.
pub fn data_dir() -> Result<PathBuf> {
    let dir = dirs::data_local_dir()
        .context("sem pasta de dados locais do usuário")?
        .join(APP_NAME);
    std::fs::create_dir_all(&dir).with_context(|| format!("criando {}", dir.display()))?;
    Ok(dir)
}

/// Resolve a pasta de instâncias, explicando de onde veio.
pub fn resolve_root(config: &Config) -> Result<(PathBuf, RootSource)> {
    if let Some(env) = std::env::var_os(ROOT_ENV).filter(|v| !v.is_empty()) {
        return checked(PathBuf::from(env), RootSource::Env);
    }
    if let Some(root) = &config.root {
        return checked(root.clone(), RootSource::Config);
    }
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    for start in starts.into_iter().flatten() {
        if let Some(found) = find_upwards(&start) {
            return Ok((found, RootSource::Detected));
        }
    }
    bail!("não sei onde ficam as instâncias: rode `srvctl root <pasta>` ou defina {ROOT_ENV}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootSource {
    Env,
    Config,
    Detected,
}

impl std::fmt::Display for RootSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Env => ROOT_ENV,
            Self::Config => "config.toml",
            Self::Detected => "detectada",
        })
    }
}

fn checked(path: PathBuf, source: RootSource) -> Result<(PathBuf, RootSource)> {
    if !path.is_dir() {
        bail!(
            "a pasta de instâncias {} não existe ({source})",
            path.display()
        );
    }
    Ok((path, source))
}

fn find_upwards(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join("instances"))
        .find(|candidate| candidate.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_ausente_e_padrao() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("nao-existe.toml")).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn config_ida_e_volta() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");
        let cfg = Config {
            root: Some(dir.path().to_path_buf()),
        };
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), cfg);
    }

    #[test]
    fn acha_instances_subindo() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("target/release");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir(dir.path().join("instances")).unwrap();
        assert_eq!(find_upwards(&deep), Some(dir.path().join("instances")));
    }
}
