# Changelog

Formato do [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões em [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

### Adicionado
- Esqueleto do app em Rust (`srv-local` e `srvctl`), toolchain no `mise.toml` e CI no Windows.
- `srv.toml` por instância, descoberta das instâncias em `instances/` e sites do nginx gerados a partir das rotas.
- `srvctl` com `list`, `boot`, `up`, `down`, `restart`, `update`, `logs`, `enable`, `disable`, `new`, `remove`, `sync`, `root` e `open`.
- Log em `%LOCALAPPDATA%\srv-local\srv-local.log`.

### Mudado
- Os projetos foram para `instances/`; containers e volumes continuam os mesmos.
