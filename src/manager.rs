//! Operações de alto nível: o que antes se fazia à mão com `docker compose`.
//!
//! Tanto o app de bandeja quanto o `srvctl` passam por aqui, então os dois
//! fazem exatamente a mesma coisa.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::cloudflare;
use crate::docker::{self, Compose, Container, Sink};
use crate::gateway;
use crate::instance::{self, Instance, Inventory, Problems};
use crate::scaffold::{self, NewInstance};

/// Quanto esperar o Docker Desktop subir no boot.
pub const ENGINE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Estado resumido de uma instância.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Todos os containers rodando (e saudáveis, se tiverem healthcheck).
    Up,
    /// Subindo ou com healthcheck ainda em `starting`.
    Starting,
    /// Parte rodando, parte parada, ou algum `unhealthy`.
    Degraded,
    /// Nenhum container rodando.
    Down,
    /// Não deu para perguntar ao Docker.
    Unknown,
}

impl Health {
    pub fn from_containers(containers: &[Container]) -> Self {
        if containers.is_empty() {
            return Self::Down;
        }
        let running = containers.iter().filter(|c| c.is_running()).count();
        if running == 0 {
            return Self::Down;
        }
        if containers
            .iter()
            .any(|c| c.health == "unhealthy" || c.state == "restarting")
        {
            return Self::Degraded;
        }
        if containers.iter().any(|c| c.health == "starting") {
            return Self::Starting;
        }
        if running < containers.len() {
            Self::Degraded
        } else {
            Self::Up
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "no ar",
            Self::Starting => "subindo",
            Self::Degraded => "com problema",
            Self::Down => "parada",
            Self::Unknown => "sem resposta",
        }
    }
}

/// Instância com o estado dos containers.
#[derive(Debug, Clone)]
pub struct Status {
    pub instance: Instance,
    pub health: Health,
    pub containers: Vec<Container>,
}

#[derive(Debug, Clone)]
pub struct Manager {
    root: PathBuf,
}

impl Manager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn inventory(&self) -> Result<Inventory> {
        instance::discover(&self.root)
    }

    /// O Compose da instância; o do gateway leva o token do túnel guardado, que
    /// vale mais que o `TUNNEL_TOKEN` do `.env`.
    fn compose(instance: &Instance) -> Compose {
        let compose = Compose::new(instance.compose_file());
        if instance.is_gateway()
            && let Ok(Some(token)) = cloudflare::cached_tunnel_token()
        {
            return compose.with_env("TUNNEL_TOKEN", token);
        }
        compose
    }

    /// Estado de todas as instâncias. Sem Docker, tudo vem `Unknown`.
    pub fn statuses(&self) -> Result<(Vec<Status>, Problems)> {
        let inventory = self.inventory()?;
        let engine = docker::engine_ready();
        let statuses = inventory
            .instances
            .into_iter()
            .map(|instance| {
                let (health, containers) = if engine {
                    match Self::compose(&instance).ps() {
                        Ok(cs) => (Health::from_containers(&cs), cs),
                        Err(_) => (Health::Unknown, Vec::new()),
                    }
                } else {
                    (Health::Unknown, Vec::new())
                };
                Status {
                    instance,
                    health,
                    containers,
                }
            })
            .collect();
        Ok((statuses, inventory.problems))
    }

    /// Sequência do login: Docker, sites do gateway, instâncias ligadas em ordem.
    /// Uma instância que falha não impede as seguintes.
    pub fn boot(&self, sink: Sink) -> Result<()> {
        docker::ensure_engine(ENGINE_TIMEOUT, sink)?;
        let inventory = self.inventory()?;
        for (path, problem) in &inventory.problems {
            sink(&format!("aviso: {}: {problem}", path.display()));
        }
        self.sync_sites(&inventory, false, sink)?;
        let mut failed = Vec::new();
        for instance in inventory.instances.iter().filter(|i| i.manifest.enabled) {
            sink(&format!("» subindo {}", instance.name));
            if let Err(err) = Self::compose(instance).up(sink) {
                sink(&format!("erro em {}: {err:#}", instance.name));
                failed.push(instance.name.clone());
            }
        }
        if failed.is_empty() {
            sink("Tudo no ar.");
            Ok(())
        } else {
            anyhow::bail!("não subiram: {}", failed.join(", "))
        }
    }

    pub fn up(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let instance = inventory.require(name)?;
        docker::ensure_engine(ENGINE_TIMEOUT, sink)?;
        if !instance.is_gateway()
            && let Some(gw) = inventory.gateway()
        {
            // A rede srv-local nasce com o gateway.
            if !Self::compose(gw)
                .ps()
                .is_ok_and(|cs| cs.iter().any(|c| c.is_running()))
            {
                sink(&format!(
                    "» subindo {} antes (cria a rede srv-local)",
                    gw.name
                ));
                if cloudflare::cached_tunnel_token()?.is_none() {
                    self.sync_cloudflare(&inventory, false, sink)?;
                }
                Self::compose(gw).up(sink)?;
            }
        }
        if instance.is_gateway() && cloudflare::cached_tunnel_token()?.is_none() {
            self.sync_cloudflare(&inventory, false, sink)?;
        }
        sink(&format!("» subindo {name}"));
        Self::compose(instance).up(sink)
    }

    pub fn down(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        sink(&format!("» parando {name}"));
        Self::compose(inventory.require(name)?).down(sink)
    }

    pub fn restart(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        sink(&format!("» reiniciando {name}"));
        Self::compose(inventory.require(name)?).restart(sink)
    }

    /// Baixa as imagens novas e recria o que mudou.
    pub fn update(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let compose = Self::compose(inventory.require(name)?);
        sink(&format!("» atualizando {name}"));
        compose.pull(sink)?;
        compose.up(sink)
    }

    pub fn logs(&self, name: &str, tail: usize) -> Result<String> {
        let inventory = self.inventory()?;
        Self::compose(inventory.require(name)?).logs(tail)
    }

    /// Liga ou desliga: grava o `srv.toml`, ajusta o gateway e sobe/para a instância.
    pub fn set_enabled(&self, name: &str, enabled: bool, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let mut instance = inventory.require(name)?.clone();
        if instance.is_gateway() && !enabled {
            anyhow::bail!("o gateway não pode ser desligado: as outras instâncias dependem dele");
        }
        instance.manifest.enabled = enabled;
        instance.save_manifest()?;
        sink(&format!(
            "{name}: {}",
            if enabled { "ligada" } else { "desligada" }
        ));
        let inventory = self.inventory()?;
        if enabled {
            self.up(name, sink)?;
            self.sync_sites(&inventory, true, sink)
        } else {
            self.sync_sites(&inventory, true, sink)?;
            self.down(name, sink)
        }
    }

    /// Túnel, rotas e DNS na Cloudflare pela API (veja [`cloudflare::sync`]).
    ///
    /// Sem API token não faz nada, a não ser com `strict`, que vira erro; sem
    /// `strict`, uma falha da API só vira aviso, para não segurar o boot.
    /// Se o token do túnel mudou e o gateway está de pé, recria o `cloudflared`.
    pub fn sync_cloudflare(
        &self,
        inventory: &Inventory,
        strict: bool,
        sink: Sink,
    ) -> Result<Option<cloudflare::Report>> {
        let Some(api_token) = cloudflare::api_token()? else {
            if strict {
                anyhow::bail!(
                    "sem API token da Cloudflare: rode `srvctl cloudflare login` (ou defina {})",
                    cloudflare::TOKEN_ENV
                );
            }
            return Ok(None);
        };
        let gw = inventory.gateway().context("sem gateway")?;
        let settings = gw
            .manifest
            .gateway
            .as_ref()
            .context("gateway sem domínio")?;
        let hostnames = gateway::hostnames(inventory, &settings.domain);
        let before = cloudflare::cached_tunnel_token().ok().flatten();
        let report = match cloudflare::sync(&api_token, settings, &hostnames, sink) {
            Ok(report) => report,
            Err(err) if !strict => {
                sink(&format!("aviso: cloudflare: {err:#}"));
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        if before.as_deref() != Some(report.tunnel_token.as_str()) {
            let compose = Self::compose(gw);
            if docker::engine_ready()
                && compose
                    .ps()
                    .is_ok_and(|cs| cs.iter().any(|c| c.service == "cloudflared"))
            {
                sink("cloudflare: token do túnel novo, recriando o cloudflared");
                compose.up(sink)?;
            }
        }
        Ok(Some(report))
    }

    /// Regenera os sites do gateway e sincroniza a Cloudflare (se houver API
    /// token); com `reload`, recarrega o nginx se algo mudou.
    pub fn sync_sites(&self, inventory: &Inventory, reload: bool, sink: Sink) -> Result<()> {
        self.sync_cloudflare(inventory, false, sink)?;
        let report = gateway::sync_sites(inventory)?;
        for path in &report.written {
            sink(&format!("site gerado: {}", file_name(path)));
        }
        for path in &report.removed {
            sink(&format!("site removido: {}", file_name(path)));
        }
        if reload && report.changed() {
            self.reload_gateway(inventory, sink)?;
        }
        Ok(())
    }

    /// `nginx -t` e `nginx -s reload` no gateway, se ele estiver de pé.
    pub fn reload_gateway(&self, inventory: &Inventory, sink: Sink) -> Result<()> {
        let gw = inventory.gateway().context("sem gateway")?;
        let compose = Self::compose(gw);
        let running = compose
            .ps()
            .is_ok_and(|cs| cs.iter().any(|c| c.service == "nginx" && c.is_running()));
        if !running {
            sink("nginx parado: os sites valem quando o gateway subir.");
            return Ok(());
        }
        compose
            .exec("nginx", &["nginx", "-t", "-q"])
            .context("configuração do nginx inválida; nada foi recarregado")?;
        compose.exec("nginx", &["nginx", "-s", "reload"])?;
        sink("nginx recarregado.");
        Ok(())
    }

    /// Cria a pasta da instância; se ligada, publica e sobe.
    pub fn create(&self, spec: &NewInstance, sink: Sink) -> Result<Instance> {
        let instance = scaffold::create(&self.root, spec)?;
        sink(&format!("criada em {}", instance.dir.display()));
        if instance.manifest.enabled {
            self.sync_sites(&self.inventory()?, true, sink)?;
            self.up(&instance.name, sink)?;
        }
        Ok(instance)
    }

    /// Para a instância (com `volumes`, apaga também os volumes) e move a pasta
    /// para `_removidas/`.
    pub fn remove(&self, name: &str, volumes: bool, sink: Sink) -> Result<PathBuf> {
        let inventory = self.inventory()?;
        let instance = inventory.require(name)?.clone();
        if instance.is_gateway() {
            anyhow::bail!("o gateway não pode ser removido");
        }
        if docker::engine_ready() {
            let args: &[&str] = if volumes { &["down", "-v"] } else { &["down"] };
            docker::stream(&mut Self::compose(&instance).cmd(args), sink)?;
        }
        let target = scaffold::archive(&self.root, &instance)?;
        sink(&format!("pasta movida para {}", target.display()));
        self.sync_sites(&self.inventory()?, true, sink)?;
        Ok(target)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(state: &str, health: &str) -> Container {
        Container {
            name: "x".into(),
            service: "s".into(),
            state: state.into(),
            health: health.into(),
            status: String::new(),
        }
    }

    #[test]
    fn resume_saude() {
        use Health::*;
        assert_eq!(Health::from_containers(&[]), Down);
        assert_eq!(Health::from_containers(&[c("exited", "")]), Down);
        assert_eq!(Health::from_containers(&[c("running", "")]), Up);
        assert_eq!(
            Health::from_containers(&[c("running", "healthy"), c("running", "")]),
            Up
        );
        assert_eq!(
            Health::from_containers(&[c("running", "starting")]),
            Starting
        );
        assert_eq!(
            Health::from_containers(&[c("running", ""), c("exited", "")]),
            Degraded
        );
        assert_eq!(
            Health::from_containers(&[c("running", "unhealthy")]),
            Degraded
        );
    }
}
