//! Hooks: comandos do `[hooks]` do `srv.toml` rodados antes/depois das ações.
//!
//! Cada comando roda no PowerShell (ou `sh` fora do Windows), sem janela de
//! console, com a pasta da instância (ou o `cwd` do hook) como diretório atual.
//! A saída vai para o mesmo `sink` da ação — console do painel, terminal do
//! `srvctl` e `srv-local.log`. Estouro de tempo mata o processo e falha o hook.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::docker::{self, Sink};
use crate::instance::Instance;
use crate::manifest::{Hook, HookEvent};

/// Roda todos os hooks de `event` na instância, na ordem do `srv.toml`.
/// Para no primeiro que falhar.
pub fn run_event(instance: &Instance, event: HookEvent, sink: Sink) -> Result<()> {
    for (index, hook) in instance.manifest.hooks.list(event).iter().enumerate() {
        run_hook(instance, event, index, hook, sink)?;
    }
    Ok(())
}

fn run_hook(
    instance: &Instance,
    event: HookEvent,
    index: usize,
    hook: &Hook,
    sink: Sink,
) -> Result<()> {
    let command = hook.command().trim();
    let cwd = resolve_cwd(&instance.dir, hook.cwd())?;
    let timeout = hook.timeout();
    sink(&format!(
        "» hook {}.{} · {}",
        event.name(),
        index + 1,
        command
    ));

    let mut cmd = shell(command);
    cmd.current_dir(&cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    docker::hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("executando hook {}: {command}", event.name()))?;

    let (tx, rx) = channel::<String>();
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|pipe| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
    })
    .collect();
    drop(tx);

    let deadline = Instant::now() + timeout;
    let mut open = true;
    let mut status = None;
    loop {
        if open {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(line) => sink(&format!("  {line}")),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        } else {
            std::thread::sleep(Duration::from_millis(40));
        }
        if status.is_none() {
            status = child.try_wait()?;
        }
        if status.is_some() && !open {
            break;
        }
        if status.is_none() && Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            for reader in readers {
                drop(reader);
            }
            bail!(
                "hook {} excedeu {}s e foi encerrado: {command}",
                event.name(),
                timeout.as_secs()
            );
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    // Drena o que ainda estiver no canal depois que os leitores fecharam.
    while let Ok(line) = rx.try_recv() {
        sink(&format!("  {line}"));
    }
    let status = status.context("hook terminou sem status")?;
    if !status.success() {
        bail!("hook {} falhou ({status}): {command}", event.name());
    }
    Ok(())
}

/// Pasta onde o hook roda: a da instância, ou o `cwd` (relativo a ela).
fn resolve_cwd(instance_dir: &Path, cwd: Option<&str>) -> Result<PathBuf> {
    let Some(cwd) = cwd.map(str::trim).filter(|c| !c.is_empty()) else {
        return Ok(instance_dir.to_path_buf());
    };
    let path = Path::new(cwd);
    let dir = if path.is_absolute() {
        path.to_path_buf()
    } else {
        instance_dir.join(path)
    };
    if !dir.is_dir() {
        bail!("cwd do hook não existe: {}", dir.display());
    }
    Ok(dir)
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        command,
    ]);
    cmd
}

#[cfg(not(windows))]
fn shell(command: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", command]);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;

    fn instance(dir: &Path, hooks: &str) -> Instance {
        let path = dir.join("app");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("compose.yaml"), "services: {}\n").unwrap();
        std::fs::write(path.join("srv.toml"), hooks).unwrap();
        let manifest = Manifest::load(&path.join("srv.toml")).unwrap();
        Instance {
            name: "app".into(),
            dir: path,
            manifest,
        }
    }

    fn ok_cmd(text: &str) -> &'static str {
        if cfg!(windows) {
            match text {
                "um" => "Write-Output um",
                "falha" => "Write-Output saindo; exit 3",
                "travado" => "Start-Sleep -Seconds 5",
                _ => "Write-Output ok",
            }
        } else {
            match text {
                "um" => "echo um",
                "falha" => "echo saindo; exit 3",
                "travado" => "sleep 5",
                _ => "echo ok",
            }
        }
    }

    #[test]
    fn roda_e_manda_saida_para_o_sink() {
        let dir = tempfile::tempdir().unwrap();
        let hooks = format!("[hooks]\nbefore_up = [\"{}\"]\n", ok_cmd("um"));
        let inst = instance(dir.path(), &hooks);
        let mut lines = Vec::new();
        run_event(&inst, HookEvent::BeforeUp, &mut |l| {
            lines.push(l.to_owned())
        })
        .unwrap();
        assert!(
            lines.iter().any(|l| l.contains("hook before_up")),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l.trim() == "um"), "{lines:?}");
    }

    #[test]
    fn falha_interrompe_os_seguintes() {
        let dir = tempfile::tempdir().unwrap();
        let hooks = format!(
            "[hooks]\nbefore_up = [\"{}\", \"{}\"]\n",
            ok_cmd("falha"),
            ok_cmd("um")
        );
        let inst = instance(dir.path(), &hooks);
        let mut lines = Vec::new();
        let err = run_event(&inst, HookEvent::BeforeUp, &mut |l| {
            lines.push(l.to_owned())
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("before_up"), "{err}");
        assert!(!lines.iter().any(|l| l.contains("hook before_up.2")));
    }

    #[test]
    fn cwd_relativo_e_absoluto() {
        let dir = tempfile::tempdir().unwrap();
        let inst = instance(dir.path(), "");
        std::fs::create_dir_all(inst.dir.join("sub")).unwrap();
        assert_eq!(resolve_cwd(&inst.dir, None).unwrap(), inst.dir);
        assert_eq!(
            resolve_cwd(&inst.dir, Some("sub")).unwrap(),
            inst.dir.join("sub")
        );
        assert!(resolve_cwd(&inst.dir, Some("nao-existe")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn estouro_de_tempo_mata_o_processo() {
        let dir = tempfile::tempdir().unwrap();
        let hooks = format!(
            "[hooks]\nbefore_up = [{{ run = \"{}\", timeout_secs = 1 }}]\n",
            ok_cmd("travado")
        );
        let inst = instance(dir.path(), &hooks);
        let start = Instant::now();
        let err = run_event(&inst, HookEvent::BeforeUp, &mut |_| {})
            .unwrap_err()
            .to_string();
        assert!(err.contains("excedeu"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
