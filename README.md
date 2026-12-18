# srv-local

Servidor de casa: projetos em Docker Compose expostos pela Cloudflare em subdomínios do seu domínio (nos exemplos, `exemplo.com`), gerenciados por um app em Rust que fica na bandeja do Windows.

```
Internet → Cloudflare (<sub>.exemplo.com) → cloudflared → nginx → instância
```

O app substitui o que antes era feito à mão: ligar o Docker no login, subir os projetos em ordem, escrever o site do nginx de cada subdomínio, atualizar imagens, olhar logs e criar projetos novos.

## Conceitos

| | |
|---|---|
| **Pasta de instâncias** | Onde ficam as suas instâncias: por padrão `%USERPROFILE%\srv-local`, fora do repositório do app. Veja [Pasta de instâncias](#pasta-de-instâncias). |
| **Instância** | Uma subpasta da pasta de instâncias com `compose.yaml` e `srv.toml`. É um projeto do Compose. |
| **`srv.toml`** | O que o app sabe da instância: descrição, se está ligada, ordem de subida, a rota opcional (com Access) e os hooks. Veja [docs/instancias.md](docs/instancias.md). |
| **Gateway** | A instância `gateway` (cloudflared + nginx), criada a partir do modelo em [`examples/gateway`](examples/gateway/). Sobe primeiro e cria a rede `srv-local`. |
| **Ligada** | Sobe no login e, se tiver `[route]`, ganha site no gateway. Desligada fica parada e fora do gateway. |
| **Domínio** | O domínio-base dos subdomínios, escolhido entre as zonas da sua conta Cloudflare e guardado no `config.toml` do usuário, não no repositório. Veja [Domínio](#domínio). |

## Pasta de instâncias

As instâncias são suas, não do repositório: o repositório só traz modelos em [`examples/`](examples/) (o gateway e a instância de exemplo [`whoami`](examples/whoami/)). Assim, atualizar o app ou o checkout nunca mexe nos seus `compose.yaml`, `srv.toml` e `.env`, e uma mudança de formato na `main` não quebra a versão instalada.

A pasta é escolhida nesta ordem: a variável `SRV_LOCAL_ROOT`, o `root` do `%APPDATA%\srv-local\config.toml` e, sem nenhum dos dois, `%USERPROFILE%\srv-local`. Na primeira execução sem pasta gravada, o app e o `srvctl` criam `%USERPROFILE%\srv-local` com o gateway do modelo (que vai embutido no executável) e gravam o `root` no `config.toml`. Não há nada para editar. Se a pasta padrão já existir com conteúdo, ela é usada como está.

O padrão fica fora do OneDrive (que sincroniza Documentos e atrapalha as pastas montadas nos containers) e fora de `%LOCALAPPDATA%\SrvLocal`, que o desinstalador apaga.

```powershell
srvctl root                                   # mostra a pasta e de onde ela veio
srvctl root D:\srv                            # usa uma pasta que já existe
srvctl root migrate $env:USERPROFILE\srv-local # copia a pasta atual para outra e passa a usar a nova
```

### Migrar uma pasta que já existe

Até a 0.4, a pasta de instâncias costumava ser o `instances/` do próprio checkout do repositório. Ele saiu do repositório: migre **antes** de atualizar o checkout, senão o `git pull` apaga os arquivos versionados do gateway que estão em uso.

```powershell
srvctl self-update                             # root migrate chegou na 0.5.0
srvctl root migrate $env:USERPROFILE\srv-local
srvctl ls                                      # confira; o app da bandeja passa a usar a pasta nova sozinho
```

`root migrate` copia a pasta inteira (com os `.env`, os sites gerados e `_removidas/`) para o destino, que não pode existir ou tem de estar vazio, e grava o novo `root`. Ele não toca no Docker: os nomes de projeto do Compose (o `name:` ou o nome da pasta, que se mantém) e os volumes continuam os mesmos, então nenhum container para. A pasta antiga fica como estava; apague-a depois de conferir.

Instâncias que montam caminhos relativos à pasta (o gateway monta `./sites`) seguem lendo a pasta antiga até serem recriadas, e o comando lista quais são. Para o gateway, isso quer dizer que rotas novas só chegam ao nginx depois de `srvctl up gateway`, que recria só o nginx, em segundos.

## O app

`srv-local.exe` vive na bandeja do Windows. No login só o ícone aparece (sem janela) e o boot roda sozinho; clicar no ícone abre o painel, e fechar o painel volta para a bandeja. Abrir o app de novo com ele já rodando só traz a janela.

![Painel no visual Bancada, com a lista de instâncias e a ficha da instância whoami](docs/img/painel.png)

- **Instâncias**: uma linha por instância, com ponto de estado (verde no ar, ocre subindo, vermelho com problema, apagado parada), rota, containers rodando e se sobe no boot. O visual "Bancada" usa papel osso, tinta quente, acento de óxido, Barlow nos títulos e texto e IBM Plex Mono só nos dados.
- **Ficha**: rota (clicável), acesso do Cloudflare Access, pasta, hooks configurados, containers e as ações — subir/parar, reiniciar, atualizar (pull + up), ligar/desligar, logs, abrir o `.env` e remover. Só a ação principal (subir ou ligar) vem cheia de acento; o remover fica separado, à direita.
- **Nova instância**: nome, imagem, porta e subdomínio; o app cria a pasta, publica no gateway e sobe.
- **Console**: tudo que o app fez, também gravado no log, recolhido na faixa inferior; abre sozinho quando um trabalho começa ou alguma linha falha.
- **Configurações**: botão no topo do painel com tudo que é editável: pasta de instâncias, conexão e zonas da Cloudflare, subir com o Windows, versão/atualização e o `config.toml`. O status de Cloudflare e Docker no topo continua só como indicador.

![Formulário de nova instância](docs/img/nova-instancia.png)

O ícone da bandeja muda de cor com o estado geral e o menu dele tem: abrir painel, subir instâncias ligadas, sincronizar gateway, abrir pasta, abrir log, **Subir com o Windows** e sair (os containers continuam rodando).

## `srvctl`

O mesmo que o app faz, pelo terminal.

```powershell
srvctl ls                         # instâncias, se sobem no boot, estado e rota
srvctl new blog --image nginx:alpine --port 80 --subdomain blog --description "Meu blog"
srvctl up blog                    # sobe (o gateway antes, se preciso)
srvctl down blog                  # para; os volumes ficam
srvctl update blog                # pull das imagens e recria o que mudou
srvctl logs gateway -n 100 -f     # logs, acompanhando
srvctl hooks blog                 # lista os hooks da instância
srvctl hooks blog --run before_up # testa os hooks de um evento, sem executar a ação
srvctl enable blog                # liga: sobe, entra no boot e no gateway
srvctl disable blog               # desliga: sai do gateway, para e não sobe mais
srvctl remove blog                # para e move a pasta para _removidas/
srvctl sync                       # regenera os sites, recarrega o nginx e sincroniza a Cloudflare
srvctl boot                       # o que roda no login
srvctl root                       # mostra a pasta de instâncias e de onde ela vem
srvctl root migrate D:\srv        # copia a pasta de instâncias para outra e passa a usar a nova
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

Ou no painel: **CONFIGURAÇÕES** no topo, seção **Cloudflare**.

![Configurações · Cloudflare sem token](docs/img/cloudflare.png)

Permissões do token (em [API Tokens](https://dash.cloudflare.com/profile/api-tokens)): **Conta → Cloudflare Tunnel → Editar**, **Zona → DNS → Editar** e **Zona → Zona → Ler**, com a zona do seu domínio incluída em *Recursos de zona*. Para usar `[route.access]` (login antes de chegar na instância), inclua também **Conta → Access: Apps and Policies → Editar**. `CLOUDFLARE_API_TOKEN` no ambiente tem prioridade sobre o token guardado.

### Cloudflare Access por instância

Com `[route.access]` no `srv.toml`, o srv-local cria/atualiza a aplicação e a política do Cloudflare Access daquele hostname e passa a validar o JWT no `cloudflared` (`originRequest.access`). Quem não estiver na política nem chega no nginx. Sem o bloco, a rota continua pública, como antes.

```toml
[route]
subdomain = "blog"
upstream = "blog-app:80"

[route.access]                # opcional: login antes de chegar no app
emails = ["eu@exemplo.com"]    # ou domains = ["exemplo.com"], groups = ["Equipe"]
session = "24h"                # padrão 24h
```

- Pode combinar `emails`, `domains` (domínios de e-mail inteiros) e `groups` (nomes de grupos de Access já cadastrados na conta); as regras valem com OU.
- O srv-local só mexe nas aplicações de Access cujo nome começa com `srv-local · `; uma aplicação sua no mesmo hostname vira erro, sem sobrescrita. Tirar o bloco, desligar ou remover a instância apaga a aplicação do srv-local na próxima sincronização.
- A aplicação é criada no **Zero Trust** da conta Cloudflare; o token precisa da permissão **Conta → Access: Apps and Policies → Editar** (as demais rotas continuam funcionando sem ela).
- O certificado grátis continua valendo: `blog.exemplo.com` sim, `blog.srv.exemplo.com` não.

### Domínio

O domínio não vem no repositório: cada um usa o seu. Ao conectar, o srv-local lista as zonas que o token enxerga:

| Zonas no token | O que acontece |
|---|---|
| **nenhuma** | A conexão é recusada com o motivo: falta **Zona → Zona → Ler** e **Zona → DNS → Editar** na zona do seu domínio. |
| **uma** | Ela vira o domínio sozinha. |
| **várias** | Você escolhe: em **Configurações**, na seção **Cloudflare** do painel (clique na zona; o acento marca a em uso) ou com `srvctl domain set exemplo.com`. |

![Configurações · Cloudflare com as zonas do token e a em uso marcada](docs/img/zonas.png)

Zonas que ainda não estão ativas na Cloudflare (`pending`, por exemplo) aparecem marcadas; dá para escolher, mas o DNS só responde quando a zona ativar. `srvctl domain set` também aceita um subdomínio de uma zona (`srv.exemplo.com`), e aí as instâncias viram `<sub>.srv.exemplo.com` (lembre do limite de um nível do certificado grátis, abaixo).

O domínio fica em `%APPDATA%\srv-local\config.toml` (`domain = "exemplo.com"`). Instalações antigas tinham `[gateway] domain` no `srv.toml` do gateway: ele ainda vale enquanto o `config.toml` não tem domínio, e é copiado para lá na primeira gravação.

**Trocar de domínio** recria tudo no novo: os sites do nginx, as rotas do túnel e os CNAME. Na sincronização seguinte, os registros do domínio antigo com o comentário `gerenciado pelo srv-local` são apagados; os outros ficam.

**Sem domínio escolhido**, nada é publicado: o gateway sobe só o nginx (sem o túnel), a sincronização com a Cloudflare não faz nada além de avisar e o cabeçalho do painel mostra **DOMÍNIO · ESCOLHER**.

Daí em diante, ligar, desligar, criar ou remover uma instância já publica ou tira o endereço dela. Detalhes:

- **Um nome por instância, sem curinga.** O certificado grátis da Cloudflare cobre só um nível (`blog.exemplo.com` sim, `blog.srv.exemplo.com` não).
- **O túnel é do srv-local.** As rotas dele são reescritas a cada sincronização; rotas criadas à mão no painel somem.
- **DNS com cuidado.** O srv-local só apaga registros com o comentário `gerenciado pelo srv-local`. CNAME de outro túnel é reapontado; qualquer outro registro com o mesmo nome vira erro, sem mexer.
- **Sem internet no boot**, o gateway sobe com o token do túnel guardado da última vez. Sem API token, vale o `TUNNEL_TOKEN` do `gateway/.env` na pasta de instâncias, como antes.

## Scripts (hooks) nas ações

Cada instância pode rodar comandos antes/depois de subir, parar, reiniciar, atualizar, ligar, desligar e no boot:

```toml
[hooks]
before_up = ["git -C C:/caminho/do/projeto pull --ff-only"]
after_up = [{ run = "pwsh -File notify.ps1", cwd = "scripts", timeout_secs = 30 }]
```

- Eventos: `before_` e `after_` de `up`, `down`, `restart`, `update`, `enable`, `disable`, e `before_boot`/`after_boot` no boot.
- Rodam no PowerShell, sem janela de console, na pasta da instância (ou no `cwd`, relativo a ela), com a saída indo para o console do painel, o terminal do `srvctl` e o `srv-local.log`.
- Falha num `before_*` cancela a ação (nenhum hook seguinte roda); falha num `after_*` só vira aviso, porque a ação já terminou. Timeout padrão de 120 s por comando (`timeout_secs` para mudar); ao estourar, o processo é encerrado e o hook falha.
- `srvctl hooks <instância>` lista o que está configurado; `srvctl hooks <instância> --run before_up` roda um evento sem executar a ação. A ficha no painel também mostra os hooks.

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

Na primeira abertura, o app cria a pasta de instâncias em `%USERPROFILE%\srv-local`, com o gateway pronto ([Pasta de instâncias](#pasta-de-instâncias)). Para usar outra, `srvctl root <pasta>` ou `srvctl root migrate <pasta>`.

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

.\target\release\srvctl.exe root              # cria %USERPROFILE%\srv-local com o gateway, se preciso
.\target\release\srvctl.exe cloudflare login  # API token; escolhe o domínio se houver uma zona só
Copy-Item -Recurse examples\whoami $env:USERPROFILE\srv-local\whoami   # opcional: a instância de exemplo
.\target\release\srvctl.exe enable whoami     # whoami.<seu domínio>
.\target\release\srvctl.exe boot
```

Para testar sem mexer na sua pasta de instâncias, aponte `SRV_LOCAL_ROOT` para outra (a variável vale mais que o `config.toml` e nunca é gravada).

## Desenvolvimento

Fluxo de branches, commits e releases em [CONTRIBUTING.md](CONTRIBUTING.md); mudanças em [CHANGELOG.md](CHANGELOG.md); como o código se organiza em [docs/arquitetura.md](docs/arquitetura.md).
