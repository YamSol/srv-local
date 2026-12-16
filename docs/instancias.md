# Instâncias

Cada subpasta de `instances/` com um `compose.yaml` é uma instância. O nome da pasta é o nome da instância: minúsculas, dígitos e hífen. Pastas que começam com `.` ou `_` são ignoradas (`_removidas/` guarda as instâncias removidas).

```
instances/
├── gateway/
│   ├── compose.yaml
│   ├── srv.toml
│   ├── .env            # fora do git
│   └── sites/          # 00-default.conf à mão; o resto é gerado
└── openlift-backend/
    ├── compose.yaml
    ├── srv.toml
    └── .env
```

## `srv.toml`

Todos os campos são opcionais; sem o arquivo valem os padrões.

```toml
description = "API do OpenLift + Postgres"   # uma linha, aparece no app e no srvctl ls
enabled = true                               # padrão true: sobe no login e ganha rota
order = 10                                   # padrão 100: menor sobe antes

[route]                                      # sem esta seção, a instância não é publicada
subdomain = "openlift"                       # openlift.<domínio do gateway>
upstream = "openlift-api:8000"               # alias:porta na rede srv-local
max_body = "10m"                             # padrão 10m (client_max_body_size)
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
