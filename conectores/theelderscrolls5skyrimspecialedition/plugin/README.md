# Plugin SKSE do ModBridge (`ModBridge.dll`)

Plugin SKSE64 para o Skyrim SE **1.7.104** (SKSE 2.3.1), em C++20. Liga o jogo ao bridge pelo `mb-shim` (Rust,
`staticlib`, linkado dentro da DLL). O desenho geral (peças, Papyrus, `ModBridge.esp`) está em
[../README.md](../README.md); o contrato, em [docs/CONTRACTS.md §22](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md).

Sem bibliotecas de modding de terceiros: só os cabeçalhos/fontes do SKSE (compilados juntos, como todo plugin SKSE),
o `common` do ianpatt, o `mb-shim` e o `nlohmann/json`. Nada de CommonLibSSE, Address Library, PapyrusUtil ou
ConsoleUtil: o que o SKSE não expõe vem de **assinaturas próprias** (abaixo).

## Compilar, instalar para teste, desfazer

```powershell
conectores\theelderscrolls5skyrimspecialedition\scripts\fetch-deps.ps1     # uma vez: SKSE + common em plugin\.deps (e o skse-dist)
conectores\theelderscrolls5skyrimspecialedition\scripts\fetch-json.ps1     # uma vez: nlohmann/json 3.11.3 (SHA-256 conferido) em plugin\.deps\json
conectores\theelderscrolls5skyrimspecialedition\scripts\build.ps1          # mb-shim (cargo) + ModBridge.dll (CMake, Release) → conectores\theelderscrolls5skyrimspecialedition\dist\Data\SKSE\Plugins
conectores\theelderscrolls5skyrimspecialedition\scripts\deploy-dev.ps1 -Activate   # copia SKSE + dist\ para a pasta do jogo e ativa o ModBridge.esp
conectores\theelderscrolls5skyrimspecialedition\scripts\undeploy-dev.ps1           # apaga o que o deploy copiou e devolve os originais
```

- `build.ps1 -SkipShim` pula o `cargo build -p mb-shim --release --target-dir bridge/target/shim`. CMake: gerador
  `Visual Studio 18 2026`, x64, CRT estático (`/MT`, igual ao `mb-shim`). O CMake recusa configurar sem o
  `mb_shim.lib` (`-DMB_SHIM_LIB=...` para outro caminho).
- `dist\` sai no layout da pasta do jogo (`Data\SKSE\Plugins\ModBridge.dll`, `ModBridge.toml`,
  `ModBridge\offsets\1.7.104.toml`); o `.pdb` fica em `plugin\build\Release`. A versão (a da tag,
  [docs/VERSOES.md](https://github.com/evmach-os/modbridge/blob/main/docs/VERSOES.md)) vai no recurso de versão da DLL (`src/ModBridge.rc.in`).
- `deploy-dev.ps1` copia: `skse64_loader.exe` e `skse64_1_7_104.dll` e os `.pex` do SKSE (de `.deps\skse-dist`), tudo
  de `dist\Data` (DLL, toml, `MB_*.pex`, `ModBridge.esp`) e os avatares (`dist\avatar\meshes|textures` →
  `Data\Meshes|Textures`). Arquivo do jogo que seria sobrescrito vai antes para `<jogo>\ModBridge.deploy-backup\`;
  a lista fica em `<jogo>\ModBridge.deploy.json`, que o `undeploy-dev.ps1` usa para desfazer (inclusive o
  `Plugins.txt`).
- Abrir: `skse64_loader.exe` na pasta do jogo (com a Steam aberta).

## `ModBridge.toml`

Em `Data\SKSE\Plugins\ModBridge.toml` (padrão em [ModBridge.toml](ModBridge.toml)). O mesmo arquivo vai para o
`mb-shim` (`configPath`), que lê `[link]` e `[log]`; as outras seções são do plugin.

| Chave | Padrão | O quê |
| --- | --- | --- |
| `link.address` / `link.enabled` | `127.0.0.1:47800` / `true` | Game Link (o `MODBRIDGE_GAMELINK` vem antes do arquivo) |
| `log.level` | `info` | `ModBridge.log` e `ModBridge.shim.log` em `Documents\My Games\Skyrim Special Edition\SKSE` |
| `snapshot.period_ms` / `snapshot.track_radius_m` | `50` / `64` | Período do `TickSnapshot` e raio dos atores acompanhados |
| `dev.autostart` / `dev.autostart_delay_ms` | — / `3000` | Desenvolvimento: comando de console rodado uma vez no menu principal (ex.: `coc WhiterunOrigin`) |
| `game.allow_remote_desktop` | `false` | O Skyrim recusa abrir numa sessão de Área de Trabalho Remota; `true` faz o `GetSystemMetrics(SM_REMOTESESSION)` do executável responder 0 (troca na tabela de importação, antes do `WinMain`). O Studio liga pelo cartão do Skyrim e reaplica ao atualizar/reinstalar. O nome antigo `dev.allow_remote_desktop` ainda vale |
| `avatar.cloth_physics` | `true` | Física de tecido (saia, abas) dos avatares que trazem `Data\Meshes\modbridge\avatar\<nome>\<nome>.physics.json` (formato v1: `cadeias`, `elos`, `capsulas`; sem arquivo = sem física). Cadeias Verlet em passo fixo de 1/60 s com gravidade, amortecimento, rigidez de volta à pose, limite de ângulo e cápsulas presas a ossos; escreve só a rotação dos ossos das cadeias da companheira. `false` desliga e devolve os ossos ao repouso. Núcleo em `src/ClothSolver.h`, testado fora do jogo por `tests/cloth_solver_test.cpp` (o `build.ps1` roda) |
| `dev.cloth_reload` | `false` | Desenvolvimento: relê o `<avatar>.physics.json` quando o arquivo muda (a cada 1 s), para regular rigidez e amortecimento com o jogo aberto; o log (debug) traz a ponta máx. de cada cadeia a cada 10 s |
| `voice.enabled` | `true` | A voz da companheira sai do jogo (`companion.voice`, §25). `false` tira a capacidade do `Hello` e o Studio toca no PC. O mesmo acontece sozinho se a saída XAudio2 não abrir |
| `voice.volume` / `voice.game_volume` | `1.0` / `true` | Ganho próprio (0 a 4) e se segue o volume de voz das opções do jogo (`AudioCategoryVOCGeneral`) |
| `voice.spatial` / `voice.distance_filter` | `true` | Direção pela câmera; perda de agudos com a distância |
| `voice.pause` / `voice.occlusion` / `voice.reverb` | `true` | Para com o jogo pausado; parede no meio abafa (3 raios do Havok a cada 100 ms); eco do lugar (tempo de queda do espaço acústico da célula) |
| `avatar.mouth` | `"bones"` | Boca dos avatares com `<nome>.mouth.json` (Lucy, Lucy com traje e Kael): `"bones"` = mandíbula e lábios; `"texture"` = cinco desenhos de boca; `"off"` = parada |
| `avatar.npc_face` | `true` | Companheira sem avatar: fonemas e expressão do rosto do jogo |
| `game.text_codepage` | `1252` | Página de código dos textos do jogo que não são UTF-8 válido (nomes, legendas, missões) |
| `game.resolve_quest_text` | `true` | `<Alias=…>`/`<Global=…>` das missões trocados pela função do jogo; `false` = texto cru |
| `coop.enabled` | `true` | Co-op entre computadores (§26). `false` tira as capacidades `coop.*` e recusa os comandos |
| `coop.goto_key` | `"F7"` | Atalho do pedido "ir até o host da sala" (`F1` a `F24`, letra ou número; vazio = sem atalho) |
| `dev.quest_log` | `false` | Desenvolvimento: texto cru das missões no log, antes e depois |
| `dev.declare_unverified` | `false` | Desenvolvimento: declara no `Hello` também as capacidades `companion.*` ainda não verificadas (roteiros da fase de verificação) |

## Por dentro

| Arquivo | O quê |
| --- | --- |
| `main.cpp` | `SKSEPlugin_Version` (runtime 1.7.104) e `SKSEPlugin_Load`: interfaces (tarefas, mensagens, serialização, Papyrus) e o ouvinte de mensagens do SKSE |
| `Runtime.*` | Ciclo de vida (`PostLoad` → config, assinaturas, módulos, `mb-shim`; `DataLoaded` → eventos, entrada, companheira; mundo aberto), pump, despacho dos comandos, `Hello` (capacidades) |
| `Shim.*` | Embrulho da API C do `mb-shim` (JSON canônico do proto3) |
| `Signatures.*` | Varredura de assinaturas no `.text` do `SkyrimSE.exe` + cache em `offsets\<versão>.toml` |
| `Game.*` | Ajudantes do jogo: ids (`0x00000014`, `Plugin.esm|0xLLLLLL`), unidades (metros = unidades/70, z para cima), ângulos, células e espaços de mundo, valores de ator, globais (hora), notificação/legenda no HUD, console, clima, grafo de animação |
| `Input.*` | Eventos de entrada sintéticos (mesmo layout de `ButtonEvent`/`ThumbstickEvent`) entregues ao `PlayerControls` |
| `Player.cpp` | `player.*`: estado, movimento, mira suave (como o Minecraft 1.3), pulo, ataque, uso, teleporte, chat, inventário, equipar |
| `World.cpp` | `world.*`: estado, hora, clima, spawn, despawn |
| `Npcs.cpp` | `npc.query`, `npc.animation`, `entity.parameters` |
| `Perception.cpp` | `perception.vision` (campo de visão + `HasLOS` do jogo) |
| `Entities.*` | `EntityState` de um ator (tags, pose, parâmetros, objetivos = pacote de IA atual, alvo de combate) |
| `Snapshot.*` | `TickSnapshot` a cada 50 ms com deltas; `entity.spawned/removed/goal_changed` |
| `Events.*` | Sinks dos eventos do jogo → `entity.*`, `dialogue.line`, `quest.updated`, `location.changed` |
| `Papyrus.*` | `MB_Native.*` (registradas pelo `SKSEPapyrusInterface`), `ModEvent` `MB_Order`, argumentos guardados por ordem, `OrderDone` |
| `Companion.cpp` | `companion.*`: formas do `ModBridge.esp`, ordens ao Papyrus, regra de controle (§22.5), eventos da companheira |
| `Voice.*` | `companion.voice`: decodifica o IMA ADPCM, fila com 0,2 s de folga, saída XAudio2 própria (aberta fora da linha principal), direção (X3DAudio), distância, parede, eco, volume e pausa do jogo |
| `Mouth.*` | A boca no compasso da voz: fonemas do FaceGen, ossos de boca dos avatares (`<nome>.mouth.json`) ou desenhos |
| `Coop.*` | Co-op (§26): poses a cada 30 ms, bonecos (IA desligada, fora do save), travas, portas, menus sem pausa, eventos `coop.*`. Sem sala, volta na primeira linha |
| `CoopCombat.*` | Co-op: desvio do dano (posições `0x104` e `0x127` da tabela virtual, só com a sala aberta), vida imposta, jogador caído, conteúdo de corpos e baús |
| `Text.*` | Todo texto do jogo que sai para o host em UTF-8 |
| `Serialization.*` | Co-save `'MBRG'`: GUID do personagem (`save_id`), nome da companheira, locais visitados, missões vistas |

### Decisões do spike

- **Pump sem gancho.** Uma thread do plugin põe uma tarefa do SKSE na fila quando a anterior já rodou (a tarefa não
  pode se re-agendar: o `ProcessTasks` do SKSE roda até esvaziar a fila e entraria em laço). Roda 1–2 vezes por frame,
  na thread principal, sem assinatura nenhuma.
- **Entrada pelo despacho do jogo.** O movimento injetado só vale se for entregue dentro do despacho de `InputEvent`
  (sink no `InputEventDispatcher`): numa tarefa, o vetor do analógico é zerado antes de ser usado (no jogo, o pulo
  funcionava e o andar não). O pump só entrega direto se o despacho parar (> 250 ms).
- **Assinaturas em C++ no próprio plugin** (sem um `mb-sigcheck` em Rust): o plugin varre o `.text` na carga, exige
  casamento único e confere os bytes do cache. Se precisou varrer, grava
  `Data\SKSE\Plugins\ModBridge\offsets\<versão>.generated.toml` (o `undeploy-dev.ps1` apaga). O
  [`offsets/1.7.104.toml`](../offsets/1.7.104.toml) do repositório é esse arquivo, gerado e conferido em jogo.
  Faltando uma assinatura, a capacidade que depende dela sai do `Hello` (ou usa o caminho alternativo).
- **Dados de evento.** Índices das fontes no `ScriptEventSourceHolder` = ordem da CommonLib + 1 (o SKSE tem uma fonte
  a mais no começo); conferido em jogo para morte, golpe, combate, missão, fala e local. O `TESTopicInfoEvent` do
  1.7.104 tem o falante em `+0x08` (bytes conferidos em jogo).

### Assinaturas (1.7.104)

| Nome | RVA | Para quê |
| --- | --- | --- |
| `Script_CompileAndRun` / `Script_SetText` | `0x343D00` / `0x3435E0` | Console: `chat` com `/...`, `world.despawn`, `[dev] autostart` |
| `ProcessLists_Singleton` | `0x219E570` | Atores carregados (`highActorHandles`) |
| `Sky_Singleton` / `Sky_ForceWeather` | `0x31E0D80` / `0x415540` | Clima atual e troca de clima |
| `DebugNotification` | `0x991A30` | Notificação no HUD (`chat`) |
| `SubtitleManager_Singleton` | `0x21A05B0` | Texto da fala (legenda) em `dialogue.line` |
| `TESObjectCELL_GetHavokWorld` | `0x2BE9B0` | Mundo do Havok da célula, para os raios da parede (`Voice.cpp`). Análise estática, não conferida em jogo |
| `Quest_ReplaceTags` | `0x399C40` | Marcas dos textos de missão (`Events.cpp`). Análise estática, não conferida em jogo |
| `Actor_SetPosition` / `Refr_SetAngle` / `Actor_EnableAI` | `0x6770A0` / `0x2F0C30` / `0x688FB0` | Bonecos do co-op. Análise estática, não conferidas em jogo |
| `Actor_ClampDamage` / `Player_ClampDamage` / `Actor_HealthDamage` | `0x6C63F0` / `0x75C0A0` / `0x6CC3D0` | `guard` e queda do co-op: a posição da tabela virtual só é trocada se apontar para elas. Idem |
| `ExtraList_SetExtraFlags` / `Actor_IsPowerAttacking` | `0x1726C0` / `0x6CB980` | `loot_lock` (o `BlockActivation` do jogo) e golpe forte. Idem |

Os raios usam `bhkWorld::PickObject` pela tabela virtual (posição 0x33, `0x104BE80`), com o começo da função conferido
antes de chamar; camadas do `Skyrim.esm` (`L_LOS` = 41). O que não conferir desliga só o recurso, com aviso no log.

Os deslocamentos de estruturas que não estão no SKSE (pacote de IA atual, `TESGlobal::value`, flags de clima, legendas)
são lidos com leitura protegida (SEH) e conferência do tipo da forma: um deslocamento errado numa versão nova dá
"vazio", não queda.

## Capacidades

Legenda: **verificado** = exercitado no jogo real pelo bridge (roteiros R1–R3 de 21/12/2026, ver
[comprovacao/VERIFICACAO.md](https://github.com/evmach-os/modbridge/blob/main/docs/verificacao-v0.4/skyrim/VERIFICACAO.md)); **carrega** = declarado e respondendo no jogo, sem conferir o
efeito; **implementado, não verificado** = código da rodada 2, compila, espera a fase de testes; **não feito** = fora do
`Hello`.

**Hello só com o verificado (companheira).** As capacidades `companion.*` e `events.companion` só entram no `Hello`
quando o `ModBridge.esp` e o Papyrus estão carregados **e** a capacidade está marcada como verificada na tabela `kCaps`
de `src/Companion.cpp` (v0.4: `companion.spawn`, `control`, `appearance`, `abilities` e `events.companion`; `interact` e `craft` ainda não). O mesmo vale para `world.objects`,
`player.autopilot` e `player.tasks` (tabela `kCaps` de `src/Objects.cpp`; as três verificadas na v0.4). Na fase de testes, `[dev] declare_unverified =
true` (o `scripts/test-env.ps1 -Setup` liga) declara todas; cada uma passa a `true` em `kCaps` quando o roteiro dela
passar.

| Capacidade | Situação | Observação |
| --- | --- | --- |
| `player.query` | verificado | Posição em metros (z para cima), yaw/pitch em graus, vida, magia/vigor e perícias em `parameters`, célula/espaço de mundo |
| `player.look` | verificado | Mira suave: automático 100–250 ms, `duration_ms` 0–5000, alvo por rotação, delta, posição ou entidade (acompanha) |
| `player.movement` | verificado | Analógico injetado; andou ~10 m em 2 s. `sneak` alterna o agachar; `sprint` segura o botão (correr não conferido) |
| `player.jump` | verificado | |
| `player.attack` / `player.use_item` | carrega | Botões injetados; a animação não foi conferida em print |
| `player.teleport` | verificado | Mesmo espaço de mundo; `world` aceita EditorID de espaço de mundo/célula (não conferido) |
| `player.chat` | verificado | Notificação no HUD; `/...` roda no console (`additem`, `setstage`, `coc` conferidos) |
| `player.inventory` | verificado | Base + mudanças; tipos por forma; "barra" = favoritos com atalho 1–8; ouro em `extra.gold` |
| `player.equip` | verificado (v0.4: `select_slot` com atalho 1 → item) | `select_slot` equipa o favorito do atalho (item) ou, se for magia/grito, `equipspell`/`equipshout` do console; `swap_hands` só armas de uma mão |
| `world.query` / `world.time` | verificado | Hora = `GameHour`; `game_time_ms` = dias passados |
| `world.weather` | verificado | `clear`, `cloudy`, `rain`, `thunder`, `snow` (classificados pelas flags do clima) ou forma |
| `world.spawn` / `world.despawn` | verificado (`objeto:<nome>` ainda não, no jogo) | `PlaceAtMe` + posição; aceita `objeto:<nome>`, os itens do usuário no `ModBridge.esp` (lista em `params.objects`); remover = `disable` + `markfordelete` |
| `npc.query` / `npc.goals` | verificado | Atores carregados (`ProcessLists`); objetivo = pacote de IA atual; alvo de combate em `target`; NPC nivelado mostra o modelo |
| `npc.animation` | carrega | Evento do grafo (`IdleWave`) aceito; efeito não conferido em print. v0.5: só aceita `Idle*` seguros (recusa salto, locomoção, sangramento, cambalear, ataques/abates pareados, montaria, móveis etc. com o motivo, `invalid_argument`) e só com o ator vivo, com 3D e fora de uma troca de base — um `JumpStandingStart` logo depois de ela correr travou o jogo uma vez (não se repetiu em 2 tentativas) |
| `perception.vision` | verificado | Campo de visão + linha de visada do jogo. Detecção: `npc.query` → `extra.detects_player` (o `SeenEntity` não tem `extra`) |
| `entity.parameters` | verificado | Leitura: magia, vigor, perícias; escrita: `graph:<variável>` do grafo de animação |
| `events.entity` | verificado | `spawned`, `removed`, `goal_changed`, `parameters_changed` vistos; `died`, `damaged`, `target_changed`: implementados, não verificados (roteiro `combat`) |
| `events.quest` | verificado | `quest.updated` (`started`/`objective`/...); texto do objetivo vazio no teste |
| `events.location` | verificado | `location.changed` com tipo (`city`...) e `discovered` |
| `events.dialogue` | parcial | `dialogue.line` com falante e tópico verificados; texto em 3 de 6 falas na v0.4. **v0.5 (implementado, não verificado):** só fontes que dizem quem fala, nunca o texto de outra pessoa. Fala do jogador (escolha no menu) = nome do tópico pai do INFO (`TESTopic` FULL; uma opção com texto próprio no INFO, RNAM, não fica na memória). Fala de NPC = a legenda **desse falante** no `SubtitleManager`, esperando até 3 s pela legenda nova (o texto que ele já tinha emitido há < 10 s é descartado; uma fala nova dele encerra a espera da anterior sem texto). A legenda do HUD não é mais usada (não diz quem fala). As respostas do INFO não ficam na memória (o jogo lê do arquivo, com strings localizadas em BSA): sem legenda (legendas gerais desligadas, fala sem texto) `text` sai vazio e o log registra `dialogue.line sem texto` |
| `companion.spawn` | verificado | `spawn`, `list`, `despawn` (rodada 1) |
| `companion.control` | verificado: `follow`, `wait`/sandbox, `stop`, `attack`, `look_at`, `say`, recusa com o controle liberado (v0.4); **`move_to` (v0.5)**: 10/30 m andando e 60 m correndo a ≤ 1,2 m, desnível de 13,7 m, rotas com obstáculos de 25–56 m em Whiterun, porta, cancelar (`interrupted`), no ar (`stuck`) — [comprovacao/v05](https://github.com/evmach-os/modbridge/blob/main/docs/verificacao-v0.4/skyrim/v05) | **`move_to` (v0.5):** pacote de viagem do jogo no alias da companheira (`MB_PkgTravel` 0x831 andando, `MB_PkgTravelRun` 0x832 correndo; ranks 4/5 da `MB_OrderFaction`), destino no alias `CompanionDest` (10) = o marcador próprio da vaga (`MB_TravelMarker`, persistente, posto com `MoveTo` com deslocamento, para cair na célula certa do espaço de mundo; quando o destino é em outro lugar e a célula dela já não está carregada, ela **reaparece ao lado do jogador** (como os seguidores do jogo) e anda dali: **não atravessa a porta andando**). `GoTo` do Papyrus: chegada a 1,8 m na mesma célula/espaço; progresso = chegou mais perto, mudou de célula ou andou 1 m; sem progresso 4 s → `EvaluatePackage`, 10 s → `stuck`; prazo pela distância (3× andando + 10 s, 15–120 s; em outro lugar, 120 s), que não corre enquanto ela está em combate (no `GoTo` e no prazo do plugin) → `timeout`; outra ordem na vaga → `interrupted`. No fim fica parada (rank de espera). O mesmo `GoTo` serve `wait` com posição, `interact` (o próprio objeto como destino), `use_ability` e `craft` (andam até o alvo/estação). Vagas de NPC (sem pacote de viagem) seguem com `PathToReference`. Fim: `position` (onde ela parou). `wait` devolve `data.mode` (`stay`/`sandbox`) |
| `companion.interact` | verificado (v0.4: corpo; v0.5: baú a 50 m, porta, veio com e sem picareta) | Alvo: `entity_id` (RefID, inclusive os do `get_objects`); senão o objeto mais perto de `position` (2 m); senão a mira do jogador; senão o mais perto à frente dela (3 m). Trancado → `locked` + `lock_level`; veio → confere picareta/mochila antes de andar e minera 1 minério no fim; contêiner/corpo → saqueia tudo para ela. Fim com `items` (`"id xN"`). Recusa de saída = `accepted: false` + `action_finished` (§22.5). v0.5: anda pelo mesmo `GoTo` do `move_to` (até 64 m; prazo pela distância; `stuck` vira `unreachable`) — não verificado |
| `companion.abilities` | verificado (v0.4: `unlock`, `light_torch`) | `params.list = ["unlock", "light_torch"]` (nativas, §22.9) e também a forma de um feitiço/grito/poção que ela tenha (pelo Papyrus). `unlock`: gazua (abre até o nível da perícia Lockpicking; novato sempre) ou feitiço de abrir (magnitude ≥ nível); `key` → `too_hard`; falhas `no_target`, `not_locked`, `too_far`, `no_lockpick`; sucesso `locked = false`, `lock_level`, `state`. `light_torch`: sem alvo equipa a tocha (`no_torch`), com alvo acende (habilita) uma luz `kind = light`. Longe do alvo, anda até ele (move_to do Papyrus; depois fica parada) |
| `companion.craft` | verificado (v0.5: anda até a forja de Whiterun e forja a 1,0 m; `no_station` na estação errada) | Receitas do jogo (COBJ): estação pelo keyword da receita; `station` = tipo, RefID ou vazio (a mais perto que serve, até 64 m dela); v0.5: confere receita/estação/materiais, anda até a estação (`GoTo`) e fabrica lá (fim com `station_id`); falhas `unknown_recipe`, `no_station` (com `station`), `missing_materials` (com `missing`); sucesso `crafted`, `count`, `station`. Condições da receita (vantagens) ignoradas; `place` não suportado |
| `world.objects` | verificado (v0.4) | `get_objects`: portas, contêineres (`extra.empty`), corpos, veios (`extra.ore`), estações (`extra.station`: forge, smelter, workbench, grindstone, alchemy, enchanting, cooking, tanning), luzes com modelo (`lit`/`unlit`), alavancas, botões, camas, itens soltos (`extra.item`) e outros com nome. `locked`/`lock_level`, `base`. Limites: raio 16 (padrão) a 64 m, até 256. v0.5 (implementado, não verificado): exterior = as células do grid carregado (`TES::gridCells`, achado pelo RTTI do `TES` e do `GridCellArray`: vtable pelo CompleteObjectLocator, o `TES` pelo ponteiro global no `.data`, célula a célula conferida; se algo não conferir, só as células dos atores, com aviso no log uma vez); `state` de porta e contêiner = `open`/`closed` pelo `GetOpenState` do Papyrus (verbo `open_state`, em lote; a resposta do `get_objects` espera até 1,5 s, sem resposta fica vazio). Alavanca continua sem estado 0.7.0 (não verificado): `extra.owned` em contêiner, item, cama e porta = seria crime para o jogador (`TESObjectREFR::IsOffLimits`, a conta do próprio jogo); sem a chave quando não dá para saber. |
| `player.autopilot` | verificado (v0.4: `activate` no baú) | Só `activate` (e `stop`): `entity_id`, `position` (objeto a até 2 m) ou a mira; até 4 m do jogador (`too_far`); contêiner/corpo = saque, veio = minerar, o resto = ativar como o E. Fim em `player.task_finished` com `items`. `params.actions` diz o que vale |
| `player.tasks` | verificado (v0.4: forja) | Só `craft` (e `stop`), como o da companheira, no inventário do jogador; resposta com `success`, `crafted`, `count`, `missing`, `station` |
| `companion.voice` | implementado na 0.7.0, não verificado em jogo; declarado normalmente | §25. Só o dono ouve (`listeners` 0 ou 1). `owner = false` (o Studio toca no PC) com `skip_owner`, sem 3D dela ou fora do alcance. `set_volume` muda o volume na hora (~50 ms). Fora do `Hello` com `[voice] enabled = false` ou sem saída de som |
| `coop.pose` · `coop.puppet` · `coop.combat` | implementado, não verificado: **fora do `Hello`** | §26. Só com `[dev] declare_unverified = true` entram, para o teste com dois jogadores; depois, `true` na tabela `kCaps` de `src/Coop.cpp` |
| `companion.appearance` | verificado (v0.4) | Lista = ARMOs do `ModBridge.esp` com nome `Avatar <nome>` (`twist` 0x820, `seed_san` 0x823, `lucy` 0x826, `kael` 0x829, `lucy_traje` 0x82C; nome em minúsculas com `_`; avatar novo no ESP entra sem mudar o plugin). O avatar é **vestido**: o ARMO dele (slots 30–33 e 37, não jogável, peso 0, sem armadura) entra no inventário dela e é equipado pelo console, tirando do lugar a roupa do outfit e a cabeça/cabelo vanilla (conferido em jogo: trocar a pele com `SetSkin` não aparecia — com "usar traços" o motor usa a pele do template e o outfit cobre o corpo; o `SetSkin` foi removido). `avatar = ""` ou `"default"` = padrão: tira os ARMO de avatar e veste de novo as peças do outfit. `SpawnCompanion.variant` = nome do avatar (vazio não mexe; desconhecido → `INVALID_ARGUMENT` `unknown_avatar` antes de criar). Avatar no co-save, vestido de novo ao carregar, e conferido a cada 3 s: se o motor (troca de célula, carregar) ou alguém (troca de itens, console) vestir outra roupa por cima, o avatar volta por cima. ARMO não jogável fica fora das listas de inventário e do saque. **Esqueleto:** avatar cujo ARMA só tem o modelo masculino (sem o feminino) é masculino e usa a base `0x830` (`MB_CompanionMale`); os outros e `default` usam a `0x800`. Trocar de esqueleto troca a referência: cria a nova no lugar dela já com o avatar, espera o 3D, passa todo o inventário (o que a base nova trouxe é tirado antes) e confere item a item, passa a vaga/ordem, o teammate e o seguidor vanilla (Papyrus `swap_base`), copia o nome e apaga a antiga; qualquer falha apaga a nova, devolve os itens e a antiga fica como estava (`ERROR`, `reason`). Recusada (`UNAVAILABLE`, `reason` = `in_combat`, `downed`, `in_dialogue`, `in_scene`, `busy`; no Control API a mensagem começa por `<reason>:`). Formato completo em `docs/CONTRACTS.md` §22.2. A resposta traz `companion_id` (o id dela agora) e, na troca, `replaced` (o antigo); os eventos saem como `entity.removed` da antiga com `reason = "appearance"`, `replaced_by = <nova>` e `entity.spawned` da nova com `reason = "appearance"`, `replaces = <antiga>`. Física de tecido: `<nome>.physics.json` ao lado do `.nif` (`Cloth.cpp`, `[avatar] cloth_physics`) |
| `events.companion` | verificado (v0.4) | `control_released`/`restored` (diálogo, cena, sangramento, carregamento), `downed`/`recovered`, `lost`, `action_finished` |
| `perception.hearing` | não feito (avaliado na v0.5: não é seguro agora) | Um som "ouvido" exige gancho no tocador de áudio (`BSAudioManager`/`BSSoundHandle::Play`, hook por assinatura num caminho quente e multithread) ou ler os eventos de ruído da detecção (`HighProcess`, layout sem fonte pública confiável no 1.7.104). Os dois são escrita/leitura sem verificação possível fora do jogo e um erro derruba o jogo; montar "audição" com os eventos que já temos (golpes, feitiços, mortes, portas) seria inventar sons. Fica não declarada; TODO no `Perception.cpp` |

## Roteiros em jogo (fase de verificação)

Cliente: [`../tools/ModBridge.SkyrimE2E`](../tools/ModBridge.SkyrimE2E) (usa só o `ModBridge.Sdk`). Ambiente:
[`../scripts/test-env.ps1`](../scripts/test-env.ps1).

```powershell
cargo build -p modbridge-bridge-app                     # em bridge/; depois rode target\debug\modbridge-bridge.exe
conectores\theelderscrolls5skyrimspecialedition\scripts\build.ps1
conectores\theelderscrolls5skyrimspecialedition\scripts\test-env.ps1 -Setup              # INIs/saves isolados, Steam, deploy, DirectX, toml de dev
dotnet build conectores\theelderscrolls5skyrimspecialedition\tools\ModBridge.SkyrimE2E -c Release
conectores\theelderscrolls5skyrimspecialedition\scripts\test-env.ps1 -Launch -E2E <ModBridge.SkyrimE2E.exe>
ModBridge.SkyrimE2E <modo> modbridge\docs\verificacao-v0.4\skyrim
conectores\theelderscrolls5skyrimspecialedition\scripts\test-env.ps1 -Teardown           # desfaz tudo (e feche o bridge)
```

| Modo | Cobre | Passa quando |
| --- | --- | --- |
| `r2`, `r3`, `r4`, `comp` | rodada 1 | (já verificados) |
| `comp2` | `move_to` andando/correndo para pontos no chão, destino inalcançável, `wait` parado e sandbox, `follow` | chega a < 2 m com `action_finished success`; inalcançável termina com `timeout`; `mode` certo; sandbox anda sem sair do raio |
| `ctl` | regra de controle: diálogo (console `activate player` nela), sangramento (`damageav health`), `lost` (jogador a 80 m) | `control_released`/`restored` com `cause`; ordem no meio → `UNAVAILABLE`; `extra.control = game`; `downed`/`recovered`; `lost far` |
| `interact <pasta> [id]` | porta, baú, corpo (alvo por id ou pela mira) | `action_finished success` com `kind`/`state` |
| `combat` | lobo de teste: `target_changed`, `damaged`, `died`, ataque do jogador e da companheira, `use_item` (bloquear), `npc.animation` (aceno) | eventos vistos; prints `cb-*.png` |
| `avatar <pasta> [keep]` | `companion.appearance` com cada avatar de `params.avatars` (V1–V3 do `tools/mb-avatar/SPIKE.md`), `unknown_avatar`, volta ao padrão | prints de frente `av-<nome>.png` mostram o corpo e a cabeça do avatar; `keep` + salvar/carregar confere a reaplicação (V8) |
| `hands` | `swap_hands` (espada/adaga), `select_slot` 0–7 | mãos trocadas no inventário |
| `objects` | `get_objects` (tudo, só estações, só portas) | objetos com `kind` e `base`; estações com `extra.station`; filtro por kind |
| `loot [base]` | baú (`TreasBanditChest`) pelo `activate` do jogador; corpo de lobo pela companheira | `player.task_finished`/`action_finished` com `success` e `items` (`kind = corpse`) |
| `mine <pasta>` | numa mina (ex.: `coc` para uma mina): veio mais perto (ela anda até ele), companheira sem e com picareta, jogador | `missing_tool` + `needed = pickaxe`; depois `items` com o minério e ela a ≤ 3 m do veio (print `m-0-veio.png`); o jogador também |
| `craft <pasta> [item]` | adaga de ferro na forja (Whiterun, Warmaiden's): jogador com estação errada e vazia; companheira com `forge` a até 64 m (anda até lá) | `no_station`; sucesso com `station = forge`; companheira com `station_id`, a ≤ 3 m da forja e print `cr-1-na-forja.png` dela na forja |
| `unlock [id]` | primeiro objeto trancado por perto (ou o id): sem gazua, com gazua, de novo | `no_lockpick`; `locked = false` + `lock_level`; `not_locked` |
| `torch` | `light_torch` sem tocha e com tocha | `no_torch`; `state = lit` e print `t-0-tocha.png` |
| `events <ms> [prefixo]` | `dialogue.line` com texto (fique perto de NPCs conversando; converse com um NPC para as falas do jogador) | `text` não vazio e igual à legenda de quem fala (conferir no print) |
| `mv <pasta>` | `move_to` a 10 m e 30 m andando e 60 m correndo (lugar aberto), cancelamento por `wait` aos 3 s, destino 20 m no ar | cada um `success` a ≤ 2,5 m do alvo (prints do caminho e da chegada com ela na tela); cancelado → `interrupted` e parada; no ar → `stuck` |
| `mvh <pasta> <x> <y> <z>` | `move_to` com desnível (ex.: mercado de Whiterun → alto da escadaria do Dragonsreach) | `success`, ≤ 2,5 m no plano e \|dz\| ≤ 2 m; print `mvh-chegou.png` |
| `mvdoor <pasta> <porta>` | começa num interior com ela; o jogador sai pela porta e manda ela até 3 m dele lá fora | `success`, ela no mundo do jogador a ≤ 3 m; print `mvdoor-la-fora.png` |
| `chest50 <pasta>` | baú criado a 50 m; `interact` da companheira | `success`, `kind = container`, `items`, ela a ≤ 3 m do baú; prints do caminho e `chest50-no-bau.png` |
| `cloth <pasta> [avatar]` | física de tecido (padrão `lucy_traje`): prints de lado parada, correndo (4), ao parar e assentada | log `tecido:` com as cadeias do avatar; a saia/capa muda de forma entre os prints (conferir a olho) |
| `kael <pasta>` | prova do esqueleto masculino: Lucy e Kael no mesmo lugar, sem arma (fora de combate), de frente, de lado e andando | log `corpo:` — Lucy `sexo feminino … skeleton_female.nif`, Kael `sexo masculino … skeleton.nif`, e os ombros do Kael mais largos no 3D carregado (os esqueletos vanilla do SE não têm ossos de seio: a prova antiga dava “não” nos dois); prints `lucy-*`/`kael-*` com o mesmo enquadramento, lado a lado no relatório |

