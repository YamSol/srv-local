# openlift-backend

API do [OpenLift](https://github.com/S06-2026-2/Openlift) para testes em casa, em `https://openlift.myptr.cc`.

A API usa a imagem `ghcr.io/s06-2026-2/openlift-api:staging`, que o workflow *Backend CD* publica a cada push na `main`. A cada subida, o container roda as migrations e o seed (idempotente) antes do servidor. A entrada pela internet fica no [`../gateway`](../gateway), que precisa estar no ar antes.

## Uso

```bash
docker compose up -d                                  # sobe API + Postgres
docker compose pull api && docker compose up -d api   # atualiza para o último build da main
docker compose logs -f api                            # logs da API
docker compose down                                   # para (os dados ficam no volume db_data)
```

- Pela internet: `https://openlift.myptr.cc` (rotas em `/docs`, saúde em `/health`)
- Na rede de casa, sem Cloudflare: `http://<ip-do-pc>:8088`

No app: `flutter run --dart-define=API_URL=https://openlift.myptr.cc/api/v1`

## Configuração

Segredos ficam no `.env` (fora do git; modelo em `.env.example`). Para fixar uma versão da API, troque `API_TAG` por uma tag `sha-<commit>`.
