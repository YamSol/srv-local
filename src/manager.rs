//! Operações de alto nível: o que antes se fazia à mão com `docker compose`.
//!
//! Tanto o app de bandeja quanto o `srvctl` passam por aqui, então os dois
//! fazem exatamente a mesma coisa.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::cloudflare::{self, Zone, ZoneChoice};
use crate::config::{Config, DomainSource};
use crate::docker::{self, Compose, Container, Sink};
use crate::gateway;
use crate::hooks;
use crate::instance::{self, Instance, Inventory, Problems};
use crate::manifest::HookEvent;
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

    /// O domínio em uso e de onde veio (só lê; nada é gravado).
    pub fn domain(&self) -> Result<Option<(String, DomainSource)>> {
        let legacy = gateway::legacy_domain(&self.inventory()?);
        Ok(Config::load()?.resolve_domain(legacy.as_deref()))
    }

    fn domain_name(&self) -> Result<Option<String>> {
        Ok(self.domain()?.map(|(d, _)| d))
    }

    /// Grava o `config.toml`, levando junto o domínio legado do gateway se o
    /// arquivo ainda não tem um (a migração acontece aqui, na primeira gravação).
    pub fn save_config(&self, cfg: &mut Config) -> Result<()> {
        if let Ok(inventory) = self.inventory() {
            cfg.adopt_legacy_domain(gateway::legacy_domain(&inventory).as_deref());
        }
        cfg.save()
    }

    /// Escolhe o domínio (ou tira, com `None`) e sincroniza: os sites e as
    /// rotas vão para o domínio novo e o DNS do antigo sai na sincronização.
    pub fn set_domain(&self, domain: Option<&str>, sink: Sink) -> Result<()> {
        let domain = domain.map(|d| d.trim().trim_end_matches('.').to_ascii_lowercase());
        if let Some(d) = &domain {
            anyhow::ensure!(
                crate::manifest::is_valid_domain(d),
                "domínio inválido {d:?}: use algo como exemplo.com"
            );
        }
        let inventory = self.inventory()?;
        let legacy = gateway::legacy_domain(&inventory);
        let mut cfg = Config::load()?;
        let changed = cfg.switch_domain(domain.clone(), legacy.as_deref());
        cfg.save()?;
        match &domain {
            Some(d) if changed => sink(&format!("domínio: {d}")),
            Some(d) => sink(&format!("domínio: {d} (já era esse)")),
            None => sink("domínio: nenhum (o túnel não sobe e nada é publicado)"),
        }
        self.sync_sites(&inventory, true, sink)
    }

    /// As zonas que o API token guardado enxerga.
    pub fn zones(&self) -> Result<Vec<Zone>> {
        let token = cloudflare::api_token()?.with_context(|| {
            format!(
                "sem API token da Cloudflare: rode `srvctl cloudflare login` (ou defina {})",
                cloudflare::TOKEN_ENV
            )
        })?;
        cloudflare::list_zones(&token)
    }

    /// Confere e guarda o token, escolhe o domínio pelas zonas (veja
    /// [`cloudflare::choose_zone`]) e sincroniza. Devolve as zonas visíveis.
    pub fn connect_cloudflare(&self, token: &str, sink: Sink) -> Result<Vec<Zone>> {
        let zones = cloudflare::login(token)?;
        sink("» token conferido e guardado no Gerenciador de Credenciais");
        self.apply_zones(&zones, sink)?;
        self.sync_sites(&self.inventory()?, true, sink)?;
        Ok(zones)
    }

    /// Decide o domínio a partir das zonas; com uma só, ela vira o domínio.
    pub fn apply_zones(&self, zones: &[Zone], sink: Sink) -> Result<ZoneChoice> {
        let current = self.domain_name()?;
        let choice = cloudflare::choose_zone(current.as_deref(), zones);
        match &choice {
            ZoneChoice::NoZones => anyhow::bail!("{}", cloudflare::NO_ZONES_HELP),
            ZoneChoice::Keep(d) => sink(&format!("cloudflare: domínio {d} confirmado no token")),
            ZoneChoice::Pick(d) => {
                sink(&format!(
                    "cloudflare: uma zona só no token, {d} vira o domínio"
                ));
                let mut cfg = Config::load()?;
                let legacy = gateway::legacy_domain(&self.inventory()?);
                cfg.switch_domain(Some(d.clone()), legacy.as_deref());
                cfg.save()?;
            }
            ZoneChoice::Choose => sink(&format!(
                "cloudflare: {} zonas no token; escolha o domínio no painel ou com `srvctl domain set <zona>`",
                zones.len()
            )),
        }
        Ok(choice)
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

    /// Sobe a instância. O gateway sem domínio escolhido sobe só o nginx: o
    /// túnel não tem o que publicar.
    fn compose_up(instance: &Instance, domain: Option<&str>, sink: Sink) -> Result<()> {
        if !instance.is_gateway() || domain.is_some() {
            return Self::compose(instance).up(sink);
        }
        sink("aviso: sem domínio escolhido; o gateway sobe sem o túnel (srvctl domain set <zona>)");
        let mut compose = Self::compose(instance);
        if cloudflare::cached_tunnel_token().ok().flatten().is_none() {
            // O compose exige TUNNEL_TOKEN mesmo para subir só o nginx.
            compose = compose.with_env("TUNNEL_TOKEN", "sem-dominio");
        }
        docker::stream(
            &mut compose.cmd(["up", "-d", "--pull", "missing", "nginx"]),
            sink,
        )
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
        let domain = self.domain_name()?;
        let mut failed = Vec::new();
        for instance in inventory.instances.iter().filter(|i| i.manifest.enabled) {
            sink(&format!("» subindo {}", instance.name));
            if let Err(err) = hooks::run_event(instance, HookEvent::BeforeBoot, sink) {
                sink(&format!("erro em {}: {err:#}", instance.name));
                failed.push(instance.name.clone());
                continue;
            }
            if let Err(err) = Self::compose_up(instance, domain.as_deref(), sink) {
                sink(&format!("erro em {}: {err:#}", instance.name));
                failed.push(instance.name.clone());
                continue;
            }
            after_hook(instance, HookEvent::AfterBoot, sink);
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
        hooks::run_event(instance, HookEvent::BeforeUp, sink)?;
        docker::ensure_engine(ENGINE_TIMEOUT, sink)?;
        let domain = self.domain_name()?;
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
                if domain.is_some() && cloudflare::cached_tunnel_token()?.is_none() {
                    self.sync_cloudflare(&inventory, false, sink)?;
                }
                Self::compose_up(gw, domain.as_deref(), sink)?;
            }
        }
        if instance.is_gateway() && domain.is_some() && cloudflare::cached_tunnel_token()?.is_none()
        {
            self.sync_cloudflare(&inventory, false, sink)?;
        }
        sink(&format!("» subindo {name}"));
        Self::compose_up(instance, domain.as_deref(), sink)?;
        after_hook(instance, HookEvent::AfterUp, sink);
        Ok(())
    }

    pub fn down(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let instance = inventory.require(name)?;
        hooks::run_event(instance, HookEvent::BeforeDown, sink)?;
        sink(&format!("» parando {name}"));
        Self::compose(instance).down(sink)?;
        after_hook(instance, HookEvent::AfterDown, sink);
        Ok(())
    }

    pub fn restart(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let instance = inventory.require(name)?;
        hooks::run_event(instance, HookEvent::BeforeRestart, sink)?;
        sink(&format!("» reiniciando {name}"));
        Self::compose(instance).restart(sink)?;
        after_hook(instance, HookEvent::AfterRestart, sink);
        Ok(())
    }

    /// Baixa as imagens novas e recria o que mudou.
    pub fn update(&self, name: &str, sink: Sink) -> Result<()> {
        let inventory = self.inventory()?;
        let instance = inventory.require(name)?;
        hooks::run_event(instance, HookEvent::BeforeUpdate, sink)?;
        let compose = Self::compose(instance);
        sink(&format!("» atualizando {name}"));
        compose.pull(sink)?;
        compose.up(sink)?;
        after_hook(instance, HookEvent::AfterUpdate, sink);
        Ok(())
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
        let before = if enabled {
            HookEvent::BeforeEnable
        } else {
            HookEvent::BeforeDisable
        };
        let after = if enabled {
            HookEvent::AfterEnable
        } else {
            HookEvent::AfterDisable
        };
        hooks::run_event(&instance, before, sink)?;
        instance.manifest.enabled = enabled;
        instance.save_manifest()?;
        sink(&format!(
            "{name}: {}",
            if enabled { "ligada" } else { "desligada" }
        ));
        let inventory = self.inventory()?;
        if enabled {
            self.up(name, sink)?;
            self.sync_sites(&inventory, true, sink)?;
        } else {
            self.sync_sites(&inventory, true, sink)?;
            self.down(name, sink)?;
        }
        after_hook(&instance, after, sink);
        Ok(())
    }

    /// Túnel, rotas e DNS na Cloudflare pela API (veja [`cloudflare::sync`]).
    ///
    /// Sem domínio escolhido não faz nada além de avisar. Sem API token não faz
    /// nada, a não ser com `strict`, que vira erro; sem `strict`, uma falha da
    /// API só vira aviso, para não segurar o boot.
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
            .gateway_settings()
            .context("gateway sem [gateway]")?;
        let legacy = gateway::legacy_domain(inventory);
        let mut cfg = Config::load()?;
        let Some((domain, source)) = cfg.resolve_domain(legacy.as_deref()) else {
            sink(
                "aviso: cloudflare: nenhum domínio escolhido; nada sincronizado \
                 (escolha um no painel ou com `srvctl domain set <zona>`)",
            );
            return Ok(None);
        };
        let routes = published_routes(inventory, &domain);
        let before = cloudflare::cached_tunnel_token().ok().flatten();
        let stale = cfg.stale_domains.clone();
        let result = cloudflare::sync(&api_token, &settings, &domain, &stale, &routes, sink);
        let report = match result {
            Ok(report) => report,
            Err(err) if !strict => {
                sink(&format!("aviso: cloudflare: {err:#}"));
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        let migrated = source == DomainSource::Legacy && cfg.adopt_legacy_domain(legacy.as_deref());
        let before_len = cfg.stale_domains.len();
        cfg.stale_domains.retain(|d| !report.cleaned.contains(d));
        if migrated || cfg.stale_domains.len() != before_len {
            cfg.save()?;
        }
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
        let domain = self.domain_name()?;
        let report = gateway::sync_sites(inventory, domain.as_deref())?;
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

/// As instâncias publicadas no domínio, com o Access de cada uma.
fn published_routes(inventory: &Inventory, domain: &str) -> Vec<cloudflare::PublishedRoute> {
    let mut routes: Vec<_> = gateway::published(inventory)
        .filter_map(|i| {
            let route = i.manifest.route.as_ref()?;
            Some(cloudflare::PublishedRoute {
                hostname: format!("{}.{domain}", route.subdomain),
                access: route.access.clone(),
            })
        })
        .collect();
    routes.sort_by(|a, b| a.hostname.cmp(&b.hostname));
    routes.dedup_by(|a, b| a.hostname == b.hostname);
    routes
}

/// Hook `after_*`: a ação já deu certo, então falha aqui só vira aviso.
fn after_hook(instance: &Instance, event: HookEvent, sink: Sink) {
    if let Err(err) = hooks::run_event(instance, event, sink) {
        sink(&format!("aviso: {}: {err:#}", instance.name));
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
