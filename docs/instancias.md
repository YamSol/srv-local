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
```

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
