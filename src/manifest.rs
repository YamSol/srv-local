//! O `srv.toml` de cada instância: o que o app precisa saber além do `compose.yaml`.
//!
//! ```toml
//! description = "API do OpenLift + Postgres"
//! enabled = true      # sobe no boot e ganha rota no gateway
//! order = 10          # ordem de subida (menor primeiro)
//!
//! [route]             # opcional: publica a instância num subdomínio
//! subdomain = "openlift"
//! upstream = "openlift-api:8000"
//! max_body = "10m"
//! ```
//!
//! O gateway tem `kind = "gateway"` e, opcionalmente, `[gateway]` com
//! `tunnel = "srv"` e `origin = "http://nginx:80"` (os padrões). O domínio não
//! fica aqui: é escolhido pelo usuário e guardado no `config.toml` (veja
//! [`crate::config`]). Um `domain` antigo neste arquivo ainda é lido e migrado.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Nome do arquivo de manifesto dentro da pasta da instância.
pub const FILE_NAME: &str = "srv.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Uma linha dizendo o que a instância é.
    #[serde(default)]
    pub description: String,

    /// O que a instância é para o app.
    #[serde(default)]
    pub kind: Kind,

    /// Ligada: sobe no boot e, se tiver rota, aparece no gateway.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Ordem de subida; o gateway sempre sobe antes de qualquer app.
    #[serde(default = "default_order")]
    pub order: i32,

    /// Publicação num subdomínio, via nginx do gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,

    /// Comandos rodados antes/depois das ações da instância.
    #[serde(default, skip_serializing_if = "Hooks::is_empty")]
    pub hooks: Hooks,

    /// Só no gateway: túnel e origem (tudo com padrão).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<GatewaySettings>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Um projeto qualquer em Docker Compose.
    #[default]
    App,
    /// A entrada compartilhada (cloudflared + nginx); cria a rede `srv-local`.
    Gateway,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Subdomínio do domínio do gateway, por exemplo `openlift`.
    pub subdomain: String,
    /// `host:porta` do serviço na rede `srv-local` (o alias do compose).
    pub upstream: String,
    /// Tamanho máximo do corpo da requisição, no formato do nginx.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_body: Option<String>,
    /// Cloudflare Access: login antes de chegar na instância.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<RouteAccess>,
}

/// Quem entra na instância pelo Cloudflare Access.
///
/// Qualquer um dos filtros (`emails`, `domains`, `groups`) basta: as regras
/// são unidas com OU, como na política da Cloudflare.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteAccess {
    /// E-mails completos, como `eu@exemplo.com`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emails: Vec<String>,
    /// Domínios de e-mail inteiros, como `exemplo.com`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<String>,
    /// Nomes de grupos de Access já cadastrados na conta.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// Duração da sessão no formato da Cloudflare (`24h`, `2h45m`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl RouteAccess {
    pub fn is_empty(&self) -> bool {
        self.emails.is_empty() && self.domains.is_empty() && self.groups.is_empty()
    }

    pub fn session_duration(&self) -> &str {
        self.session
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("24h")
    }
}

// ---------------------------------------------------------------- hooks

/// Momento de uma ação em que o hook roda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    BeforeUp,
    AfterUp,
    BeforeDown,
    AfterDown,
    BeforeRestart,
    AfterRestart,
    BeforeUpdate,
    AfterUpdate,
    BeforeEnable,
    AfterEnable,
    BeforeDisable,
    AfterDisable,
    BeforeBoot,
    AfterBoot,
}

impl HookEvent {
    pub const ALL: [HookEvent; 14] = [
        HookEvent::BeforeUp,
        HookEvent::AfterUp,
        HookEvent::BeforeDown,
        HookEvent::AfterDown,
        HookEvent::BeforeRestart,
        HookEvent::AfterRestart,
        HookEvent::BeforeUpdate,
        HookEvent::AfterUpdate,
        HookEvent::BeforeEnable,
        HookEvent::AfterEnable,
        HookEvent::BeforeDisable,
        HookEvent::AfterDisable,
        HookEvent::BeforeBoot,
        HookEvent::AfterBoot,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HookEvent::BeforeUp => "before_up",
            HookEvent::AfterUp => "after_up",
            HookEvent::BeforeDown => "before_down",
            HookEvent::AfterDown => "after_down",
            HookEvent::BeforeRestart => "before_restart",
            HookEvent::AfterRestart => "after_restart",
            HookEvent::BeforeUpdate => "before_update",
            HookEvent::AfterUpdate => "after_update",
            HookEvent::BeforeEnable => "before_enable",
            HookEvent::AfterEnable => "after_enable",
            HookEvent::BeforeDisable => "before_disable",
            HookEvent::AfterDisable => "after_disable",
            HookEvent::BeforeBoot => "before_boot",
            HookEvent::AfterBoot => "after_boot",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// `[hooks]` do `srv.toml`: listas de comandos por evento.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hooks {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_up: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_up: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_down: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_down: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_restart: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_restart: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_update: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_update: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_enable: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_enable: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_disable: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_disable: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_boot: Vec<Hook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_boot: Vec<Hook>,
}

impl Hooks {
    pub fn list(&self, event: HookEvent) -> &[Hook] {
        match event {
            HookEvent::BeforeUp => &self.before_up,
            HookEvent::AfterUp => &self.after_up,
            HookEvent::BeforeDown => &self.before_down,
            HookEvent::AfterDown => &self.after_down,
            HookEvent::BeforeRestart => &self.before_restart,
            HookEvent::AfterRestart => &self.after_restart,
            HookEvent::BeforeUpdate => &self.before_update,
            HookEvent::AfterUpdate => &self.after_update,
            HookEvent::BeforeEnable => &self.before_enable,
            HookEvent::AfterEnable => &self.after_enable,
            HookEvent::BeforeDisable => &self.before_disable,
            HookEvent::AfterDisable => &self.after_disable,
            HookEvent::BeforeBoot => &self.before_boot,
            HookEvent::AfterBoot => &self.after_boot,
        }
    }

    pub fn is_empty(&self) -> bool {
        HookEvent::ALL.iter().all(|e| self.list(*e).is_empty())
    }

    /// Todos os hooks configurados, em ordem de evento.
    pub fn entries(&self) -> impl Iterator<Item = (HookEvent, &Hook)> + '_ {
        HookEvent::ALL
            .into_iter()
            .flat_map(move |event| self.list(event).iter().map(move |hook| (event, hook)))
    }
}

/// Um comando de hook: string simples ou tabela com `run`, `cwd` e `timeout_secs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Hook {
    Command(String),
    Detailed(HookDetail),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookDetail {
    /// Linha de comando para o PowerShell (ou `sh` fora do Windows).
    pub run: String,
    /// Pasta onde o comando roda; relativa à pasta da instância. Padrão: a própria.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Tempo máximo em segundos; padrão 120.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
}

/// Tempo máximo padrão de um comando de hook.
pub const DEFAULT_HOOK_TIMEOUT_SECS: u64 = 120;

impl Hook {
    pub fn command(&self) -> &str {
        match self {
            Hook::Command(cmd) => cmd,
            Hook::Detailed(detail) => &detail.run,
        }
    }

    pub fn cwd(&self) -> Option<&str> {
        match self {
            Hook::Command(_) => None,
            Hook::Detailed(detail) => detail.cwd.as_deref(),
        }
    }

    pub fn timeout(&self) -> Duration {
        let secs = match self {
            Hook::Command(_) => DEFAULT_HOOK_TIMEOUT_SECS,
            Hook::Detailed(detail) => detail.timeout_secs.unwrap_or(DEFAULT_HOOK_TIMEOUT_SECS),
        };
        Duration::from_secs(secs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewaySettings {
    /// Legado: domínio-base gravado no repositório. Hoje o domínio vem do
    /// `config.toml`; este campo só é lido para migrar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Nome do túnel da Cloudflare (criado pela API se não existir).
    #[serde(default = "default_tunnel")]
    pub tunnel: String,
    /// Para onde o túnel manda os pedidos: o nginx do gateway.
    #[serde(default = "default_origin")]
    pub origin: String,
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            domain: None,
            tunnel: default_tunnel(),
            origin: default_origin(),
        }
    }
}

fn default_tunnel() -> String {
    "srv".to_owned()
}

fn default_origin() -> String {
    "http://nginx:80".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_order() -> i32 {
    100
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            description: String::new(),
            kind: Kind::App,
            enabled: true,
            order: default_order(),
            route: None,
            hooks: Hooks::default(),
            gateway: None,
        }
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Self = toml::from_str(text)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("lendo {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("em {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text).with_context(|| format!("gravando {}", path.display()))
    }

    /// Túnel e origem do gateway; `[gateway]` ausente vale os padrões.
    pub fn gateway_settings(&self) -> Option<GatewaySettings> {
        match self.kind {
            Kind::Gateway => Some(self.gateway.clone().unwrap_or_default()),
            Kind::App => None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(route) = &self.route {
            if !is_valid_label(&route.subdomain) {
                bail!(
                    "subdomínio inválido {:?}: use letras minúsculas, dígitos e hífen",
                    route.subdomain
                );
            }
            if !is_valid_upstream(&route.upstream) {
                bail!("upstream inválido {:?}: use host:porta", route.upstream);
            }
            if let Some(max_body) = &route.max_body
                && !is_valid_size(max_body)
            {
                bail!("max_body inválido {max_body:?}: use algo como 10m ou 512k");
            }
            if let Some(access) = &route.access {
                access.validate()?;
            }
        }
        for (event, hook) in self.hooks.entries() {
            if hook.command().trim().is_empty() {
                bail!("hook {} com comando vazio", event.name());
            }
            if let Some(cwd) = hook.cwd()
                && cwd.trim().is_empty()
            {
                bail!("hook {} com cwd vazio", event.name());
            }
            if let Hook::Detailed(detail) = hook
                && detail.timeout_secs == Some(0)
            {
                bail!("hook {} com timeout_secs = 0", event.name());
            }
        }
        match (self.kind, &self.gateway) {
            (Kind::App, Some(_)) => bail!("[gateway] só vale com kind = \"gateway\""),
            (Kind::Gateway, Some(g))
                if g.domain.as_deref().is_some_and(|d| !is_valid_domain(d)) =>
            {
                bail!(
                    "domínio inválido {:?}",
                    g.domain.as_deref().unwrap_or_default()
                )
            }
            (Kind::Gateway, Some(g)) if g.tunnel.trim().is_empty() => {
                bail!("[gateway] tunnel vazio")
            }
            _ => Ok(()),
        }
    }
}

impl RouteAccess {
    pub fn validate(&self) -> Result<()> {
        if self.is_empty() {
            bail!("[route.access] precisa de pelo menos um e-mail, domínio ou grupo");
        }
        for email in &self.emails {
            if !is_valid_email(email) {
                bail!("e-mail inválido em [route.access] {email:?}");
            }
        }
        for domain in &self.domains {
            if !is_valid_domain(domain) {
                bail!("domínio inválido em [route.access] {domain:?}: use algo como exemplo.com");
            }
        }
        for group in &self.groups {
            if group.trim().is_empty() {
                bail!("grupo vazio em [route.access]");
            }
        }
        if let Some(session) = &self.session
            && !is_valid_duration(session)
        {
            bail!("session inválida {session:?}: use algo como 24h ou 2h45m");
        }
        Ok(())
    }
}

fn is_valid_email(s: &str) -> bool {
    let Some((user, domain)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && !user.contains(char::is_whitespace)
        && !domain.contains('@')
        && is_valid_domain(domain)
}

/// Duração no formato da Cloudflare Access: `30m`, `24h`, `2h45m`, `300ms`.
fn is_valid_duration(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut parts = 0;
    while i < bytes.len() {
        let digits = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits {
            return false;
        }
        if s[i..].starts_with("ms") {
            i += 2;
        } else if i < bytes.len() && matches!(bytes[i], b's' | b'm' | b'h') {
            i += 1;
        } else {
            return false;
        }
        parts += 1;
    }
    parts > 0
}

/// Rótulo de DNS (e nome de instância): minúsculas, dígitos e hífen, sem hífen nas pontas.
pub fn is_valid_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// Nome de domínio com ao menos dois rótulos válidos, como `exemplo.com`.
pub fn is_valid_domain(s: &str) -> bool {
    s.len() <= 253 && s.contains('.') && s.split('.').all(is_valid_label)
}

fn is_valid_upstream(s: &str) -> bool {
    let Some((host, port)) = s.rsplit_once(':') else {
        return false;
    };
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    host_ok && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn is_valid_size(s: &str) -> bool {
    let digits = s.trim_end_matches(['k', 'K', 'm', 'M', 'g', 'G']);
    !digits.is_empty() && digits.len() + 1 >= s.len() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifesto_minimo_usa_padroes() {
        let m = Manifest::parse("").unwrap();
        assert_eq!(m, Manifest::default());
        assert!(m.enabled);
        assert_eq!(m.kind, Kind::App);
    }

    #[test]
    fn manifesto_com_rota() {
        let m = Manifest::parse(
            r#"
            description = "API"
            enabled = false
            order = 10
            [route]
            subdomain = "openlift"
            upstream = "openlift-api:8000"
            max_body = "10m"
            "#,
        )
        .unwrap();
        let route = m.route.unwrap();
        assert_eq!(route.subdomain, "openlift");
        assert_eq!(route.max_body.as_deref(), Some("10m"));
        assert!(!m.enabled);
    }

    #[test]
    fn rejeita_campos_desconhecidos() {
        assert!(Manifest::parse("enable = true").is_err());
    }

    #[test]
    fn gateway_sem_dominio_usa_padroes() {
        let m = Manifest::parse("kind = \"gateway\"").unwrap();
        let gw = m.gateway_settings().unwrap();
        assert_eq!(gw.domain, None);
        assert_eq!(gw.tunnel, "srv");
        assert_eq!(gw.origin, "http://nginx:80");
        assert_eq!(Manifest::default().gateway_settings(), None);
    }

    #[test]
    fn gateway_ainda_le_dominio_legado() {
        let m = Manifest::parse("kind = \"gateway\"\n[gateway]\ndomain = \"exemplo.com\"").unwrap();
        assert_eq!(
            m.gateway_settings().unwrap().domain.as_deref(),
            Some("exemplo.com")
        );
        assert!(Manifest::parse("kind = \"gateway\"\n[gateway]\ndomain = \"Exemplo\"").is_err());
    }

    #[test]
    fn valida_dominio() {
        assert!(is_valid_domain("exemplo.com"));
        assert!(is_valid_domain("srv.exemplo.com.br"));
        assert!(!is_valid_domain("exemplo"));
        assert!(!is_valid_domain("exemplo..com"));
        assert!(!is_valid_domain("-x.com"));
    }

    #[test]
    fn valida_rota() {
        for bad in [
            "subdomain = \"Open\"\nupstream = \"a:1\"",
            "subdomain = \"ok\"\nupstream = \"semporta\"",
            "subdomain = \"ok\"\nupstream = \"a:0\"",
            "subdomain = \"ok\"\nupstream = \"a:1\"\nmax_body = \"10mb\"",
            "subdomain = \"-x\"\nupstream = \"a:1\"",
        ] {
            assert!(
                Manifest::parse(&format!("[route]\n{bad}")).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn le_access_e_hooks() {
        let m = Manifest::parse(
            r#"
            [route]
            subdomain = "blog"
            upstream = "blog-web:80"
            [route.access]
            emails = ["eu@exemplo.com"]
            domains = ["exemplo.com"]
            groups = ["Equipe"]
            session = "24h"

            [hooks]
            before_up = ["git -C . pull --ff-only", { run = "build.ps1", cwd = "scripts", timeout_secs = 240 }]
            after_boot = ["notify"]
            "#,
        )
        .unwrap();
        let access = m.route.as_ref().unwrap().access.as_ref().unwrap();
        assert_eq!(access.emails, ["eu@exemplo.com"]);
        assert_eq!(access.session_duration(), "24h");
        let hooks: Vec<_> = m.hooks.entries().collect();
        assert_eq!(hooks.len(), 3);
        assert_eq!(hooks[0].1.command(), "git -C . pull --ff-only");
        assert_eq!(hooks[1].1.cwd(), Some("scripts"));
        assert_eq!(hooks[1].1.timeout().as_secs(), 240);
        assert_eq!(hooks[2].0, HookEvent::AfterBoot);
    }

    #[test]
    fn rejeita_access_e_hooks_invalidos() {
        for bad in [
            "[route]\nsubdomain = \"a\"\nupstream = \"a:1\"\n[route.access]\n",
            "[route]\nsubdomain = \"a\"\nupstream = \"a:1\"\n[route.access]\nemails = [\"sem-arroba\"]",
            "[route]\nsubdomain = \"a\"\nupstream = \"a:1\"\n[route.access]\nemails = [\"a@b.com\"]\nsession = \"24 horas\"",
            "[hooks]\nbefore_up = [\"\"]",
            "[hooks]\nbefore_up = [{ run = \"x\", timeout_secs = 0 }]",
            "[hooks]\nantes = [\"x\"]",
        ] {
            assert!(Manifest::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ida_e_volta_pelo_disco() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let m = Manifest {
            description: "x".into(),
            route: Some(Route {
                subdomain: "blog".into(),
                upstream: "blog-web:80".into(),
                max_body: None,
                access: Some(RouteAccess {
                    emails: vec!["eu@exemplo.com".into()],
                    domains: vec!["exemplo.com".into()],
                    groups: vec!["Equipe".into()],
                    session: Some("24h".into()),
                }),
            }),
            hooks: Hooks {
                before_up: vec![
                    Hook::Command("git pull --ff-only".into()),
                    Hook::Detailed(HookDetail {
                        run: "pwsh -File build.ps1".into(),
                        cwd: Some("scripts".into()),
                        timeout_secs: Some(300),
                    }),
                ],
                ..Hooks::default()
            },
            ..Manifest::default()
        };
        m.save(&path).unwrap();
        assert_eq!(Manifest::load(&path).unwrap(), m);
    }
}
