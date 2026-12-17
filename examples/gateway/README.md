# gateway

Criado pelo srv-local a partir do modelo em [`examples/gateway`](https://github.com/YamSol/srv-local/tree/main/examples/gateway). Esta pasta é sua: o app não volta a mexer nela, só nos sites gerados.

Entrada compartilhada das instâncias: o túnel `srv` da Cloudflare chega ao nginx, que encaminha pelo subdomínio. Túnel, rotas e DNS são criados pelo srv-local pela API ([Cloudflare sem painel](https://github.com/YamSol/srv-local#cloudflare-sem-painel)).

```
Internet → Cloudflare → cloudflared → nginx:80 → <alias>:<porta> na rede srv-local
```

O gateway sobe antes de qualquer instância (`kind = "gateway"` no [`srv.toml`](srv.toml)) e cria a rede `srv-local`.

O domínio dos subdomínios (nos exemplos, `exemplo.com`) não fica aqui: é escolhido entre as zonas da sua conta Cloudflare e guardado no `config.toml` do usuário ([Domínio](https://github.com/YamSol/srv-local#domínio)). Sem domínio escolhido, o gateway sobe só o nginx: o túnel fica parado e nenhum site é gerado.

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
   subdomain = "meuprojeto"          # meuprojeto.exemplo.com
   upstream = "meuprojeto-web:8080"  # alias:porta na rede srv-local
   ```
3. O app (ou `srvctl sync`) gera o site, recarrega o nginx e, com o API token conectado, cria a rota no túnel e o CNAME `meuprojeto.exemplo.com`. Nada de painel da Cloudflare.

A instância criada pelo app já sai com esses dois passos prontos.
