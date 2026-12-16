# Liga o Docker Desktop (se preciso) e sobe os projetos do srv-local.
# Roda no login do Windows pelo atalho que o install-startup.ps1 cria.
# Log: %LOCALAPPDATA%\srv-local\start.log

$root = Split-Path -Parent $PSScriptRoot
$projects = 'gateway' #, 'openlift-backend'   # gateway primeiro: cria a rede srv-local

$log = Join-Path $env:LOCALAPPDATA 'srv-local\start.log'
New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
Start-Transcript -Path $log -Append | Out-Null

try {
    docker info *> $null
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'Iniciando o Docker Desktop...'
        Start-Process "$env:ProgramFiles\Docker\Docker\Docker Desktop.exe"
        $deadline = (Get-Date).AddMinutes(5)
        do {
            Start-Sleep 5
            docker info *> $null
        } until ($LASTEXITCODE -eq 0 -or (Get-Date) -gt $deadline)
        if ($LASTEXITCODE -ne 0) { throw 'O Docker não respondeu em 5 minutos.' }
    }

    foreach ($p in $projects) {
        Write-Host "Subindo $p..."
        # --pull missing: no boot a rede pode ainda não estar pronta; atualizar a
        # imagem fica para o "docker compose pull" manual.
        docker compose -f (Join-Path $root "instances\$p\compose.yaml") up -d --pull missing
        if ($LASTEXITCODE -ne 0) { throw "Falha ao subir $p." }
    }
    Write-Host 'Tudo no ar.'
}
catch {
    Write-Host "ERRO: $_"
    exit 1
}
finally {
    Stop-Transcript | Out-Null
}
