<#
.SYNOPSIS
    Compila os scripts Papyrus do ModBridge com o PapyrusCompiler do Creation Kit e confere o manifesto de hashes.

.DESCRIPTION
    - conectores/theelderscrolls5skyrimspecialedition/papyrus/source/MB_*.psc  ->  conectores/theelderscrolls5skyrimspecialedition/papyrus/compiled/MB_*.pex (versionados).
      Otimizado (-op; o compilador do Skyrim não tem -release/-final, que são do Fallout 4).
      Import, nesta ordem: nossas fontes; fontes do SKSE juntadas às vanilla (sobrescrevem as vanilla); fontes vanilla
      (plugin/.deps/papyrus-vanilla, extraídas do Data\Scripts.zip do jogo — nunca dentro da pasta do jogo).
    - Compilador e fontes do SKSE vêm do conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1: a cópia do compilador em
      plugin/.deps/papyrus-compiler (com .config para rodar no CLR 4, sem o .NET 3.5) e as fontes juntadas em
      plugin/.deps/skse-scripts/merged. Os .pex do SKSE também são dele (plugin/.deps/skse-dist/Data/Scripts): este
      script não recompila o SKSE. Sem o fetch-deps, cai no compilador do jogo e junta as fontes do SKSE sozinho.
    - Só recompila um script cuja fonte mudou (pelo hashes.txt) ou com -Force: o compilador não é determinístico (a
      ordem da tabela de textos do .pex muda a cada compilação), então recompilar sem mudança só geraria diff.
    - O cabeçalho de cada .pex é normalizado (datas 0, usuário/máquina "ModBridge", nome da fonte sem pasta): o .pex
      não leva o nome de quem compilou nem caminhos da máquina.
    - Gera conectores/theelderscrolls5skyrimspecialedition/papyrus/hashes.txt (SHA-256 da fonte com fim de linha LF -> SHA-256 do .pex). O CI confere
      esse manifesto sem o Creation Kit (-Check faz a mesma conferência aqui).
    - Copia os MB_*.pex para conectores/theelderscrolls5skyrimspecialedition/dist/Data/Scripts/ e o ModBridge.esp para conectores/theelderscrolls5skyrimspecialedition/dist/Data/ (o dist/
      espelha a pasta do jogo; não versionado).

.PARAMETER GameDir
    Pasta do Skyrim Special Edition (com "Papyrus Compiler" e Data\Scripts.zip). Padrão: $env:SKYRIM_DIR ou a da Steam.

.PARAMETER Check
    Só confere conectores/theelderscrolls5skyrimspecialedition/papyrus/hashes.txt contra as fontes e os .pex (não precisa do jogo). Sai com 1 se não bater.

.PARAMETER Force
    Recompila todos os scripts, mesmo sem mudança na fonte.
#>
[CmdletBinding()]
param(
    [string]$GameDir = $(if ($env:SKYRIM_DIR) { $env:SKYRIM_DIR } else { 'C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition' }),
    [switch]$Check,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$skyrim = Split-Path -Parent $PSScriptRoot
$repo = if ($env:MODBRIDGE_RAIZ) { $env:MODBRIDGE_RAIZ } else { Join-Path $skyrim '..\..\..\modbridge' } # a pasta do ModBridge
$papyrus = Join-Path $skyrim 'papyrus'
$source = Join-Path $papyrus 'source'
$compiled = Join-Path $papyrus 'compiled'
$hashesPath = Join-Path $papyrus 'hashes.txt'
$deps = Join-Path $skyrim 'plugin\.deps'
$skseModified = Join-Path $deps 'skse64\scripts\modified'
$skseVanilla = Join-Path $deps 'skse64\scripts\vanilla'
$skseMerged = Join-Path $deps 'skse-scripts\merged'
$vanilla = Join-Path $deps 'papyrus-vanilla\Source\Scripts'
$distData = Join-Path $skyrim 'dist\Data'

function Get-Sha256([byte[]]$bytes) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try { return ([System.BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLowerInvariant() }
    finally { $sha.Dispose() }
}

# Hash da fonte com fim de linha LF (o checkout do Git pode trazer CRLF ou LF).
function Get-SourceHash([string]$path) {
    $text = [System.IO.File]::ReadAllText($path) -replace "`r`n", "`n"
    return Get-Sha256 ([System.Text.UTF8Encoding]::new($false).GetBytes($text))
}

function Get-FileHashHex([string]$path) { return Get-Sha256 ([System.IO.File]::ReadAllBytes($path)) }

# Manifesto: "<sha da fonte>  <sha do pex>  <nome>", uma linha por script, ordenado.
function New-Manifest {
    $lines = @(
        '# SHA-256 das fontes Papyrus (fim de linha LF) e dos .pex compilados. Gerado por conectores/theelderscrolls5skyrimspecialedition/scripts/build-papyrus.ps1.',
        '# Formato: <sha256 de source/X.psc>  <sha256 de compiled/X.pex>  X. O CI confere (sem o Creation Kit).'
    )
    foreach ($psc in Get-ChildItem $source -Filter 'MB_*.psc' | Sort-Object Name) {
        $name = [System.IO.Path]::GetFileNameWithoutExtension($psc.Name)
        $pex = Join-Path $compiled "$name.pex"
        $pexHash = if (Test-Path $pex) { Get-FileHashHex $pex } else { 'faltando' }
        $lines += "$(Get-SourceHash $psc.FullName)  $pexHash  $name"
    }
    return ($lines -join "`n") + "`n"
}

function Test-Manifest {
    if (-not (Test-Path $hashesPath)) { Write-Error "falta $hashesPath"; return $false }
    $expected = New-Manifest
    $actual = [System.IO.File]::ReadAllText($hashesPath) -replace "`r`n", "`n"
    $extra = Get-ChildItem $compiled -Filter '*.pex' | Where-Object { -not (Test-Path (Join-Path $source ($_.BaseName + '.psc'))) }
    if ($extra) { Write-Host "pex sem fonte: $($extra.Name -join ', ')"; return $false }
    if ($expected -ne $actual) {
        Write-Host 'hashes.txt não bate com as fontes/.pex. Esperado:'
        Write-Host $expected
        Write-Host 'Achado:'
        Write-Host $actual
        return $false
    }
    return $true
}

if ($Check) {
    & dotnet run --project (Join-Path $repo 'tools\mb-esp\src\MbEsp\MbEsp.csproj') -c Release -- verify (Join-Path $skyrim 'esp\ModBridge.esp.toml')
    if ($LASTEXITCODE -ne 0) { throw 'o ModBridge.esp não bate com a descrição dele' }
    if (Test-Manifest) { Write-Host 'papyrus: hashes.txt confere com as fontes e os .pex'; exit 0 }
    Write-Host 'papyrus: fonte alterada sem recompilar (rode conectores/theelderscrolls5skyrimspecialedition/scripts/build-papyrus.ps1 com o Creation Kit)'
    exit 1
}

# Normaliza o cabeçalho do .pex: magic, versão, jogo, data (u64) e três textos (u16 big-endian + bytes):
# fonte, usuário, máquina. O resto do arquivo não tem deslocamentos absolutos, então pode ser copiado como está.
function Set-PexHeader([string]$path) {
    $bytes = [System.IO.File]::ReadAllBytes($path)
    if ($bytes[0] -ne 0xFA -or $bytes[1] -ne 0x57 -or $bytes[2] -ne 0xC0 -or $bytes[3] -ne 0xDE) { throw "$path não é um .pex do Skyrim" }
    $pos = 16
    for ($i = 0; $i -lt 3; $i++) { $len = [int]$bytes[$pos] * 256 + $bytes[$pos + 1]; $pos += 2 + $len }
    $name = [System.IO.Path]::GetFileNameWithoutExtension($path) + '.psc'
    $ms = [System.IO.MemoryStream]::new()
    $ms.Write($bytes, 0, 8)                       # magic, versão, id do jogo
    $ms.Write([byte[]]::new(8), 0, 8)             # data de compilação = 0
    foreach ($s in @($name, 'ModBridge', 'ModBridge')) {
        $b = [System.Text.Encoding]::ASCII.GetBytes($s)
        $ms.WriteByte([byte]($b.Length -shr 8)); $ms.WriteByte([byte]($b.Length -band 0xFF))
        $ms.Write($b, 0, $b.Length)
    }
    $ms.Write($bytes, $pos, $bytes.Length - $pos)
    $out = $ms.ToArray()
    # Depois da tabela de textos vem a informação de depuração: u8 "tem" + u64 data de modificação da fonte (zerada).
    $p = 16
    for ($i = 0; $i -lt 3; $i++) { $len = [int]$out[$p] * 256 + $out[$p + 1]; $p += 2 + $len }
    $count = [int]$out[$p] * 256 + $out[$p + 1]; $p += 2
    for ($i = 0; $i -lt $count; $i++) { $len = [int]$out[$p] * 256 + $out[$p + 1]; $p += 2 + $len }
    if ($out[$p] -eq 1) { for ($i = 1; $i -le 8; $i++) { $out[$p + $i] = 0 } }
    [System.IO.File]::WriteAllBytes($path, $out)
}

function Invoke-Papyrus([string]$folder, [string]$imports, [string]$out) {
    New-Item -ItemType Directory -Force $out | Out-Null
    # O compilador escreve os erros no stderr: sem "Stop" aqui, para mostrar todos.
    $ErrorActionPreference = 'Continue'
    & $compiler $folder -all "-f=$flags" "-i=$imports" "-o=$out" -op -q 2>&1 | ForEach-Object { Write-Host "$_" }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw "PapyrusCompiler falhou ($LASTEXITCODE) em $folder" }
}

# --- Compilação ---------------------------------------------------------------------------------------------------

# Manifesto atual: nome -> hash da fonte (para saber o que mudou).
$known = @{}
if (Test-Path $hashesPath) {
    foreach ($line in [System.IO.File]::ReadAllLines($hashesPath)) {
        if ($line -match '^([0-9a-f]{64})  (\S+)  (\S+)$') { $known[$Matches[3]] = $Matches[1] }
    }
}
$changed = @(Get-ChildItem $source -Filter 'MB_*.psc' | Sort-Object Name | Where-Object {
    $Force -or -not (Test-Path (Join-Path $compiled ($_.BaseName + '.pex'))) -or $known[$_.BaseName] -ne (Get-SourceHash $_.FullName)
})

if ($changed.Count -gt 0) {
    $compiler = Join-Path $deps 'papyrus-compiler\PapyrusCompiler.exe'
    if (-not (Test-Path $compiler)) { $compiler = Join-Path $GameDir 'Papyrus Compiler\PapyrusCompiler.exe' }
    if (-not (Test-Path $compiler)) { throw "PapyrusCompiler não encontrado (rode conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1 com o Creation Kit instalado)" }

    if (-not (Test-Path (Join-Path $vanilla 'Actor.psc'))) {
        $zip = Join-Path $GameDir 'Data\Scripts.zip'
        if (-not (Test-Path $zip)) { throw "fontes vanilla não encontradas: $zip (instale o Creation Kit)" }
        Write-Host "extraindo $zip -> $(Join-Path $deps 'papyrus-vanilla')"
        Expand-Archive -Path $zip -DestinationPath (Join-Path $deps 'papyrus-vanilla') -Force
    }
    $flags = Join-Path $vanilla 'TESV_Papyrus_Flags.flg'

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("mb-papyrus-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Force (Join-Path $tmp 'src'), (Join-Path $tmp 'out') | Out-Null
    try {
        # Fontes do SKSE juntadas (as do fetch-deps; senão, junta aqui como o skse64/scripts/build.py).
        $skseSrc = $skseMerged
        if (-not (Test-Path (Join-Path $skseSrc 'Form.psc'))) {
            if (-not (Test-Path $skseModified)) { throw "fontes do SKSE não encontradas: $skseModified (rode conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1)" }
            $skseSrc = Join-Path $tmp 'skse'
            New-Item -ItemType Directory -Force $skseSrc | Out-Null
            $latin1 = [System.Text.Encoding]::GetEncoding(28591)
            foreach ($mod in Get-ChildItem $skseModified -Filter '*.psc') {
                $base = Join-Path $skseVanilla $mod.Name
                $text = ''
                if (Test-Path $base) { $text = [System.IO.File]::ReadAllText($base, $latin1) + "`n`n; SKSE64 additions`n" }
                $text += [System.IO.File]::ReadAllText($mod.FullName, $latin1)
                [System.IO.File]::WriteAllText((Join-Path $skseSrc $mod.Name), $text, $latin1)
            }
        }

        foreach ($psc in $changed) { Copy-Item $psc.FullName (Join-Path $tmp 'src') }
        Write-Host "papyrus: compilando $($changed.Name -join ', ')"
        Invoke-Papyrus (Join-Path $tmp 'src') "$source;$skseSrc;$vanilla" (Join-Path $tmp 'out')
        New-Item -ItemType Directory -Force $compiled | Out-Null
        foreach ($pex in Get-ChildItem (Join-Path $tmp 'out') -Filter '*.pex') {
            Set-PexHeader $pex.FullName
            Copy-Item $pex.FullName (Join-Path $compiled $pex.Name) -Force
            Write-Host "  $($pex.Name)"
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
} else {
    Write-Host 'papyrus: nenhuma fonte mudou (use -Force para recompilar tudo)'
}

# .pex sem fonte (script apagado) saem do compiled/.
Get-ChildItem $compiled -Filter '*.pex' | Where-Object { -not (Test-Path (Join-Path $source ($_.BaseName + '.psc'))) } | Remove-Item -Force

[System.IO.File]::WriteAllText($hashesPath, (New-Manifest), [System.Text.UTF8Encoding]::new($false))
Write-Host "papyrus: $hashesPath atualizado"

# dist/ espelha a pasta do jogo.
$distScripts = Join-Path $distData 'Scripts'
New-Item -ItemType Directory -Force $distScripts | Out-Null
Copy-Item (Join-Path $compiled 'MB_*.pex') $distScripts -Force
$esp = Join-Path $skyrim 'esp\ModBridge.esp'
if (Test-Path $esp) { Copy-Item $esp $distData -Force }
Write-Host "papyrus: MB_*.pex e ModBridge.esp copiados para $distData"
