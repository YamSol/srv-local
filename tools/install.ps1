# Instala (ou atualiza) o srv-local a partir de uma release do GitHub.
#
#   pwsh -File tools/install.ps1                  # última release
#   pwsh -File tools/install.ps1 -Version v0.1.0
#
# Fecha o app se estiver aberto, extrai os executáveis em
# %LOCALAPPDATA%\Programs\srv-local, grava a pasta de instâncias, liga o
# autostart e abre o app só na bandeja. Precisa do gh autenticado (repo privado).

param(
    [string]$Version = '',
    [string]$Root = (Join-Path (Split-Path -Parent $PSScriptRoot) 'instances'),
    [string]$Dest = (Join-Path $env:LOCALAPPDATA 'Programs\srv-local')
)

$ErrorActionPreference = 'Stop'
$repo = 'YamSol/srv-local'

$tmp = Join-Path ([IO.Path]::GetTempPath()) "srv-local-install-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    Write-Host "Baixando a release $(if ($Version) { $Version } else { 'mais nova' })..."
    $ghArgs = @('release', 'download')
    if ($Version) { $ghArgs += $Version }
    $ghArgs += @('--repo', $repo, '--pattern', '*-windows-x64.zip*', '--dir', $tmp)
    gh @ghArgs
    if ($LASTEXITCODE -ne 0) { throw 'gh release download falhou.' }

    $zip = Get-ChildItem $tmp -Filter '*.zip' | Select-Object -First 1
    $expected = (Get-Content "$($zip.FullName).sha256" -Raw).Split(' ')[0].Trim()
    $actual = (Get-FileHash $zip.FullName -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "SHA-256 não confere: $actual" }

    $running = Get-Process srv-local -ErrorAction SilentlyContinue
    if ($running) {
        Write-Host 'Fechando o srv-local aberto...'
        $running | Stop-Process -Force
        Start-Sleep 1
    }

    New-Item -ItemType Directory -Force $Dest | Out-Null
    Expand-Archive $zip.FullName -DestinationPath $Dest -Force
    Write-Host "Instalado em $Dest"

    $srvctl = Join-Path $Dest 'srvctl.exe'
    & $srvctl root $Root
    & $srvctl autostart on
    Start-Process (Join-Path $Dest 'srv-local.exe') -ArgumentList '--background'
    Write-Host 'srv-local rodando na bandeja.'
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
