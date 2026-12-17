# Modelos

Estas pastas são modelos, não instâncias em uso. As instâncias de verdade ficam na pasta de instâncias do usuário (por padrão `%USERPROFILE%\srv-local`; `srvctl root` mostra qual), fora do repositório.

| Pasta | Para quê |
|---|---|
| [`gateway/`](gateway/) | O gateway (cloudflared + nginx). Vai embutido no executável: na primeira execução sem pasta de instâncias, o srv-local cria a pasta com uma cópia dele. |
| [`whoami/`](whoami/) | Uma instância de exemplo publicada num subdomínio. Copie a pasta para a sua pasta de instâncias e ligue com `srvctl enable whoami`. |

Mudar um arquivo de `gateway/` muda o modelo das próximas pastas criadas; as que já existem não são tocadas.
