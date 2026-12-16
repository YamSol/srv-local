//! O lado Cloudflare do gateway, pela API: nada de configurar o painel à mão.
//!
//! Com um API token guardado (`srvctl cloudflare login`), [`sync`]:
//!
//! 1. acha a zona do domínio do gateway e a conta dela;
//! 2. acha o túnel pelo nome (`[gateway] tunnel`) ou cria um gerenciado pela Cloudflare;
//! 3. deixa as rotas do túnel iguais às instâncias publicadas: um hostname por
//!    instância, todos para o nginx do gateway, e 404 no resto;
//! 4. cria os CNAME `<sub>.<domínio>` → `<túnel>.cfargotunnel.com` (com proxy) e
//!    apaga os que o srv-local criou e não servem mais;
//! 5. busca o token do túnel, que o `cloudflared` usa no lugar do `.env`.
//!
//! Um nome por instância, sem curinga, porque o certificado grátis da Cloudflare
//! só cobre um nível de subdomínio.
//!
//! Permissões do API token: Conta → Cloudflare Tunnel → Editar; Zona → DNS →
//! Editar; Zona → Zona → Ler.

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::docker::Sink;
use crate::manifest::GatewaySettings;
use crate::secret;

const API: &str = "https://api.cloudflare.com/client/v4";

/// Comentário dos registros DNS criados pelo srv-local; só esses ele apaga.
pub const DNS_MARKER: &str = "gerenciado pelo srv-local";

/// Variável de ambiente que tem prioridade sobre o token guardado.
pub const TOKEN_ENV: &str = "CLOUDFLARE_API_TOKEN";

/// O API token: `CLOUDFLARE_API_TOKEN` ou o guardado no Gerenciador de Credenciais.
pub fn api_token() -> Result<Option<String>> {
    if let Ok(token) = std::env::var(TOKEN_ENV)
        && !token.trim().is_empty()
    {
        return Ok(Some(token.trim().to_owned()));
    }
    secret::get(secret::CLOUDFLARE_API_TOKEN)
}

/// Token do túnel da última sincronização, para subir o gateway sem internet.
pub fn cached_tunnel_token() -> Result<Option<String>> {
    secret::get(secret::TUNNEL_TOKEN)
}

/// Confere o token na API e guarda.
pub fn login(token: &str) -> Result<()> {
    let token = token.trim();
    if token.is_empty() {
        bail!("token vazio");
    }
    Client::new(token)
        .verify()
        .context("a Cloudflare recusou o token")?;
    secret::set(secret::CLOUDFLARE_API_TOKEN, token)
}

/// Esquece o API token e o token do túnel.
pub fn logout() -> Result<bool> {
    let had = secret::delete(secret::CLOUDFLARE_API_TOKEN)?;
    secret::delete(secret::TUNNEL_TOKEN)?;
    Ok(had)
}

/// O que a sincronização encontrou e fez.
#[derive(Debug, Clone)]
pub struct Report {
    pub zone: String,
    pub tunnel_id: String,
    pub tunnel_created: bool,
    pub routes_changed: bool,
    pub tunnel_token: String,
}

/// Deixa túnel, rotas e DNS iguais às instâncias publicadas e guarda o token do túnel.
pub fn sync(
    api_token: &str,
    gateway: &GatewaySettings,
    hostnames: &[String],
    sink: Sink,
) -> Result<Report> {
    let client = Client::new(api_token);
    let zone = client.find_zone(&gateway.domain)?;

    let (tunnel, tunnel_created) = match client.find_tunnel(&zone.account.id, &gateway.tunnel)? {
        Some(t) if !t.remote_config => bail!(
            "o túnel {:?} é gerenciado localmente (config.yml); use outro nome em [gateway] tunnel",
            gateway.tunnel
        ),
        Some(t) => (t, false),
        None => {
            sink(&format!("cloudflare: criando o túnel {:?}", gateway.tunnel));
            (
                client.create_tunnel(&zone.account.id, &gateway.tunnel)?,
                true,
            )
        }
    };

    let current = client.tunnel_config(&zone.account.id, &tunnel.id)?;
    let desired = with_ingress(&current, &desired_ingress(hostnames, &gateway.origin));
    let routes_changed = ingress_of(&current) != ingress_of(&desired);
    if routes_changed {
        client.put_tunnel_config(&zone.account.id, &tunnel.id, &desired)?;
        sink(&format!(
            "cloudflare: rotas do túnel: {}",
            if hostnames.is_empty() {
                "nenhuma".to_owned()
            } else {
                hostnames.join(", ")
            }
        ));
    }

    let target = format!("{}.cfargotunnel.com", tunnel.id);
    let records = client.dns_records(&zone.id)?;
    let mut conflicts = Vec::new();
    for action in plan_dns(hostnames, &records, &target) {
        match action {
            DnsAction::Create(name) => {
                client.create_cname(&zone.id, &name, &target)?;
                sink(&format!("cloudflare: DNS criado: {name}"));
            }
            DnsAction::Update { id, name } => {
                client.update_cname(&zone.id, &id, &name, &target)?;
                sink(&format!("cloudflare: DNS apontado para o túnel: {name}"));
            }
            DnsAction::Delete { id, name } => {
                client.delete_record(&zone.id, &id)?;
                sink(&format!("cloudflare: DNS removido: {name}"));
            }
            DnsAction::Conflict { name, reason } => conflicts.push(format!("{name} ({reason})")),
        }
    }

    let tunnel_token = client.tunnel_token(&zone.account.id, &tunnel.id)?;
    if cached_tunnel_token()?.as_deref() != Some(tunnel_token.as_str()) {
        secret::set(secret::TUNNEL_TOKEN, &tunnel_token)?;
    }

    if !conflicts.is_empty() {
        bail!(
            "registros DNS que não são do srv-local ocupam: {}; apague-os no painel ou mude o subdomínio",
            conflicts.join(", ")
        );
    }

    Ok(Report {
        zone: zone.name,
        tunnel_id: tunnel.id,
        tunnel_created,
        routes_changed,
        tunnel_token,
    })
}

// ---------------------------------------------------------------- planejamento

/// Regras de entrada do túnel: cada hostname para a origem, e 404 no resto.
pub fn desired_ingress(hostnames: &[String], origin: &str) -> Vec<Value> {
    let mut rules: Vec<Value> = hostnames
        .iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|host| json!({ "hostname": host, "service": origin }))
        .collect();
    rules.push(json!({ "service": "http_status:404" }));
    rules
}

/// A configuração atual com as regras trocadas; o resto (warp-routing etc.) fica.
fn with_ingress(config: &Value, ingress: &[Value]) -> Value {
    let mut config = match config {
        Value::Object(_) => config.clone(),
        _ => json!({}),
    };
    config["ingress"] = Value::Array(ingress.to_vec());
    config
}

/// Pares (hostname, serviço) das regras, para comparar sem os campos extras.
fn ingress_of(config: &Value) -> Vec<(Option<String>, String)> {
    config["ingress"]
        .as_array()
        .map(|rules| {
            rules
                .iter()
                .map(|r| {
                    (
                        r["hostname"].as_str().map(str::to_owned),
                        r["service"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DnsRecord {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsAction {
    Create(String),
    Update { id: String, name: String },
    Delete { id: String, name: String },
    Conflict { name: String, reason: String },
}

/// O que mudar no DNS para cada hostname apontar para o túnel.
///
/// Nunca mexe em registro de outra origem: CNAME para outro túnel é reapontado,
/// qualquer outra coisa vira conflito. Só apaga o que tem o [`DNS_MARKER`].
pub fn plan_dns(hostnames: &[String], records: &[DnsRecord], target: &str) -> Vec<DnsAction> {
    let wanted: BTreeSet<&str> = hostnames.iter().map(String::as_str).collect();
    let mut actions = Vec::new();
    for &name in &wanted {
        let same: Vec<&DnsRecord> = records
            .iter()
            .filter(|r| r.name.eq_ignore_ascii_case(name))
            .collect();
        match same.as_slice() {
            [] => actions.push(DnsAction::Create(name.to_owned())),
            [r] if r.kind == "CNAME" && r.content.eq_ignore_ascii_case(target) => {}
            [r] if r.kind == "CNAME" && r.content.ends_with(".cfargotunnel.com") => {
                actions.push(DnsAction::Update {
                    id: r.id.clone(),
                    name: name.to_owned(),
                });
            }
            [r] => actions.push(DnsAction::Conflict {
                name: name.to_owned(),
                reason: format!("{} → {}", r.kind, r.content),
            }),
            _ => actions.push(DnsAction::Conflict {
                name: name.to_owned(),
                reason: format!("{} registros", same.len()),
            }),
        }
    }
    for r in records {
        let ours = r.comment.as_deref() == Some(DNS_MARKER);
        if ours && !wanted.contains(r.name.to_ascii_lowercase().as_str()) {
            actions.push(DnsAction::Delete {
                id: r.id.clone(),
                name: r.name.clone(),
            });
        }
    }
    actions
}

/// Zonas candidatas de um domínio: ele mesmo e os pais, até o domínio registrado.
fn zone_candidates(domain: &str) -> Vec<String> {
    let labels: Vec<&str> = domain.split('.').collect();
    (0..labels.len().saturating_sub(1))
        .map(|i| labels[i..].join("."))
        .collect()
}

// ---------------------------------------------------------------- HTTP

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ApiMessage>,
    result: Option<T>,
    #[serde(default)]
    result_info: Option<ResultInfo>,
}

#[derive(Debug, Deserialize)]
struct ApiMessage {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct ResultInfo {
    #[serde(default)]
    total_pages: u32,
}

#[derive(Debug, Deserialize)]
struct Zone {
    id: String,
    name: String,
    account: Account,
}

#[derive(Debug, Deserialize)]
struct Account {
    id: String,
}

#[derive(Debug, Deserialize)]
struct Tunnel {
    id: String,
    #[serde(default)]
    remote_config: bool,
}

#[derive(Debug, Deserialize)]
struct TunnelConfig {
    #[serde(default)]
    config: Value,
}

struct Client {
    agent: ureq::Agent,
    auth: String,
}

impl Client {
    fn new(token: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .user_agent(concat!("srv-local/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self {
            agent,
            auth: format!("Bearer {token}"),
        }
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(T, Option<ResultInfo>)> {
        let url = format!("{API}{path}");
        let response = match (method, body) {
            ("GET", _) => self
                .agent
                .get(&url)
                .header("Authorization", &self.auth)
                .call(),
            ("DELETE", _) => self
                .agent
                .delete(&url)
                .header("Authorization", &self.auth)
                .call(),
            ("POST", Some(b)) => self
                .agent
                .post(&url)
                .header("Authorization", &self.auth)
                .send_json(b),
            ("PUT", Some(b)) => self
                .agent
                .put(&url)
                .header("Authorization", &self.auth)
                .send_json(b),
            _ => bail!("requisição inválida: {method} {path}"),
        };
        let mut response = response.with_context(|| format!("{method} {path}: sem resposta"))?;
        let status = response.status();
        let envelope: Envelope<T> = response
            .body_mut()
            .read_json()
            .with_context(|| format!("{method} {path}: resposta {status} ilegível"))?;
        if !envelope.success {
            let detail = envelope
                .errors
                .iter()
                .map(|e| format!("{} (código {})", e.message, e.code))
                .collect::<Vec<_>>()
                .join("; ");
            bail!("{method} {path}: {status}: {detail}");
        }
        let result = envelope
            .result
            .with_context(|| format!("{method} {path}: resposta sem result"))?;
        Ok((result, envelope.result_info))
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(self.request("GET", path, None)?.0)
    }

    fn verify(&self) -> Result<()> {
        // Funciona com token de usuário; token de conta cai no teste das zonas.
        if self.get::<Value>("/user/tokens/verify").is_ok() {
            return Ok(());
        }
        self.get::<Vec<Value>>("/zones?per_page=1").map(drop)
    }

    fn find_zone(&self, domain: &str) -> Result<Zone> {
        for candidate in zone_candidates(domain) {
            let zones: Vec<Zone> = self.get(&format!("/zones?name={candidate}"))?;
            if let Some(zone) = zones.into_iter().next() {
                return Ok(zone);
            }
        }
        bail!("nenhuma zona da Cloudflare para {domain} visível com este token (falta Zona → Ler?)")
    }

    fn find_tunnel(&self, account: &str, name: &str) -> Result<Option<Tunnel>> {
        let tunnels: Vec<Tunnel> = self.get(&format!(
            "/accounts/{account}/cfd_tunnel?name={name}&is_deleted=false"
        ))?;
        Ok(tunnels.into_iter().next())
    }

    fn create_tunnel(&self, account: &str, name: &str) -> Result<Tunnel> {
        let body = json!({ "name": name, "config_src": "cloudflare" });
        Ok(self
            .request(
                "POST",
                &format!("/accounts/{account}/cfd_tunnel"),
                Some(&body),
            )?
            .0)
    }

    fn tunnel_config(&self, account: &str, tunnel: &str) -> Result<Value> {
        let config: TunnelConfig = self.get(&format!(
            "/accounts/{account}/cfd_tunnel/{tunnel}/configurations"
        ))?;
        Ok(config.config)
    }

    fn put_tunnel_config(&self, account: &str, tunnel: &str, config: &Value) -> Result<()> {
        let body = json!({ "config": config });
        self.request::<Value>(
            "PUT",
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}/configurations"),
            Some(&body),
        )?;
        Ok(())
    }

    fn tunnel_token(&self, account: &str, tunnel: &str) -> Result<String> {
        self.get(&format!("/accounts/{account}/cfd_tunnel/{tunnel}/token"))
    }

    fn dns_records(&self, zone: &str) -> Result<Vec<DnsRecord>> {
        let mut all = Vec::new();
        let mut page = 1;
        loop {
            let (records, info): (Vec<DnsRecord>, _) = self.request(
                "GET",
                &format!("/zones/{zone}/dns_records?per_page=1000&page={page}"),
                None,
            )?;
            all.extend(records);
            let pages = info.map_or(1, |i| i.total_pages);
            if page >= pages {
                return Ok(all);
            }
            page += 1;
        }
    }

    fn cname_body(name: &str, target: &str) -> Value {
        json!({
            "type": "CNAME",
            "name": name,
            "content": target,
            "proxied": true,
            "ttl": 1,
            "comment": DNS_MARKER,
        })
    }

    fn create_cname(&self, zone: &str, name: &str, target: &str) -> Result<()> {
        let body = Self::cname_body(name, target);
        self.request::<Value>("POST", &format!("/zones/{zone}/dns_records"), Some(&body))?;
        Ok(())
    }

    fn update_cname(&self, zone: &str, id: &str, name: &str, target: &str) -> Result<()> {
        let body = Self::cname_body(name, target);
        self.request::<Value>(
            "PUT",
            &format!("/zones/{zone}/dns_records/{id}"),
            Some(&body),
        )?;
        Ok(())
    }

    fn delete_record(&self, zone: &str, id: &str) -> Result<()> {
        self.request::<Value>("DELETE", &format!("/zones/{zone}/dns_records/{id}"), None)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "abc.cfargotunnel.com";

    fn rec(id: &str, name: &str, kind: &str, content: &str, ours: bool) -> DnsRecord {
        DnsRecord {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            content: content.into(),
            comment: ours.then(|| DNS_MARKER.to_owned()),
        }
    }

    fn hosts(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn ingress_tem_um_host_por_instancia_e_404_no_fim() {
        let rules = desired_ingress(&hosts(&["b.x.cc", "a.x.cc"]), "http://nginx:80");
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0]["hostname"], "a.x.cc");
        assert_eq!(rules[1]["service"], "http://nginx:80");
        assert_eq!(rules[2], json!({ "service": "http_status:404" }));
    }

    #[test]
    fn troca_so_o_ingress_e_compara_sem_campos_extras() {
        let current = json!({
            "warp-routing": { "enabled": false },
            "ingress": [
                { "hostname": "a.x.cc", "service": "http://nginx:80", "originRequest": {} },
                { "service": "http_status:404" }
            ]
        });
        let desired = with_ingress(
            &current,
            &desired_ingress(&hosts(&["a.x.cc"]), "http://nginx:80"),
        );
        assert_eq!(desired["warp-routing"]["enabled"], false);
        assert_eq!(ingress_of(&current), ingress_of(&desired));
        assert_eq!(ingress_of(&Value::Null), vec![]);
    }

    #[test]
    fn dns_cria_reaponta_e_mantem() {
        let records = vec![
            rec("1", "ok.x.cc", "CNAME", T, false),
            rec("2", "velho.x.cc", "CNAME", "zzz.cfargotunnel.com", false),
        ];
        let actions = plan_dns(&hosts(&["ok.x.cc", "velho.x.cc", "novo.x.cc"]), &records, T);
        assert_eq!(
            actions,
            vec![
                DnsAction::Create("novo.x.cc".into()),
                DnsAction::Update {
                    id: "2".into(),
                    name: "velho.x.cc".into()
                },
            ]
        );
    }

    #[test]
    fn dns_nao_mexe_no_que_nao_e_dele() {
        let records = vec![
            rec("1", "site.x.cc", "A", "1.2.3.4", false),
            rec("2", "x.cc", "CNAME", T, false),
            rec("3", "antigo.x.cc", "CNAME", T, true),
        ];
        let actions = plan_dns(&hosts(&["site.x.cc"]), &records, T);
        assert_eq!(
            actions,
            vec![
                DnsAction::Conflict {
                    name: "site.x.cc".into(),
                    reason: "A → 1.2.3.4".into()
                },
                DnsAction::Delete {
                    id: "3".into(),
                    name: "antigo.x.cc".into()
                },
            ]
        );
    }

    #[test]
    fn zonas_candidatas_sobem_ate_o_dominio_registrado() {
        assert_eq!(zone_candidates("myptr.cc"), vec!["myptr.cc"]);
        assert_eq!(
            zone_candidates("srv.myptr.cc"),
            vec!["srv.myptr.cc", "myptr.cc"]
        );
    }
}
