# gateway

Entrada compartilhada dos projetos em `srv-local`: o túnel `mysrv` da Cloudflare (`myptr.cc`, `*.myptr.cc`) chega ao nginx, que encaminha pelo subdomínio.

| Subdomínio | Projeto | Upstream |
|---|---|---|
| `openlift.myptr.cc` | [`../openlift-backend`](../openlift-backend) | `openlift-api:8000` |
| qualquer outro, inclusive `myptr.cc` | — | 404 |

Suba o gateway primeiro: ele cria a rede `srv-local`, que os projetos usam.

```bash
docker compose up -d
docker compose exec nginx nginx -s reload   # depois de mudar algo em sites/
```

## Adicionar um projeto

1. No compose do projeto, ligue o serviço web à rede `srv-local` com um alias único:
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
2. Crie `sites/meuprojeto.conf` com `server_name meuprojeto.myptr.cc;` e `proxy_pass` para `http://meuprojeto-web:<porta>` (copie o `openlift.conf`).
3. Recarregue o nginx. O `*.myptr.cc` já cobre o subdomínio novo, sem mexer no painel da Cloudflare.
