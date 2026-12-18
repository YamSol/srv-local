//! O lado Cloudflare do gateway, pela API: nada de configurar o painel à mão.
//!
//! Ao conectar ([`login`]), o srv-local lista as zonas que o token enxerga
//! ([`list_zones`]) e o domínio sai delas ([`choose_zone`]): com uma zona só,
//! ela vira o domínio; com várias, o usuário escolhe (`srvctl domain set` ou o
//! painel); sem nenhuma, o token não serve e o erro diz o que falta.
//!
//! Com um API token guardado e um domínio escolhido, [`sync`]:
//!
//! 1. acha a zona do domínio e a conta dela;
//! 2. acha o túnel pelo nome (`[gateway] tunnel`) ou cria um gerenciado pela Cloudflare;
//! 3. para cada instância com `[route.access]`, cria/atualiza a aplicação e a
//!    política do Cloudflare Access e guarda o `aud` para validar o JWT no
//!    `cloudflared`; apaga as aplicações do srv-local que não servem mais;
//! 4. deixa as rotas do túnel iguais às instâncias publicadas: um hostname por
//!    instância, todos para o nginx do gateway (com `originRequest.access` nas
//!    que têm Access), e 404 no resto;
//! 5. cria os CNAME `<sub>.<domínio>` → `<túnel>.cfargotunnel.com` (com proxy) e
//!    apaga os que o srv-local criou e não servem mais;
//! 6. apaga os registros do srv-local nos domínios usados antes ([`plan_cleanup`]);
//! 7. busca o token do túnel, que o `cloudflared` usa no lugar do `.env`.
//!
//! Um nome por instância, sem curinga, porque o certificado grátis da Cloudflare
//! só cobre um nível de subdomínio.
//!
//! Permissões do API token: Conta → Cloudflare Tunnel → Editar; Conta → Access:
//! Apps and Policies → Editar (só necessária com `[route.access]`); Zona → DNS
//! → Editar; Zona → Zona → Ler.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::docker::Sink;
use crate::manifest::{GatewaySettings, RouteAccess};
use crate::secret;

const API: &str = "https://api.cloudflare.com/client/v4";

/// Comentário dos registros DNS criados pelo srv-local; só esses ele apaga.
pub const DNS_MARKER: &str = "gerenciado pelo srv-local";

/// Começo do nome das aplicações de Access criadas pelo srv-local; só essas
/// ele atualiza ou apaga.
pub const ACCESS_APP_PREFIX: &str = "srv-local · ";

/// Uma instância publicada que vai para o túnel (e, se tiver, para o Access).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedRoute {
    pub hostname: String,
    pub access: Option<RouteAccess>,
}

/// O que o `cloudflared` precisa para validar o JWT de uma rota protegida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessBinding {
    pub team_name: String,
    pub aud_tag: String,
}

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

/// O que falta quando o token não enxerga nenhuma zona.
pub const NO_ZONES_HELP: &str = "o token não enxerga nenhuma zona: crie o token com Zona → Zona → Ler \
     e Zona → DNS → Editar incluindo a zona do seu domínio (Recursos de zona → Incluir → \
     Zona específica ou Todas as zonas)";

/// Confere o token na API, lista as zonas que ele enxerga e só então guarda.
///
/// Um token sem nenhuma zona é recusado com [`NO_ZONES_HELP`]: não daria para
/// publicar nada com ele.
pub fn login(token: &str) -> Result<Vec<Zone>> {
    let token = token.trim();
    if token.is_empty() {
        bail!("token vazio");
    }
    let client = Client::new(token);
    client.verify().context("a Cloudflare recusou o token")?;
    let zones = client.zones()?;
    if zones.is_empty() {
        bail!("{NO_ZONES_HELP}");
    }
    secret::set(secret::CLOUDFLARE_API_TOKEN, token)?;
    Ok(zones)
}

/// Todas as zonas que o token enxerga, em ordem de nome (só leitura).
pub fn list_zones(api_token: &str) -> Result<Vec<Zone>> {
    Client::new(api_token).zones()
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
    /// Domínios antigos já limpos (ou impossíveis de limpar); saem da lista.
    pub cleaned: Vec<String>,
}

/// Deixa túnel, rotas e DNS iguais às instâncias publicadas em `domain` e
/// guarda o token do túnel. Os registros do srv-local nos domínios de `stale`
/// (usados antes) são apagados.
pub fn sync(
    api_token: &str,
    gateway: &GatewaySettings,
    domain: &str,
    stale: &[String],
    routes: &[PublishedRoute],
    sink: Sink,
) -> Result<Report> {
    let client = Client::new(api_token);
    let zone = client.find_zone(domain)?;
    if !zone.is_active() {
        sink(&format!(
            "aviso: cloudflare: a zona {} está {:?}; o DNS só responde quando ela ficar ativa",
            zone.name, zone.status
        ));
    }
    let hostnames: Vec<String> = routes.iter().map(|r| r.hostname.clone()).collect();

    let access_routes: Vec<&PublishedRoute> =
        routes.iter().filter(|r| r.access.is_some()).collect();
    // Só chama a API de Access quando há rota protegida; sem rota, tenta limpar
    // aplicações antigas e ignora token sem a permissão de Access.
    let apps = match client.access_apps(&zone.account.id) {
        Ok(apps) => apps,
        Err(_) if access_routes.is_empty() => Vec::new(),
        Err(err) => {
            return Err(err).context(
                "Access: não deu para listar as aplicações de Access; ative o Zero Trust no painel \
                 da Cloudflare e confira a permissão Conta → Access: Apps and Policies → Editar \
                 no API token",
            );
        }
    };
    let mut bindings = BTreeMap::new();
    if !access_routes.is_empty() {
        let org = client.access_organization(&zone.account.id).context(
            "Access: não deu para ler a organização do Zero Trust; ative o Access no painel \
             da Cloudflare e confira a permissão Conta → Access: Apps and Policies → Editar",
        )?;
        let team = team_name(&org.auth_domain).with_context(|| {
            format!(
                "Access: a organização não tem auth_domain (veio {:?})",
                org.auth_domain
            )
        })?;
        let groups = resolve_groups(&client, &zone.account.id, &access_routes)?;
        for route in &access_routes {
            let access = route.access.as_ref().expect("filtrado acima");
            let include = access_include(access, &groups)?;
            let body = access_app_body(&route.hostname, access, &include);
            let aud = ensure_access_app(
                &client,
                &zone.account.id,
                &route.hostname,
                &body,
                &apps,
                sink,
            )?;
            bindings.insert(
                route.hostname.clone(),
                AccessBinding {
                    team_name: team.clone(),
                    aud_tag: aud,
                },
            );
        }
    }
    cleanup_access_apps(&client, &zone.account.id, &apps, &access_routes, sink)?;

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
    let desired = with_ingress(
        &current,
        &desired_ingress(routes, &gateway.origin, &bindings),
    );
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
    for action in plan_dns(&hostnames, &records, &target) {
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

    let mut cleaned = Vec::new();
    for old in stale {
        if old.eq_ignore_ascii_case(domain) {
            cleaned.push(old.clone());
            continue;
        }
        let old_zone = match client.find_zone(old) {
            Ok(z) => z,
            Err(err) => {
                // Sem acesso à zona antiga não há o que fazer; não insiste toda vez.
                sink(&format!(
                    "aviso: cloudflare: não deu para limpar o DNS de {old}: {err:#}"
                ));
                cleaned.push(old.clone());
                continue;
            }
        };
        // Na mesma zona, o plan_dns acima já apagou o que sobrou.
        if old_zone.id != zone.id {
            let records = client.dns_records(&old_zone.id)?;
            for action in plan_cleanup(&records, old, &hostnames) {
                if let DnsAction::Delete { id, name } = action {
                    client.delete_record(&old_zone.id, &id)?;
                    sink(&format!("cloudflare: DNS antigo removido: {name}"));
                }
            }
        }
        cleaned.push(old.clone());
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
        cleaned,
    })
}

// ---------------------------------------------------------------- planejamento

/// Regras de entrada do túnel: cada hostname para a origem (com a validação do
/// Access quando a rota está protegida), e 404 no resto.
pub fn desired_ingress(
    routes: &[PublishedRoute],
    origin: &str,
    bindings: &BTreeMap<String, AccessBinding>,
) -> Vec<Value> {
    let hosts: BTreeSet<&str> = routes.iter().map(|r| r.hostname.as_str()).collect();
    let mut rules: Vec<Value> = hosts
        .into_iter()
        .map(|host| {
            let mut rule = json!({ "hostname": host, "service": origin });
            if let Some(binding) = bindings.get(host) {
                rule["originRequest"] = json!({
                    "access": {
                        "required": true,
                        "teamName": binding.team_name,
                        "audTag": [binding.aud_tag],
                    }
                });
            }
            rule
        })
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

/// O que importa numa regra de entrada para saber se mudou.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IngressRule {
    hostname: Option<String>,
    service: String,
    access: Option<OriginAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OriginAccess {
    required: bool,
    team_name: Option<String>,
    aud_tag: Vec<String>,
}

/// As regras de entrada reduzidas ao que o srv-local controla.
fn ingress_of(config: &Value) -> Vec<IngressRule> {
    config["ingress"]
        .as_array()
        .map(|rules| {
            rules
                .iter()
                .map(|r| {
                    let access = r["originRequest"]["access"]
                        .as_object()
                        .map(|a| OriginAccess {
                            required: a.get("required").and_then(Value::as_bool).unwrap_or(false),
                            team_name: a.get("teamName").and_then(Value::as_str).map(str::to_owned),
                            aud_tag: a
                                .get("audTag")
                                .and_then(Value::as_array)
                                .map(|tags| {
                                    tags.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default(),
                        });
                    IngressRule {
                        hostname: r["hostname"].as_str().map(str::to_owned),
                        service: r["service"].as_str().unwrap_or_default().to_owned(),
                        access,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------- Access

/// O nome do time do Zero Trust a partir do `auth_domain` (`time.cloudflareaccess.com`).
pub fn team_name(auth_domain: &str) -> Option<String> {
    auth_domain
        .trim()
        .trim_end_matches('.')
        .split('.')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Regras `include` da política de Access para quem pode entrar.
pub fn access_include(
    access: &RouteAccess,
    groups: &BTreeMap<String, String>,
) -> Result<Vec<Value>> {
    let mut include = Vec::new();
    for email in &access.emails {
        include.push(json!({ "email": { "email": email } }));
    }
    for domain in &access.domains {
        include.push(json!({ "email_domain": { "domain": domain } }));
    }
    for group in &access.groups {
        let id = groups
            .get(group)
            .with_context(|| format!("grupo de Access {group:?} não encontrado na conta"))?;
        include.push(json!({ "group": { "id": id } }));
    }
    if include.is_empty() {
        bail!("[route.access] sem ninguém: use emails, domains ou groups");
    }
    Ok(include)
}

/// Corpo da aplicação de Access (com a política inline) para um hostname.
pub fn access_app_body(hostname: &str, access: &RouteAccess, include: &[Value]) -> Value {
    json!({
        "name": format!("{ACCESS_APP_PREFIX}{hostname}"),
        "domain": hostname,
        "type": "self_hosted",
        "session_duration": access.session_duration(),
        "destinations": [{ "type": "public", "uri": hostname }],
        "policies": [{
            "name": format!("Permitir {hostname}"),
            "decision": "allow",
            "include": include,
            "precedence": 1,
        }],
    })
}

/// Os campos da política sem a ordem das regras, para comparar com a resposta.
fn normalized_rules(value: &Value) -> Vec<String> {
    let mut rules: Vec<String> = value
        .as_array()
        .map(|a| a.iter().map(Value::to_string).collect())
        .unwrap_or_default();
    rules.sort();
    rules
}

/// A aplicação que já existe na Cloudflare já está igual ao corpo desejado?
fn access_app_matches(app: &AccessApp, body: &Value) -> bool {
    let text = |key: &str| body[key].as_str().unwrap_or_default();
    let current_session = if app.session_duration.is_empty() {
        "24h"
    } else {
        app.session_duration.as_str()
    };
    if app.name != text("name")
        || app.domain != text("domain")
        || current_session != text("session_duration")
    {
        return false;
    }
    let Some(wanted) = body["policies"].as_array() else {
        return false;
    };
    if app.policies.len() != wanted.len() {
        return false;
    }
    app.policies.iter().zip(wanted).all(|(current, want)| {
        let same_name = current["name"]
            .as_str()
            .is_none_or(|name| Some(name) == want["name"].as_str());
        current["decision"] == want["decision"]
            && same_name
            && normalized_rules(&current["include"]) == normalized_rules(&want["include"])
    })
}

/// Resolve os nomes de grupos de Access configurados para os IDs da conta.
fn resolve_groups(
    client: &Client,
    account: &str,
    routes: &[&PublishedRoute],
) -> Result<BTreeMap<String, String>> {
    let wanted: BTreeSet<&str> = routes
        .iter()
        .filter_map(|r| r.access.as_ref())
        .flat_map(|a| a.groups.iter().map(String::as_str))
        .collect();
    let mut resolved = BTreeMap::new();
    for name in wanted {
        match client.access_group(account, name)? {
            Some(group) => {
                resolved.insert(name.to_owned(), group.id);
            }
            None => bail!("grupo de Access {name:?} não encontrado na conta"),
        }
    }
    Ok(resolved)
}

/// Cria ou atualiza a aplicação de Access do hostname e devolve o `aud`.
fn ensure_access_app(
    client: &Client,
    account: &str,
    hostname: &str,
    body: &Value,
    apps: &[AccessApp],
    sink: Sink,
) -> Result<String> {
    let existing: Vec<&AccessApp> = apps
        .iter()
        .filter(|a| a.domain.eq_ignore_ascii_case(hostname))
        .collect();
    let app = match existing.as_slice() {
        [] => {
            let created = client.create_access_app(account, body)?;
            sink(&format!("cloudflare: Access criado para {hostname}"));
            created
        }
        [app] if app.name.starts_with(ACCESS_APP_PREFIX) => {
            if access_app_matches(app, body) {
                (**app).clone()
            } else {
                let updated = client.update_access_app(account, &app.id, body)?;
                sink(&format!("cloudflare: Access atualizado para {hostname}"));
                updated
            }
        }
        [app] => bail!(
            "já existe uma aplicação de Access para {hostname} ({:?}) que não é do srv-local; \
             apague ou renomeie no painel da Cloudflare",
            app.name
        ),
        _ => bail!(
            "há {} aplicações de Access para {hostname}; deixe só uma no painel da Cloudflare",
            existing.len()
        ),
    };
    if app.aud.is_empty() {
        bail!("Access: a Cloudflare não devolveu o aud de {hostname}");
    }
    Ok(app.aud)
}

/// Apaga as aplicações do srv-local que não correspondem a rotas protegidas.
fn cleanup_access_apps(
    client: &Client,
    account: &str,
    apps: &[AccessApp],
    access_routes: &[&PublishedRoute],
    sink: Sink,
) -> Result<()> {
    let wanted: BTreeSet<String> = access_routes
        .iter()
        .map(|r| r.hostname.to_ascii_lowercase())
        .collect();
    for app in apps {
        if app.name.starts_with(ACCESS_APP_PREFIX)
            && !wanted.contains(&app.domain.to_ascii_lowercase())
        {
            client.delete_access_app(account, &app.id)?;
            sink(&format!("cloudflare: Access removido de {}", app.domain));
        }
    }
    Ok(())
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

/// Registros do srv-local num domínio que não está mais em uso.
///
/// Apaga só o que tem o [`DNS_MARKER`] e fica em `old_domain` (ele mesmo ou um
/// subdomínio), e nunca um hostname que continua em uso.
pub fn plan_cleanup(records: &[DnsRecord], old_domain: &str, keep: &[String]) -> Vec<DnsAction> {
    let old = old_domain.to_ascii_lowercase();
    let suffix = format!(".{old}");
    records
        .iter()
        .filter(|r| r.comment.as_deref() == Some(DNS_MARKER))
        .filter(|r| {
            let name = r.name.to_ascii_lowercase();
            (name == old || name.ends_with(&suffix))
                && !keep.iter().any(|k| k.eq_ignore_ascii_case(&name))
        })
        .map(|r| DnsAction::Delete {
            id: r.id.clone(),
            name: r.name.clone(),
        })
        .collect()
}

/// A zona que cobre `domain`: a de nome igual ou a mais específica entre as pais.
pub fn zone_for<'a>(domain: &str, zones: &'a [Zone]) -> Option<&'a Zone> {
    let domain = domain.to_ascii_lowercase();
    zones
        .iter()
        .filter(|z| {
            let name = z.name.to_ascii_lowercase();
            domain == name || domain.ends_with(&format!(".{name}"))
        })
        .max_by_key(|z| z.name.len())
}

/// O que fazer com o domínio depois de listar as zonas do token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneChoice {
    /// O token não enxerga nenhuma zona (veja [`NO_ZONES_HELP`]).
    NoZones,
    /// O domínio atual está numa das zonas: fica como está.
    Keep(String),
    /// Uma zona só: ela vira o domínio.
    Pick(String),
    /// Várias zonas e nenhuma escolhida: o usuário escolhe.
    Choose,
}

/// Decide o domínio a partir do atual e das zonas visíveis.
pub fn choose_zone(current: Option<&str>, zones: &[Zone]) -> ZoneChoice {
    if zones.is_empty() {
        return ZoneChoice::NoZones;
    }
    if let Some(current) = current
        && zone_for(current, zones).is_some()
    {
        return ZoneChoice::Keep(current.to_owned());
    }
    match zones {
        [only] => ZoneChoice::Pick(only.name.clone()),
        _ => ZoneChoice::Choose,
    }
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

/// Uma zona (domínio) da Cloudflare visível com o token.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Zone {
    pub id: String,
    pub name: String,
    /// `active`, `pending`, `initializing`, `moved`…
    #[serde(default)]
    pub status: String,
    pub account: Account,
}

impl Zone {
    /// Só zona `active` responde DNS; as outras aparecem, mas marcadas.
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub id: String,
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

#[derive(Debug, Clone, Default, Deserialize)]
struct AccessApp {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    aud: String,
    #[serde(default)]
    session_duration: String,
    #[serde(default)]
    policies: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct Organization {
    #[serde(default)]
    auth_domain: String,
}

#[derive(Debug, Clone, Deserialize)]
struct AccessGroup {
    id: String,
    #[serde(default)]
    name: String,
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

    fn zones(&self) -> Result<Vec<Zone>> {
        let mut all = Vec::new();
        let mut page = 1;
        loop {
            let (zones, info): (Vec<Zone>, _) =
                self.request("GET", &format!("/zones?per_page=50&page={page}"), None)?;
            all.extend(zones);
            let pages = info.map_or(1, |i| i.total_pages);
            if page >= pages {
                break;
            }
            page += 1;
        }
        all.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(all)
    }

    fn find_zone(&self, domain: &str) -> Result<Zone> {
        for candidate in zone_candidates(domain) {
            let zones: Vec<Zone> = self.get(&format!("/zones?name={candidate}"))?;
            if let Some(zone) = zones.into_iter().next() {
                return Ok(zone);
            }
        }
        bail!(
            "nenhuma zona da Cloudflare para {domain} visível com este token: \
             falta Zona → Zona → Ler e Zona → DNS → Editar nessa zona, ou escolha outro \
             domínio (srvctl cloudflare zones)"
        )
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

    fn access_organization(&self, account: &str) -> Result<Organization> {
        self.get(&format!("/accounts/{account}/access/organizations"))
    }

    fn access_apps(&self, account: &str) -> Result<Vec<AccessApp>> {
        let mut all = Vec::new();
        let mut page = 1;
        loop {
            let (apps, info): (Vec<AccessApp>, _) = self.request(
                "GET",
                &format!("/accounts/{account}/access/apps?per_page=1000&page={page}"),
                None,
            )?;
            all.extend(apps);
            let pages = info.map_or(1, |i| i.total_pages);
            if page >= pages {
                return Ok(all);
            }
            page += 1;
        }
    }

    fn create_access_app(&self, account: &str, body: &Value) -> Result<AccessApp> {
        Ok(self
            .request(
                "POST",
                &format!("/accounts/{account}/access/apps"),
                Some(body),
            )?
            .0)
    }

    fn update_access_app(&self, account: &str, id: &str, body: &Value) -> Result<AccessApp> {
        Ok(self
            .request(
                "PUT",
                &format!("/accounts/{account}/access/apps/{id}"),
                Some(body),
            )?
            .0)
    }

    fn delete_access_app(&self, account: &str, id: &str) -> Result<()> {
        self.request::<Value>(
            "DELETE",
            &format!("/accounts/{account}/access/apps/{id}"),
            None,
        )?;
        Ok(())
    }

    /// Grupo de Access pelo nome exato (a API filtra por nome; confere de novo).
    fn access_group(&self, account: &str, name: &str) -> Result<Option<AccessGroup>> {
        let groups: Vec<AccessGroup> = self.get(&format!(
            "/accounts/{account}/access/groups?name={}&per_page=100",
            urlencode(name)
        ))?;
        Ok(groups.into_iter().find(|g| g.name == name))
    }
}

/// Codificação mínima para query string (`%20` etc.).
fn urlencode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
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

    fn routes(names: &[&str]) -> Vec<PublishedRoute> {
        names
            .iter()
            .map(|h| PublishedRoute {
                hostname: (*h).into(),
                access: None,
            })
            .collect()
    }

    #[test]
    fn ingress_tem_um_host_por_instancia_e_404_no_fim() {
        let rules = desired_ingress(
            &routes(&["b.x.cc", "a.x.cc"]),
            "http://nginx:80",
            &BTreeMap::new(),
        );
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
            &desired_ingress(&routes(&["a.x.cc"]), "http://nginx:80", &BTreeMap::new()),
        );
        assert_eq!(desired["warp-routing"]["enabled"], false);
        assert_eq!(ingress_of(&current), ingress_of(&desired));
        assert_eq!(ingress_of(&Value::Null), vec![]);
    }

    #[test]
    fn ingress_protegido_valida_o_jwt_do_access() {
        let mut bindings = BTreeMap::new();
        bindings.insert(
            "blog.x.cc".to_owned(),
            AccessBinding {
                team_name: "time".into(),
                aud_tag: "aud-123".into(),
            },
        );
        let routes = vec![PublishedRoute {
            hostname: "blog.x.cc".into(),
            access: Some(RouteAccess {
                emails: vec!["eu@exemplo.com".into()],
                ..RouteAccess::default()
            }),
        }];
        let rules = desired_ingress(&routes, "http://nginx:80", &bindings);
        assert_eq!(rules[0]["originRequest"]["access"]["required"], true);
        assert_eq!(rules[0]["originRequest"]["access"]["teamName"], "time");
        assert_eq!(
            rules[0]["originRequest"]["access"]["audTag"],
            json!(["aud-123"])
        );
        // A comparação enxerga o Access (antes só olhava hostname e serviço).
        let config = json!({ "ingress": rules });
        let current = json!({ "ingress": [{ "hostname": "blog.x.cc", "service": "http://nginx:80" }, { "service": "http_status:404" }] });
        assert_ne!(ingress_of(&config), ingress_of(&current));
        assert_eq!(ingress_of(&config), ingress_of(&config));
    }

    #[test]
    fn politica_do_access_une_emails_dominios_e_grupos() {
        let access = RouteAccess {
            emails: vec!["eu@exemplo.com".into()],
            domains: vec!["exemplo.com".into()],
            groups: vec!["Equipe".into()],
            session: Some("12h".into()),
        };
        let mut groups = BTreeMap::new();
        groups.insert("Equipe".to_owned(), "g-1".to_owned());
        let include = access_include(&access, &groups).unwrap();
        assert_eq!(
            include,
            vec![
                json!({ "email": { "email": "eu@exemplo.com" } }),
                json!({ "email_domain": { "domain": "exemplo.com" } }),
                json!({ "group": { "id": "g-1" } }),
            ]
        );
        let body = access_app_body("blog.exemplo.com", &access, &include);
        assert_eq!(body["name"], "srv-local · blog.exemplo.com");
        assert_eq!(body["domain"], "blog.exemplo.com");
        assert_eq!(body["type"], "self_hosted");
        assert_eq!(body["session_duration"], "12h");
        assert_eq!(body["policies"][0]["decision"], "allow");
        assert_eq!(body["policies"][0]["include"], json!(include));
    }

    #[test]
    fn aplicacao_do_access_igual_nao_e_atualizada() {
        let access = RouteAccess {
            emails: vec!["eu@exemplo.com".into()],
            ..RouteAccess::default()
        };
        let include = access_include(&access, &BTreeMap::new()).unwrap();
        let body = access_app_body("blog.exemplo.com", &access, &include);
        let app: AccessApp = serde_json::from_value(json!({
            "id": "app-1",
            "aud": "aud-1",
            "name": "srv-local · blog.exemplo.com",
            "domain": "blog.exemplo.com",
            "session_duration": "24h",
            "policies": [{ "id": "p-1", "decision": "allow", "name": "Permitir blog.exemplo.com",
                           "include": [{ "email": { "email": "eu@exemplo.com" } }] }]
        }))
        .unwrap();
        assert!(access_app_matches(&app, &body));
        let mut changed = app.clone();
        changed.session_duration = "1h".into();
        assert!(!access_app_matches(&changed, &body));
        let mut other_rule = app.clone();
        other_rule.policies[0]["include"] = json!([{ "email": { "email": "outro@exemplo.com" } }]);
        assert!(!access_app_matches(&other_rule, &body));
    }

    #[test]
    fn time_sai_do_auth_domain() {
        assert_eq!(
            team_name("time.cloudflareaccess.com").as_deref(),
            Some("time")
        );
        assert_eq!(team_name(""), None);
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
        assert_eq!(zone_candidates("exemplo.com"), vec!["exemplo.com"]);
        assert_eq!(
            zone_candidates("srv.exemplo.com"),
            vec!["srv.exemplo.com", "exemplo.com"]
        );
    }

    fn zone(name: &str, status: &str) -> Zone {
        Zone {
            id: format!("id-{name}"),
            name: name.into(),
            status: status.into(),
            account: Account { id: "conta".into() },
        }
    }

    #[test]
    fn zona_le_a_resposta_da_api() {
        let z: Zone = serde_json::from_value(json!({
            "id": "z1", "name": "exemplo.com", "status": "pending",
            "account": { "id": "a1", "name": "Minha conta" },
            "name_servers": ["x.ns.cloudflare.com"]
        }))
        .unwrap();
        assert_eq!(z.account.id, "a1");
        assert!(!z.is_active());
        assert!(zone("exemplo.com", "active").is_active());
    }

    #[test]
    fn zona_que_cobre_o_dominio() {
        let zones = vec![
            zone("exemplo.com", "active"),
            zone("srv.exemplo.com", "active"),
            zone("outro.net", "active"),
        ];
        assert_eq!(zone_for("exemplo.com", &zones).unwrap().name, "exemplo.com");
        assert_eq!(
            zone_for("a.exemplo.com", &zones).unwrap().name,
            "exemplo.com"
        );
        assert_eq!(
            zone_for("x.srv.exemplo.com", &zones).unwrap().name,
            "srv.exemplo.com"
        );
        assert_eq!(zone_for("Outro.NET", &zones).unwrap().name, "outro.net");
        assert!(zone_for("xexemplo.com", &zones).is_none());
        assert!(zone_for("terceiro.org", &zones).is_none());
    }

    #[test]
    fn nenhuma_zona_explica_a_permissao() {
        assert_eq!(choose_zone(None, &[]), ZoneChoice::NoZones);
        assert_eq!(choose_zone(Some("exemplo.com"), &[]), ZoneChoice::NoZones);
        assert!(NO_ZONES_HELP.contains("Zona → Zona → Ler"));
    }

    #[test]
    fn uma_zona_escolhe_sozinha() {
        let zones = vec![zone("exemplo.com", "active")];
        assert_eq!(
            choose_zone(None, &zones),
            ZoneChoice::Pick("exemplo.com".into())
        );
        // O domínio antigo não está no token: a única zona assume.
        assert_eq!(
            choose_zone(Some("velho.net"), &zones),
            ZoneChoice::Pick("exemplo.com".into())
        );
        // Subdomínio da zona já escolhido: fica.
        assert_eq!(
            choose_zone(Some("srv.exemplo.com"), &zones),
            ZoneChoice::Keep("srv.exemplo.com".into())
        );
    }

    #[test]
    fn varias_zonas_o_usuario_escolhe() {
        let zones = vec![zone("exemplo.com", "active"), zone("outro.net", "pending")];
        assert_eq!(choose_zone(None, &zones), ZoneChoice::Choose);
        assert_eq!(choose_zone(Some("velho.org"), &zones), ZoneChoice::Choose);
        assert_eq!(
            choose_zone(Some("outro.net"), &zones),
            ZoneChoice::Keep("outro.net".into())
        );
    }

    #[test]
    fn trocar_de_dominio_na_mesma_zona_apaga_os_antigos() {
        // exemplo.com → srv.exemplo.com: a zona é a mesma, o plan_dns já limpa.
        let records = vec![
            rec("1", "blog.exemplo.com", "CNAME", T, true),
            rec("2", "www.exemplo.com", "CNAME", "x.vercel.app", false),
        ];
        let actions = plan_dns(&hosts(&["blog.srv.exemplo.com"]), &records, T);
        assert_eq!(
            actions,
            vec![
                DnsAction::Create("blog.srv.exemplo.com".into()),
                DnsAction::Delete {
                    id: "1".into(),
                    name: "blog.exemplo.com".into()
                },
            ]
        );
    }

    #[test]
    fn limpeza_do_dominio_antigo_so_apaga_o_que_e_dele() {
        let records = vec![
            rec("1", "blog.velho.net", "CNAME", T, true),
            rec("2", "velho.net", "CNAME", T, true),
            rec("3", "site.velho.net", "A", "1.2.3.4", false),
            rec("4", "api.outro-velho.net", "CNAME", T, true),
            rec("5", "fica.velho.net", "CNAME", T, true),
            rec("6", "xvelho.net", "CNAME", T, true),
        ];
        let actions = plan_cleanup(&records, "Velho.net", &hosts(&["FICA.velho.net"]));
        assert_eq!(
            actions,
            vec![
                DnsAction::Delete {
                    id: "1".into(),
                    name: "blog.velho.net".into()
                },
                DnsAction::Delete {
                    id: "2".into(),
                    name: "velho.net".into()
                },
            ]
        );
    }
}
