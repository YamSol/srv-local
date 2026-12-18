//! Criação de instâncias novas: pasta, `compose.yaml`, `srv.toml`, `.env`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::instance::{COMPOSE_FILE, Instance};
use crate::manifest::{self, Manifest, Route};

/// O que se pede para criar uma instância.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewInstance {
    /// Nome da pasta e do projeto no Compose.
    pub name: String,
    pub description: String,
    /// Imagem do serviço principal, por exemplo `ghcr.io/eu/app:latest`.
    pub image: String,
    /// Porta em que o serviço escuta dentro do container; com subdomínio, vira rota.
    pub port: Option<u16>,
    /// Subdomínio do gateway; vazio não publica.
    pub subdomain: Option<String>,
    /// Liga já (sobe no boot e aparece no gateway).
    pub enabled: bool,
}

impl NewInstance {
    /// Alias do serviço principal na rede `srv-local`.
    pub fn alias(&self) -> String {
        format!("{}-app", self.name)
    }

    pub fn validate(&self) -> Result<()> {
        if !manifest::is_valid_label(&self.name) {
            bail!(
                "nome inválido {:?}: use minúsculas, dígitos e hífen",
                self.name
            );
        }
        if self.image.trim().is_empty() || self.image.contains(char::is_whitespace) {
            bail!("informe a imagem, sem espaços (ex.: nginx:alpine)");
        }
        if self.subdomain.is_some() && self.port.is_none() {
            bail!("para publicar num subdomínio, informe a porta do container");
        }
        if self.port == Some(0) {
            bail!("porta inválida");
        }
        Ok(())
    }

    fn manifest(&self) -> Manifest {
        Manifest {
            description: self.description.trim().to_owned(),
            enabled: self.enabled,
            route: self
                .subdomain
                .as_ref()
                .zip(self.port)
                .map(|(sub, port)| Route {
                    subdomain: sub.clone(),
                    upstream: format!("{}:{port}", self.alias()),
                    max_body: None,
                    access: None,
                }),
            ..Manifest::default()
        }
    }

    fn compose(&self) -> String {
        let description = match self.description.trim() {
            "" => String::new(),
            d => format!(" — {d}"),
        };
        let expose = self
            .port
            .map(|p| {
                format!("    # Porta do serviço dentro do container: {p}.\n    expose: [\"{p}\"]\n")
            })
            .unwrap_or_default();
        format!(
            "# {name}{description}
# Criado pelo srv-local. Edite à vontade: o app sobe, para e atualiza este
# projeto com `docker compose`. Segredos vão no .env (fora do git).

name: {name}

services:
  app:
    image: {image}
    restart: unless-stopped
    env_file:
      - path: .env
        required: false
{expose}    networks:
      default:
      srv-local:
        aliases: [{alias}]

networks:
  srv-local:
    external: true
",
            name = self.name,
            image = self.image.trim(),
            alias = self.alias(),
        )
    }
}

/// Cria a instância em `root/<nome>` e devolve como ficou.
pub fn create(root: &Path, spec: &NewInstance) -> Result<Instance> {
    spec.validate()?;
    let manifest = spec.manifest();
    manifest.validate()?;

    let dir = root.join(&spec.name);
    if dir.exists() {
        bail!("já existe {}", dir.display());
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("criando {}", dir.display()))?;

    let write = |file: &str, text: &str| -> Result<PathBuf> {
        let path = dir.join(file);
        std::fs::write(&path, text).with_context(|| format!("gravando {}", path.display()))?;
        Ok(path)
    };
    write(COMPOSE_FILE, &spec.compose())?;
    write(
        ".env.example",
        "# Variáveis do serviço app. Copie para .env e preencha.\n",
    )?;
    write(".env", "")?;
    manifest.save(&dir.join(manifest::FILE_NAME))?;
    Instance::load(&dir)
}

/// Tira a instância da pasta de instâncias sem apagar nada: move para
/// `_removidas/<nome>-<timestamp>`, que a descoberta ignora.
pub fn archive(root: &Path, instance: &Instance) -> Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let trash = root.join("_removidas");
    std::fs::create_dir_all(&trash)?;
    let target = trash.join(format!("{}-{stamp}", instance.name));
    std::fs::rename(&instance.dir, &target).with_context(|| {
        format!(
            "movendo {} para {}",
            instance.dir.display(),
            target.display()
        )
    })?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::discover;

    fn spec() -> NewInstance {
        NewInstance {
            name: "blog".into(),
            description: "Meu blog".into(),
            image: "nginx:alpine".into(),
            port: Some(80),
            subdomain: Some("blog".into()),
            enabled: true,
        }
    }

    #[test]
    fn cria_instancia_publicada() {
        let root = tempfile::tempdir().unwrap();
        let inst = create(root.path(), &spec()).unwrap();
        assert_eq!(inst.name, "blog");
        let route = inst.manifest.route.unwrap();
        assert_eq!(route.upstream, "blog-app:80");
        let compose = std::fs::read_to_string(inst.dir.join(COMPOSE_FILE)).unwrap();
        assert!(compose.contains("name: blog\n"));
        assert!(compose.contains("image: nginx:alpine"));
        assert!(compose.contains("aliases: [blog-app]"));
        assert!(inst.dir.join(".env").exists());
    }

    #[test]
    fn cria_instancia_interna() {
        let root = tempfile::tempdir().unwrap();
        let s = NewInstance {
            subdomain: None,
            port: None,
            ..spec()
        };
        let inst = create(root.path(), &s).unwrap();
        assert!(inst.manifest.route.is_none());
    }

    #[test]
    fn recusa_entradas_ruins() {
        let root = tempfile::tempdir().unwrap();
        for bad in [
            NewInstance {
                name: "Blog".into(),
                ..spec()
            },
            NewInstance {
                image: " ".into(),
                ..spec()
            },
            NewInstance {
                port: None,
                ..spec()
            },
            NewInstance {
                subdomain: Some("Nope".into()),
                ..spec()
            },
        ] {
            assert!(create(root.path(), &bad).is_err(), "{bad:?}");
        }
        create(root.path(), &spec()).unwrap();
        assert!(create(root.path(), &spec()).is_err(), "duplicada");
    }

    #[test]
    fn arquiva_sem_apagar() {
        let root = tempfile::tempdir().unwrap();
        let inst = create(root.path(), &spec()).unwrap();
        let moved = archive(root.path(), &inst).unwrap();
        assert!(moved.join(COMPOSE_FILE).exists());
        assert!(discover(root.path()).unwrap().instances.is_empty());
    }
}
