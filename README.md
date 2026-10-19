
## Subir junto com o Windows

```powershell
pwsh -File scripts/install-startup.ps1
```

Cria o atalho `srv-local.lnk` na pasta Inicializar (`shell:startup`). No login, o [`scripts/start.ps1`](scripts/start.ps1) liga o Docker Desktop se precisar, espera até 5 minutos ele responder e sobe o `gateway` e o `openlift-backend`. Log em `%LOCALAPPDATA%\srv-local\start.log`. Para desfazer, apague o atalho.
kend/`](openlift-backend/) | API do [OpenLift](https://github.com/S06-2026-2/Openlift) + Postgres | https://openlift.myptr.cc |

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
