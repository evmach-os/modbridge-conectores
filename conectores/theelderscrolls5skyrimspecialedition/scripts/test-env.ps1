# test-env.ps1 — ambiente isolado para os roteiros em jogo do ModBridge (conectores/theelderscrolls5skyrimspecialedition/tools/ModBridge.SkyrimE2E).
#
#   test-env.ps1 -Setup     INIs de teste (saves em Saves\ModBridgeTest\, janela 1280x720, legendas, bAlwaysActive),
#                           Steam, deploy-dev -Activate, DLLs do DirectX 2010 que faltarem e o ModBridge.toml de dev.
#   test-env.ps1 -Launch    fecha o jogo, copia a DLL do dist, abre pelo skse64_loader e espera "mundo aberto".
#   test-env.ps1 -Teardown  fecha o jogo, undeploy-dev, devolve os INIs/pasta My Games e fecha a Steam se foi aberta.
#
# Nada dos saves do usuário é tocado: o jogo grava em Saves\ModBridgeTest\ e o estado anterior fica em
# <jogo>\ModBridge.test-state.json até o -Teardown.
[CmdletBinding()]
param(
    [switch]$Setup,
    [switch]$Launch,
    [switch]$Teardown,
    [string]$GameDir = 'C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition',
    [string]$Autostart = 'coc WhiterunOrigin',
    [int]$AutostartDelayMs = 15000,
    [string]$E2E = ''   # ModBridge.SkyrimE2E.exe (fecha os avisos do menu e do modo sobrevivência depois de abrir)
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$skyrim = Split-Path -Parent $here
$myGames = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'My Games\Skyrim Special Edition'
$statePath = Join-Path $GameDir 'ModBridge.test-state.json'
$steamDir = 'C:\Program Files (x86)\Steam'
$utf8 = New-Object Text.UTF8Encoding $false

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class MbWin {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
}
'@
# Janela do jogo atrás das outras, no canto inferior direito da tela, sem ativar; foco de volta para $prev.
function Send-GameBack($prev) {
    $p = Get-Process SkyrimSE -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if (-not $p) { return }
    $h = $p.MainWindowHandle
    if ([MbWin]::IsIconic($h)) { [void][MbWin]::ShowWindow($h, 4) }   # SW_SHOWNOACTIVATE (minimizada não renderiza)
    $x = [Math]::Max(0, [MbWin]::GetSystemMetrics(0) - 1290); $y = [Math]::Max(0, [MbWin]::GetSystemMetrics(1) - 800)
    [void][MbWin]::SetWindowPos($h, [IntPtr]1, $x, $y, 0, 0, 0x0001 -bor 0x0010)   # HWND_BOTTOM, SWP_NOSIZE|SWP_NOACTIVATE
    if ($prev -ne [IntPtr]::Zero -and [MbWin]::GetForegroundWindow() -eq $h) { [void][MbWin]::SetForegroundWindow($prev) }
}

function Save-State($s) { [IO.File]::WriteAllText($statePath, ($s | ConvertTo-Json -Depth 5), $utf8) }

if ($Setup) {
    # Repetível: com o estado já gravado (setup interrompido ou repetido), mantém o "antes" original.
    $resume = Test-Path $statePath
    $state = if ($resume) { Get-Content -Raw $statePath | ConvertFrom-Json } else {
        [pscustomobject]@{ myGamesExisted = (Test-Path $myGames); iniBackup = $null; steamStarted = $false } }
    # INIs: backup do que existir; o jogo de teste usa os nossos.
    if ($state.myGamesExisted -and -not $resume) {
        $bak = Join-Path $GameDir 'ModBridge.test-ini-backup'
        New-Item -ItemType Directory -Force $bak | Out-Null
        foreach ($f in 'Skyrim.ini', 'SkyrimPrefs.ini', 'SkyrimCustom.ini') {
            if (Test-Path (Join-Path $myGames $f)) { Copy-Item -Force (Join-Path $myGames $f) $bak }
        }
        $state.iniBackup = $bak
    }
    New-Item -ItemType Directory -Force $myGames | Out-Null
    $custom = "[General]`r`nSLocalSavePath=Saves\ModBridgeTest\`r`nbAlwaysActive=1`r`n[Camera]`r`nfAutoVanityModeDelay=999999`r`n[Interface]`r`nbShowTutorials=0`r`n"
    [IO.File]::WriteAllText((Join-Path $myGames 'SkyrimCustom.ini'), $custom, $utf8)
    $prefs = [IO.File]::ReadAllText((Join-Path $GameDir 'Skyrim\SkyrimPrefs.ini'))
    $prefs = $prefs -replace '(?m)^bFull Screen=.*$', 'bFull Screen=0' -replace '(?m)^iSize W=.*$', 'iSize W=1280' `
        -replace '(?m)^iSize H=.*$', 'iSize H=720' -replace '(?m)^bBorderless=.*$', 'bBorderless=0' `
        -replace '(?m)^bDialogueSubtitles=.*$', 'bDialogueSubtitles=1' -replace '(?m)^bGeneralSubtitles=.*$', 'bGeneralSubtitles=1'
    [IO.File]::WriteAllText((Join-Path $myGames 'SkyrimPrefs.ini'), $prefs, $utf8)
    # Steam (o jogo não abre sem ela).
    if (-not (Get-Process steam -ErrorAction SilentlyContinue)) {
        Start-Process (Join-Path $steamDir 'steam.exe') -ArgumentList '-silent'
        $state.steamStarted = $true
        Start-Sleep 20
    }
    Save-State $state
    & (Join-Path $here 'deploy-dev.ps1') -GameDir $GameDir -Activate
    # DirectX 2010 (X3DAudio1_7, xinput1_3, d3dx9_42): sem eles o jogo para num diálogo de erro. Cópia local na pasta do
    # jogo, extraída dos .cab da própria Steam e anotada no manifesto do deploy (o undeploy apaga).
    $cabs = Join-Path $steamDir 'steamapps\common\Steamworks Shared\_CommonRedist\DirectX\Jun2010'
    $manifestPath = Join-Path $GameDir 'ModBridge.deploy.json'
    $manifest = Get-Content -Raw $manifestPath | ConvertFrom-Json
    $files = [Collections.ArrayList]@($manifest.files)
    foreach ($dx in @(@('X3DAudio1_7.dll', 'Feb2010_X3DAudio_x64.cab'), @('xinput1_3.dll', 'APR2007_xinput_x64.cab'),
            @('d3dx9_42.dll', 'Aug2009_d3dx9_42_x64.cab'))) {
        if (Test-Path (Join-Path $env:WINDIR "System32\$($dx[0])")) { continue }
        if (Test-Path (Join-Path $GameDir $dx[0])) { continue }
        $tmp = Join-Path $env:TEMP "mb-dx-$([guid]::NewGuid().ToString('N'))"
        New-Item -ItemType Directory $tmp | Out-Null
        & (Join-Path $env:WINDIR 'System32\expand.exe') (Join-Path $cabs $dx[1]) -F:$($dx[0]) $tmp | Out-Null
        Copy-Item -Force (Join-Path $tmp $dx[0]) $GameDir
        Remove-Item -Recurse -Force $tmp
        [void]$files.Add($dx[0])
        Write-Host "  $($dx[0]) (DirectX 2010, cópia local)"
    }
    $manifest.files = @($files)
    [IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 5), $utf8)
    # ModBridge.toml de dev: log debug, autostart, RDP e as capacidades ainda não verificadas.
    $toml = Join-Path $GameDir 'Data\SKSE\Plugins\ModBridge.toml'
    $t = [IO.File]::ReadAllText($toml)
    $t = $t -replace '(?m)^level = [^\r\n]*', 'level = "debug"'
    $t = $t -replace '(?m)^\[dev\][ \t]*(?=\r?$)', '# [dev] (secao de teste no fim do arquivo)'
    $t = $t -replace '(?m)^allow_remote_desktop = [^\r\n]*', 'allow_remote_desktop = true'
    $t += "`r`n[dev]`r`nautostart = `"$Autostart`"`r`nautostart_delay_ms = $AutostartDelayMs`r`ndeclare_unverified = true`r`ncloth_reload = true`r`nchat_input = true`r`nautostart_world = `"set Survival_PlayerHasBeenPrompted to 1; set Survival_ModeToggle to 0; set Survival_ModeEnabled to 0`"`r`n"
    [IO.File]::WriteAllText($toml, $t, $utf8)
    Write-Host "OK: ambiente de teste montado (estado em $statePath)"
}

if ($Launch) {
    Get-Process SkyrimSE -ErrorAction SilentlyContinue | Stop-Process -Force
    # Espera o processo sumir de verdade (ele segura a DLL e o log por alguns segundos).
    for ($i = 0; $i -lt 30 -and (Get-Process SkyrimSE -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
    Start-Sleep 2
    Copy-Item -Force (Join-Path $skyrim 'dist\Data\SKSE\Plugins\ModBridge.dll') (Join-Path $GameDir 'Data\SKSE\Plugins\')
    # Outro lugar de partida: troca o autostart do toml de dev.
    if ($PSBoundParameters.ContainsKey('Autostart')) {
        $toml = Join-Path $GameDir 'Data\SKSE\Plugins\ModBridge.toml'
        $t = [IO.File]::ReadAllText($toml) -replace '(?m)^autostart = [^\r\n]*', "autostart = `"$Autostart`""
        [IO.File]::WriteAllText($toml, $t, $utf8)
    }
    # Papyrus e ESP também (os mesmos caminhos que o deploy-dev já anotou para desfazer).
    Copy-Item -Force (Join-Path $skyrim 'dist\Data\Scripts\MB_*.pex') (Join-Path $GameDir 'Data\Scripts\')
    Copy-Item -Force (Join-Path $skyrim 'dist\Data\ModBridge.esp') (Join-Path $GameDir 'Data\')
    $log = Join-Path $myGames 'SKSE\ModBridge.log'
    if (Test-Path $log) { Remove-Item -Force $log }
    # Sem roubar o foco: a janela do jogo vai para trás das outras (canto inferior direito, sem ativar) e o foco volta
    # para a janela que estava ativa, a cada volta da espera (o jogo se ativa de novo ao carregar). Nada de teclado ou
    # mouse reais: as caixas de mensagem do início o plugin fecha sozinho ([dev], UIManager); os prints são da própria
    # janela (Windows Graphics Capture, funciona atrás das outras, não minimizada).
    $prev = [MbWin]::GetForegroundWindow()
    Start-Process -FilePath (Join-Path $GameDir 'skse64_loader.exe') -WorkingDirectory $GameDir
    $deadline = (Get-Date).AddSeconds(240)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep 1
        Send-GameBack $prev
        if ((Test-Path $log) -and (Select-String -Path $log -Pattern 'mundo aberto' -Quiet)) { break }
    }
    if (-not ((Test-Path $log) -and (Select-String -Path $log -Pattern 'mundo aberto' -Quiet))) { throw 'o mundo não abriu em 240 s' }
    for ($i = 0; $i -lt 10; $i++) { Start-Sleep 1; Send-GameBack $prev }
    Write-Host 'OK: mundo aberto'
}

if ($Teardown) {
    # (sem janela: o jogo é fechado)
    Get-Process SkyrimSE -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 3
    & (Join-Path $here 'undeploy-dev.ps1') -GameDir $GameDir
    if (Test-Path $statePath) {
        $state = Get-Content -Raw $statePath | ConvertFrom-Json
        if (-not $state.myGamesExisted) {
            Remove-Item -Recurse -Force $myGames
        } else {
            Remove-Item -Recurse -Force (Join-Path $myGames 'Saves\ModBridgeTest') -ErrorAction SilentlyContinue
            Remove-Item -Force (Join-Path $myGames 'SkyrimCustom.ini'), (Join-Path $myGames 'SkyrimPrefs.ini') -ErrorAction SilentlyContinue
            if ($state.iniBackup) {
                Copy-Item -Force (Join-Path $state.iniBackup '*') $myGames
                Remove-Item -Recurse -Force $state.iniBackup
            }
        }
        if ($state.steamStarted) { Start-Process (Join-Path $steamDir 'steam.exe') -ArgumentList '-shutdown' }
        Remove-Item -Force $statePath
    }
    Write-Host 'OK: ambiente de teste desfeito'
}
