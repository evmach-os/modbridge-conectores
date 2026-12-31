<#
.SYNOPSIS
  Compila o plugin SKSE do ModBridge (ModBridge.dll, Release) e copia para conectores/theelderscrolls5skyrimspecialedition/dist/ (espelho da pasta do jogo).

.DESCRIPTION
  1. mb-shim (Rust, staticlib): cargo build -p mb-shim --release --target-dir bridge/target/shim (pule com -SkipShim).
  2. nlohmann/json (scripts/fetch-json.ps1), se faltar.
  3. CMake (gerador do VS 18 2026 ou, sem ele, do VS 17 2022, x64) em plugin/build, Release.
  4. Copia para dist/Data/SKSE/Plugins: ModBridge.dll (o .pdb fica em plugin/build/Release), ModBridge.toml (o padrão de plugin/ModBridge.toml) e
     ModBridge/offsets/<versão>.toml; e o esp/ModBridge.esp do conector (versionado) para dist/Data, para o deploy nunca levar
     um .esp antigo (aconteceu na fase de verificação). Não mexe no resto do dist/ (.pex e avatares são de outras etapas).
  Pré-requisito: scripts/fetch-deps.ps1 (SKSE64 + common em plugin/.deps).
#>
[CmdletBinding()]
param(
    [switch]$SkipShim,
    [switch]$Clean,
    [string]$CMake = 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
)

$ErrorActionPreference = 'Stop'
$skyrim = Split-Path -Parent $PSScriptRoot
$repo = if ($env:MODBRIDGE_RAIZ) { $env:MODBRIDGE_RAIZ } else { Join-Path $skyrim '..\..\..\modbridge' } # a pasta do ModBridge
$plugin = Join-Path $skyrim 'plugin'
$build = Join-Path $plugin 'build'
$dist = Join-Path $skyrim 'dist'

$generator = 'Visual Studio 18 2026'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (Test-Path $vswhere) {
    $cpp = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
    if (-not (& $vswhere -products * -prerelease -version '[18.0,19.0)' -requires $cpp -property installationPath) -and
        (& $vswhere -products * -version '[17.0,18.0)' -requires $cpp -property installationPath)) {
        $generator = 'Visual Studio 17 2022'
    }
}
if (-not (Test-Path $CMake)) { $CMake = 'cmake' }

if (-not $SkipShim) {
    Write-Host '== mb-shim (cargo, release)'
    Push-Location (Join-Path $repo 'bridge')
    try {
        & cargo build -p mb-shim --release --target-dir (Join-Path $build 'shim')
        if ($LASTEXITCODE -ne 0) { throw "cargo build -p mb-shim falhou ($LASTEXITCODE)" }
    } finally { Pop-Location }
}

if (-not (Test-Path (Join-Path $plugin '.deps\json\nlohmann\json.hpp'))) {
    & (Join-Path $PSScriptRoot 'fetch-json.ps1')
}

if ($Clean -and (Test-Path $build)) { Remove-Item -Recurse -Force $build }

Write-Host '== CMake (Release)'
& $CMake -S $plugin -B $build -G $generator -A x64 "-DMB_REPO_ROOT=$($repo -replace '\\', '/')" "-DMB_SHIM_LIB=$("$build/shim/release/mb_shim.lib" -replace '\\', '/')"
if ($LASTEXITCODE -ne 0) { throw "cmake (configurar) falhou ($LASTEXITCODE)" }
& $CMake --build $build --config Release
if ($LASTEXITCODE -ne 0) { throw "cmake (compilar) falhou ($LASTEXITCODE)" }

Write-Host '== teste do solver de tecido (fora do jogo)'
& (Join-Path $build 'Release\cloth_solver_test.exe')
if ($LASTEXITCODE -ne 0) { throw "cloth_solver_test falhou ($LASTEXITCODE)" }

Write-Host '== dist'
$out = Join-Path $dist 'Data\SKSE\Plugins'
$offsetsOut = Join-Path $out 'ModBridge\offsets'
New-Item -ItemType Directory -Force $out, $offsetsOut | Out-Null
Copy-Item -Force (Join-Path $build 'Release\ModBridge.dll') $out
Copy-Item -Force (Join-Path $plugin 'ModBridge.toml') $out
Copy-Item -Force (Join-Path $skyrim 'offsets\*.toml') $offsetsOut
$esp = Join-Path $skyrim 'esp\ModBridge.esp'
if (Test-Path $esp) { Copy-Item -Force $esp (Join-Path $dist 'Data') }

$ver = (Get-Item (Join-Path $out 'ModBridge.dll')).VersionInfo.FileVersion
Write-Host "OK: ModBridge.dll $ver -> $out"
