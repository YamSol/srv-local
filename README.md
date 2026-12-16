# srv-local

Servidor de casa: projetos em Docker Compose expostos pela Cloudflare em subdomínios do seu domínio (nos exemplos, `exemplo.com`), gerenciados por um app em Rust que fica na bandeja do Windows.

```
Internet → Cloudflare (<sub>.exemplo.com) → cloudflared → nginx → instância
```

O app substitui o que antes era feito à mão: ligar o Docker no login, subir os projetos em ordem, escrever o site do nginx de cada subdomínio, atualizar imagens, olhar logs e criar projetos novos.

## Conceitos

| | |
|---|---|
| **Instância** | Uma pasta em [`instances/`](instances/) com `compose.yaml` e `srv.toml`. É um projeto do Compose. |
| **`srv.toml`** | O que o app sabe da instância: descrição, se está ligada, ordem de subida e a rota opcional. Veja [docs/instancias.md](docs/instancias.md). |
| **Gateway** | A instância [`gateway`](instances/gateway/) (cloudflared + nginx). Sobe primeiro e cria a rede `srv-local`. |
| **Ligada** | Sobe no login e, se tiver `[route]`, ganha site no gateway. Desligada fica parada e fora do gateway. |
| **Domínio** | O domínio-base dos subdomínios, escolhido entre as zonas da sua conta Cloudflare e guardado no `config.toml` do usuário, não no repositório. Veja [Domínio](#domínio). |

Instâncias hoje:

| Instância | O que é | Endereço | Ligada |
|---|---|---|---|
| [`gateway`](instances/gateway/) | Túnel Cloudflare + nginx | `<sub>.<domínio>` | sim |
| [`openlift-backend`](instances/openlift-backend/) | API do [OpenLift](https://github.com/S06-2026-2/Openlift) + Postgres | `https://openlift.<domínio>` | sim |

## O app

`srv-local.exe` vive na bandeja do Windows. No login só o ícone aparece (sem janela) e o boot roda sozinho; clicar no ícone abre o painel, e fechar o painel volta para a bandeja. Abrir o app de novo com ele já rodando só traz a janela.

![Painel com o rack de instâncias e a ficha do openlift-backend](docs/img/painel.png)

- **Rack**: uma linha por instância, com LED (âmbar aceso no ar, piscando subindo, vermelho com problema, apagado parada), rota, containers rodando e se sobe no boot.
- **Ficha**: rota (clicável), pasta, containers e as ações — subir/parar, reiniciar, atualizar (pull + up), ligar/desligar, logs, abrir o `.env` e remover.
- **Nova instância**: nome, imagem, porta e subdomínio; o app cria a pasta, publica no gateway e sobe.
- **Console**: tudo que o app fez, também gravado no log.

![Formulário de nova instância](docs/img/nova-instancia.png)

O ícone da bandeja muda de cor com o estado geral e o menu dele tem: abrir painel, subir instâncias ligadas, sincronizar gateway, abrir pasta, abrir log, **Subir com o Windows** e sair (os containers continuam rodando).

## `srvctl`

O mesmo que o app faz, pelo terminal.

```powershell
srvctl ls                         # instâncias, se sobem no boot, estado e rota
srvctl up openlift-backend        # sobe (o gateway antes, se preciso)
srvctl down openlift-backend      # para; os volumes ficam
srvctl update openlift-backend    # pull das imagens e recria o que mudou
srvctl logs gateway -n 100 -f     # logs, acompanhando
srvctl enable openlift-backend    # liga: sobe, entra no boot e no gateway
srvctl disable openlift-backend   # desliga: sai do gateway, para e não sobe mais
srvctl new blog --image nginx:alpine --port 80 --subdomain blog --description "Meu blog"
srvctl remove blog                # para e move a pasta para instances/_removidas/
srvctl sync                       # regenera os sites, recarrega o nginx e sincroniza a Cloudflare
srvctl boot                       # o que roda no login
srvctl root                       # mostra de onde vêm as instâncias
srvctl root C:\caminho\instances  # grava a pasta no config.toml
srvctl domain                     # mostra o domínio em uso
srvctl domain set exemplo.com     # escolhe o domínio (uma zona do token) e sincroniza
```

Tudo que o `srvctl` e o app fazem vai para `%LOCALAPPDATA%\srv-local\srv-local.log`.

## Cloudflare sem painel

O srv-local cuida do lado Cloudflare pela API: cria o túnel (`[gateway] tunnel`, padrão `srv`) se não existir, deixa as rotas dele iguais às instâncias publicadas, cria o CNAME `<sub>.exemplo.com` de cada uma e passa o token do túnel ao `cloudflared`. Só é preciso um API token, uma vez:

```powershell
srvctl cloudflare login     # pede o token sem mostrar; guarda no Gerenciador de Credenciais
srvctl cloudflare zones     # zonas (domínios) que o token enxerga; ● marca a em uso
srvctl cloudflare sync      # cria/ajusta túnel, rotas e DNS agora
srvctl cloudflare status    # há token? há token do túnel guardado?
srvctl cloudflare logout
```

Ou no painel: **CLOUDFLARE · CONECTAR** no topo.

![Tela de conexão com a Cloudflare](docs/img/cloudflare.png)

Permissões do token (em [API Tokens](https://dash.cloudflare.com/profile/api-tokens)): **Conta → Cloudflare Tunnel → Editar**, **Zona → DNS → Editar** e **Zona → Zona → Ler**, com a zona do seu domínio incluída em *Recursos de zona*. `CLOUDFLARE_API_TOKEN` no ambiente tem prioridade sobre o token guardado.

### Domínio

O domínio não vem no repositório: cada um usa o seu. Ao conectar, o srv-local lista as zonas que o token enxerga:

| Zonas no token | O que acontece |
|---|---|
| **nenhuma** | A conexão é recusada com o motivo: falta **Zona → Zona → Ler** e **Zona → DNS → Editar** na zona do seu domínio. |
| **uma** | Ela vira o domínio sozinha. |
| **várias** | Você escolhe: na tela **Cloudflare** do painel (clique na zona; o LED âmbar marca a em uso) ou com `srvctl domain set exemplo.com`. |

![Tela da Cloudflare com as zonas do token e a em uso acesa](docs/img/zonas.png)

Zonas que ainda não estão ativas na Cloudflare (`pending`, por exemplo) aparecem marcadas; dá para escolher, mas o DNS só responde quando a zona ativar. `srvctl domain set` também aceita um subdomínio de uma zona (`srv.exemplo.com`), e aí as instâncias viram `<sub>.srv.exemplo.com` (lembre do limite de um nível do certificado grátis, abaixo).

O domínio fica em `%APPDATA%\srv-local\config.toml` (`domain = "exemplo.com"`). Instalações antigas tinham `[gateway] domain` no `srv.toml` do gateway: ele ainda vale enquanto o `config.toml` não tem domínio, e é copiado para lá na primeira gravação.

**Trocar de domínio** recria tudo no novo: os sites do nginx, as rotas do túnel e os CNAME. Na sincronização seguinte, os registros do domínio antigo com o comentário `gerenciado pelo srv-local` são apagados; os outros ficam.

**Sem domínio escolhido**, nada é publicado: o gateway sobe só o nginx (sem o túnel), a sincronização com a Cloudflare não faz nada além de avisar e o cabeçalho do painel mostra **DOMÍNIO · ESCOLHER**.

Daí em diante, ligar, desligar, criar ou remover uma instância já publica ou tira o endereço dela. Detalhes:

- **Um nome por instância, sem curinga.** O certificado grátis da Cloudflare cobre só um nível (`blog.exemplo.com` sim, `blog.srv.exemplo.com` não).
- **O túnel é do srv-local.** As rotas dele são reescritas a cada sincronização; rotas criadas à mão no painel somem.
- **DNS com cuidado.** O srv-local só apaga registros com o comentário `gerenciado pelo srv-local`. CNAME de outro túnel é reapontado; qualquer outro registro com o mesmo nome vira erro, sem mexer.
- **Sem internet no boot**, o gateway sobe com o token do túnel guardado da última vez. Sem API token, vale o `TUNNEL_TOKEN` do `instances/gateway/.env`, como antes.

## Subir com o Windows

```powershell
srvctl autostart on       # grava HKCU\Software\Microsoft\Windows\CurrentVersion\Run\srv-local
srvctl autostart          # mostra o estado
srvctl autostart off
```

No login, o Windows roda `srv-local.exe --background`: só o ícone aparece na bandeja, sem janela. O app liga o Docker Desktop se preciso (espera até 5 minutos), gera os sites do gateway e sobe as instâncias ligadas, gateway primeiro.

O registro aponta para o `srv-local.exe` que está ao lado do `srvctl.exe` usado no comando (o Setup liga isso sozinho); rode de novo depois de mover os executáveis. `autostart on` também apaga o atalho antigo `srv-local.lnk` da pasta Inicializar, dos tempos do `scripts/start.ps1`.

## Instalar

Baixe e abra o **[SrvLocal-win-Setup.exe](https://github.com/YamSol/srv-local/releases/latest/download/SrvLocal-win-Setup.exe)** da última release. Ele instala só para o seu usuário, sem pedir administrador, em `%LOCALAPPDATA%\SrvLocal`, e:

- cria os atalhos **srv-local** no Menu Iniciar e na Área de Trabalho;
- liga o autostart (o app sobe com o Windows, só na bandeja);
- registra o desinstalador em **Configurações → Apps**. Desinstalar tira o autostart e os atalhos; containers, instâncias e tokens ficam.

Na primeira abertura, o painel pede a pasta das instâncias (ou rode `srvctl root <pasta>`).

Do terminal, sem perguntas (também migra a instalação antiga da 0.2, em `%LOCALAPPDATA%\Programs\srv-local`):

```powershell
pwsh -File tools/install.ps1                 # ou -Version v0.3.0
```

O zip da release continua lá, com os dois `.exe` soltos, para quem não quer instalador. Ele não se atualiza sozinho.

### Atualizar

O app procura versão nova um minuto depois de abrir e depois a cada 6 horas. Quando há uma, o tooltip da bandeja avisa, o menu mostra **Atualizar para X** e o cabeçalho do painel ganha a etiqueta **▲ X · ATUALIZAR**. Ao clicar, ele baixa a versão (só a diferença, quando dá) e reabre do mesmo jeito que estava. Os containers não param. Do terminal:

```powershell
srvctl self-update --check   # só diz se há versão nova
srvctl self-update           # atualiza e reabre o app na bandeja
```

## Subindo do zero

```powershell
mise install                                  # Rust do projeto
cargo build --release                         # target\release\srv-local.exe e srvctl.exe

Copy-Item instances\gateway\.env.example instances\gateway\.env                    # preencha TUNNEL_TOKEN
Copy-Item instances\openlift-backend\.env.example instances\openlift-backend\.env  # POSTGRES_PASSWORD e JWT_SECRET

# A imagem da API do OpenLift é privada: login no GHCR uma vez
gh auth refresh -h github.com -s read:packages
gh auth token | docker login ghcr.io -u <usuario-github> --password-stdin

.\target\release\srvctl.exe root .\instances
.\target\release\srvctl.exe boot
```

## Desenvolvimento

Fluxo de branches, commits e releases em [CONTRIBUTING.md](CONTRIBUTING.md); mudanças em [CHANGELOG.md](CHANGELOG.md); como o código se organiza em [docs/arquitetura.md](docs/arquitetura.md).
