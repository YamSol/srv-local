# Arquitetura

Um crate, uma biblioteca e dois executáveis.

```
src/
├── lib.rs           núcleo compartilhado
├── config.rs        config.toml: pasta de instâncias, domínio e pasta de dados do app
├── root.rs          pasta de instâncias padrão, modelo do gateway embutido e migração
├── manifest.rs      srv.toml
├── instance.rs      descoberta das instâncias em ordem de boot
├── gateway.rs       sites do nginx gerados a partir das rotas
├── hooks.rs         comandos do [hooks] antes/depois das ações (PowerShell, timeout)
├── cloudflare.rs    túnel, rotas, DNS e Access pela API da Cloudflare
├── secret.rs        tokens no Gerenciador de Credenciais do Windows
├── update.rs        instalação e atualização do próprio app (Velopack)
├── docker.rs        docker / docker compose pelo CLI, sem console
├── scaffold.rs      criação e arquivamento de instâncias
├── manager.rs       operações de alto nível (boot, subir, ligar, criar…)
├── journal.rs       log em %LOCALAPPDATA%\srv-local\srv-local.log
├── main.rs          srv-local.exe: app de bandeja
├── app/             bandeja (tray.rs), painel (window.rs), fila de trabalhos (backend.rs),
│                    tema (theme.rs), ícone desenhado (icon.rs), cópia única (single.rs)
└── bin/srvctl.rs    srvctl.exe: linha de comando
```

## Decisões

**Docker pelo CLI, não pela API.** O app chama `docker compose` como se fazia à mão. Assim `.env`, `pull_policy`, `depends_on`, healthchecks e o `name:` de cada compose valem sem reimplementar nada, e qualquer coisa que o app faça pode ser repetida no terminal. Os processos rodam com `CREATE_NO_WINDOW` para não piscar console.

**Estado em arquivos, não em banco.** A verdade é o que está na pasta de instâncias: `compose.yaml`, `srv.toml` e `.env` de cada instância. O app não guarda estado próprio além do `config.toml` (a pasta de instâncias, o domínio escolhido e os domínios antigos ainda por limpar) e do log.

**Instâncias do usuário, fora do repositório.** O repositório traz só modelos (`examples/`); as instâncias e o domínio são de quem usa, não do projeto. A pasta padrão é `%USERPROFILE%\srv-local`, criada na primeira execução com o gateway do modelo, que vai embutido no executável (`include_str!`) para o app instalado não depender de um checkout. Antes, a pasta de instâncias do dono era o `instances/` do próprio checkout, e uma mudança de formato na `main` quebrava o app instalado na versão anterior. `srvctl root migrate` só copia arquivos e grava o `root`: os projetos do Compose são identificados pelo nome, não pela pasta, e os volumes nomeados são do Docker, então os containers não param.

**Sites gerados com marcador.** Os `.conf` gerados começam com `# gerado pelo srv-local`. O app só apaga ou sobrescreve arquivos com o marcador; os escritos à mão ficam intactos, e um arquivo à mão com o nome de um que seria gerado é erro, não sobrescrita.

**Remover não apaga.** Remover uma instância move a pasta para `_removidas/`. Volumes do Docker só são apagados quando se pede explicitamente.

**Dois executáveis.** `srv-local.exe` usa o subsistema `windows` (sem console) para poder subir no login só na bandeja; `srvctl.exe` é um programa de console comum. Os dois passam pelo mesmo `Manager`.

**Bandeja sem janela.** A thread principal alterna entre um laço de mensagens do Win32 (só o ícone, nenhuma janela criada) e o `eframe` com o painel aberto. Assim o login não pisca janela nenhuma, e fechar o painel libera a janela de verdade em vez de só escondê-la.

**Nada bloqueia a interface.** Operações rodam numa fila em outra thread, uma de cada vez; outra thread lê o estado do Docker (4 s com o painel aberto, 20 s na bandeja). As duas acordam a janela e a bandeja quando algo muda.

**Visual próprio: "Bancada".** Instrumento de oficina em luz de dia: papel osso, tinta quente, acento de óxido e cores de estado com significado próprio (verde no ar, ocre subindo, vermelho problema). Barlow Semi Condensed nos títulos, Barlow no texto e IBM Plex Mono só nos dados, todas embutidas. Linhas de 1 px, cantos de 2 px, um único botão cheio de acento por ação principal e o remover separado. O ícone é desenhado em código e muda o LED conforme o estado.

**Cloudflare pela API, segredos fora de arquivo.** O API token e o token do túnel ficam no Gerenciador de Credenciais do Windows, não no repositório nem no `.env`. A sincronização é idempotente: compara as rotas do túnel e o DNS com as instâncias publicadas e só muda a diferença. Ela roda junto com a geração dos sites; uma falha da API vira aviso para não segurar o boot, e o gateway sobe com o último token do túnel guardado. O domínio sai das zonas que o token enxerga (`cloudflare::choose_zone`), e a troca de domínio é planejada por funções puras e testadas, como o resto do DNS: `plan_dns` acerta a zona atual e `plan_cleanup` apaga, na zona antiga, só os registros com o comentário do srv-local.

**Configurações numa página só.** Tudo que o usuário pode editar no app mora em **Configurações**: pasta de instâncias, Cloudflare (token, zonas, domínio), subir com o Windows, versão/atualização e o `config.toml`. O status de Cloudflare e Docker no cabeçalho é só indicador; a entrada é o botão explícito **CONFIGURAÇÕES**, sem depender de descobrir que um rótulo é clicável.

**Hooks no núcleo, não no app.** `[hooks]` roda dentro do `Manager`, então o painel, a bandeja e o `srvctl` disparam os mesmos comandos com as mesmas regras (falha de `before_*` cancela, falha de `after_*` avisa, timeout mata o processo). A saída usa o mesmo `Sink` do Docker e cai no console e no log sem caminho paralelo.

**Access pela API, validado no túnel.** Cada `[route.access]` vira uma aplicação de Access com política inline (`srv-local · <hostname>`) e uma regra de ingress com `originRequest.access` (`teamName` + `audTag`), então o `cloudflared` recusa quem não tem JWT válido antes de chegar no nginx. A comparação do ingress inclui o bloco de Access, e as aplicações com o prefixo do srv-local que somem das rotas são apagadas. Token sem permissão de Access não quebra quem não usa o bloco: a API de Access só é obrigatória quando há rota protegida.

**Instalador e atualização pelo Velopack.** A release traz um `Setup.exe` do [Velopack](https://velopack.io): instala por usuário em `%LOCALAPPDATA%\SrvLocal\current`, sem admin, com atalhos e desinstalador. O `srv-local.exe` chama `VelopackApp::build().run()` antes de tudo, e é ali que rodam os ganchos de instalação (ligar o autostart) e desinstalação (desligar). O app lê o feed `releases.win.json` das releases públicas do GitHub, baixa o pacote (delta quando a release anterior também é do Velopack) e reinicia pelo `Update.exe`. Os containers não dependem do processo do app, então atualizar não derruba nada. Fora de uma instalação do Setup (`cargo run`, zip solto), a atualização só responde "não instalado".
