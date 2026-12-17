//! Instâncias: subpastas da pasta de instâncias com `compose.yaml` e `srv.toml`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::manifest::{self, Kind, Manifest};

/// Arquivo do Docker Compose dentro da pasta da instância.
pub const COMPOSE_FILE: &str = "compose.yaml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// Nome da pasta; também é o nome do projeto no Compose.
    pub name: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Instance {
    /// Lê a instância na pasta `dir`. Sem `srv.toml`, usa o manifesto padrão.
    pub fn load(dir: &Path) -> Result<Self> {
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .with_context(|| format!("pasta sem nome: {}", dir.display()))?
            .to_owned();
        if !manifest::is_valid_label(&name) {
            bail!("nome de instância inválido {name:?}: use minúsculas, dígitos e hífen");
        }
        if !dir.join(COMPOSE_FILE).is_file() {
            bail!("{} não tem {COMPOSE_FILE}", dir.display());
        }
        let manifest_path = dir.join(manifest::FILE_NAME);
        let manifest = if manifest_path.is_file() {
            Manifest::load(&manifest_path)?
        } else {
            Manifest::default()
        };
        Ok(Self {
            name,
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    pub fn compose_file(&self) -> PathBuf {
        self.dir.join(COMPOSE_FILE)
    }

    pub fn manifest_file(&self) -> PathBuf {
        self.dir.join(manifest::FILE_NAME)
    }

    pub fn env_file(&self) -> PathBuf {
        self.dir.join(".env")
    }

    pub fn is_gateway(&self) -> bool {
        self.manifest.kind == Kind::Gateway
    }

    /// Grava o manifesto atual no `srv.toml`.
    pub fn save_manifest(&self) -> Result<()> {
        self.manifest.save(&self.manifest_file())
    }
}

/// Pastas que não viraram instância, com o motivo.
pub type Problems = Vec<(PathBuf, String)>;

/// Resultado da varredura: instâncias válidas e as pastas que falharam.
#[derive(Debug, Default)]
pub struct Inventory {
    /// Em ordem de subida: gateway primeiro, depois `order`, depois nome.
    pub instances: Vec<Instance>,
    /// Pastas com erro, para mostrar sem derrubar o resto.
    pub problems: Problems,
}

impl Inventory {
    pub fn get(&self, name: &str) -> Option<&Instance> {
        self.instances.iter().find(|i| i.name == name)
    }

    pub fn require(&self, name: &str) -> Result<&Instance> {
        self.get(name)
            .with_context(|| format!("instância {name:?} não encontrada"))
    }

    pub fn gateway(&self) -> Option<&Instance> {
        self.instances.iter().find(|i| i.is_gateway())
    }
}

/// Varre `root` atrás de instâncias. Pastas que começam com `.` ou `_` são ignoradas.
pub fn discover(root: &Path) -> Result<Inventory> {
    let entries =
        std::fs::read_dir(root).with_context(|| format!("lendo a pasta {}", root.display()))?;
    let mut inventory = Inventory::default();
    for entry in entries {
        let path = entry?.path();
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.') || n.starts_with('_'));
        if !path.is_dir() || hidden {
            continue;
        }
        match Instance::load(&path) {
            Ok(instance) => inventory.instances.push(instance),
            Err(err) => inventory.problems.push((path, format!("{err:#}"))),
        }
    }
    sort_for_boot(&mut inventory.instances);

    let gateways = inventory
        .instances
        .iter()
        .filter(|i| i.is_gateway())
        .count();
    if gateways > 1 {
        inventory.problems.push((
            root.to_path_buf(),
            format!("há {gateways} gateways; só um é usado"),
        ));
    }
    Ok(inventory)
}

fn sort_for_boot(instances: &mut [Instance]) {
    instances.sort_by(|a, b| {
        (!a.is_gateway(), a.manifest.order, &a.name).cmp(&(
            !b.is_gateway(),
            b.manifest.order,
            &b.name,
        ))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(root: &Path, name: &str, srv: Option<&str>) {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(COMPOSE_FILE), "services: {}\n").unwrap();
        if let Some(srv) = srv {
            std::fs::write(dir.join(manifest::FILE_NAME), srv).unwrap();
        }
    }

    #[test]
    fn descobre_em_ordem_de_boot() {
        let root = tempfile::tempdir().unwrap();
        make(root.path(), "zeta", Some("order = 1"));
        make(root.path(), "alfa", None);
        make(root.path(), "beta", Some("order = 1"));
        make(
            root.path(),
            "gateway",
            Some("kind = \"gateway\"\norder = 999\n[gateway]\ndomain = \"exemplo.com\""),
        );
        let inv = discover(root.path()).unwrap();
        let names: Vec<_> = inv.instances.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["gateway", "beta", "zeta", "alfa"]);
        assert!(inv.problems.is_empty());
        assert_eq!(inv.gateway().unwrap().name, "gateway");
    }

    #[test]
    fn problemas_nao_derrubam_a_varredura() {
        let root = tempfile::tempdir().unwrap();
        make(root.path(), "boa", None);
        make(root.path(), "ruim", Some("isso nao e toml ="));
        std::fs::create_dir(root.path().join("sem-compose")).unwrap();
        std::fs::create_dir(root.path().join("_rascunho")).unwrap();
        std::fs::create_dir(root.path().join("Maiuscula")).unwrap();
        let inv = discover(root.path()).unwrap();
        assert_eq!(inv.instances.len(), 1);
        assert_eq!(inv.problems.len(), 3);
        assert!(inv.require("boa").is_ok());
        assert!(inv.require("ruim").is_err());
    }
}
