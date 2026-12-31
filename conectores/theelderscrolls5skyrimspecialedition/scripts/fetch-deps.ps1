<#
.SYNOPSIS
    Baixa e compila as dependências do plugin do Skyrim: SKSE64 2.3.1 e ianpatt/common, do código-fonte oficial.

.DESCRIPTION
    Etapas (idempotentes: o que já está certo é pulado):
      1. clona https://github.com/ianpatt/common e https://github.com/ianpatt/skse64 em conectores/theelderscrolls5skyrimspecialedition/plugin/.deps/
         e faz checkout dos commits fixados em conectores/theelderscrolls5skyrimspecialedition/README.md (confere o commit; a tag v2.3.1 do skse64 tem
         de apontar para o commit fixado);
      2. compila e instala o common:  cmake -B common/build -S common -DCMAKE_INSTALL_PREFIX=extern -A x64
                                      cmake --build common/build --config Release --target install
      3. compila e instala o skse64 do mesmo jeito (skse64_1_7_104.dll, skse64_loader.exe);
      4. scripts Papyrus do SKSE (opcional): se o Creation Kit estiver instalado (PapyrusCompiler.exe e
         Data\Scripts.zip na pasta do jogo), junta os .psc vanilla com os acréscimos do SKSE (o mesmo que o
         scripts/build.py do SKSE faz) e compila os .pex;
      5. monta .deps/skse-dist/ no layout do SKSE oficial (skse64_loader.exe, skse64_1_7_104.dll,
         skse64_license.txt, Data/Scripts/*.pex e Data/Scripts/Source/*.psc). É isso que o tools/publish.ps1 -ComSkyrim
         põe no pacote (mods/skyrim/skse/) e que o instalador do Studio usa como "build do código-fonte oficial".

    Usa o cmake do PATH ou, sem ele, o CMake que vem com o Visual Studio / Build Tools 18 (vswhere).
    O skse64_license.txt não traz permissão expressa para redistribuir: não distribua o que este script gera sem
    autorização dos autores do SKSE.

.EXAMPLE
    conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1
.EXAMPLE
    conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1 -SkipScripts
.EXAMPLE
    conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1 -GameDir 'D:\SteamLibrary\steamapps\common\Skyrim Special Edition'
#>
[CmdletBinding()]
param(
    # Pasta do Skyrim SE (para achar o PapyrusCompiler e o Scripts.zip). Vazio = procura na Steam.
    [string]$GameDir = '',
    # Não compila os scripts Papyrus do SKSE (o skse-dist sai sem Data/Scripts).
    [switch]$SkipScripts,
    # Recompila tudo (apaga common/build e skse64/build antes).
    [switch]$Clean,
    # Configuração do build do CMake.
    [string]$Configuration = 'Release'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0

# ---------------------------------------------------------------------------
# Versões fixadas (fonte: conectores/theelderscrolls5skyrimspecialedition/README.md, "Versões fixadas")
# ---------------------------------------------------------------------------
$SkseRepo = 'https://github.com/ianpatt/skse64.git'
$SkseTag = 'v2.3.1'
$SkseCommit = '7ff865f4a27d6dc936ab5fd0533ff2d706c8f857'
$CommonRepo = 'https://github.com/ianpatt/common.git'
$CommonCommit = '64e233c096735551f6ac9a773726a8a3960e46cd'
$RuntimeDll = 'skse64_1_7_104.dll'
$Loader = 'skse64_loader.exe'

$SkyrimRoot = Split-Path -Parent $PSScriptRoot
$Deps = Join-Path $SkyrimRoot 'plugin\.deps'
$CommonDir = Join-Path $Deps 'common'
$SkseDir = Join-Path $Deps 'skse64'
$Extern = Join-Path $Deps 'extern'
$Dist = Join-Path $Deps 'skse-dist'
$ScriptsWork = Join-Path $Deps 'skse-scripts'

# ---------------------------------------------------------------------------
# Utilidades
# ---------------------------------------------------------------------------
function Write-Step([string]$Text) {
    Write-Host ''
    Write-Host "==> $Text" -ForegroundColor Cyan
}

function Invoke-Native {
    # Roda um executável e confere o código de saída. Sem 'Stop' durante a execução: git, cmake e o MSBuild
    # escrevem progresso no stderr, e o PowerShell 5.1 trataria isso como erro.
    param([string]$What, [scriptblock]$Command)
    $previous = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & $Command
    }
    finally {
        $ErrorActionPreference = $previous
    }
    if ($LASTEXITCODE -ne 0) {
        throw "$What falhou (código de saída $LASTEXITCODE)."
    }
}

function Get-GitOutput {
    param([string]$Repo, [string[]]$Arguments)
    $previous = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $out = & git -C $Repo @Arguments 2>$null
    }
    finally {
        $ErrorActionPreference = $previous
    }
    if ($LASTEXITCODE -ne 0) {
        return $null
    }
    return ($out | Select-Object -First 1)
}

function Find-CMake {
    $cmd = Get-Command cmake -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }

    # CMake que vem com o Visual Studio / Build Tools (componente "C++ CMake tools for Windows").
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $installs = & $vswhere -products * -prerelease -latest -property installationPath 2>$null
        foreach ($vs in @($installs)) {
            $candidate = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
            if (Test-Path -LiteralPath $candidate) {
                return $candidate
            }
        }
    }

    foreach ($root in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
        if (-not $root) { continue }
        $found = Get-ChildItem -Path (Join-Path $root 'Microsoft Visual Studio\*\*\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe') -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($found) {
            return $found.FullName
        }
    }

    throw ('cmake não encontrado. Instale o Visual Studio Build Tools 18 com "Desenvolvimento para desktop com C++" ' +
        '(inclui o CMake) ou ponha o cmake no PATH.')
}

function Sync-Repository {
    # Clona (se faltar) e deixa o repositório no commit fixado; confere o commit no fim.
    param([string]$Dir, [string]$Url, [string]$Commit, [string]$Tag)
    if (-not (Test-Path -LiteralPath (Join-Path $Dir '.git'))) {
        if (Test-Path -LiteralPath $Dir) {
            throw "$Dir existe mas não é um repositório git. Apague a pasta e rode de novo."
        }
        Write-Host "    clonando $Url"
        Invoke-Native "git clone $Url" { & git clone --quiet $Url $Dir }
    }

    $head = Get-GitOutput $Dir @('rev-parse', 'HEAD')
    if ($head -ne $Commit) {
        $has = Get-GitOutput $Dir @('cat-file', '-t', $Commit)
        if ($has -ne 'commit') {
            Write-Host "    buscando $Commit"
            Invoke-Native "git fetch ($Dir)" { & git -C $Dir fetch --quiet --tags origin }
        }
        Invoke-Native "git checkout $Commit" { & git -C $Dir -c advice.detachedHead=false checkout --quiet $Commit }
        $head = Get-GitOutput $Dir @('rev-parse', 'HEAD')
    }

    if ($head -ne $Commit) {
        throw "$Dir está em $head, esperado $Commit."
    }

    if ($Tag) {
        $tagCommit = Get-GitOutput $Dir @('rev-parse', "$Tag^{commit}")
        if (-not $tagCommit) {
            Invoke-Native "git fetch --tags ($Dir)" { & git -C $Dir fetch --quiet --tags origin }
            $tagCommit = Get-GitOutput $Dir @('rev-parse', "$Tag^{commit}")
        }
        if ($tagCommit -ne $Commit) {
            throw "A tag $Tag de $Url aponta para $tagCommit, mas o commit fixado é $Commit. Confira conectores/theelderscrolls5skyrimspecialedition/README.md."
        }
    }

    $dirty = Get-GitOutput $Dir @('status', '--porcelain', '--untracked-files=no')
    if ($dirty) {
        Write-Warning "$Dir tem alterações locais (git status). O build usa o que está no disco."
    }
    Write-Host "    $(Split-Path -Leaf $Dir): $Commit$(if ($Tag) { " ($Tag)" })"
}

function Build-CMakeProject {
    param([string]$CMake, [string]$Source, [string]$Name)
    $build = Join-Path $Source 'build'
    if ($Clean -and (Test-Path -LiteralPath $build)) {
        Remove-Item -LiteralPath $build -Recurse -Force
    }

    # Configura só na primeira vez (ou depois de -Clean); o build é incremental.
    if (-not (Test-Path -LiteralPath (Join-Path $build 'CMakeCache.txt'))) {
        Invoke-Native "cmake (configurar $Name)" {
            & $CMake -B $build -S $Source "-DCMAKE_INSTALL_PREFIX=$Extern" "-DCMAKE_PREFIX_PATH=$Extern" -A x64
        }
    }
    Invoke-Native "cmake (compilar e instalar $Name)" {
        & $CMake --build $build --config $Configuration --target install
    }
}

function Find-SkyrimDir {
    if ($GameDir) {
        return $GameDir
    }

    $steamRoots = New-Object System.Collections.Generic.List[string]
    try {
        $reg = Get-ItemProperty -Path 'HKCU:\Software\Valve\Steam' -Name SteamPath -ErrorAction Stop
        $steamRoots.Add(($reg.SteamPath -replace '/', '\'))
    }
    catch { }
    $steamRoots.Add((Join-Path ${env:ProgramFiles(x86)} 'Steam'))

    $libraries = New-Object System.Collections.Generic.List[string]
    foreach ($steam in $steamRoots) {
        $libraries.Add($steam)
        $vdf = Join-Path $steam 'steamapps\libraryfolders.vdf'
        if (Test-Path -LiteralPath $vdf) {
            foreach ($m in [regex]::Matches((Get-Content -LiteralPath $vdf -Raw), '"path"\s+"([^"]+)"')) {
                $libraries.Add(($m.Groups[1].Value -replace '\\\\', '\'))
            }
        }
    }

    foreach ($lib in $libraries) {
        $candidate = Join-Path $lib 'steamapps\common\Skyrim Special Edition'
        if (Test-Path -LiteralPath (Join-Path $candidate 'SkyrimSE.exe')) {
            return $candidate
        }
    }
    return $null
}

function Build-SkseScripts {
    # O mesmo que o scripts/build.py do SKSE: cada .psc de scripts/modified é acrescentado ao final do .psc vanilla de
    # mesmo nome; o resto do vanilla vai junto só para os imports. Os .psc vanilla completos vêm do Scripts.zip que o
    # Creation Kit instala em Data\ (arquivos da Bethesda: ficam só em .deps, nunca no repositório nem no pacote).
    param([string]$Skyrim)
    $compiler = Join-Path $Skyrim 'Papyrus Compiler\PapyrusCompiler.exe'
    $scriptsZip = Join-Path $Skyrim 'Data\Scripts.zip'
    if (-not (Test-Path -LiteralPath $compiler) -or -not (Test-Path -LiteralPath $scriptsZip)) {
        Write-Warning ("Creation Kit não encontrado em $Skyrim (faltam 'Papyrus Compiler\PapyrusCompiler.exe' ou " +
            "'Data\Scripts.zip'): o skse-dist sai sem os scripts Papyrus do SKSE. Instale o Creation Kit pela Steam " +
            'e rode de novo (ou use -SkipScripts para calar este aviso).')
        return $false
    }

    # O PapyrusCompiler é .NET Framework 2.0/3.5, que o Windows não traz ligado (código de saída 0x80131700 sem ele).
    # Uma cópia em .deps com um .exe.config que aceita o CLR 4 roda sem instalar nada (a pasta do jogo não é tocada).
    $compilerCopy = Join-Path $Deps 'papyrus-compiler'
    New-Item -ItemType Directory -Force -Path $compilerCopy | Out-Null
    Copy-Item -Path (Join-Path (Split-Path -Parent $compiler) '*') -Destination $compilerCopy -Force
    $clr4 = '<?xml version="1.0" encoding="utf-8"?>' + "`r`n" +
        '<configuration><startup useLegacyV2RuntimeActivationPolicy="true"><supportedRuntime version="v4.0"/></startup></configuration>'
    foreach ($exe in @('PapyrusCompiler.exe', 'PapyrusAssembler.exe')) {
        Set-Content -LiteralPath (Join-Path $compilerCopy "$exe.config") -Value $clr4 -Encoding Ascii
    }
    $compiler = Join-Path $compilerCopy 'PapyrusCompiler.exe'

    $latin1 = [System.Text.Encoding]::GetEncoding(28591)
    $vanillaFull = Join-Path $ScriptsWork 'vanilla-full'
    $buildSrc = Join-Path $ScriptsWork 'build_src'
    $merged = Join-Path $ScriptsWork 'merged'
    $binOut = Join-Path $ScriptsWork 'build_bin'
    $stamp = Join-Path $ScriptsWork 'build.stamp'
    $expectedStamp = "$SkseCommit|$((Get-Item -LiteralPath $scriptsZip).Length)|$((Get-Item -LiteralPath $compiler).Length)"
    if ((Test-Path -LiteralPath $stamp) -and ((Get-Content -LiteralPath $stamp -Raw).Trim() -eq $expectedStamp) -and
        (Get-ChildItem -LiteralPath $binOut -Filter '*.pex' -ErrorAction SilentlyContinue)) {
        Write-Host '    scripts do SKSE já compilados (nada mudou).'
        return $true
    }

    foreach ($d in @($vanillaFull, $buildSrc, $merged, $binOut)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $d | Out-Null
    }

    Write-Host "    extraindo os .psc vanilla de $scriptsZip"
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($scriptsZip)
    try {
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -notmatch '^Source/Scripts/[^/]+\.(psc|flg)$') { continue }
            $dest = Join-Path $vanillaFull $entry.Name
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $true)
        }
    }
    finally {
        $zip.Dispose()
    }

    $flags = Join-Path $vanillaFull 'TESV_Papyrus_Flags.flg'
    if (-not (Test-Path -LiteralPath $flags)) {
        throw "TESV_Papyrus_Flags.flg não está em $scriptsZip."
    }

    Copy-Item -Path (Join-Path $vanillaFull '*') -Destination $buildSrc -Force
    $buildTime = [DateTime]::UtcNow.ToString('yyyy-MM-dd HH:mm:ss')
    $modifiedDir = Join-Path $SkseDir 'scripts\modified'
    $repoVanilla = Join-Path $SkseDir 'scripts\vanilla'
    $count = 0
    foreach ($file in Get-ChildItem -LiteralPath $modifiedDir -Filter '*.psc') {
        $base = Join-Path $repoVanilla $file.Name
        if (-not (Test-Path -LiteralPath $base)) {
            $base = Join-Path $vanillaFull $file.Name
        }
        $text = ''
        if (Test-Path -LiteralPath $base) {
            $text = [System.IO.File]::ReadAllText($base, $latin1) + "`n`n; SKSE64 additions built $buildTime UTC`n"
        }
        $text += [System.IO.File]::ReadAllText($file.FullName, $latin1)
        [System.IO.File]::WriteAllText((Join-Path $buildSrc $file.Name), $text, $latin1)
        [System.IO.File]::WriteAllText((Join-Path $merged $file.Name), $text, $latin1)
        $count++
    }

    Write-Host "    compilando $count scripts do SKSE (PapyrusCompiler)"
    Invoke-Native 'PapyrusCompiler (scripts do SKSE)' {
        & $compiler $merged -all -op "-f=$flags" "-i=$buildSrc" "-o=$binOut"
    }

    $pex = @(Get-ChildItem -LiteralPath $binOut -Filter '*.pex')
    if ($pex.Count -lt $count) {
        throw "O PapyrusCompiler gerou $($pex.Count) de $count .pex (veja a saída acima)."
    }
    Set-Content -LiteralPath $stamp -Value $expectedStamp -Encoding Ascii
    return $true
}

# ---------------------------------------------------------------------------
# 1. Código-fonte
# ---------------------------------------------------------------------------
Write-Step 'Código-fonte (git, commits fixados)'
if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    throw 'git não encontrado no PATH. Instale o Git for Windows (winget install Git.Git).'
}
New-Item -ItemType Directory -Force -Path $Deps | Out-Null
Sync-Repository -Dir $CommonDir -Url $CommonRepo -Commit $CommonCommit -Tag ''
Sync-Repository -Dir $SkseDir -Url $SkseRepo -Commit $SkseCommit -Tag $SkseTag

# ---------------------------------------------------------------------------
# 2-3. Build
# ---------------------------------------------------------------------------
Write-Step 'Build (CMake + MSVC, x64)'
$cmake = Find-CMake
Write-Host "    cmake: $cmake"
Build-CMakeProject -CMake $cmake -Source $CommonDir -Name 'common'
Build-CMakeProject -CMake $cmake -Source $SkseDir -Name 'skse64'

$builtDll = Join-Path $SkseDir "build\skse64\$Configuration\$RuntimeDll"
$builtLoader = Join-Path $SkseDir "build\skse64_loader\$Configuration\$Loader"
foreach ($f in @($builtDll, $builtLoader)) {
    if (-not (Test-Path -LiteralPath $f)) {
        throw "$f não foi gerado pelo build do SKSE."
    }
}

# ---------------------------------------------------------------------------
# 4. Scripts Papyrus do SKSE
# ---------------------------------------------------------------------------
Write-Step 'Scripts Papyrus do SKSE'
$withScripts = $false
if ($SkipScripts) {
    Write-Host '    -SkipScripts: pulando.'
}
else {
    $skyrim = Find-SkyrimDir
    if (-not $skyrim) {
        Write-Warning 'Skyrim SE não encontrado na Steam (use -GameDir): o skse-dist sai sem os scripts Papyrus do SKSE.'
    }
    else {
        Write-Host "    jogo: $skyrim"
        $withScripts = Build-SkseScripts -Skyrim $skyrim
    }
}

# ---------------------------------------------------------------------------
# 5. skse-dist (layout do SKSE oficial)
# ---------------------------------------------------------------------------
Write-Step 'skse-dist (layout do arquivo oficial)'
if (Test-Path -LiteralPath $Dist) {
    Remove-Item -LiteralPath $Dist -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
Copy-Item -LiteralPath $builtLoader -Destination (Join-Path $Dist $Loader) -Force
Copy-Item -LiteralPath $builtDll -Destination (Join-Path $Dist $RuntimeDll) -Force
foreach ($doc in @('skse64_license.txt', 'skse64_readme.txt', 'skse64_whatsnew.txt')) {
    $src = Join-Path $SkseDir $doc
    if (Test-Path -LiteralPath $src) {
        Copy-Item -LiteralPath $src -Destination (Join-Path $Dist $doc) -Force
    }
}
if ($withScripts) {
    $distScripts = Join-Path $Dist 'Data\Scripts'
    $distSource = Join-Path $distScripts 'Source'
    New-Item -ItemType Directory -Force -Path $distSource | Out-Null
    Copy-Item -Path (Join-Path $ScriptsWork 'build_bin\*.pex') -Destination $distScripts -Force
    # Só os .psc do SKSE (os vanilla com os acréscimos); os vanilla puros não são redistribuídos.
    Copy-Item -Path (Join-Path $ScriptsWork 'merged\*.psc') -Destination $distSource -Force
}
# Versão e origem, para o instalador mostrar e conferir.
@(
    "skse64 $SkseTag $SkseCommit",
    "common $CommonCommit",
    "scripts $(if ($withScripts) { 'sim' } else { 'nao' })"
) | Set-Content -LiteralPath (Join-Path $Dist 'modbridge-skse-build.txt') -Encoding Ascii

Get-ChildItem -LiteralPath $Dist -Recurse -File | Measure-Object | ForEach-Object {
    Write-Host ("    {0}: {1} arquivo(s)" -f $Dist, $_.Count)
}
Write-Host ''
Write-Host "Pronto: SKSE $SkseTag compilado ($RuntimeDll, $Loader)$(if (-not $withScripts) { ', sem os scripts Papyrus' })." -ForegroundColor Green
