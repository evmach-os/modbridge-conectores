# ModBridge — Skyrim Special Edition (fase 8, v0.4)

Plano, escopo e roteiros: [docs/propostas/PLANO-SKYRIM.md](https://github.com/evmach-os/modbridge/blob/main/docs/propostas/PLANO-SKYRIM.md). Contrato:
[docs/CONTRACTS.md §22](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md) (protocolo 1.9). Guia de uso: [docs/jogos/skyrim](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/skyrim/README.md).

Este arquivo é o **desenho interno** do shim: as interfaces entre as peças (plugin C++, `mb-shim`, Papyrus, `ModBridge.esp`)
que as frentes de implementação seguem.

## Versões fixadas

| Peça | Versão | Origem |
| --- | --- | --- |
| Skyrim SE (Steam, appid 489830) | **1.7.104** (`SkyrimSE.exe` 1.7.104.0, buildid Steam 24914197) | Steam |
| SKSE64 | **2.3.1** (tag `v2.3.1`, commit `7ff865f4a27d6dc936ab5fd0533ff2d706c8f857`) | Oficial: <https://skse.silverlock.org> (binário só no Nexus) ou o código-fonte oficial <https://github.com/ianpatt/skse64> |
| `ianpatt/common` | commit `64e233c096735551f6ac9a773726a8a3960e46cd` | <https://github.com/ianpatt/common> |
| Toolchain | MSVC 14.51 (VS Build Tools 18), CMake 4.x do VS, Rust stable `x86_64-pc-windows-msvc` | — |
| Compilador Papyrus | `Papyrus Compiler\PapyrusCompiler.exe` do Creation Kit (Steam) | Bethesda |

`scripts/fetch-deps.ps1` baixa o SKSE e o `common` nos commits acima (conferidos) para `plugin/.deps/` (ignorado pelo git)
e compila o SKSE (`skse64_1_7_104.dll`, `skse64_loader.exe`). O `skse64_license.txt` só proíbe o uso por
um projeto específico e não traz permissão expressa para redistribuir: por isso nada do Skyrim vai nos pacotes prontos. Ele também monta `plugin/.deps/skse-dist/` no layout do arquivo oficial (loader, DLL, licença e, com o Creation Kit
instalado, os scripts Papyrus do SKSE em `Data/Scripts`), que o Studio usa ao rodar
a partir do código. Quem compila usa o ModBridge compilado ao lado.

**`dist/` (saída do build, ignorada pelo git).** O instalador do Studio pega os arquivos do
ModBridge em `conectores/theelderscrolls5skyrimspecialedition/dist/`, no layout da pasta do jogo: `Data/SKSE/Plugins/ModBridge.dll`,
`Data/SKSE/Plugins/ModBridge.toml`, `Data/Scripts/MB_*.pex`, `Data/ModBridge.esp`, `Data/Meshes/ModBridge/...`,
`Data/Textures/ModBridge/...`. Arquivos soltos na raiz também são aceitos (DLL/toml → `Data/SKSE/Plugins`, `.pex` →
`Data/Scripts`, `.esp` → `Data`). O Studio também gera o `ModBridge.esp`, com os avatares da pessoa, a partir da descrição em `esp/`.

**SKSE no instalador.** O binário oficial da 2.3.1 só está no Nexus (exige conta). O instalador do Studio aceita o
arquivo oficial baixado pelo usuário (`skse64_2_03_01.7z`, procurado em Downloads ou escolhido) e, sem ele, oferece o
build feito do código-fonte oficial na tag fixada, que vai no pacote do ModBridge. Nos dois casos: aceite do usuário,
como o ViGEmBus.

## Peças e pastas

```
conectores/theelderscrolls5skyrimspecialedition/
├── README.md              este desenho
├── plugin/                ModBridge.dll (plugin SKSE, C++20 + mb-shim estático), CMake
│   ├── CMakeLists.txt
│   ├── README.md          o plugin por dentro: módulos, assinaturas, decisões do spike, o que está verificado
│   ├── ModBridge.toml     configuração padrão (vai para Data/SKSE/Plugins)
│   ├── src/               main.cpp (SKSEPlugin_Version/Load), Runtime.* (ciclo de vida, pump, Hello), Shim.*, Player.*,
│   │                      World.*, Npcs.*, Perception.*, Entities.*, Snapshot.*, Events.*, Companion.*, Papyrus.*
│   │                      (MB_Native), Input.*, Game.*, Signatures.*, Serialization.*, Config.*, Log.*
│   └── .deps/             (ignorado) skse64, common, extern, json
├── papyrus/
│   ├── README.md          scripts, compilação, manifesto
│   ├── source/            MB_*.psc
│   ├── compiled/          MB_*.pex (versionados; o CI confere o hashes.txt)
│   └── hashes.txt
├── esp/
│   ├── ModBridge.esp.toml descrição em texto do plugin (registros, form ids fixos)
│   ├── vanilla.lock.toml  formas vanilla usadas (EditorID → form id), travadas pelo `mb-esp resolve`
│   └── ModBridge.esp      gerado por tools/mb-esp (versionado; o CI confere que bate com a descrição)
├── offsets/1.7.104.toml   cache de assinaturas (gerado pelo próprio plugin no jogo; ver plugin/README.md)
├── scripts/               fetch-deps.ps1, fetch-json.ps1, build.ps1, build-papyrus.ps1, deploy-dev.ps1 /
│                          undeploy-dev.ps1 (copia para a pasta do jogo de teste e desfaz), test-env.ps1 (ambiente
│                          isolado dos roteiros em jogo: -Setup / -Launch / -Teardown)
└── tools/ModBridge.SkyrimE2E/  cliente dos roteiros em jogo (SDK público; modos no plugin/README.md)
```

Saída instalada na pasta do jogo (`Skyrim Special Edition\`):

```
skse64_loader.exe, skse64_1_7_104.dll           (SKSE)
Data\SKSE\Plugins\ModBridge.dll, ModBridge.toml, (ModBridge.log aparece aqui ou em Documents\My Games\...\SKSE)
Data\Scripts\MB_*.pex, (SKSE) *.pex
Data\ModBridge.esp                              (ativado no Plugins.txt)
Data\Meshes\ModBridge\..., Data\Textures\ModBridge\...   (avatares)
```

## Threads e frame

- O `mb-shim` (Rust, `staticlib`, API em [`mb_shim.h`](https://github.com/evmach-os/modbridge/blob/main/bridge/crates/mb-shim/include/mb_shim.h)) cuida da rede numa
  thread própria. O plugin chama `mb_shim_*` só da **thread principal**.
- **Pump por frame** na thread principal, **sem gancho próprio** (decisão do spike): uma thread auxiliar do plugin põe
  uma tarefa do SKSE (`SKSETaskInterface::AddTask`) na fila sempre que a anterior já rodou. Não dá para a tarefa se
  re-agendar sozinha: o `BSTaskPool::ProcessTasks` do SKSE roda até a fila esvaziar, então ela rodaria em laço dentro
  do mesmo frame. Resultado: 1–2 execuções por frame, na thread principal. A cada execução: drena
  `mb_shim_poll_command`, aplica, responde; a cada 50 ms monta o `TickSnapshot` (deltas; `full` quando
  `mb_shim_take_resync`) e envia.
- **Entrada injetada** (`player.movement`, `jump`, `attack`, `use_item`) é entregue de dentro do despacho de
  `InputEvent` do jogo (um sink no `InputEventDispatcher`), não na tarefa: fora dele o vetor de movimento do
  analógico é zerado antes de ser usado (conferido em jogo).
- Ordens que dependem do Papyrus (latentes) saem pelo `ModEvent` (abaixo) e respondem depois, quando o Papyrus chama
  `MB_Native.OrderDone`. Prazo: o `timeout_ms` do `Command`.

## Ciclo de vida (mensagens do SKSE)

| Mensagem SKSE | Faz |
| --- | --- |
| `kMessage_PostLoad` | Lê `ModBridge.toml`, cria o `mb-shim` (conecta, Hello com capacidades) |
| `kMessage_DataLoaded` | Resolve formas do `ModBridge.esp` (`ModBridge.esp|0x800`...), registra eventos do jogo |
| `kMessage_NewGame` / `kMessage_PostLoadGame` | Abre o "mundo": `save_id` = GUID do personagem (co-save, cria se não houver), snapshot completo |
| (nenhuma) mundo carregado sem mensagem | `coc` no menu principal (`[dev] autostart`) entra no mundo sem `NewGame`/`PostLoadGame`: o pump detecta e abre o mundo do mesmo jeito |
| Serialização (co-save, tipo `'MBRG'`) | Grava/lê o GUID do personagem e o nome da companheira |

## Interface plugin ↔ Papyrus

Papyrus só para ordens que o motor faz melhor (pacotes, combate, ativar, feitiço). **Nada de laço com `OnUpdate`.**

**Nativo → Papyrus.** O plugin dispara o `ModEvent` do SKSE `"MB_Order"` com `strArg` = verbo e `numArg` = id da ordem
(int; como o `numArg` é `float`, o id precisa ficar abaixo de 2^24 = 16.777.216 para chegar exato). Os argumentos ficam
guardados no plugin e o script os lê com as funções nativas abaixo (índice 0 = primeiro argumento da tabela). Quem
recebe é o script `MB_ControlQuest` (na quest `MB_ControlQuest`, `RegisterForModEvent("MB_Order", "OnMBOrder")` no
`OnInit` e no `OnPlayerLoadGame` do alias do jogador).

**Toda ordem recebe exatamente um `OrderDone`**, também as imediatas (logo ao aplicar). Falhas comuns a todos os verbos:
`disabled` (`IsEnabled()` falso), `not_found` (ator ou alvo `None`), `no_slot` (as 8 vagas de NPC ocupadas),
`unknown_verb`. Uma ordem latente que perde a vaga para uma ordem mais nova responde `interrupted`.

**Vagas e pacotes.** Ordens de movimento põem o ator numa vaga (alias 1 = a companheira, pela base `MB_Companion`;
aliases 2–9 = NPCs, na primeira livre). Todas as vagas têm os pacotes `MB_PkgFollow`/`MB_PkgWait`/`MB_PkgSandbox`,
e o rank do ator na facção escondida `MB_OrderFaction` escolhe qual vale (1 seguir o jogador, 2 esperar, 3 sandbox; fora
da facção, nenhum: IA normal ou a do seguidor vanilla).

| Verbo (`strArg`) | Argumentos (`MB_Native.Arg*`) | Papyrus faz | `OrderDone` (ok: `state`) |
| --- | --- | --- | --- |
| `follow` | 0 ator, 1 alvo (ref), 2 distância mín, 3 máx (unid.) | Alvo = jogador: pacote `MB_PkgFollow` (256–384 unid., passa por portas). Outro ator: `KeepOffsetFromActor` com as distâncias | imediato: `follow`; `no_target` se o alvo não é ator |
| `wait` | 0 ator, 1 sandbox (bool), 2 raio (unid.), 3 marcador (ref, opcional) | Responde logo; se há marcador a mais de ~1,4 m, `PathToReference` até ele; depois `MB_PkgWait` (fica parada) ou `MB_PkgSandbox` (raio fixo de 512 unid.; o raio pedido ainda não muda o pacote) | imediato: `stay`/`sandbox` |
| `move_to` | 0 ator, 1 marcador (ref), 2 correr (bool) | `PathToReference` (latente); no fim fica parada (`MB_PkgWait`) | `arrived`; `unreachable`, `interrupted` |
| `attack` | 0 ator, 1 alvo (ator) | `StartCombat` | imediato: `attacking`; `no_target` (vazio ou morto) |
| `stop` | 0 ator | `ClearKeepOffsetFromActor`, `StopCombat`. A companheira **fica onde está** (`MB_PkgWait`, semântica do Minecraft, PLANO §8); um NPC sai da vaga e volta à IA dele | imediato: `stopped` |
| `interact` | 0 ator, 1 alvo (ref) | `PathToReference` até o alvo (se longe) + `alvo.Activate(ator)`; depois volta ao pacote de antes | `kind` (`door`, `container`, `corpse`, `npc`, `other`) e `state` (`open`/`closed` pela `GetOpenState`); `locked`, `unreachable`, `interrupted` |
| `use_ability` | 0 ator, 1 forma (Spell/Shout/Potion), 2 alvo (ref, opcional: vazio = alvo de combate, senão ela mesma) | Spell: confere e gasta a magia (`GetEffectiveMagickaCost`) e `Cast`; Shout: `Cast` do feitiço da 1ª palavra; Potion: `EquipItem` (o ator bebe) | imediato; `no_magicka`, `unknown_ability` |
| `look_at` | 0 ator, 1 alvo (ref; vazio = para de olhar) | `SetLookAt` / `ClearLookAt` | imediato |
| `animation` | 0 ator, 1 evento (string) | `Debug.SendAnimationEvent` | imediato; `invalid_argument` se vazio |
| `release_all` | — | Desligar: solta todas as vagas (alias, facção de ordens, deslocamento, olhar) | imediato |

**Papyrus → nativo, sem ordem.** `ControlChanged(ator, released, cause)`: `dialogue` (menu de diálogo aberto/fechado
com um ator das vagas, `RegisterForMenu` do SKSE no `MB_ControlQuest`), `scene` (o `MB_SlotAlias` vê o pacote mudar e
o ator entrar/sair de uma cena) e `downed` (`OnEnterBleedout`; a volta é vista por um `RegisterForSingleUpdate` de 1 s
que só roda enquanto o ator sangra). `load` fica com o plugin. O poder menor chama `PowerMenu(choice)`; "Desligar" e
"Dispensar" também soltam as vagas no próprio Papyrus (funciona sem o plugin, R11).

Funções nativas (`Scriptname MB_Native Hidden`, todas `global native`, registradas pelo plugin):

```
Actor  Function ArgActor(int order, int index)
ObjectReference Function ArgRef(int order, int index)
Form   Function ArgForm(int order, int index)
float  Function ArgFloat(int order, int index)
bool   Function ArgBool(int order, int index)
string Function ArgString(int order, int index)
Function OrderDone(int order, bool ok, string reason, string kind, string targetState)   ; "state" é palavra reservada do Papyrus
Function ControlChanged(Actor who, bool released, string cause)   ; cena/diálogo/sangramento vistos no Papyrus
Function PowerMenu(int choice)                                     ; 0 ligar, 1 desligar, 2 dispensar a companheira
bool   Function IsEnabled()
Function Log(string text)
```

## `ModBridge.esp` (ESL; form ids fixos, de `0x800` a `0xFFF`)

| Form id | EditorID | Tipo | O quê |
| --- | --- | --- | --- |
| `0x800` | `MB_Companion` | NPC_ | A companheira: template de um NPC vanilla (traços), voz de seguidor, essencial, nas facções de seguidor vanilla (`PotentialFollowerFaction`, `CurrentFollowerFaction` só ao recrutar), inventário inicial simples |
| `0x801` | `MB_ControlQuest` | QUST | Começa com o jogo, prioridade 70 (> 50 do `DialogueFollower`); script `MB_ControlQuest`; aliases: 0 `Player` (script `MB_PlayerAlias`: `OnPlayerLoadGame`), 1 `Companion`, 2–9 `Npc1`–`Npc8` (vagas de controle de NPC; script `MB_SlotAlias`), com os pacotes `MB_Pkg*` |
| `0x802` | `MB_Power` | SPEL | Poder menor "ModBridge" |
| `0x803` | `MB_PowerEffect` | MGEF | Efeito de script (`MB_PowerEffect`) que abre a caixa |
| `0x804` | `MB_PowerMenu` | MESG | "ModBridge": Ligar / Desligar / Dispensar a companheira / Cancelar |
| `0x805` | `MB_PkgFollow` | PACK | Seguir o jogador (`FollowerPackageTemplate`, dados do `PlayerFollowerPackage` vanilla); condição: rank 1 em `MB_OrderFaction` |
| `0x806` | `MB_PkgWait` | PACK | Ficar parada (`HoldPosition` perto de onde o pacote começou, raio 64); rank 2 |
| `0x807` | `MB_PkgSandbox` | PACK | Sandbox perto de onde o pacote começou (template `Sandbox`, raio 512); rank 3 |
| `0x808`–`0x80F` | — | PACK | Reservado (sem `MB_PkgTravel`: o `move_to` usa `PathToReference`) |
| `0x810` | `MB_TravelMarker` | STAT | Marcador (modelo do `XMarker`, invisível) que o plugin coloca/move: destino do `move_to` / centro do `wait` |
| `0x811` | `MB_OrderFaction` | FACT | Facção escondida; o rank escolhe o pacote da vaga (1 seguir, 2 esperar, 3 sandbox) |
| `0x820`–`0x822` | `MB_AvatarTwist`, `MB_AvatarTwistAA` | ARMO/ARMA | Avatar `baked` "twist" (pele do NPC; `0x822` reservado para a alternativa de dois ARMAs) |
| `0x823`–`0x825` | `MB_AvatarSeedSan`, `MB_AvatarSeedSanAA` | ARMO/ARMA | Avatar `baked` "seed_san" (idem) |
| `0x826`–`0x82E` | `MB_AvatarLucy…`, `MB_AvatarKael…`, `MB_AvatarLucyTraje…` | ARMO/ARMA | Avatares `baked` "lucy", "kael", "lucy_traje" (3 ids cada) |
| `0x831`, `0x832` | `MB_PkgTravel`, `MB_PkgTravelRun` | PACK | Viajar andando/correndo até o alias `CompanionDest` (10) da `MB_ControlQuest` (ranks 4/5 da `MB_OrderFaction`; só no alias `Companion`): `move_to`, `wait` com posição, `interact`, `use_ability`, `craft` |
| `0x830` | `MB_CompanionMale` | NPC_ | A companheira com esqueleto masculino (sem template, sem itens nem outfit): o plugin troca a referência por uma desta base quando o avatar é masculino (ARMA só com modelo masculino); `default` volta para a `0x800` |

Companheira: template **Annekke Crag-Jumper** (`Annekke`, nórdica, voz `FemaleEvenToned`, seguidora vanilla em
potencial), só "usar traços"; classe `CombatWarrior1H`, nível do jogador (6–50), roupa `ArmorLeatherNoHelmetOutfit`,
espada de ferro e 3 poções. Detalhes e formas vanilla: `esp/ModBridge.esp.toml` e `esp/vanilla.lock.toml`.

## Capacidades por marco

A tabela da §5 do plano. O plugin declara só o que estiver implementado e verificado; o resto fica de fora do `Hello`
(o bridge responde `UNSUPPORTED`). Situação de cada capacidade (compila / carrega / verificada no jogo): tabela em
[plugin/README.md](plugin/README.md#capacidades).

## TODOs

Formato `TODO(fase-8, skyrim): descrição`.
