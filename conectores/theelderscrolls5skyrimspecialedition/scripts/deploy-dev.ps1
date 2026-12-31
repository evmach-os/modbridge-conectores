<#
.SYNOPSIS
  Copia o SKSE64 e o ModBridge (dist/) para a pasta do Skyrim SE, para testar. Desfaz com undeploy-dev.ps1.

.DESCRIPTION
  Copia, nesta ordem:
    - SKSE64 (plugin/.deps/skse-dist, layout do arquivo oficial): skse64_loader.exe, skse64_1_7_104.dll e os .pex do
      SKSE em Data\Scripts (sem eles as funções Papyrus do SKSE não existem no jogo);
    - conectores/theelderscrolls5skyrimspecialedition/dist/Data/**: ModBridge.dll, ModBridge.toml, offsets, MB_*.pex e ModBridge.esp, o que existir.
  Arquivo que já existia no jogo e é diferente vai para <jogo>\ModBridge.deploy-backup\ antes de ser sobrescrito.
  A lista do que foi copiado fica em <jogo>\ModBridge.deploy.json (o undeploy-dev.ps1 lê dali).
  Com -Activate, põe ModBridge.esp no Plugins.txt (%LOCALAPPDATA%\Skyrim Special Edition) e anota para desfazer.
#>
[CmdletBinding()]
param(
    [string]$GameDir = 'C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition',
    [switch]$Activate,
    [switch]$NoSkse
)

$ErrorActionPreference = 'Stop'
$skyrim = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $skyrim 'dist'
$skseDist = Join-Path $skyrim 'plugin\.deps\skse-dist'
$manifestPath = Join-Path $GameDir 'ModBridge.deploy.json'
$backupDir = Join-Path $GameDir 'ModBridge.deploy-backup'

if (-not (Test-Path (Join-Path $GameDir 'SkyrimSE.exe'))) { throw "SkyrimSE.exe não encontrado em $GameDir" }

$manifest = [ordered]@{ deployedAt = (Get-Date).ToString('o'); files = @(); backups = @(); pluginsTxt = $null }
if (Test-Path $manifestPath) {
    # Deploy anterior: mantém os backups originais (o "antes do ModBridge") e soma os arquivos.
    $old = Get-Content -Raw $manifestPath | ConvertFrom-Json
    $manifest.files = @($old.files)
    $manifest.backups = @($old.backups)
    $manifest.pluginsTxt = $old.pluginsTxt
}

function Copy-Tracked([string]$src, [string]$rel) {
    $dst = Join-Path $GameDir $rel
    New-Item -ItemType Directory -Force (Split-Path -Parent $dst) | Out-Null
    if ((Test-Path $dst) -and ($manifest.files -notcontains $rel)) {
        $same = (Get-FileHash $src).Hash -eq (Get-FileHash $dst).Hash
        if (-not $same) {
            $bak = Join-Path $backupDir $rel
            New-Item -ItemType Directory -Force (Split-Path -Parent $bak) | Out-Null
            Copy-Item -Force $dst $bak
            $script:manifest.backups += $rel
        } else {
            return   # já era igual e não é nosso: não anota (o undeploy não apaga)
        }
    }
    Copy-Item -Force $src $dst
    if ($script:manifest.files -notcontains $rel) { $script:manifest.files += $rel }
    Write-Host "  $rel"
}

if (-not $NoSkse) {
    if (-not (Test-Path $skseDist)) { throw "SKSE não encontrado em $skseDist (rode scripts/fetch-deps.ps1)" }
    Write-Host '== SKSE64'
    Get-ChildItem -File -LiteralPath $skseDist | Where-Object { $_.Extension -in '.exe', '.dll' } |
        ForEach-Object { Copy-Tracked $_.FullName $_.Name }
    $skseScripts = Join-Path $skseDist 'Data\Scripts'
    if (Test-Path $skseScripts) {
        Get-ChildItem -File $skseScripts -Filter *.pex | ForEach-Object { Copy-Tracked $_.FullName "Data\Scripts\$($_.Name)" }
    }
}

Write-Host '== ModBridge (dist)'
$distData = Join-Path $dist 'Data'
if (-not (Test-Path $distData)) { throw "dist vazio: rode scripts/build.ps1" }
Get-ChildItem -File -Recurse $distData | Where-Object { $_.Extension -ne '.pdb' } | ForEach-Object {
    $rel = 'Data' + $_.FullName.Substring($distData.Length)
    Copy-Tracked $_.FullName $rel
}

# Avatares (mb-avatar): dist/avatar/{meshes,textures}/modbridge/avatar/... → Data\Meshes\..., Data\Textures\...
# (os .esp.toml/.json do mb-avatar e as prévias .png não vão para o jogo; dos .json, só os <nome>.physics.json da
# física de tecido e os <nome>.mouth.json da boca, que o plugin lê ao lado do .nif).
$avatar = Join-Path $dist 'avatar'
foreach ($kind in @(@('meshes', 'Meshes'), @('textures', 'Textures'))) {
    $src = Join-Path $avatar $kind[0]
    if (-not (Test-Path $src)) { continue }
    Get-ChildItem -File -Recurse $src | Where-Object { $_.Extension -in '.nif', '.dds', '.tri' -or $_.Name -like '*.physics.json' -or $_.Name -like '*.mouth.json' } | ForEach-Object {
        Copy-Tracked $_.FullName ("Data\$($kind[1])" + $_.FullName.Substring($src.Length))
    }
}

if ($Activate -and (Test-Path (Join-Path $GameDir 'Data\ModBridge.esp'))) {
    $pluginsTxt = Join-Path $env:LOCALAPPDATA 'Skyrim Special Edition\Plugins.txt'
    $lines = @()
    if (Test-Path $pluginsTxt) { $lines = @(Get-Content $pluginsTxt) }
    if (-not ($lines | Where-Object { $_ -match '^\*?ModBridge\.esp$' })) {
        if (-not $manifest.pluginsTxt) {
            $bak = Join-Path $backupDir 'Plugins.txt'
            New-Item -ItemType Directory -Force $backupDir | Out-Null
            if (Test-Path $pluginsTxt) { Copy-Item -Force $pluginsTxt $bak }
            $manifest.pluginsTxt = $pluginsTxt
        }
        New-Item -ItemType Directory -Force (Split-Path -Parent $pluginsTxt) | Out-Null
        Add-Content -Encoding ascii $pluginsTxt '*ModBridge.esp'
        Write-Host "  Plugins.txt: *ModBridge.esp"
    }
}

$manifest | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 $manifestPath
Write-Host "OK: $($manifest.files.Count) arquivo(s) do ModBridge/SKSE na pasta do jogo; lista em $manifestPath"
