//! Núcleo do srv-local: tudo que o app de bandeja e o `srvctl` compartilham.
//!
//! - [`autostart`]: subir com o Windows (registro);
//! - [`config`]: onde ficam as instâncias e os arquivos do app;
//! - [`root`]: a pasta de instâncias do usuário: padrão, modelo e migração;
//! - [`manifest`]: o `srv.toml` de cada instância;
//! - [`instance`]: descoberta das instâncias em disco;
//! - [`gateway`]: sites do nginx gerados a partir das rotas;
//! - [`hooks`]: comandos antes/depois das ações de cada instância;
//! - [`cloudflare`]: túnel, rotas, DNS e Access pela API da Cloudflare;
//! - [`docker`]: chamadas ao `docker` e ao `docker compose`;
//! - [`scaffold`]: criação e arquivamento de instâncias;
//! - [`manager`]: as operações que o app e o `srvctl` oferecem;
//! - [`secret`]: segredos no Gerenciador de Credenciais do Windows;
//! - [`update`]: instalação e atualização do próprio app (Velopack);
//! - [`journal`]: log em arquivo.

pub mod autostart;
pub mod cloudflare;
pub mod config;
pub mod docker;
pub mod gateway;
pub mod hooks;
pub mod instance;
pub mod journal;
pub mod manager;
pub mod manifest;
pub mod root;
pub mod scaffold;
pub mod secret;
pub mod update;

/// Versão do pacote, igual à do `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
