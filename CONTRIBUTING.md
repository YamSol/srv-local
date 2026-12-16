# Como trabalhar neste repositório

## Ambiente

```powershell
mise install          # Rust na versão do mise.toml, com clippy e rustfmt
cargo run             # app de bandeja (srv-local.exe)
cargo run --bin srvctl -- --help
```

## Fluxo de git

- Nada vai direto na `main`: cada mudança sai de um branch (`feat/…`, `fix/…`, `chore/…`, `docs/…`, `ci/…`) e entra por pull request.
- O CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) precisa passar: `cargo fmt --check`, `cargo clippy` sem warnings, `cargo test` (o build de release roda só na `main` e na tag).
- O PR entra por *rebase*, para a `main` guardar os commits um a um.

## Commits

Um commit faz uma coisa só e compila sozinho. A mensagem segue o [Conventional Commits](https://www.conventionalcommits.org/pt-br/), em português:

```
feat(gateway): gera o site do nginx a partir do srv.toml

Corpo explicando o porquê, quando não for óbvio.
```

Tipos usados: `feat`, `fix`, `refactor`, `docs`, `test`, `ci`, `build`, `chore`.

Sem rodapés de coautoria ou atribuição a ferramentas de IA.

## Versões

A versão mora no `Cargo.toml`. Para publicar, suba a versão num PR, atualize o [`CHANGELOG.md`](CHANGELOG.md) e, depois do merge, crie a tag:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

O workflow de release compila, empacota com o `vpk` do Velopack (gerando o delta a partir da release anterior) e anexa à release da tag o `SrvLocal-win-Setup.exe`, o feed `releases.win.json` com os `.nupkg` e o zip com os executáveis. Os apps instalados acham a versão nova nesse feed. Por isso a versão da tag precisa ser maior que a anterior, e a release não pode ser rascunho.

Para testar o pacote localmente: `dotnet tool install -g vpk --version 1.2.161` e o mesmo `vpk pack` do workflow.
