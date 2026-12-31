<#
.SYNOPSIS
  Desfaz o deploy-dev.ps1: apaga da pasta do jogo os arquivos copiados (lista em <jogo>\ModBridge.deploy.json),
  devolve os arquivos originais que tinham sido guardados em <jogo>\ModBridge.deploy-backup\ e restaura o Plugins.txt.
#>
[CmdletBinding()]
param(
    [string]$GameDir = 'C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition'
)

$ErrorActionPreference = 'Stop'
$manifestPath = Join-Path $GameDir 'ModBridge.deploy.json'
$backupDir = Join-Path $GameDir 'ModBridge.deploy-backup'
if (-not (Test-Path $manifestPath)) { Write-Host "Nada a desfazer ($manifestPath não existe)"; exit 0 }
$manifest = Get-Content -Raw $manifestPath | ConvertFrom-Json

foreach ($rel in @($manifest.files)) {
    $dst = Join-Path $GameDir $rel
    if (Test-Path $dst) { Remove-Item -Force $dst; Write-Host "  - $rel" }
}
foreach ($rel in @($manifest.backups)) {
    $bak = Join-Path $backupDir $rel
    if (Test-Path $bak) { Copy-Item -Force $bak (Join-Path $GameDir $rel); Write-Host "  + $rel (original)" }
}
if ($manifest.pluginsTxt) {
    $bak = Join-Path $backupDir 'Plugins.txt'
    if (Test-Path $bak) { Copy-Item -Force $bak $manifest.pluginsTxt }
    else { Remove-Item -Force $manifest.pluginsTxt -ErrorAction SilentlyContinue }
    Write-Host "  Plugins.txt restaurado"
}
# O plugin grava o cache de assinaturas que precisou varrer (offsets\<versão>.generated.toml): não é do deploy, mas
# é do ModBridge.
$generated = Join-Path $GameDir 'Data\SKSE\Plugins\ModBridge\offsets'
if (Test-Path $generated) {
    Get-ChildItem -File $generated -Filter '*.generated.toml' | ForEach-Object { Remove-Item -Force $_.FullName; Write-Host "  - $($_.Name) (gerado pelo plugin)" }
}
# Pastas que ficaram vazias (ex.: Data\SKSE\Plugins\ModBridge\offsets, Data\Meshes\modbridge\avatar\twist).
$dirs = @($manifest.files) | ForEach-Object { Split-Path -Parent $_ } | Where-Object { $_ } | Sort-Object -Unique
foreach ($rel in $dirs) {
    $d = $rel
    while ($d -and $d -ne 'Data') {
        $p = Join-Path $GameDir $d
        if ((Test-Path $p) -and -not (Get-ChildItem -Force $p)) { Remove-Item -Force $p } else { break }
        $d = Split-Path -Parent $d
    }
}
Remove-Item -Recurse -Force $backupDir -ErrorAction SilentlyContinue
Remove-Item -Force $manifestPath
Write-Host 'OK: deploy desfeito'
