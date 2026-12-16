# gateway

Entrada compartilhada das instâncias: o túnel `mysrv` da Cloudflare (`myptr.cc`, `*.myptr.cc`) chega ao nginx, que encaminha pelo subdomínio.

```
Internet → Cloudflare → cloudflared → nginx:80 → <alias>:<porta> na rede srv-local
```

O gateway sobe antes de qualquer instância (`kind = "gateway"` no [`srv.toml`](srv.toml)) e cria a rede `srv-local`.

## Sites

| Arquivo em `sites/` | Origem |
|---|---|
| `00-default.conf` | Escrito à mão: 404 para hosts sem site, resolver do Docker e `map` de WebSocket. |
| `<instância>.conf` | **Gerado** pelo srv-local a partir do `[route]` de cada instância ligada. Começa com `# gerado pelo srv-local`; não edite. |

Ligar, desligar ou mudar a rota de uma instância regenera os sites e recarrega o nginx. Uma instância desligada some do gateway: o subdomínio dela passa a dar 404.

## Publicar uma instância

1. No `compose.yaml` da instância, ligue o serviço web à rede `srv-local` com um alias único:
   ```yaml
   services:
     web:
       networks:
         default:
         srv-local:
           aliases: [meuprojeto-web]
   networks:
     srv-local:
       external: true
   ```
2. No `srv.toml` da instância:
   ```toml
   [route]
   subdomain = "meuprojeto"          # meuprojeto.myptr.cc
   upstream = "meuprojeto-web:8080"  # alias:porta na rede srv-local
   ```
3. O app (ou `srvctl sync`) gera o site e recarrega o nginx. O `*.myptr.cc` já cobre o subdomínio novo, sem mexer no painel da Cloudflare.

A instância criada pelo app já sai com esses dois passos prontos.
