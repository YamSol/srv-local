//! A pasta de instâncias do usuário: o padrão, a criação a partir do modelo e
//! a migração de uma pasta para outra.
//!
//! As instâncias são do usuário, não do repositório do app: o repositório só
//! traz o modelo em `examples/`. O modelo do gateway vai embutido no
//! executável, para o app instalado não depender de um checkout.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::instance::COMPOSE_FILE;

/// Nome da pasta padrão dentro da pasta do usuário.
pub const DEFAULT_DIR: &str = "srv-local";

/// Arquivos do gateway do modelo (`examples/gateway`), caminho → conteúdo.
pub const GATEWAY_TEMPLATE: &[(&str, &str)] = &[
    (
        "compose.yaml",
        include_str!("../examples/gateway/compose.yaml"),
    ),
    ("srv.toml", include_str!("../examples/gateway/srv.toml")),
    ("README.md", include_str!("../examples/gateway/README.md")),
    (
        ".env.example",
        include_str!("../examples/gateway/.env.example"),
    ),
    (
        "sites/00-default.conf",
        include_str!("../examples/gateway/sites/00-default.conf"),
    ),
];

/// `%USERPROFILE%\srv-local`: fora do OneDrive (que sincroniza Documentos e
/// atrapalha bind mounts) e fora de `%LOCALAPPDATA%\SrvLocal`, que o
/// desinstalador apaga.
pub fn default_path() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("sem pasta do usuário")?
        .join(DEFAULT_DIR))
}

/// Se a pasta não existe ou está vazia.
fn is_empty_or_missing(dir: &Path) -> Result<bool> {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().is_none()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e).with_context(|| format!("lendo {}", dir.display())),
    }
}

/// Cria a pasta de instâncias com o gateway do modelo. Só age numa pasta que
/// não existe ou está vazia; devolve se criou algo.
pub fn bootstrap(dir: &Path) -> Result<bool> {
    if !is_empty_or_missing(dir)? {
        return Ok(false);
    }
    let gateway = dir.join("gateway");
    for (file, text) in GATEWAY_TEMPLATE {
        let path = gateway.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("criando {}", parent.display()))?;
        }
        std::fs::write(&path, text).with_context(|| format!("gravando {}", path.display()))?;
    }
    Ok(true)
}

/// O que [`migrate`] fez.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Migration {
    /// Arquivos copiados.
    pub files: usize,
    /// Instâncias cujo `compose.yaml` monta caminhos relativos à pasta, com
    /// esses caminhos: os containers de pé seguem lendo a pasta antiga até
    /// serem recriados.
    pub relative_mounts: Vec<(String, Vec<String>)>,
}

/// Copia a pasta de instâncias `from` inteira (com `.env`, sites gerados e
/// `_removidas/`) para `to`, que não pode existir ou tem de estar vazia.
///
/// Não toca no Docker nem apaga a pasta antiga: os nomes de projeto do Compose
/// (o `name:` ou o nome da pasta, que se mantém) e os volumes continuam os
/// mesmos, e os containers seguem de pé.
pub fn migrate(from: &Path, to: &Path) -> Result<Migration> {
    let from = std::path::absolute(from)?;
    let to = std::path::absolute(to)?;
    if !from.is_dir() {
        bail!("{} não é uma pasta", from.display());
    }
    let same = |a: &Path, b: &Path| {
        let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
        let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
        a == b
    };
    if same(&from, &to) {
        bail!("origem e destino são a mesma pasta: {}", to.display());
    }
    if to.starts_with(&from) || from.starts_with(&to) {
        bail!(
            "o destino {} não pode ficar dentro da origem {} (nem o contrário)",
            to.display(),
            from.display()
        );
    }
    if !is_empty_or_missing(&to)? {
        bail!("o destino {} já existe e não está vazio", to.display());
    }

    let mut report = Migration::default();
    copy_dir(&from, &to, &mut report.files)?;

    for entry in std::fs::read_dir(&to)? {
        let dir = entry?.path();
        let compose = dir.join(COMPOSE_FILE);
        let Ok(text) = std::fs::read_to_string(&compose) else {
            continue;
        };
        let mounts = relative_mounts(&text);
        if !mounts.is_empty() {
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            report.relative_mounts.push((name.into_owned(), mounts));
        }
    }
    report.relative_mounts.sort();
    Ok(report)
}

fn copy_dir(from: &Path, to: &Path, files: &mut usize) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("criando {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("lendo {}", from.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target, files)?;
        } else {
            std::fs::copy(entry.path(), &target).with_context(|| {
                format!(
                    "copiando {} para {}",
                    entry.path().display(),
                    target.display()
                )
            })?;
            *files += 1;
        }
    }
    Ok(())
}

/// Caminhos relativos montados no `compose.yaml` (`- ./x:/y` ou
/// `source: ./x`). Leitura simples, linha a linha: serve para avisar.
pub fn relative_mounts(compose: &str) -> Vec<String> {
    compose
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let value = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("source:"))?
                .trim()
                .trim_matches(['"', '\'']);
            (value.starts_with("./") || value.starts_with("../"))
                .then(|| value.split(':').next().unwrap_or(value).to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::discover;
    use crate::manifest::Kind;

    #[test]
    fn cria_pasta_com_o_gateway_do_modelo() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("srv-local");
        assert!(bootstrap(&root).unwrap());
        let inventory = discover(&root).unwrap();
        assert!(inventory.problems.is_empty(), "{:?}", inventory.problems);
        let gw = inventory.gateway().expect("gateway");
        assert_eq!(gw.manifest.kind, Kind::Gateway);
        assert!(gw.dir.join("sites/00-default.conf").is_file());
        // O modelo não traz domínio: ele é escolhido pelo usuário.
        assert!(
            gw.manifest
                .gateway
                .as_ref()
                .is_none_or(|g| g.domain.is_none())
        );
    }

    #[test]
    fn nao_mexe_em_pasta_com_conteudo() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("algo.txt"), "meu").unwrap();
        assert!(!bootstrap(dir.path()).unwrap());
        assert!(!dir.path().join("gateway").exists());
        // Vazia, cria.
        let empty = dir.path().join("vazia");
        std::fs::create_dir(&empty).unwrap();
        assert!(bootstrap(&empty).unwrap());
    }

    #[test]
    fn migra_copiando_tudo_e_avisando_montagens() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("antiga");
        bootstrap(&from).unwrap();
        std::fs::write(from.join("gateway/.env"), "TUNNEL_TOKEN=x\n").unwrap();
        std::fs::write(from.join("gateway/sites/app.conf"), "# gerado\n").unwrap();
        std::fs::create_dir_all(from.join("_removidas/velha-1")).unwrap();
        std::fs::write(from.join("_removidas/velha-1/compose.yaml"), "name: v\n").unwrap();

        let to = dir.path().join("nova");
        let report = migrate(&from, &to).unwrap();
        assert_eq!(report.files, GATEWAY_TEMPLATE.len() + 3);
        assert_eq!(
            std::fs::read_to_string(to.join("gateway/.env")).unwrap(),
            "TUNNEL_TOKEN=x\n"
        );
        assert!(to.join("_removidas/velha-1/compose.yaml").is_file());
        assert_eq!(
            report.relative_mounts,
            [("gateway".to_owned(), vec!["./sites".to_owned()])]
        );
        // A antiga fica como estava.
        assert!(from.join("gateway/.env").is_file());
        // O nome do projeto no Compose não muda.
        let compose = std::fs::read_to_string(to.join("gateway/compose.yaml")).unwrap();
        assert!(compose.contains("\nname: gateway\n"));
    }

    #[test]
    fn migracao_recusa_destinos_ruins() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("antiga");
        bootstrap(&from).unwrap();
        assert!(migrate(&from, &from).is_err(), "mesma pasta");
        assert!(
            migrate(&from, &from.join("dentro")).is_err(),
            "dentro da origem"
        );
        let cheia = dir.path().join("cheia");
        std::fs::create_dir(&cheia).unwrap();
        std::fs::write(cheia.join("x"), "").unwrap();
        assert!(migrate(&from, &cheia).is_err(), "destino com conteúdo");
        assert!(migrate(&dir.path().join("nada"), &dir.path().join("n")).is_err());
    }

    #[test]
    fn acha_montagens_relativas() {
        let compose = "services:\n  web:\n    volumes:\n      - ./data:/data\n      - \"../x:/x:ro\"\n      - dados:/var/lib\n      - type: bind\n        source: ./conf\n    env_file:\n      - .env\n";
        assert_eq!(relative_mounts(compose), ["./data", "../x", "./conf"]);
    }
}
