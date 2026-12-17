# Changelog

Formato do [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões em [SemVer](https://semver.org/lang/pt-BR/).

## [Não lançado]

### Corrigido
- `tools/install.ps1` travava: o Setup do Velopack para quando recebe argumentos para o app. Agora ele roda o Setup só com `--silent` e abre o app na bandeja depois.

## [0.3.0] - 2026-12-16

### Adicionado
- Instalador `SrvLocal-win-Setup.exe` (Velopack) na release: instala por usuário, sem admin, cria atalhos no Menu Iniciar e na Área de Trabalho, liga o autostart e registra o desinstalador em Configurações → Apps.
- O app se atualiza: procura versão nova a cada 6 horas e oferece **Atualizar para X** na bandeja e no painel; baixa só a diferença quando dá e não para os containers.
- `srvctl self-update` (e `--check`).

### Mudado
- `tools/install.ps1` baixa e roda o Setup em silêncio e apaga a instalação antiga em `%LOCALAPPDATA%\Programs\srv-local`.
- O repositório agora é público.

### Corrigido
- O link da rota na ficha da instância não abria o navegador.

## [0.2.1] - 2026-12-16

### Corrigido
- Colar (Ctrl+V) e copiar não funcionavam nos campos do painel.
- O campo do token da Cloudflare mostra quantos caracteres recebeu e pode exibir o token.
- Acento quebrado no prompt do `srvctl cloudflare login`.

## [0.2.0] - 2026-12-16

### Mudado
- Cada instância publicada ganha o próprio hostname (`<sub>.myptr.cc`) em vez de depender de um curinga; `[gateway]` aceita `tunnel` e `origin`.

### Adicionado
- Cloudflare pela API: com `srvctl cloudflare login` (ou a tela **Cloudflare** do painel), o srv-local cria o túnel, as rotas e um CNAME por instância e passa o token do túnel ao `cloudflared`, sem painel nem `.env`.
- Tokens guardados no Gerenciador de Credenciais do Windows.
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
