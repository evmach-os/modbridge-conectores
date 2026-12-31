# retomar-v05.ps1 — roda de uma vez os roteiros da verificação v0.5 que dependem de print (ficaram para depois porque a
# sessão do Windows estava bloqueada: sem tela, a captura da janela não recebe quadros). Tudo no ambiente isolado do
# test-env.ps1, com o jogo sem foco (atrás das outras janelas) e sem teclado/mouse reais.
#
#   powershell -ExecutionPolicy Bypass -File conectores\theelderscrolls5skyrimspecialedition\scripts\retomar-v05.ps1
#
# Faz: bridge (se não estiver rodando) → test-env -Setup → -Launch (planície de Whiterun) → céu limpo, 13 h
# → poses dos 5 avatares (frente, lado, costas, closes, andando, correndo com velocidade conferida, sentada, virando)
# → Lucy na sombra → JPG em plugin\comprovacao\v05\final\ → -Teardown → fecha o bridge que abriu.
# Pré-requisito: a sessão desbloqueada (a janela do jogo pode ficar atrás das outras, mas não minimizada).
[CmdletBinding()]
param(
    [string]$GameDir = 'C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition',
    [switch]$KeepOpen   # não faz o teardown no fim (para repetir algum roteiro à mão)
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$skyrim = Split-Path -Parent $here
$repo = if ($env:MODBRIDGE_RAIZ) { $env:MODBRIDGE_RAIZ } else { Join-Path $skyrim '..\..\..\modbridge' } # a pasta do ModBridge
$e2e = Join-Path $skyrim 'tools\ModBridge.SkyrimE2E\bin\Release\net10.0\ModBridge.SkyrimE2E.exe'
$out = Join-Path $skyrim 'plugin\comprovacao\v05'
# Enquadramento das fotos (ver comprovacao/VERIFICACAO.md, v0.5): estrada de pedra a oeste do estábulo, rumo 36°,
# corrida de 30 m voltando, ~2,8 m, fov 80, sem grama/HUD, closes.
$env:MB_E2E_YAW = '36'; $env:MB_POSE_CLEAN = '1'; $env:MB_POSE_FOV = '80'; $env:MB_POSE_CLOSE = '1'
$env:MB_POSE_RUN_BACK = '1'; $env:MB_POSE_RUN_M = '30'

if (-not (Test-Path $e2e)) { throw "falta o cliente E2E: $e2e (dotnet build -c Release)" }
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { Write-Warning 'a sessão parece bloqueada (LogonUI): os prints vão falhar' }

$bridge = $null
if (-not (Get-Process modbridge-bridge -ErrorAction SilentlyContinue)) {
    $exe = Join-Path $repo 'bridge\target\release\modbridge-bridge.exe'
    $bridge = Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe) -WindowStyle Hidden -PassThru
    Start-Sleep 3
}

function Invoke-E2E { param([string[]]$Argv, [string]$Log)
    $r = & $e2e @Argv 2>&1
    if ($Log) { $r | Out-File -Encoding utf8 $Log }
    $r | Where-Object { $_ -match '^\[FALHA\]|^==' } | ForEach-Object { Write-Host "  $_" }
}

try {
    & (Join-Path $here 'test-env.ps1') -Setup -GameDir $GameDir
    & (Join-Path $here 'test-env.ps1') -Launch -GameDir $GameDir -Autostart 'cow Tamriel 3 -3'
    Invoke-E2E @('tp', '146.5', '-203.9', '-69.8')
    Invoke-E2E @('chat', '/sw 81a')
    Invoke-E2E @('chat', '/set gamehour to 13')
    Start-Sleep 3

    $poses = Join-Path $out 'final'
    New-Item -ItemType Directory -Force $poses | Out-Null
    foreach ($av in 'lucy', 'kael', 'twist', 'seed_san', 'lucy_traje') {
        Write-Host "poses $av"
        Invoke-E2E @('tp', '146.5', '-203.9', '-69.8')
        Start-Sleep 3
        Invoke-E2E @('poses', $poses, $av) (Join-Path $out "final-$av.txt")
    }
    Write-Host 'Lucy na sombra (baia do estábulo)'
    Invoke-E2E @('tp', '222.3', '-181.6', '-67.5')
    Invoke-E2E @('ccon', 'moveto', 'player')
    Start-Sleep 3
    Invoke-E2E @('closes', $poses, 'lucy-sombra')

    # PNG → JPG (qualidade 85), apagando os PNG.
    Add-Type -AssemblyName System.Drawing
    $codec = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
    $prm = New-Object Drawing.Imaging.EncoderParameters 1
    $prm.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), 85L
    Get-ChildItem -Recurse $out -Filter *.png | ForEach-Object {
        $img = [Drawing.Image]::FromFile($_.FullName)
        $img.Save(($_.FullName -replace '\.png$', '.jpg'), $codec, $prm)
        $img.Dispose()
        Remove-Item $_.FullName
    }
    Write-Host "prints em $out (abra cada um antes de contar como prova)"
}
finally {
    if (-not $KeepOpen) {
        & (Join-Path $here 'test-env.ps1') -Teardown -GameDir $GameDir
        if ($bridge) { Stop-Process -Id $bridge.Id -ErrorAction SilentlyContinue }
    }
}
