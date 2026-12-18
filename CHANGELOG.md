# Changelog

Formato do [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões em [SemVer](https://semver.org/lang/pt-BR/).

## [0.6.0] - 2026-12-18

### Mudado
- Novo visual "Bancada": papel osso, tinta quente, acento de óxido e cores de estado semânticas (verde/ocre/vermelho); Barlow Semi Condensed nos títulos, Barlow no texto e IBM Plex Mono só nos dados; lista de instâncias sem os U01 da metáfora de rack, status em etiqueta, ação principal única, remover separado, console recolhido que abre sozinho quando um trabalho começa ou falha, e novo ícone de bandeja.

### Adicionado
- Página **Configurações** no painel: pasta de instâncias (com gravar e abrir), Cloudflare (token, zonas, domínio, sincronizar e desconectar), subir com o Windows, versão/atualização e `config.toml`. O status de Cloudflare e Docker no topo fica só como indicador; o botão **CONFIGURAÇÕES** é a entrada explícita.
- `[hooks]` no `srv.toml`: comandos PowerShell antes/depois de `up`, `down`, `restart`, `update`, `enable`, `disable` e `boot`, com `cwd` e `timeout_secs` opcionais, saída no console/log, falha em `before_*` cancela a ação e falha em `after_*` só avisa. `srvctl hooks <instância> [--run <evento>]` lista e testa; a ficha no painel mostra os hooks.
- `[route.access]` no `srv.toml`: Cloudflare Access por instância, criado/atualizado pela API (aplicação + política inline) e validado no `cloudflared` via `originRequest.access`. Aceita `emails`, `domains`, `groups` e `session`; só mexe em aplicações `srv-local · <hostname>` e apaga as que sobram. O token precisa de **Conta → Access: Apps and Policies → Editar**.

## [0.5.0] - 2026-12-17

### Adicionado
- Pasta de instâncias padrão em `%USERPROFILE%\srv-local`: sem `SRV_LOCAL_ROOT` nem `root` no `config.toml`, o app e o `srvctl` criam a pasta com o gateway do modelo (embutido no executável) e gravam o `root`, sem nada para editar.
- `srvctl root migrate <destino>` copia a pasta de instâncias (com `.env`, sites gerados e `_removidas/`) para outra e passa a usar a nova, sem parar nenhum container: os nomes de projeto do Compose e os volumes continuam os mesmos. O comando avisa as instâncias que montam caminhos relativos, que seguem lendo a pasta antiga até a próxima subida.
- Instância de exemplo `whoami` em `examples/`.

### Mudado
- As instâncias saem do repositório: ele traz só modelos em `examples/` (o gateway e o `whoami`). **Quem usava o `instances/` do checkout como pasta de instâncias**: atualize o app e rode `srvctl root migrate $env:USERPROFILE\srv-local` antes de atualizar o checkout, senão o `git pull` apaga os arquivos versionados do gateway em uso.
- O app da bandeja relê a pasta de instâncias a cada atualização de estado, e pega uma troca feita pelo `srvctl` sem reiniciar.
- Os sites gerados dizem `a partir de <instância>/srv.toml`, sem o `instances/`; na primeira sincronização eles são regravados uma vez.
- `tools/install.ps1` não grava mais o `instances/` do checkout como pasta de instâncias; `-Root` só vale se for passado.

### Removido
- A procura de uma pasta `instances/` subindo a partir do executável ou da pasta atual.
- As instâncias pessoais do repositório (`openlift-backend` e o site gerado dela).

## [0.4.1] - 2026-12-17

### Corrigido
- A procura de atualização falhava com HTTP 403 quando a API do GitHub limitava o IP (60 consultas por hora sem login). Agora o app lê o feed pelo endereço de download da última release, que não tem esse limite.

## [0.4.0] - 2026-12-17

### Adicionado
- Domínio escolhido pelo usuário a partir das zonas da Cloudflare: ao conectar, o srv-local lista as zonas que o token enxerga; com uma só, ela vira o domínio; com várias, você escolhe na tela **Cloudflare** do painel ou com `srvctl domain set <zona>`; sem nenhuma, a conexão é recusada explicando a permissão que falta.
- `srvctl cloudflare zones` lista as zonas do token (as que não estão ativas aparecem marcadas) e `srvctl domain [show|set <zona>|clear]` mostra, escolhe ou tira o domínio.
- Trocar de domínio recria sites, rotas do túnel e DNS no novo e apaga só os registros antigos marcados como `gerenciado pelo srv-local`.

### Mudado
- O domínio sai do repositório e vai para `%APPDATA%\srv-local\config.toml`; `[gateway]` no `srv.toml` do gateway fica opcional. Um `[gateway] domain` antigo ainda vale enquanto o `config.toml` não tem domínio e migra para ele na primeira gravação.
- Sem domínio escolhido, o gateway sobe só o nginx (sem o túnel), a sincronização com a Cloudflare só avisa e o cabeçalho do painel mostra **DOMÍNIO · ESCOLHER**.
- A documentação usa `exemplo.com` nos exemplos.
- Quem já usava: o `srv.toml` do gateway no repositório não traz mais domínio. Se o seu veio do repositório, escolha o domínio de novo depois de atualizar (tela **Cloudflare** ou `srvctl domain set <zona>`); os registros e rotas existentes continuam valendo.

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
- Cada instância publicada ganha o próprio hostname (`<sub>.<domínio>`) em vez de depender de um curinga; `[gateway]` aceita `tunnel` e `origin`.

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
