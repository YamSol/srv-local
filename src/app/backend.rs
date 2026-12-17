//! O trabalho pesado fora da thread da interface.
//!
//! - uma thread executa as operações (subir, parar, pull…) uma de cada vez,
//!   na ordem em que foram pedidas;
//! - outra pergunta ao Docker o estado das instâncias de tempos em tempos.
//!
//! As duas escrevem num [`Shared`] protegido por mutex e acordam quem estiver
//! desenhando (a janela e o laço da bandeja) pelo [`Waker`].

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use srv_local::cloudflare::Zone;
use srv_local::config::{self, Config};
use srv_local::docker;
use srv_local::instance::Problems;
use srv_local::journal;
use srv_local::manager::{Health, Manager, Status};
use srv_local::scaffold::NewInstance;

use super::icon::Led;

/// Linhas guardadas no console da janela.
const CONSOLE_LINES: usize = 400;

/// Texto secreto: o `Debug` não mostra o valor.
#[derive(Clone)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

#[derive(Debug, Clone)]
pub enum Job {
    Boot,
    Up(String),
    Down(String),
    Restart(String),
    Update(String),
    SetEnabled(String, bool),
    Create(NewInstance),
    Remove {
        name: String,
        volumes: bool,
    },
    Sync,
    Logs(String),
    SetRoot(PathBuf),
    /// Confere e guarda o API token da Cloudflare, depois sincroniza.
    CloudflareLogin(Secret),
    CloudflareLogout,
    /// Consulta se há versão nova do próprio app.
    CheckAppUpdate,
    /// Baixa a versão nova e reinicia o app nela.
    InstallAppUpdate,
    /// Lista as zonas que o token enxerga (só leitura).
    LoadZones,
    /// Escolhe o domínio e sincroniza.
    SetDomain(String),
}

/// Estado da atualização do próprio app.
#[derive(Debug, Clone, Default)]
pub enum AppUpdate {
    /// Ainda não consultou.
    #[default]
    Unknown,
    /// Rodando fora de uma instalação do Setup.
    NotInstalled,
    UpToDate,
    Available {
        version: String,
        info: Box<srv_local::update::UpdateInfo>,
    },
    Failed(String),
}

impl AppUpdate {
    pub fn available(&self) -> Option<&str> {
        match self {
            AppUpdate::Available { version, .. } => Some(version),
            _ => None,
        }
    }
}

/// De quanto em quanto tempo o app procura versão nova.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

impl Job {
    fn title(&self) -> String {
        match self {
            Job::Boot => "boot".into(),
            Job::Up(n) => format!("subir {n}"),
            Job::Down(n) => format!("parar {n}"),
            Job::Restart(n) => format!("reiniciar {n}"),
            Job::Update(n) => format!("atualizar {n}"),
            Job::SetEnabled(n, true) => format!("ligar {n}"),
            Job::SetEnabled(n, false) => format!("desligar {n}"),
            Job::Create(spec) => format!("criar {}", spec.name),
            Job::Remove { name, .. } => format!("remover {name}"),
            Job::Sync => "sincronizar gateway".into(),
            Job::Logs(n) => format!("logs de {n}"),
            Job::SetRoot(_) => "trocar pasta de instâncias".into(),
            Job::CloudflareLogin(_) => "conectar a Cloudflare".into(),
            Job::CloudflareLogout => "desconectar a Cloudflare".into(),
            Job::CheckAppUpdate => "procurar atualização".into(),
            Job::InstallAppUpdate => "atualizar o srv-local".into(),
            Job::LoadZones => "ler zonas da Cloudflare".into(),
            Job::SetDomain(d) => format!("usar o domínio {d}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Step,
    Info,
    Ok,
    Error,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub at: chrono::DateTime<chrono::Local>,
    pub kind: LineKind,
    pub text: String,
}

/// Logs de uma instância, buscados sob demanda.
#[derive(Debug, Clone)]
pub struct Logs {
    pub instance: String,
    pub text: String,
    pub fetched: chrono::DateTime<chrono::Local>,
}

#[derive(Debug, Default)]
pub struct Shared {
    pub root: Option<PathBuf>,
    pub root_error: Option<String>,
    pub engine: Option<bool>,
    pub statuses: Vec<Status>,
    pub problems: Problems,
    pub last_refresh: Option<Instant>,
    /// Operação em andamento e as que esperam na fila.
    pub busy: Option<String>,
    pub queued: usize,
    pub console: VecDeque<Line>,
    pub logs: Option<Logs>,
    /// Nome da última instância criada, para a janela selecionar.
    pub created: Option<String>,
    /// A janela está aberta: o estado é atualizado mais vezes.
    pub window_open: bool,
    /// Há API token da Cloudflare guardado (ou na variável de ambiente).
    pub cloudflare: bool,
    /// Versão nova do próprio app.
    pub app_update: AppUpdate,
    /// Domínio-base em uso; `None` enquanto nenhum foi escolhido.
    pub domain: Option<String>,
    /// Zonas que o token enxerga; `None` enquanto não foram lidas.
    pub zones: Option<Vec<Zone>>,
    /// Erro da última leitura das zonas.
    pub zones_error: Option<String>,
    /// Estado fingido do snapshot: vale mais que o lido do disco e da API.
    pub fake: Option<Fake>,
}

/// Cloudflare e domínio inventados para o snapshot (veja `snapshot.rs`).
#[derive(Debug, Clone, Default)]
pub struct Fake {
    pub cloudflare: Option<bool>,
    /// `Some(None)`: finge que não há domínio.
    pub domain: Option<Option<String>>,
}

impl Shared {
    fn push(&mut self, kind: LineKind, text: impl Into<String>) {
        let text = text.into();
        journal::write(&text);
        if self.console.len() == CONSOLE_LINES {
            self.console.pop_front();
        }
        self.console.push_back(Line {
            at: chrono::Local::now(),
            kind,
            text,
        });
    }

    /// Estado geral para o LED do ícone da bandeja.
    pub fn led(&self) -> Led {
        if self.busy.is_some() {
            return Led::Busy;
        }
        if self.engine != Some(true) {
            return Led::Off;
        }
        let enabled_ok = self
            .statuses
            .iter()
            .filter(|s| s.instance.manifest.enabled)
            .all(|s| matches!(s.health, Health::Up | Health::Starting));
        if enabled_ok && self.problems.is_empty() {
            Led::Ok
        } else {
            Led::Alert
        }
    }

    /// Texto do tooltip da bandeja.
    pub fn summary(&self) -> String {
        if let Some(busy) = &self.busy {
            return format!("srv-local — {busy}…");
        }
        if let Some(version) = self.app_update.available() {
            return format!("srv-local — versão {version} disponível");
        }
        match self.engine {
            Some(true) => {
                let enabled: Vec<_> = self
                    .statuses
                    .iter()
                    .filter(|s| s.instance.manifest.enabled)
                    .collect();
                let up = enabled.iter().filter(|s| s.health == Health::Up).count();
                format!("srv-local — {up}/{} no ar", enabled.len())
            }
            Some(false) => "srv-local — Docker parado".into(),
            None => "srv-local".into(),
        }
    }
}

/// Função que acorda o laço da bandeja.
type TrayWake = Box<dyn Fn() + Send>;

/// Acorda quem desenha: a janela (via egui) e o laço da bandeja.
#[derive(Clone, Default)]
pub struct Waker {
    egui: Arc<Mutex<Option<eframe::egui::Context>>>,
    tray: Arc<Mutex<Option<TrayWake>>>,
}

impl Waker {
    pub fn set_egui(&self, ctx: Option<eframe::egui::Context>) {
        *lock(&self.egui) = ctx;
    }

    pub fn set_tray(&self, wake: impl Fn() + Send + 'static) {
        *lock(&self.tray) = Some(Box::new(wake));
    }

    pub fn wake(&self) {
        if let Some(ctx) = lock(&self.egui).as_ref() {
            ctx.request_repaint();
        }
        if let Some(wake) = lock(&self.tray).as_ref() {
            wake();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct Backend {
    shared: Arc<Mutex<Shared>>,
    jobs: Sender<Job>,
    pub waker: Waker,
}

impl Backend {
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let waker = Waker::default();
        let (jobs, rx) = std::sync::mpsc::channel();
        let backend = Self {
            shared,
            jobs,
            waker,
        };
        backend.load_root();
        let worker = backend.clone();
        std::thread::Builder::new()
            .name("jobs".into())
            .spawn(move || worker.run_jobs(rx))
            .expect("thread de trabalhos");
        let poller = backend.clone();
        std::thread::Builder::new()
            .name("poller".into())
            .spawn(move || poller.poll())
            .expect("thread de estado");
        let updater = backend.clone();
        std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                // Deixa o boot andar antes da primeira consulta.
                std::thread::sleep(Duration::from_secs(60));
                loop {
                    updater.check_app_update();
                    std::thread::sleep(UPDATE_EVERY);
                }
            })
            .expect("thread de atualização");
        backend
    }

    pub fn state(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    pub fn submit(&self, job: Job) {
        self.state().queued += 1;
        let _ = self.jobs.send(job);
        self.waker.wake();
    }

    fn load_root(&self) {
        let resolved = Config::load().and_then(|cfg| config::resolve_root(&cfg));
        let mut s = self.state();
        match resolved {
            Ok((root, _)) => {
                s.root = Some(root);
                s.root_error = None;
            }
            Err(err) => {
                s.root = None;
                s.root_error = Some(format!("{err:#}"));
            }
        }
    }

    fn manager(&self) -> Option<Manager> {
        self.state().root.clone().map(Manager::new)
    }

    /// Pergunta o estado ao Docker agora.
    pub fn refresh(&self) {
        // Relê a pasta de instâncias: `srvctl root` ou `srvctl root migrate`
        // podem tê-la trocado com o app aberto.
        self.load_root();
        let engine = docker::engine_ready();
        let manager = self.manager();
        let result = manager.as_ref().map(|m| m.statuses());
        let domain = manager
            .as_ref()
            .and_then(|m| m.domain().ok().flatten())
            .map(|(d, _)| d);
        let mut cloudflare = srv_local::cloudflare::api_token().is_ok_and(|t| t.is_some());
        let mut s = self.state();
        let mut domain = domain;
        if let Some(fake) = &s.fake {
            cloudflare = fake.cloudflare.unwrap_or(cloudflare);
            if let Some(d) = &fake.domain {
                domain = d.clone();
            }
        }
        if !cloudflare && s.fake.is_none() {
            // O erro fica: explica por que a conexão falhou.
            s.zones = None;
        }
        s.engine = Some(engine);
        s.cloudflare = cloudflare;
        s.domain = domain;
        s.last_refresh = Some(Instant::now());
        match result {
            Some(Ok((statuses, problems))) => {
                s.statuses = statuses;
                s.problems = problems;
            }
            Some(Err(err)) => s.root_error = Some(format!("{err:#}")),
            None => {}
        }
        drop(s);
        self.waker.wake();
    }

    /// Uma linha no console do painel (e no log).
    fn say(&self, text: &str) {
        self.state().push(LineKind::Info, text);
        self.waker.wake();
    }

    /// Consulta as releases e guarda o resultado; falha vira estado, não erro.
    fn check_app_update(&self) -> AppUpdate {
        use srv_local::update::{self, Check};
        let state = match update::check() {
            Ok(Check::NotInstalled) => AppUpdate::NotInstalled,
            Ok(Check::UpToDate { .. }) => AppUpdate::UpToDate,
            Ok(Check::Available { version, info, .. }) => AppUpdate::Available { version, info },
            Err(err) => AppUpdate::Failed(format!("{err:#}")),
        };
        self.state().app_update = state.clone();
        self.waker.wake();
        state
    }

    fn poll(&self) {
        loop {
            self.refresh();
            let fast = self.state().window_open;
            std::thread::sleep(Duration::from_secs(if fast { 4 } else { 20 }));
        }
    }

    fn run_jobs(&self, rx: Receiver<Job>) {
        for job in rx {
            let title = job.title();
            {
                let mut s = self.state();
                s.queued = s.queued.saturating_sub(1);
                s.busy = Some(title.clone());
                s.push(LineKind::Step, format!("» {title}"));
            }
            self.waker.wake();

            let result = self.execute(job);

            {
                let mut s = self.state();
                s.busy = None;
                match result {
                    Ok(()) => s.push(LineKind::Ok, format!("ok · {title}")),
                    Err(err) => s.push(LineKind::Error, format!("erro · {title}: {err:#}")),
                }
            }
            self.refresh();
        }
    }

    fn execute(&self, job: Job) -> anyhow::Result<()> {
        if let Job::SetRoot(path) = job {
            let mut cfg = Config::load()?;
            cfg.root = Some(path.clone());
            Manager::new(path).save_config(&mut cfg)?;
            self.load_root();
            return Ok(());
        }
        if let Job::CloudflareLogout = job {
            srv_local::cloudflare::logout()?;
            let mut s = self.state();
            s.zones = None;
            s.zones_error = None;
            return Ok(());
        }
        if let Job::CheckAppUpdate = job {
            return match self.check_app_update() {
                AppUpdate::NotInstalled => {
                    anyhow::bail!("este srv-local não foi instalado pelo Setup")
                }
                AppUpdate::UpToDate => {
                    self.say("já está na versão mais nova");
                    Ok(())
                }
                AppUpdate::Available { version, .. } => {
                    self.say(&format!("versão {version} disponível"));
                    Ok(())
                }
                AppUpdate::Failed(err) => anyhow::bail!(err),
                AppUpdate::Unknown => Ok(()),
            };
        }
        if let Job::InstallAppUpdate = job {
            let (current, background) = {
                let s = self.state();
                (s.app_update.clone(), !s.window_open)
            };
            let current = match current {
                AppUpdate::Available { .. } => current,
                _ => self.check_app_update(),
            };
            let AppUpdate::Available { version, info } = current else {
                anyhow::bail!("não há versão nova para instalar");
            };
            self.say(&format!(
                "» baixando {version}; o app reinicia sozinho, os containers continuam"
            ));
            // Só volta se der erro: se der certo, o processo sai e o Velopack reabre.
            return srv_local::update::install(&info, background);
        }
        let m = self
            .manager()
            .ok_or_else(|| anyhow::anyhow!("pasta de instâncias não definida"))?;
        let shared = self.shared.clone();
        let waker = self.waker.clone();
        let mut sink = move |line: &str| {
            let kind = if line.starts_with('»') {
                LineKind::Step
            } else {
                LineKind::Info
            };
            lock(&shared).push(kind, line);
            waker.wake();
        };
        match job {
            Job::Boot => m.boot(&mut sink),
            Job::Up(n) => m.up(&n, &mut sink),
            Job::Down(n) => m.down(&n, &mut sink),
            Job::Restart(n) => m.restart(&n, &mut sink),
            Job::Update(n) => m.update(&n, &mut sink),
            Job::SetEnabled(n, on) => m.set_enabled(&n, on, &mut sink),
            Job::Create(spec) => {
                let inst = m.create(&spec, &mut sink)?;
                self.state().created = Some(inst.name);
                Ok(())
            }
            Job::Remove { name, volumes } => m.remove(&name, volumes, &mut sink).map(|_| ()),
            Job::Sync => m.sync_sites(&m.inventory()?, true, &mut sink),
            Job::Logs(n) => {
                let text = m.logs(&n, 400)?;
                self.state().logs = Some(Logs {
                    instance: n,
                    text,
                    fetched: chrono::Local::now(),
                });
                Ok(())
            }
            Job::CloudflareLogin(token) => {
                let zones = m.connect_cloudflare(&token.0, &mut sink);
                let mut s = self.state();
                match zones {
                    Ok(zones) => {
                        s.zones = Some(zones);
                        s.zones_error = None;
                        Ok(())
                    }
                    Err(err) => {
                        s.zones_error = Some(format!("{err:#}"));
                        Err(err)
                    }
                }
            }
            Job::LoadZones => {
                let zones = m.zones();
                let mut s = self.state();
                match zones {
                    Ok(zones) => {
                        s.zones_error = zones
                            .is_empty()
                            .then(|| srv_local::cloudflare::NO_ZONES_HELP.to_owned());
                        s.zones = Some(zones);
                        Ok(())
                    }
                    Err(err) => {
                        s.zones = Some(Vec::new());
                        s.zones_error = Some(format!("{err:#}"));
                        Err(err)
                    }
                }
            }
            Job::SetDomain(domain) => m.set_domain(Some(&domain), &mut sink),
            Job::SetRoot(_)
            | Job::CloudflareLogout
            | Job::CheckAppUpdate
            | Job::InstallAppUpdate => unreachable!("tratado acima"),
        }
    }
}
