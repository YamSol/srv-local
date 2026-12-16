# Arquitetura

Um crate, uma biblioteca e dois executáveis.

```
src/
├── lib.rs           núcleo compartilhado
├── config.rs        pasta de instâncias e pasta de dados do app
├── manifest.rs      srv.toml
├── instance.rs      descoberta das instâncias em ordem de boot
├── gateway.rs       sites do nginx gerados a partir das rotas
├── docker.rs        docker / docker compose pelo CLI, sem console
├── scaffold.rs      criação e arquivamento de instâncias
├── manager.rs       operações de alto nível (boot, subir, ligar, criar…)
├── journal.rs       log em %LOCALAPPDATA%\srv-local\srv-local.log
├── main.rs          srv-local.exe: app de bandeja
└── bin/srvctl.rs    srvctl.exe: linha de comando
```

## Decisões

**Docker pelo CLI, não pela API.** O app chama `docker compose` como se fazia à mão. Assim `.env`, `pull_policy`, `depends_on`, healthchecks e o `name:` de cada compose valem sem reimplementar nada, e qualquer coisa que o app faça pode ser repetida no terminal. Os processos rodam com `CREATE_NO_WINDOW` para não piscar console.

**Estado em arquivos, não em banco.** A verdade é o que está em `instances/`: `compose.yaml` e `srv.toml` versionados no git, `.env` fora dele. O app não guarda estado próprio além do `config.toml` (onde fica a pasta de instâncias) e do log.

**Sites gerados com marcador.** Os `.conf` gerados começam com `# gerado pelo srv-local`. O app só apaga ou sobrescreve arquivos com o marcador; os escritos à mão ficam intactos, e um arquivo à mão com o nome de um que seria gerado é erro, não sobrescrita.

**Remover não apaga.** Remover uma instância move a pasta para `_removidas/`. Volumes do Docker só são apagados quando se pede explicitamente.

**Dois executáveis.** `srv-local.exe` usa o subsistema `windows` (sem console) para poder subir no login só na bandeja; `srvctl.exe` é um programa de console comum. Os dois passam pelo mesmo `Manager`.
