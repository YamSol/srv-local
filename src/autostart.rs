//! Subir com o Windows: valor `srv-local` em
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! O registro aponta para `srv-local.exe --background`, que abre só o ícone na
//! bandeja e roda o boot. Ligar o autostart também apaga o atalho antigo
//! `srv-local.lnk` da pasta Inicializar, que rodava o `scripts/start.ps1`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Nome do valor no registro.
pub const VALUE_NAME: &str = "srv-local";
/// Argumento que faz o app abrir só na bandeja e rodar o boot.
pub const BACKGROUND_ARG: &str = "--background";

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Linha de comando gravada no registro para `exe`.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\" {BACKGROUND_ARG}", exe.display())
}

/// O `srv-local.exe` ao lado do executável atual (vale para o `srvctl.exe`).
pub fn app_exe() -> Result<PathBuf> {
    let current = std::env::current_exe().context("caminho do executável atual")?;
    let exe = current.with_file_name(if cfg!(windows) {
        "srv-local.exe"
    } else {
        "srv-local"
    });
    anyhow::ensure!(exe.is_file(), "não achei {}", exe.display());
    Ok(exe)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Desligado.
    Off,
    /// Ligado apontando para este executável.
    On,
    /// Ligado, mas para outro caminho (outra cópia ou versão antiga).
    Elsewhere(String),
}

/// Atalho antigo na pasta Inicializar.
pub fn legacy_shortcut() -> Option<PathBuf> {
    let path = dirs::config_dir()?
        .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        .join("srv-local.lnk");
    path.is_file().then_some(path)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

    fn run_key(flags: u32) -> Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, flags)
            .context("abrindo a chave Run do registro")
    }

    pub fn state(exe: &Path) -> Result<State> {
        match run_key(KEY_READ)?.get_value::<String, _>(VALUE_NAME) {
            Ok(cmd) if cmd.eq_ignore_ascii_case(&command_for(exe)) => Ok(State::On),
            Ok(cmd) => Ok(State::Elsewhere(cmd)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::Off),
            Err(e) => Err(e).context("lendo o registro"),
        }
    }

    pub fn enable(exe: &Path) -> Result<()> {
        run_key(KEY_SET_VALUE)?
            .set_value(VALUE_NAME, &command_for(exe))
            .context("gravando no registro")?;
        if let Some(lnk) = legacy_shortcut() {
            std::fs::remove_file(&lnk)
                .with_context(|| format!("apagando o atalho antigo {}", lnk.display()))?;
        }
        Ok(())
    }

    pub fn disable() -> Result<()> {
        match run_key(KEY_SET_VALUE)?.delete_value(VALUE_NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).context("apagando do registro")
            }
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn state(_exe: &Path) -> Result<State> {
        Ok(State::Off)
    }

    pub fn enable(_exe: &Path) -> Result<()> {
        anyhow::bail!("autostart só existe no Windows")
    }

    pub fn disable() -> Result<()> {
        Ok(())
    }
}

pub use imp::{disable, enable, state};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comando_entre_aspas_com_flag() {
        let cmd = command_for(Path::new(r"C:\Program Files\srv-local\srv-local.exe"));
        assert_eq!(
            cmd,
            r#""C:\Program Files\srv-local\srv-local.exe" --background"#
        );
    }
}
