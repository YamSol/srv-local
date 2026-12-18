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
use srv_local::manifest::HookEvent;
use srv_local::scaffold::NewInstance;

#[derive(Parser)]
#[command(
    name = "srvctl",
    version,
    about = "Gerencia as instâncias do srv-local"
)]
struct Cli {
    /// Pasta de instâncias (por padrão: SRV_LOCAL_ROOT, config.toml ou %USERPROFILE%\srv-local).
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
    /// Lista os hooks de uma instância; com --run, testa um evento.
    Hooks {
        name: String,
        /// Roda os hooks deste evento agora (before_up, after_up, before_boot…).
        #[arg(long)]
        run: Option<String>,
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
    /// Regenera os sites do gateway, recarrega o nginx e sincroniza a Cloudflare.
    Sync,
    /// Atualiza o próprio srv-local pela última release (instalado pelo Setup).
    SelfUpdate {
        /// Só diz se há versão nova, sem instalar.
        #[arg(long)]
        check: bool,
    },
    /// Túnel, rotas e DNS da Cloudflare pela API.
    #[command(subcommand)]
    Cloudflare(CloudflareCmd),
    /// Mostra ou escolhe o domínio-base (uma zona da Cloudflare).
    Domain {
        #[command(subcommand)]
        action: Option<DomainCmd>,
    },
    /// Mostra ou grava a pasta de instâncias no config.toml.
    #[command(args_conflicts_with_subcommands = true)]
    Root {
        #[command(subcommand)]
        action: Option<RootCmd>,
        /// Pasta que já existe, gravada como pasta de instâncias.
        path: Option<PathBuf>,
    },
    /// Abre a pasta de uma instância (ou a raiz) no Explorer.
    Open { name: Option<String> },
    /// Liga, desliga ou mostra o app subindo com o Windows (só na bandeja).
    Autostart {
        #[arg(value_enum, default_value_t = Toggle::Status)]
        action: Toggle,
    },
}

#[derive(Subcommand)]
enum CloudflareCmd {
    /// Guarda o API token no Gerenciador de Credenciais (pede o token; aceita pela entrada padrão).
    Login,
    /// Esquece o API token e o token do túnel guardados.
    Logout,
    /// Mostra se há API token e token do túnel guardados (sem chamar a API).
    Status,
    /// Cria/ajusta túnel, rotas e DNS e atualiza o token do túnel.
    Sync,
    /// Lista as zonas (domínios) que o API token enxerga.
    Zones,
}

#[derive(Subcommand)]
enum DomainCmd {
    /// Mostra o domínio em uso e de onde ele vem.
    Show,
    /// Escolhe o domínio: uma zona do token (ou um subdomínio dela) e sincroniza.
    Set {
        /// Por exemplo exemplo.com.
        zona: String,
    },
    /// Tira o domínio: nada mais é publicado; o DNS antigo sai quando outro for escolhido.
    Clear,
}

#[derive(Subcommand)]
enum RootCmd {
    /// Copia a pasta de instâncias atual para outra e passa a usar a nova.
    ///
    /// Não para nada: os nomes de projeto do Compose e os volumes continuam
    /// os mesmos, e a pasta antiga fica como estava.
    Migrate {
        /// Pasta nova; não pode existir ou tem de estar vazia.
        destino: PathBuf,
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
        Cmd::Root {
            action: Some(RootCmd::Migrate { destino }),
            ..
        } => return root_migrate(cli.root.clone(), destino),
        Cmd::Root { path, .. } => return root(path.as_deref()),
        Cmd::Autostart { action } => return autostart(*action),
        Cmd::SelfUpdate { check } => return self_update(*check),
        Cmd::Cloudflare(CloudflareCmd::Login) => return cloudflare_login(cli.root.clone()),
        Cmd::Cloudflare(CloudflareCmd::Status) => {
            use srv_local::cloudflare;
            let source = if std::env::var(cloudflare::TOKEN_ENV).is_ok_and(|v| !v.trim().is_empty())
            {
                format!("da variável {}", cloudflare::TOKEN_ENV)
            } else {
                "do Gerenciador de Credenciais".to_owned()
            };
            match cloudflare::api_token()? {
                Some(_) => println!("API token: sim ({source})"),
                None => println!("API token: não (srvctl cloudflare login)"),
            }
            match cloudflare::cached_tunnel_token()? {
                Some(_) => println!("token do túnel: guardado (o gateway usa ele)"),
                None => println!("token do túnel: não (o gateway usa o TUNNEL_TOKEN do .env)"),
            }
            return Ok(());
        }
        Cmd::Cloudflare(CloudflareCmd::Logout) => {
            let had = srv_local::cloudflare::logout()?;
            println!(
                "{}",
                if had {
                    "token apagado"
                } else {
                    "não havia token guardado"
                }
            );
            return Ok(());
        }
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
        Cmd::Hooks { name, run } => hooks_cmd(&m, &name, run.as_deref()),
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
        Cmd::Cloudflare(CloudflareCmd::Zones) => zones(&m),
        Cmd::Domain { action } => match action.unwrap_or(DomainCmd::Show) {
            DomainCmd::Show => {
                match m.domain()? {
                    Some((d, source)) => println!("{d}  ({source})"),
                    None => println!(
                        "nenhum domínio escolhido: srvctl cloudflare zones e srvctl domain set <zona>"
                    ),
                }
                Ok(())
            }
            DomainCmd::Set { zona } => domain_set(&m, &zona),
            DomainCmd::Clear => m.set_domain(None, &mut sink),
        },
        Cmd::Cloudflare(CloudflareCmd::Sync) => {
            let report = m.sync_cloudflare(&m.inventory()?, true, &mut sink)?;
            if let Some(r) = report {
                println!("zona {}  túnel {}", r.zone, r.tunnel_id);
                if r.tunnel_created {
                    println!("túnel criado agora");
                }
                if !r.routes_changed {
                    println!("rotas já estavam certas");
                }
                println!("token do túnel guardado; o gateway usa ele no lugar do .env");
            }
            Ok(())
        }
        Cmd::Root { .. }
        | Cmd::Autostart { .. }
        | Cmd::SelfUpdate { .. }
        | Cmd::Cloudflare(CloudflareCmd::Login | CloudflareCmd::Logout | CloudflareCmd::Status) => {
            unreachable!("tratado acima")
        }
    }
}

fn root(path: Option<&std::path::Path>) -> Result<()> {
    match path {
        Some(path) => {
            let path = std::path::absolute(path)?;
            anyhow::ensure!(path.is_dir(), "{} não é uma pasta", path.display());
            let mut cfg = Config::load()?;
            cfg.root = Some(path.clone());
            Manager::new(&path).save_config(&mut cfg)?;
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

fn root_migrate(from: Option<PathBuf>, to: &std::path::Path) -> Result<()> {
    use srv_local::root;
    let mut cfg = Config::load()?;
    let from = match from {
        Some(from) => from,
        None => config::resolve_root(&cfg)?.0,
    };
    let from = std::path::absolute(from)?;
    let to = std::path::absolute(to)?;
    let report = root::migrate(&from, &to)?;
    cfg.root = Some(to.clone());
    Manager::new(&to).save_config(&mut cfg)?;
    print(&format!(
        "pasta de instâncias migrada: {} → {} ({} arquivos)",
        from.display(),
        to.display(),
        report.files
    ));
    println!("Gravado em {}", Config::path()?.display());
    println!("Nenhum container foi parado; a pasta antiga ficou como estava.");
    if !report.relative_mounts.is_empty() {
        println!(
            "\nEstas instâncias montam caminhos da pasta; os containers de pé seguem lendo a antiga\naté a próxima subida, que os recria apontando para a nova:"
        );
        for (name, mounts) in &report.relative_mounts {
            println!("  {name}: {}  →  srvctl up {name}", mounts.join(", "));
        }
        if report.relative_mounts.iter().any(|(n, _)| n == "gateway") {
            println!(
                "Até lá, rotas novas não chegam ao nginx, que ainda lê gateway/sites da pasta antiga."
            );
        }
    }
    if std::env::var_os(config::ROOT_ENV).is_some_and(|v| !v.is_empty()) {
        println!(
            "\naviso: {} está definida e vale mais que o config.toml; tire-a ou aponte para {}",
            config::ROOT_ENV,
            to.display()
        );
    }
    println!(
        "\nO app da bandeja passa a usar a pasta nova sozinho. Confira com `srvctl ls` e só então apague a antiga."
    );
    Ok(())
}

fn self_update(only_check: bool) -> Result<()> {
    use srv_local::update::{self, Check};
    match update::check()? {
        Check::NotInstalled => {
            println!(
                "Este srv-local não foi instalado pelo Setup; baixe o srv-local-Setup.exe da release."
            );
        }
        Check::UpToDate { current } => println!("Já está na versão mais nova ({current})."),
        Check::Available {
            current,
            version,
            info,
        } => {
            println!("Versão nova: {current} → {version}");
            if !only_check {
                println!(
                    "Baixando e reiniciando o app na versão nova (os containers continuam)..."
                );
                // Reabre só na bandeja; o painel abre pelo ícone.
                update::install(&info, true)?;
            }
        }
    }
    Ok(())
}

/// Marca da zona que cobre o domínio em uso.
fn zones(m: &Manager) -> Result<()> {
    use srv_local::cloudflare;
    let zones = m.zones()?;
    if zones.is_empty() {
        anyhow::bail!("{}", cloudflare::NO_ZONES_HELP);
    }
    let domain = m.domain()?.map(|(d, _)| d);
    let chosen = domain
        .as_deref()
        .and_then(|d| cloudflare::zone_for(d, &zones))
        .map(|z| z.id.clone());
    for z in &zones {
        let mark = if chosen.as_deref() == Some(z.id.as_str()) {
            "●"
        } else {
            " "
        };
        let status = if z.is_active() {
            String::new()
        } else {
            format!(
                "  ({}: o DNS só responde quando a zona ficar ativa)",
                z.status
            )
        };
        println!("{mark} {}{status}", z.name);
    }
    match (&domain, &chosen) {
        (None, _) => println!("\nnenhum domínio escolhido: srvctl domain set <zona>"),
        (Some(d), None) => println!("\no domínio {d} não está em nenhuma zona deste token"),
        (Some(d), Some(_)) => println!("\nem uso: {d}"),
    }
    Ok(())
}

fn domain_set(m: &Manager, zona: &str) -> Result<()> {
    use srv_local::cloudflare;
    let wanted = zona.trim().trim_end_matches('.').to_ascii_lowercase();
    if cloudflare::api_token()?.is_some() {
        let zones = m.zones()?;
        match cloudflare::zone_for(&wanted, &zones) {
            Some(z) if !z.is_active() => print(&format!(
                "aviso: a zona {} está {:?}; o DNS só responde quando ela ficar ativa",
                z.name, z.status
            )),
            Some(_) => {}
            None if zones.is_empty() => anyhow::bail!("{}", cloudflare::NO_ZONES_HELP),
            None => anyhow::bail!(
                "{wanted} não está em nenhuma zona deste token; zonas: {}",
                zones
                    .iter()
                    .map(|z| z.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    } else {
        print("aviso: sem API token, não deu para conferir a zona na Cloudflare");
    }
    m.set_domain(Some(&wanted), &mut print)
}

fn cloudflare_login(root: Option<PathBuf>) -> Result<()> {
    use std::io::{BufRead, IsTerminal};
    println!("Crie o token em https://dash.cloudflare.com/profile/api-tokens com:");
    println!("  Conta → Cloudflare Tunnel → Editar");
    println!("  Zona  → DNS → Editar");
    println!("  Zona  → Zona → Ler");
    let token = if std::io::stdin().is_terminal() {
        // O prompt do rpassword sai em UTF-8 cru e o console mostra "n├úo";
        // o print! do Rust escreve certo no console do Windows.
        print!("Cole o API token (não aparece na tela) e tecle Enter: ");
        std::io::Write::flush(&mut std::io::stdout())?;
        rpassword::read_password()?
    } else {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        line
    };
    // Sem pasta de instâncias só dá para guardar o token.
    let Ok(m) = manager(root) else {
        let zones = srv_local::cloudflare::login(&token)?;
        println!("Token conferido e guardado no Gerenciador de Credenciais do Windows.");
        println!(
            "Zonas: {}",
            zones
                .iter()
                .map(|z| z.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!("Agora: srvctl root <pasta> e srvctl domain set <zona>");
        return Ok(());
    };
    m.connect_cloudflare(&token, &mut print)?;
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
    let domain = m.domain()?.map(|(d, _)| d);
    println!(
        "{:<20} {:<6} {:<13} {:<28} DESCRIÇÃO",
        "INSTÂNCIA", "BOOT", "ESTADO", "ROTA"
    );
    for s in &statuses {
        let mf = &s.instance.manifest;
        let route = match (&mf.route, s.instance.is_gateway(), &domain) {
            (Some(r), _, _) => format!("{} → {}", r.subdomain, r.upstream),
            (None, true, Some(d)) => format!("*.{d}"),
            (None, true, None) => "sem domínio".into(),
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
    if domain.is_none() {
        eprintln!(
            "aviso: nenhum domínio escolhido; nada é publicado (srvctl cloudflare zones e srvctl domain set <zona>)"
        );
    }
    Ok(())
}

fn hooks_cmd(m: &Manager, name: &str, run: Option<&str>) -> Result<()> {
    let inventory = m.inventory()?;
    let instance = inventory.require(name)?;
    if let Some(event) = run {
        let event = HookEvent::parse(event).with_context(|| {
            let names: Vec<_> = HookEvent::ALL.iter().map(|e| e.name()).collect();
            format!(
                "evento desconhecido {event:?}; use um de: {}",
                names.join(", ")
            )
        })?;
        srv_local::hooks::run_event(instance, event, &mut print)
            .with_context(|| format!("hooks de {name} ({})", event.name()))
    } else {
        let entries: Vec<_> = instance.manifest.hooks.entries().collect();
        if entries.is_empty() {
            println!("{name}: nenhum hook configurado ([hooks] no srv.toml)");
            return Ok(());
        }
        for (event, hook) in entries {
            let mut extras = Vec::new();
            if let Some(cwd) = hook.cwd() {
                extras.push(format!("cwd = {cwd}"));
            }
            if let Some(timeout) = (hook.timeout().as_secs()
                != srv_local::manifest::DEFAULT_HOOK_TIMEOUT_SECS)
                .then(|| hook.timeout().as_secs())
            {
                extras.push(format!("timeout = {timeout}s"));
            }
            let suffix = if extras.is_empty() {
                String::new()
            } else {
                format!("  ({})", extras.join(", "))
            };
            println!("{}: {}{suffix}", event.name(), hook.command());
        }
        Ok(())
    }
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
