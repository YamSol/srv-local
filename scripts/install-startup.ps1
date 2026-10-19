# Cria o atalho na pasta Inicializar do Windows que roda o start.ps1 no login.
# Para desfazer: apague "srv-local.lnk" em shell:startup.

$pwsh = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\pwsh.exe'   # alias estável do PowerShell 7
$script = Join-Path $PSScriptRoot 'start.ps1'
$lnk = Join-Path ([Environment]::GetFolderPath('Startup')) 'srv-local.lnk'

$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
$shortcut.TargetPath = $pwsh
$shortcut.Arguments = "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$script`""
$shortcut.WorkingDirectory = $PSScriptRoot
$shortcut.WindowStyle = 7   # minimizado
$shortcut.Description = 'Sobe o Docker e os projetos do srv-local'
$shortcut.Save()

Write-Host "Atalho criado: $lnk"
