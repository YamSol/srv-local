//! Onde ficam as instâncias e os arquivos do próprio app.
//!
//! A pasta de instâncias é escolhida nesta ordem:
//! 1. variável de ambiente `SRV_LOCAL_ROOT`;
//! 2. `root` em `%APPDATA%\srv-local\config.toml`;
//! 3. uma pasta `instances/` subindo a partir do executável ou da pasta atual
//!    (cobre o `cargo run` dentro do repositório).
//!
//! O domínio-base dos subdomínios também fica no `config.toml` (`domain`), e
//! não no repositório: cada usuário escolhe o seu entre as zonas que o API
//! token da Cloudflare enxerga. Um `[gateway] domain` antigo no `srv.toml` do
//! gateway ainda vale enquanto o `config.toml` não tem domínio, e é copiado
//! para ele na primeira gravação.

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

    /// Domínio-base: cada instância publicada vira `<subdomínio>.<domain>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,

    /// Domínios usados antes, cujos registros DNS do srv-local ainda precisam
    /// ser apagados na próxima sincronização.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale_domains: Vec<String>,
}

/// De onde veio o domínio em uso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainSource {
    /// `domain` no `config.toml`.
    Config,
    /// `[gateway] domain` no `srv.toml` do gateway (legado, ainda não migrado).
    Legacy,
}

impl std::fmt::Display for DomainSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Config => "config.toml",
            Self::Legacy => "srv.toml do gateway, legado",
        })
    }
}

impl Config {
    /// O domínio em uso: o do `config.toml` ou, sem ele, o legado do gateway.
    pub fn resolve_domain(&self, legacy: Option<&str>) -> Option<(String, DomainSource)> {
        if let Some(domain) = self.domain.as_deref().filter(|d| !d.is_empty()) {
            return Some((domain.to_owned(), DomainSource::Config));
        }
        legacy
            .filter(|d| !d.is_empty())
            .map(|d| (d.to_owned(), DomainSource::Legacy))
    }

    /// Copia o domínio legado para o `config.toml` se ainda não há um.
    /// Devolve se mudou algo.
    pub fn adopt_legacy_domain(&mut self, legacy: Option<&str>) -> bool {
        match self.resolve_domain(legacy) {
            Some((domain, DomainSource::Legacy)) => {
                self.domain = Some(domain);
                true
            }
            _ => false,
        }
    }

    /// Troca o domínio (ou tira, com `None`). O anterior vai para
    /// [`Config::stale_domains`], para a sincronização apagar o DNS antigo.
    /// Devolve se o domínio mudou.
    pub fn switch_domain(&mut self, new: Option<String>, legacy: Option<&str>) -> bool {
        let old = self.resolve_domain(legacy).map(|(d, _)| d);
        if let Some(new) = &new {
            self.stale_domains.retain(|d| d != new);
        }
        let changed = old != new;
        if changed
            && let Some(old) = old
            && !self.stale_domains.contains(&old)
        {
            self.stale_domains.push(old);
        }
        self.domain = new;
        changed
    }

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
            domain: Some("exemplo.com".into()),
            stale_domains: vec!["antigo.net".into()],
        };
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), cfg);
    }

    #[test]
    fn config_antiga_so_com_root_ainda_le() {
        let cfg: Config = toml::from_str("root = 'C:/srv'").unwrap();
        assert_eq!(cfg.domain, None);
        assert!(cfg.stale_domains.is_empty());
        // Sem domínio, nada de `domain = ` vazio no arquivo.
        assert!(
            !toml::to_string(&Config::default())
                .unwrap()
                .contains("domain")
        );
    }

    #[test]
    fn dominio_do_config_vale_mais_que_o_legado() {
        let mut cfg = Config::default();
        assert_eq!(cfg.resolve_domain(None), None);
        assert_eq!(
            cfg.resolve_domain(Some("velho.com")),
            Some(("velho.com".into(), DomainSource::Legacy))
        );
        cfg.domain = Some("exemplo.com".into());
        assert_eq!(
            cfg.resolve_domain(Some("velho.com")),
            Some(("exemplo.com".into(), DomainSource::Config))
        );
    }

    #[test]
    fn migra_dominio_legado_uma_vez() {
        let mut cfg = Config::default();
        assert!(!cfg.adopt_legacy_domain(None));
        assert!(cfg.adopt_legacy_domain(Some("velho.com")));
        assert_eq!(cfg.domain.as_deref(), Some("velho.com"));
        assert!(!cfg.adopt_legacy_domain(Some("outro.com")));
        assert_eq!(cfg.domain.as_deref(), Some("velho.com"));
    }

    #[test]
    fn trocar_dominio_guarda_o_antigo_para_limpar() {
        let mut cfg = Config::default();
        // Primeira escolha: não há o que limpar.
        assert!(cfg.switch_domain(Some("a.com".into()), None));
        assert!(cfg.stale_domains.is_empty());
        // A mesma de novo: nada muda.
        assert!(!cfg.switch_domain(Some("a.com".into()), None));
        // Troca: o antigo vai para a limpeza.
        assert!(cfg.switch_domain(Some("b.com".into()), None));
        assert_eq!(cfg.stale_domains, ["a.com"]);
        // Volta para o antigo: ele sai da limpeza e o outro entra.
        assert!(cfg.switch_domain(Some("a.com".into()), None));
        assert_eq!(cfg.stale_domains, ["b.com"]);
        assert_eq!(cfg.domain.as_deref(), Some("a.com"));
    }

    #[test]
    fn trocar_dominio_legado_tambem_limpa_o_legado() {
        let mut cfg = Config::default();
        assert!(cfg.switch_domain(Some("novo.com".into()), Some("velho.com")));
        assert_eq!(cfg.stale_domains, ["velho.com"]);
        assert_eq!(cfg.domain.as_deref(), Some("novo.com"));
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
