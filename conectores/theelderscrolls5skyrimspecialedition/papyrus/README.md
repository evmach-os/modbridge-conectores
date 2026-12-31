# Papyrus do ModBridge (Skyrim SE)

Scripts mínimos, só para o que o motor faz melhor (pacotes, combate, ativar, feitiço). O estado contínuo fica no
plugin nativo. **Sem laço de `OnUpdate`.** Interface com o plugin (verbos do `MB_Order`, funções `MB_Native.*`):
[conectores/theelderscrolls5skyrimspecialedition/README.md](../README.md#interface-plugin--papyrus).

| Script | Onde (`ModBridge.esp`) | Faz |
| --- | --- | --- |
| `MB_Native` | — (`Hidden`, só `global native`) | Funções registradas pelo plugin: `Arg*`, `OrderDone`, `ControlChanged`, `PowerMenu`, `IsEnabled`, `Log` |
| `MB_ControlQuest` | quest `MB_ControlQuest` (0x801) | Recebe o `ModEvent` `MB_Order`, executa os verbos e responde com `OrderDone`; vagas (aliases 1–9) e ranks da `MB_OrderFaction`; diálogo pelo menu (`RegisterForMenu`); dá o poder menor ao jogador |
| `MB_PlayerAlias` | alias 0 `Player` | `OnPlayerLoadGame`: refaz os registros do `MB_ControlQuest` (não ficam no save) |
| `MB_SlotAlias` | aliases 1–9 (vagas) | Cena (`OnPackageStart/Change/End` + `GetCurrentScene`) e sangramento (`OnEnterBleedout`; espera a volta com um `RegisterForSingleUpdate` que só roda enquanto sangra) → `ControlChanged` |
| `MB_PowerEffect` | efeito `MB_PowerEffect` (0x803) do poder `MB_Power` | Mostra a caixa `MB_PowerMenu` e chama `PowerMenu(escolha)`; "Desligar"/"Dispensar" também soltam as vagas aqui (funciona sem o plugin) |

## Compilar

Precisa do Creation Kit (Steam) e do `conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1` (fontes do SKSE, cópia do compilador que
roda no CLR 4 e os `.pex` do SKSE em `plugin/.deps/skse-dist`).

```powershell
conectores/theelderscrolls5skyrimspecialedition/scripts/build-papyrus.ps1          # recompila só as fontes que mudaram, atualiza hashes.txt
conectores/theelderscrolls5skyrimspecialedition/scripts/build-papyrus.ps1 -Force   # recompila tudo
conectores/theelderscrolls5skyrimspecialedition/scripts/build-papyrus.ps1 -Check   # só confere hashes.txt (o que o CI faz, sem o CK)
```

- Compilador: `plugin/.deps/papyrus-compiler/PapyrusCompiler.exe` (do `fetch-deps`), senão o do jogo. Flags: `-op`
  (o compilador do Skyrim não tem `-release`/`-final`), `TESV_Papyrus_Flags.flg` vanilla.
- Import, nesta ordem: `source/`; fontes do SKSE juntadas às vanilla (`plugin/.deps/skse-scripts/merged`, que
  sobrescrevem as vanilla); vanilla (`plugin/.deps/papyrus-vanilla/Source/Scripts`, extraídas do `Data\Scripts.zip`).
- Cabeçalho do `.pex` normalizado (datas 0, usuário/máquina `ModBridge`, nome da fonte sem pasta). O compilador não é
  determinístico (a ordem da tabela de textos muda a cada compilação), por isso o script só recompila o que mudou.
- `hashes.txt`: `<sha256 da fonte, fim de linha LF>  <sha256 do .pex>  <nome>`. O CI confere que nenhuma fonte mudou
  sem recompilar e que o `.pex` versionado é o compilado.
- Saída para instalar: `conectores/theelderscrolls5skyrimspecialedition/dist/Data/Scripts/MB_*.pex` (+ `dist/Data/ModBridge.esp`); os `.pex` do SKSE vêm
  do `plugin/.deps/skse-dist/Data/Scripts`.

## Regras

- Palavras reservadas do Papyrus não servem de nome (`state` → `targetState` no `OrderDone`; nada de variável com nome
  de tipo, como `potion`).
- Toda ordem recebida responde **uma** vez com `OrderDone`; ordem latente confere se ainda é a última da vaga antes de
  aplicar o resultado.
- TODOs no formato `TODO(fase-8, skyrim): ...`.
