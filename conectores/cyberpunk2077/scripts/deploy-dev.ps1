<#
.SYNOPSIS
  Copia o ModBridge (dist/) para a pasta do Cyberpunk 2077, ou tira com -Remove. Não sobrescreve arquivo que não seja nosso.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$GameDir, [switch]$Remove)

$ErrorActionPreference = 'Stop'
$source = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist\bin\x64'
$target = Join-Path $GameDir 'bin\x64'
$manifest = Join-Path $target 'modbridge-dev.json'
if (-not (Test-Path -LiteralPath (Join-Path $target 'Cyberpunk2077.exe'))) { throw "Cyberpunk2077.exe não encontrado em $target" }
if (Get-Process Cyberpunk2077 -ErrorAction SilentlyContinue) { throw 'feche o jogo antes' }
if (Test-Path -LiteralPath (Join-Path $target 'modbridge-install.json')) { throw 'instalado pelo Studio: remova por lá, em Jogos e mods' }

# O que copiamos da última vez, com o hash: só isso pode ser trocado ou apagado.
$ours = @{}
if (Test-Path -LiteralPath $manifest) {
    (Get-Content -Raw -LiteralPath $manifest | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $ours[$_.Name] = $_.Value }
}
function Test-Ours([string]$path, [string]$name) { $ours[$name] -eq (Get-FileHash -LiteralPath $path).Hash }

if ($Remove) {
    foreach ($name in $ours.Keys) {
        $path = Join-Path $target $name
        if (-not (Test-Path -LiteralPath $path)) { continue }
        if (Test-Ours $path $name) { Remove-Item -LiteralPath $path; "tirado: $name" } else { "mantido, mudou depois da cópia: $name" }
    }
    if (Test-Path -LiteralPath $manifest) { Remove-Item -LiteralPath $manifest }
    'o modbridge.log fica, para consulta'
    return
}

$files = @(Get-ChildItem -LiteralPath $source -Filter *.dll)
if (-not $files) { throw "nada em $source" }
foreach ($f in $files) {
    $path = Join-Path $target $f.Name
    if ((Test-Path -LiteralPath $path) -and -not (Test-Ours $path $f.Name)) { throw "$($f.Name) já existe e não é nosso; nada foi copiado" }
}
# Anota antes de copiar: se a cópia parar no meio, o -Remove ainda sabe o que tirar.
$next = [ordered]@{}
foreach ($f in $files) { $next[$f.Name] = (Get-FileHash -LiteralPath $f.FullName).Hash }
$next | ConvertTo-Json | Set-Content -Encoding utf8 -LiteralPath $manifest
foreach ($f in $files) { Copy-Item -LiteralPath $f.FullName -Destination $target -Force; "copiado: $($f.Name)" }
