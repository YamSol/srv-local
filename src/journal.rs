//! Log em arquivo: `%LOCALAPPDATA%\srv-local\srv-local.log`.
//!
//! Tudo que o app faz (boot, subir, parar, criar…) fica registrado com data e
//! hora, porque no login não há console para olhar. Acima de 2 MiB o arquivo
//! vira `srv-local.log.1` e começa de novo.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Result;

use crate::config;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

pub fn path() -> Result<PathBuf> {
    Ok(config::data_dir()?.join("srv-local.log"))
}

/// Acrescenta uma linha com data e hora. Falhas de escrita são ignoradas:
/// o log nunca derruba uma operação.
pub fn write(line: &str) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(path) = path() else { return };
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(file, "{now}  {line}");
    }
}
