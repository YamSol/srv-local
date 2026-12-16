//! Conversa com o Docker pela linha de comando (`docker`, `docker compose`).
//!
//! Usar o CLI em vez da API mantém o comportamento idêntico ao que se fazia à
//! mão e respeita `.env`, `pull_policy`, `depends_on` etc. do Compose. No
//! Windows os processos sobem sem janela de console.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// Recebe cada linha de saída de um comando longo.
pub type Sink<'a> = &'a mut dyn FnMut(&str);

/// Um `Command` do `docker` que não abre console no Windows.
pub fn docker() -> Command {
    let mut cmd = Command::new("docker");
    hide_console(&mut cmd);
    cmd
}

#[cfg(windows)]
pub fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console(_cmd: &mut Command) {}

/// Roda e devolve a saída padrão; erro com o stderr se o comando falhar.
pub fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("executando {}", describe(cmd)))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("{} falhou: {}", describe(cmd), stderr.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Roda mandando stdout e stderr, linha a linha, para `sink`.
pub fn stream(cmd: &mut Command, sink: Sink) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("executando {}", describe(cmd)))?;

    // stderr numa thread, stdout aqui; as linhas se juntam num canal.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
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
    for line in rx {
        sink(&line);
    }
    for reader in readers {
        let _ = reader.join();
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("{} terminou com {status}", describe(cmd));
    }
    Ok(())
}

fn describe(cmd: &Command) -> String {
    std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

/// O daemon responde?
pub fn engine_ready() -> bool {
    docker()
        .args(["info", "--format", "{{.ServerVersion}}"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Caminho padrão do Docker Desktop.
pub fn desktop_exe() -> PathBuf {
    let program_files =
        std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    Path::new(&program_files).join(r"Docker\Docker\Docker Desktop.exe")
}

/// Liga o Docker Desktop se preciso e espera o daemon responder.
pub fn ensure_engine(timeout: Duration, sink: Sink) -> Result<()> {
    if engine_ready() {
        return Ok(());
    }
    let exe = desktop_exe();
    sink(&format!("Iniciando o Docker Desktop ({})…", exe.display()));
    Command::new(&exe)
        .spawn()
        .with_context(|| format!("abrindo {}", exe.display()))?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(3));
        if engine_ready() {
            sink("Docker no ar.");
            return Ok(());
        }
    }
    bail!("o Docker não respondeu em {} s", timeout.as_secs())
}

/// Um projeto do Compose (uma instância).
#[derive(Debug, Clone)]
pub struct Compose {
    file: PathBuf,
    env: Vec<(String, String)>,
}

impl Compose {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            env: Vec::new(),
        }
    }

    /// Variável de ambiente para o `docker compose`; vale mais que o `.env`.
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// `docker compose -f <arquivo> <args…>`.
    pub fn cmd<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let mut cmd = docker();
        cmd.arg("compose").arg("-f").arg(&self.file).args(args);
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = self.file.parent() {
            cmd.current_dir(dir);
        }
        cmd
    }

    /// Sobe em segundo plano. `--pull missing`: no boot a rede pode não estar
    /// pronta; atualizar imagem é o [`Compose::pull`].
    pub fn up(&self, sink: Sink) -> Result<()> {
        stream(
            &mut self.cmd(["up", "-d", "--remove-orphans", "--pull", "missing"]),
            sink,
        )
    }

    /// Para e remove os containers. Volumes ficam.
    pub fn down(&self, sink: Sink) -> Result<()> {
        stream(&mut self.cmd(["down"]), sink)
    }

    pub fn restart(&self, sink: Sink) -> Result<()> {
        stream(&mut self.cmd(["restart"]), sink)
    }

    /// Baixa as imagens mais novas.
    pub fn pull(&self, sink: Sink) -> Result<()> {
        stream(&mut self.cmd(["pull"]), sink)
    }

    /// Últimas `tail` linhas de log de todos os serviços.
    pub fn logs(&self, tail: usize) -> Result<String> {
        output(&mut self.cmd([
            "logs",
            "--no-color",
            "--timestamps",
            "--tail",
            &tail.to_string(),
        ]))
    }

    /// Estado dos containers do projeto, inclusive os parados.
    pub fn ps(&self) -> Result<Vec<Container>> {
        parse_ps(&output(&mut self.cmd(["ps", "-a", "--format", "json"]))?)
    }

    /// Roda um comando num serviço já de pé.
    pub fn exec(&self, service: &str, args: &[&str]) -> Result<String> {
        let mut cmd = self.cmd(["exec", "-T", service]);
        cmd.args(args);
        output(&mut cmd)
    }
}

/// Uma linha do `docker compose ps`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Container {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Service")]
    pub service: String,
    /// `running`, `exited`, `restarting`, `created`, `paused`, `dead`.
    #[serde(rename = "State")]
    pub state: String,
    /// `healthy`, `unhealthy`, `starting` ou vazio.
    #[serde(rename = "Health", default)]
    pub health: String,
    /// Texto livre, como `Up 3 hours (healthy)`.
    #[serde(rename = "Status", default)]
    pub status: String,
}

impl Container {
    pub fn is_running(&self) -> bool {
        self.state == "running"
    }
}

/// Aceita os dois formatos do Compose: um JSON por linha ou um array.
fn parse_ps(text: &str) -> Result<Vec<Container>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.starts_with('[') {
        return Ok(serde_json::from_str(text)?);
    }
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).with_context(|| format!("linha do ps: {l}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = r#"{"Name":"gateway-nginx-1","Service":"nginx","State":"running","Health":"","Status":"Up 2 hours","Extra":1}"#;

    #[test]
    fn ps_um_json_por_linha() {
        let text = format!("{LINE}\n{}\n", LINE.replace("running", "exited"));
        let cs = parse_ps(&text).unwrap();
        assert_eq!(cs.len(), 2);
        assert!(cs[0].is_running());
        assert!(!cs[1].is_running());
        assert_eq!(cs[0].service, "nginx");
    }

    #[test]
    fn ps_em_array_e_vazio() {
        assert_eq!(parse_ps(&format!("[{LINE}]")).unwrap().len(), 1);
        assert!(parse_ps("  \n").unwrap().is_empty());
    }

    #[test]
    fn stream_junta_stdout_e_stderr() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo um & echo dois 1>&2"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo um; echo dois >&2"]);
            c
        };
        let mut lines = Vec::new();
        stream(&mut cmd, &mut |l| lines.push(l.trim().to_owned())).unwrap();
        lines.sort();
        assert_eq!(lines, ["dois", "um"]);
    }
}
