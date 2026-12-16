//! Núcleo do srv-local: tudo que o app de bandeja e o `srvctl` compartilham.

pub mod gateway;
pub mod instance;
pub mod manifest;

/// Versão do pacote, igual à do `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
