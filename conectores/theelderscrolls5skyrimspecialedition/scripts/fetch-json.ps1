<#
.SYNOPSIS
  Baixa o nlohmann/json (single header) numa versão fixa, confere o SHA-256 e grava em plugin/.deps/json.

.DESCRIPTION
  Dependência só de compilação do plugin SKSE (ModBridge.dll): JSON do mb-shim (mb_shim.h). Licença MIT.
  Idempotente: se o arquivo já existe com o hash certo, não baixa de novo.
  (O integrador pode juntar este passo ao scripts/fetch-deps.ps1, que baixa o SKSE e o common.)
#>
[CmdletBinding()]
param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$Version = '3.11.3'
$Url = "https://github.com/nlohmann/json/releases/download/v$Version/json.hpp"
$Sha256 = '9BEA4C8066EF4A1C206B2BE5A36302F8926F7FDC6087AF5D20B417D0CF103EA6'

$root = Split-Path -Parent $PSScriptRoot          # conectores/theelderscrolls5skyrimspecialedition
$dest = Join-Path $root 'plugin\.deps\json\nlohmann'
$file = Join-Path $dest 'json.hpp'

function Get-Sha256([string]$path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToUpperInvariant()
}

if ((Test-Path $file) -and -not $Force) {
    if ((Get-Sha256 $file) -eq $Sha256) {
        Write-Host "nlohmann/json $Version já presente: $file"
        exit 0
    }
    Write-Warning "json.hpp com hash diferente; baixando de novo"
}

New-Item -ItemType Directory -Force $dest | Out-Null
$tmp = "$file.download"
Write-Host "Baixando nlohmann/json $Version..."
Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $tmp
$got = Get-Sha256 $tmp
if ($got -ne $Sha256) {
    Remove-Item -Force $tmp
    throw "SHA-256 não confere para json.hpp: esperado $Sha256, veio $got"
}
Move-Item -Force $tmp $file
Write-Host "OK: $file"
