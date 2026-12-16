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
    fn ida_e_volta_pelo_disco() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let m = Manifest {
            description: "x".into(),
            route: Some(Route {
                subdomain: "blog".into(),
                upstream: "blog-web:80".into(),
                max_body: None,
            }),
            ..Manifest::default()
        };
        m.save(&path).unwrap();
        assert_eq!(Manifest::load(&path).unwrap(), m);
    }
}
