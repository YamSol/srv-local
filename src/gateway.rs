//! Sites do nginx do gateway, gerados a partir das rotas nos `srv.toml`.
//!
//! Cada instância ligada com `[route]` vira `sites/<nome>.conf` no gateway. Os
//! arquivos gerados começam com [`MARKER`]; os demais (como `00-default.conf`)
//! são escritos à mão e nunca são tocados.
//!
//! Sem domínio escolhido não há hostname para gerar: os sites gerados saem e
//! sobra só o que foi escrito à mão (o 404 padrão).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::instance::{Instance, Inventory};
use crate::manifest::Route;

/// Primeira linha de todo site gerado.
pub const MARKER: &str = "# gerado pelo srv-local";

/// Pasta dos sites dentro da instância do gateway.
pub const SITES_DIR: &str = "sites";

/// Conteúdo de `sites/<nome>.conf` para uma instância publicada.
pub fn render_site(instance_name: &str, route: &Route, domain: &str) -> String {
    let host = format!("{}.{domain}", route.subdomain);
    let max_body = route.max_body.as_deref().unwrap_or("10m");
    format!(
        "{MARKER} a partir de {instance_name}/srv.toml — não edite à mão.
# {host} → {upstream}
server {{
    listen 80;
    server_name {host};

    client_max_body_size {max_body};

    location / {{
        # Variável: o nginx resolve a cada requisição e sobe mesmo com a instância parada.
        set $upstream http://{upstream};
        proxy_pass $upstream;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $http_cf_connecting_ip;
        proxy_set_header X-Forwarded-For $http_cf_connecting_ip;
        proxy_set_header X-Forwarded-Proto https;
    }}
}}
",
        upstream = route.upstream,
    )
}

/// O que [`sync_sites`] mudou no disco.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub written: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

impl SyncReport {
    /// Se o nginx precisa recarregar.
    pub fn changed(&self) -> bool {
        !self.written.is_empty() || !self.removed.is_empty()
    }
}

/// Sites que devem existir: nome do arquivo → conteúdo.
pub fn desired_sites(inventory: &Inventory, domain: &str) -> Result<BTreeMap<String, String>> {
    let mut sites = BTreeMap::new();
    let mut hosts: BTreeMap<&str, &str> = BTreeMap::new();
    for instance in published(inventory) {
        let route = instance
            .manifest
            .route
            .as_ref()
            .expect("filtrado em published");
        if let Some(other) = hosts.insert(&route.subdomain, &instance.name) {
            bail!(
                "{other} e {} usam o mesmo subdomínio {:?}",
                instance.name,
                route.subdomain
            );
        }
        sites.insert(
            format!("{}.conf", instance.name),
            render_site(&instance.name, route, domain),
        );
    }
    Ok(sites)
}

/// Hostnames públicos das instâncias ligadas com rota, em ordem.
pub fn hostnames(inventory: &Inventory, domain: &str) -> Vec<String> {
    let mut hosts: Vec<String> = published(inventory)
        .filter_map(|i| i.manifest.route.as_ref())
        .map(|r| format!("{}.{domain}", r.subdomain))
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Instâncias ligadas e com rota, fora o próprio gateway.
pub fn published(inventory: &Inventory) -> impl Iterator<Item = &Instance> {
    inventory
        .instances
        .iter()
        .filter(|i| !i.is_gateway() && i.manifest.enabled && i.manifest.route.is_some())
}

/// Deixa `sites/` do gateway igual às rotas do inventário, no `domain` em uso.
pub fn sync_sites(inventory: &Inventory, domain: Option<&str>) -> Result<SyncReport> {
    let gateway = inventory
        .gateway()
        .context("nenhuma instância com kind = \"gateway\"")?;
    let desired = match domain {
        Some(domain) => desired_sites(inventory, domain)?,
        None => BTreeMap::new(),
    };
    sync_dir(&gateway.dir.join(SITES_DIR), &desired)
}

/// O domínio legado do `srv.toml` do gateway, se houver.
pub fn legacy_domain(inventory: &Inventory) -> Option<String> {
    inventory
        .gateway()?
        .manifest
        .gateway
        .as_ref()?
        .domain
        .clone()
}

fn sync_dir(dir: &Path, desired: &BTreeMap<String, String>) -> Result<SyncReport> {
    std::fs::create_dir_all(dir).with_context(|| format!("criando {}", dir.display()))?;
    let mut report = SyncReport::default();

    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_file() && !desired.contains_key(name) && is_generated(&path) {
            std::fs::remove_file(&path).with_context(|| format!("apagando {}", path.display()))?;
            report.removed.push(path);
        }
    }

    for (name, content) in desired {
        let path = dir.join(name);
        if path.is_file() && !is_generated(&path) {
            bail!(
                "{} foi escrito à mão; apague ou renomeie para o srv-local gerar",
                path.display()
            );
        }
        if std::fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
            std::fs::write(&path, content)
                .with_context(|| format!("gravando {}", path.display()))?;
            report.written.push(path);
        }
    }
    Ok(report)
}

fn is_generated(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.starts_with(MARKER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::discover;

    fn route(sub: &str) -> Route {
        Route {
            subdomain: sub.into(),
            upstream: format!("{sub}-web:80"),
            max_body: None,
            access: None,
        }
    }

    #[test]
    fn renderiza_site() {
        let text = render_site("openlift-backend", &route("openlift"), "exemplo.com");
        assert!(text.starts_with(MARKER));
        assert!(text.contains("server_name openlift.exemplo.com;"));
        assert!(text.contains("set $upstream http://openlift-web:80;"));
        assert!(text.contains("client_max_body_size 10m;"));
    }

    fn setup(root: &Path) {
        let write = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("gateway/compose.yaml", "");
        write("gateway/srv.toml", "kind = \"gateway\"");
        write("gateway/sites/00-default.conf", "server {}");
        write("gateway/sites/velho.conf", &format!("{MARKER}\n"));
        write("blog/compose.yaml", "");
        write(
            "blog/srv.toml",
            "[route]\nsubdomain = \"blog\"\nupstream = \"blog-web:80\"",
        );
        write("off/compose.yaml", "");
        write(
            "off/srv.toml",
            "enabled = false\n[route]\nsubdomain = \"off\"\nupstream = \"off:80\"",
        );
        write("interna/compose.yaml", "");
    }

    #[test]
    fn sincroniza_pasta_de_sites() {
        let root = tempfile::tempdir().unwrap();
        setup(root.path());
        let sites = root.path().join("gateway/sites");

        let report = sync_sites(&discover(root.path()).unwrap(), Some("exemplo.com")).unwrap();
        assert_eq!(report.written, [sites.join("blog.conf")]);
        assert_eq!(report.removed, [sites.join("velho.conf")]);
        assert!(sites.join("00-default.conf").exists());
        assert!(!sites.join("off.conf").exists());

        // Segunda passada: nada muda, nada para recarregar.
        let again = sync_sites(&discover(root.path()).unwrap(), Some("exemplo.com")).unwrap();
        assert!(!again.changed());
        assert!(
            std::fs::read_to_string(sites.join("blog.conf"))
                .unwrap()
                .contains("server_name blog.exemplo.com;")
        );

        // Outro domínio: o site é reescrito com o hostname novo.
        let moved = sync_sites(&discover(root.path()).unwrap(), Some("outro.net")).unwrap();
        assert_eq!(moved.written, [sites.join("blog.conf")]);
        assert!(
            std::fs::read_to_string(sites.join("blog.conf"))
                .unwrap()
                .contains("server_name blog.outro.net;")
        );
    }

    #[test]
    fn sem_dominio_tira_os_sites_gerados() {
        let root = tempfile::tempdir().unwrap();
        setup(root.path());
        let sites = root.path().join("gateway/sites");
        sync_sites(&discover(root.path()).unwrap(), Some("exemplo.com")).unwrap();
        let report = sync_sites(&discover(root.path()).unwrap(), None).unwrap();
        assert_eq!(report.removed, [sites.join("blog.conf")]);
        assert!(sites.join("00-default.conf").exists());
        assert_eq!(legacy_domain(&discover(root.path()).unwrap()), None);
    }

    #[test]
    fn nao_sobrescreve_site_escrito_a_mao() {
        let root = tempfile::tempdir().unwrap();
        setup(root.path());
        std::fs::write(root.path().join("gateway/sites/blog.conf"), "meu").unwrap();
        assert!(sync_sites(&discover(root.path()).unwrap(), Some("exemplo.com")).is_err());
    }

    #[test]
    fn subdominio_repetido_e_erro() {
        let root = tempfile::tempdir().unwrap();
        setup(root.path());
        std::fs::write(
            root.path().join("off/srv.toml"),
            "[route]\nsubdomain = \"blog\"\nupstream = \"off:80\"",
        )
        .unwrap();
        assert!(sync_sites(&discover(root.path()).unwrap(), Some("exemplo.com")).is_err());
    }
}
