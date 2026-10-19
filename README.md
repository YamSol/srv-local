# srv-local

Servidor de casa: projetos em Docker Compose expostos pela Cloudflare em subdomínios de `myptr.cc`, pelo túnel `mysrv`.

```
Internet → Cloudflare (*.myptr.cc) → gateway (cloudflared → nginx) → projeto
```

| Pasta | O que é | Endereço |
|---|---|---|
| [`gateway/`](gateway/) | cloudflared + nginx compartilhados; um arquivo por subdomínio em `sites/` | — |
| [`openlift-backend/`](openlift-backend/) | API do [OpenLift](https://github.com/S06-2026-2/Openlift) + Postgres | https://openlift.myptr.cc |

## Subindo do zero

```bash
cp gateway/.env.example gateway/.env                    # preencha TUNNEL_TOKEN
cp openlift-backend/.env.example openlift-backend/.env  # preencha POSTGRES_PASSWORD e JWT_SECRET

# A imagem da API é privada: login no GHCR uma vez
gh auth refresh -h github.com -s read:packages
gh auth token | docker login ghcr.io -u <usuario-github> --password-stdin

docker compose -f gateway/compose.yaml up -d            # primeiro: cria a rede srv-local
docker compose -f openlift-backend/compose.yaml up -d
```

Para adicionar um projeto em outro subdomínio, veja o [README do gateway](gateway/README.md).
