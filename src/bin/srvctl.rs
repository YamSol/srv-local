//! `srvctl`: o srv-local pela linha de comando.
//!
//! Faz o mesmo que o app de bandeja, passando pelo mesmo [`Manager`].

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use srv_local::config::{self, Config};
use srv_local::journal;
use srv_local::manager::{Health, Manager};
use srv_local::scaffold::NewInstance;

#[derive(Parser)]
#[command(
    name = "srvctl",
    version,
    about = "Gerencia as instâncias do srv-local"
)]
struct Cli {
    /// Pasta de instâncias (por padrão: SRV_LOCAL_ROOT, config.toml ou detectada).
    #[arg(long, global = true, value_name = "PASTA")]
    root: Option<PathBuf>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lista as instâncias com o estado dos containers.
    #[command(visible_alias = "ls")]
    List,
    /// Sequência do login: liga o Docker e sobe as instâncias ligadas.
    Boot,
    /// Sobe instâncias (o gateway antes, se preciso).
    Up {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Para instâncias (os volumes ficam).
    Down {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Reinicia os containers de instâncias.
    Restart {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Baixa as imagens novas e recria os containers.
    Update {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Mostra os logs de uma instância.
    Logs {
        name: String,
        /// Quantas linhas do fim.
        #[arg(short = 'n', long, default_value_t = 200)]
        tail: usize,
        /// Acompanha os logs novos até Ctrl+C.
        #[arg(short, long)]
        follow: bool,
    },
    /// Liga: sobe agora, sobe no boot e publica a rota no gateway.
    Enable { name: String },
    /// Desliga: tira do gateway, para e não sobe mais no boot.
    Disable { name: String },
    /// Cria uma instância nova a partir de uma imagem.
    New {
        /// Nome da pasta e do projeto (minúsculas, dígitos e hífen).
        name: String,
        /// Imagem do serviço principal, ex.: ghcr.io/eu/app:latest.
        #[arg(long)]
        image: String,
        /// Porta em que o serviço escuta dentro do container.
        #[arg(long)]
        port: Option<u16>,
        /// Publica em <subdomínio>.<domínio do gateway>.
        #[arg(long)]
        subdomain: Option<String>,
        #[arg(long, default_value = "")]
        description: String,
        /// Cria desligada (não sobe agora nem no boot).
        #[arg(long)]
        disabled: bool,
    },
    /// Para a instância e move a pasta para _removidas/ (nada é apagado).
    Remove {
        name: String,
        /// Apaga também os volumes do Docker (dados!).
        #[arg(long)]
        volumes: bool,
    },
    /// Regenera os sites do gateway e recarrega o nginx.
    Sync,
    /// Mostra ou grava a pasta de instâncias no config.toml.
    Root { path: Option<PathBuf> },
    /// Abre a pasta de uma instância (ou a raiz) no Explorer.
    Open { name: Option<String> },
    /// Liga, desliga ou mostra o app subindo com o Windows (só na bandeja).
    Autostart {
        #[arg(value_enum, default_value_t = Toggle::Status)]
        action: Toggle,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Toggle {
    On,
    Off,
    Status,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("erro: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn manager(root: Option<PathBuf>) -> Result<Manager> {
    let root = match root {
        Some(root) => root,
        None => config::resolve_root(&Config::load()?)?.0,
    };
    Ok(Manager::new(root))
}

/// Imprime e registra no log do app.
fn print(line: &str) {
    println!("{line}");
    journal::write(line);
}

fn run(cli: Cli) -> Result<()> {
    match &cli.command {
        Cmd::Root { path } => return root(path.as_deref()),
        Cmd::Autostart { action } => return autostart(*action),
        _ => {}
    }
    let m = manager(cli.root)?;
    let mut sink = print;
    let each = |names: &[String], op: &dyn Fn(&str) -> Result<()>| -> Result<()> {
        names.iter().try_for_each(|n| op(n))
    };

    match cli.command {
        Cmd::List => list(&m),
        Cmd::Boot => m.boot(&mut sink),
        Cmd::Up { names } => each(&names, &|n| m.up(n, &mut print)),
        Cmd::Down { names } => each(&names, &|n| m.down(n, &mut print)),
        Cmd::Restart { names } => each(&names, &|n| m.restart(n, &mut print)),
        Cmd::Update { names } => each(&names, &|n| m.update(n, &mut print)),
        Cmd::Logs { name, tail, follow } => logs(&m, &name, tail, follow),
        Cmd::Enable { name } => m.set_enabled(&name, true, &mut sink),
        Cmd::Disable { name } => m.set_enabled(&name, false, &mut sink),
        Cmd::New {
            name,
            image,
            port,
            subdomain,
            description,
            disabled,
        } => {
            let spec = NewInstance {
                name,
                description,
                image,
                port,
                subdomain,
                enabled: !disabled,
            };
            let inst = m.create(&spec, &mut sink)?;
            println!(
                "\nPróximos passos:\n  - segredos em {}\n  - ajuste {} se precisar",
                inst.env_file().display(),
                inst.compose_file().display()
            );
            Ok(())
        }
        Cmd::Remove { name, volumes } => m.remove(&name, volumes, &mut sink).map(|_| ()),
        Cmd::Sync => m.sync_sites(&m.inventory()?, true, &mut sink),
        Cmd::Open { name } => {
            let dir = match name {
                Some(n) => m.inventory()?.require(&n)?.dir.clone(),
                None => m.root().to_path_buf(),
            };
            open::that_detached(&dir).with_context(|| format!("abrindo {}", dir.display()))
        }
        Cmd::Root { .. } | Cmd::Autostart { .. } => unreachable!("tratado acima"),
    }
}

fn root(path: Option<&std::path::Path>) -> Result<()> {
    match path {
        Some(path) => {
            let path = std::path::absolute(path)?;
            anyhow::ensure!(path.is_dir(), "{} não é uma pasta", path.display());
            let mut cfg = Config::load()?;
            cfg.root = Some(path.clone());
            cfg.save()?;
            println!("Pasta de instâncias: {}", path.display());
            println!("Gravado em {}", Config::path()?.display());
        }
        None => {
            let (root, source) = config::resolve_root(&Config::load()?)?;
            println!("{}  ({source})", root.display());
        }
    }
    Ok(())
}

fn autostart(action: Toggle) -> Result<()> {
    use srv_local::autostart::{self, State};
    let exe = autostart::app_exe()?;
    match action {
        Toggle::On => {
            autostart::enable(&exe)?;
            print(&format!(
                "autostart ligado: {}",
                autostart::command_for(&exe)
            ));
        }
        Toggle::Off => {
            autostart::disable()?;
            print("autostart desligado");
        }
        Toggle::Status => {}
    }
    match autostart::state(&exe)? {
        State::On => println!("sobe com o Windows: {}", autostart::command_for(&exe)),
        State::Off => println!("não sobe com o Windows"),
        State::Elsewhere(cmd) => println!("sobe com o Windows, mas por outro executável: {cmd}"),
    }
    if let Some(lnk) = autostart::legacy_shortcut() {
        println!(
            "atalho antigo ainda existe: {} (some com `srvctl autostart on`)",
            lnk.display()
        );
    }
    Ok(())
}

fn list(m: &Manager) -> Result<()> {
    let (statuses, problems) = m.statuses()?;
    println!(
        "{:<20} {:<6} {:<13} {:<28} DESCRIÇÃO",
        "INSTÂNCIA", "BOOT", "ESTADO", "ROTA"
    );
    for s in &statuses {
        let mf = &s.instance.manifest;
        let route = match (&mf.route, &mf.gateway) {
            (Some(r), _) => format!("{} → {}", r.subdomain, r.upstream),
            (None, Some(g)) => format!("*.{}", g.domain),
            _ => "—".into(),
        };
        let running = s.containers.iter().filter(|c| c.is_running()).count();
        let state = match s.health {
            Health::Unknown => Health::Unknown.label().to_owned(),
            h => format!("{} {running}/{}", h.label(), s.containers.len()),
        };
        println!(
            "{:<20} {:<6} {:<13} {:<28} {}",
            s.instance.name,
            if mf.enabled { "sim" } else { "não" },
            state,
            route,
            mf.description
        );
    }
    for (path, problem) in problems {
        eprintln!("aviso: {}: {problem}", path.display());
    }
    Ok(())
}

fn logs(m: &Manager, name: &str, tail: usize, follow: bool) -> Result<()> {
    if !follow {
        print!("{}", m.logs(name, tail)?);
        return Ok(());
    }
    let inventory = m.inventory()?;
    let instance = inventory.require(name)?;
    let status = std::process::Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(instance.compose_file())
        .args(["logs", "-f", "--tail", &tail.to_string()])
        .status()?;
    anyhow::ensure!(
        status.success(),
        "docker compose logs terminou com {status}"
    );
    Ok(())
}
