# Changelog

Formato do [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões em [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

### Adicionado
- `tools/install.ps1`: instala ou atualiza a partir da release, conferindo o SHA-256, e liga o autostart.

## [0.1.0] - 2026-12-16

### Adicionado
- Esqueleto do app em Rust (`srv-local` e `srvctl`), toolchain no `mise.toml` e CI no Windows.
- `srv.toml` por instância, descoberta das instâncias em `instances/` e sites do nginx gerados a partir das rotas.
- `srvctl` com `list`, `boot`, `up`, `down`, `restart`, `update`, `logs`, `enable`, `disable`, `new`, `remove`, `sync`, `root` e `open`.
- Log em `%LOCALAPPDATA%\srv-local\srv-local.log`.
- App de bandeja `srv-local.exe` com o painel "Rack de usina": rack de instâncias, ficha com ações, nova instância, logs e console; ícone da bandeja com LED de estado.
- `srvctl autostart on|off|status`: sobe com o Windows pela chave `Run` do registro.
- Ícone nos executáveis e release por tag com o zip para Windows.

### Removido
- `scripts/start.ps1` e `scripts/install-startup.ps1`, substituídos pelo app.

### Mudado
- Os projetos foram para `instances/`; containers e volumes continuam os mesmos.
