# Instâncias

As instâncias ficam na pasta de instâncias do usuário, fora do repositório do app: por padrão `%USERPROFILE%\srv-local` (`srvctl root` mostra qual está em uso; veja [Pasta de instâncias](../README.md#pasta-de-instâncias)). O repositório só traz modelos em [`examples/`](../examples/).

Cada subpasta da pasta de instâncias com um `compose.yaml` é uma instância. O nome da pasta é o nome da instância: minúsculas, dígitos e hífen. Pastas que começam com `.` ou `_` são ignoradas (`_removidas/` guarda as instâncias removidas).

```
%USERPROFILE%\srv-local\
├── gateway/            # criado a partir de examples/gateway na primeira execução
│   ├── compose.yaml
│   ├── srv.toml
│   ├── .env            # TUNNEL_TOKEN, só sem API token
│   └── sites/          # 00-default.conf à mão; o resto é gerado
└── blog/
    ├── compose.yaml
    ├── srv.toml
    └── .env            # segredos da instância
```

A pasta é sua: versione com git se quiser, mas mantenha os `.env` fora dele.

## Mudar a pasta de lugar

`srvctl root migrate <destino>` copia a pasta inteira para o destino (vazio ou inexistente), grava o novo `root` no `config.toml` e não toca no Docker. O nome do projeto no Compose vem do `name:` do `compose.yaml` ou, sem ele, do nome da pasta da instância, e os dois se mantêm na cópia; os volumes nomeados são do Docker, não da pasta. Por isso os containers seguem de pé e a próxima subida reconhece os mesmos projetos.

O que muda é o caminho dos *bind mounts* relativos (`./dados:/dados`): os containers de pé continuam montando a pasta antiga até serem recriados pela próxima subida (`srvctl up <instância>`). O comando lista as instâncias nessa situação. Dados guardados num bind mount relativo são copiados no estado em que estavam; se a instância escreve neles o tempo todo, pare-a antes de migrar.

## `srv.toml`

Todos os campos são opcionais; sem o arquivo valem os padrões.

```toml
description = "API e Postgres"   # uma linha, aparece no app e no srvctl ls
enabled = true                   # padrão true: sobe no login e ganha rota
order = 10                       # padrão 100: menor sobe antes

[route]                          # sem esta seção, a instância não é publicada
subdomain = "api"                # api.<domínio>
upstream = "minha-api:8000"      # alias:porta na rede srv-local
max_body = "10m"                 # padrão 10m (client_max_body_size)

[route.access]                   # opcional: Cloudflare Access (login) neste hostname
emails = ["eu@exemplo.com"]      # e/ou domains = ["exemplo.com"], groups = ["Equipe"]
session = "24h"                  # padrão 24h

[hooks]                          # opcional: comandos antes/depois das ações
before_up = ["git pull --ff-only"]
after_up = [{ run = "build.ps1", cwd = "scripts", timeout_secs = 300 }]
before_boot = ["echo ligando"]
```

### `[route.access]`

Protege só aquele subdomínio com o **Cloudflare Access** (a pessoa faz login antes de chegar no app). A política aceita `emails` completos, `domains` (qualquer e-mail daquele domínio) e `groups` (nomes de grupos de Access já cadastrados na conta), unidos com OU. O `srv.toml` precisa de pelo menos um deles; `session` é a duração da sessão no formato da Cloudflare (`24h`, `2h45m`).

Na sincronização, o srv-local cria ou atualiza uma aplicação chamada `srv-local · <hostname>` com a política inline, e liga a validação do JWT na regra do túnel (`originRequest.access` com `teamName` e `audTag`). Ele só mexe em aplicações com esse prefixo; se houver outra aplicação de Access no mesmo hostname, a sincronização falha sem tocá-la. Quando o bloco some (ou a instância é desligada/removida), a aplicação do srv-local é apagada. Exige **Conta → Access: Apps and Policies → Editar** no API token.

### `[hooks]`

Listas de comandos por evento: `before_up`, `after_up`, `before_down`, `after_down`, `before_restart`, `after_restart`, `before_update`, `after_update`, `before_enable`, `after_enable`, `before_disable`, `after_disable`, `before_boot` e `after_boot`. Cada item é uma string (linha de comando) ou uma tabela `{ run = "…", cwd = "…", timeout_secs = 120 }`.

- Rodam no PowerShell (`sh` fora do Windows), sem janela de console, com a pasta da instância como diretório atual; `cwd` relativo é resolvido a partir dela.
- A saída aparece no console do painel, no terminal do `srvctl` e no `srv-local.log`.
- Falha num `before_*` cancela a ação e os hooks seguintes do mesmo evento; falha num `after_*` só vira aviso.
- Timeout padrão: 120 s por comando; ao estourar, o processo é encerrado e o hook falha.
- `boot` roda `before_boot`/`after_boot` em volta da subida de cada instância ligada. `enable`/`disable` rodam seus próprios hooks e, por chamarem `up`/`down`, também os hooks de `up`/`down`.

O gateway é marcado assim:

```toml
kind = "gateway"
order = 0

[gateway]                    # opcional; estes são os padrões
tunnel = "srv"               # túnel da Cloudflare (criado se não existir)
origin = "http://nginx:80"   # para onde o túnel manda
```

O domínio não fica no `srv.toml`: cada instância vira `<subdomínio>.<domínio>`, e o domínio é escolhido entre as zonas da sua conta Cloudflare (painel → **Cloudflare**, ou `srvctl domain set exemplo.com`) e guardado em `%APPDATA%\srv-local\config.toml`. Um `domain = "…"` antigo em `[gateway]` ainda é lido enquanto o `config.toml` não tem domínio, e migra para ele na primeira gravação. Veja [Domínio](../README.md#domínio).

Campos desconhecidos são erro: um `enable = true` com erro de digitação não passa em silêncio. Uma instância com erro aparece como aviso e não impede as outras.

## O que o app faz com isso

| Ação | Efeito |
|---|---|
| **Boot** (login) | Liga o Docker Desktop se preciso (espera até 5 min), regenera os sites do gateway e sobe as instâncias ligadas em ordem, gateway primeiro. Uma falha não impede as seguintes. |
| **Subir** | `docker compose up -d --remove-orphans --pull missing`. Se o gateway estiver parado, sobe ele antes (a rede `srv-local` nasce com ele). |
| **Parar** | `docker compose down`. Volumes ficam. |
| **Atualizar** | `docker compose pull` e `up -d`: recria só o que mudou. |
| **Ligar** | `enabled = true` no `srv.toml`, sobe, gera o site e recarrega o nginx. |
| **Desligar** | `enabled = false`, remove o site, recarrega o nginx e para. O subdomínio passa a dar 404. |
| **Criar** | Pasta nova com `compose.yaml`, `srv.toml`, `.env` e `.env.example`; se ligada, publica e sobe. |
| **Remover** | `docker compose down` (com `-v` só se pedido) e move a pasta para `_removidas/<nome>-<timestamp>`. Nada é apagado do disco. |

Antes de recarregar, o nginx valida a configuração (`nginx -t`); se ela estiver errada, nada é recarregado e o erro aparece.

## Instância criada pelo app

```yaml
name: blog

services:
  app:
    image: nginx:alpine
    restart: unless-stopped
    env_file:
      - path: .env
        required: false
    expose: ["80"]
    networks:
      default:
      srv-local:
        aliases: [blog-app]

networks:
  srv-local:
    external: true
```

Com `--subdomain blog --port 80`, o `srv.toml` ganha `[route] subdomain = "blog"` e `upstream = "blog-app:80"`. Depois de criada, a instância é uma pasta comum: edite o `compose.yaml` à vontade (mais serviços, volumes, healthcheck), só mantenha o serviço publicado na rede `srv-local` com o alias do `upstream`.
