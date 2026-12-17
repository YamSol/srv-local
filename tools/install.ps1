# Instala o srv-local pelo Setup da release do GitHub, sem perguntas.
#
#   pwsh -File tools/install.ps1                  # última release
#   pwsh -File tools/install.ps1 -Version v0.3.0
#
# Para a maioria das pessoas basta baixar e abrir o SrvLocal-win-Setup.exe da
# release. Este script serve para instalar de um terminal e para migrar a
# instalação antiga (0.2.x, extraída em %LOCALAPPDATA%\Programs\srv-local):
# fecha o app, roda o Setup em silêncio, abre o app na bandeja, grava a pasta de instâncias se ainda
# não houver uma gravada e apaga a pasta antiga. O Setup instala em
# %LOCALAPPDATA%\SrvLocal, cria os atalhos, liga o autostart e abre o app na
# bandeja. Depois disso o próprio app se atualiza.

param(
    [string]$Version = '',
    # Pasta de instâncias que já existe. Sem ela, o srvctl usa (e cria, com o
    # gateway do modelo) %USERPROFILE%\srv-local.
    [string]$Root = ''
)

$ErrorActionPreference = 'Stop'
$repo = 'YamSol/srv-local'
$setupName = 'SrvLocal-win-Setup.exe'
$old = Join-Path $env:LOCALAPPDATA 'Programs\srv-local'
$installed = Join-Path $env:LOCALAPPDATA 'SrvLocal\current'

$tmp = Join-Path ([IO.Path]::GetTempPath()) "srv-local-install-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    $url = if ($Version) {
        "https://github.com/$repo/releases/download/$Version/$setupName"
    } else {
        "https://github.com/$repo/releases/latest/download/$setupName"
    }
    Write-Host "Baixando $url"
    $setup = Join-Path $tmp $setupName
    Invoke-WebRequest $url -OutFile $setup -UseBasicParsing

    $running = Get-Process srv-local -ErrorAction SilentlyContinue
    if ($running) {
        Write-Host 'Fechando o srv-local aberto...'
        $running | Stop-Process -Force
        Start-Sleep 1
    }

    Write-Host 'Instalando...'
    # Sem argumentos para o app depois de `--`: o Setup do Velopack 1.2.161 entra
    # em pânico com eles e fica parado. Em silêncio ele também não abre o app,
    # que é aberto abaixo. Espera só o Setup (Start-Process -Wait esperaria
    # também os filhos).
    $proc = Start-Process $setup -ArgumentList '--silent' -PassThru
    $proc.WaitForExit()
    if ($proc.ExitCode -ne 0) { throw "o Setup saiu com código $($proc.ExitCode)" }

    # Pasta de instâncias: grava só se ainda não houver uma no config.toml.
    $srvctl = Join-Path $installed 'srvctl.exe'
    Push-Location $env:TEMP
    try { $current = & $srvctl root 2>$null } finally { Pop-Location }
    if ($Root -and -not ($current -match '\(config\.toml\)') -and (Test-Path $Root)) {
        & $srvctl root $Root
    }

    if (Test-Path $old) {
        Write-Host "Apagando a instalação antiga em $old"
        Remove-Item -Recurse -Force -LiteralPath $old
    }
    Start-Process (Join-Path $installed 'srv-local.exe') -ArgumentList '--background'
    Write-Host "Instalado em $(Split-Path -Parent $installed); srv-local rodando na bandeja."
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
