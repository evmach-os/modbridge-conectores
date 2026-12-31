# ModBridge — mod do Minecraft (Fabric)

> Veja também: [guia de uso do Minecraft](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/minecraft/README.md) (como rodar, instalar,
> capacidades e problemas) e o [guia geral](https://github.com/evmach-os/modbridge/blob/main/docs/COMO-RODAR.md).

Shim do ModBridge para **Minecraft Java 26.4.1** com **Fabric Loader 0.20.1** e **Java 25**, escrito
com os nomes oficiais da Mojang (o 26.x não é ofuscado; o build usa o plugin
`net.fabricmc.fabric-loom` sem remapeamento). O mod só traduz: recebe comandos genéricos do bridge
pelo Game Link, aplica no tick do jogo e devolve estado (`TickSnapshot`) e eventos. Toda a lógica de
"mod" fica nos scripts C# do host.

- Depende só do **Fabric Loader + Mixin**. O **Fabric API é opcional**: se estiver instalado, o mod
  registra o comando `/modbridge status`; sem ele, todo o resto funciona igual.
- Nenhuma biblioteca de modding de terceiros. O `protobuf-java` vai embutido no jar (jar-in-jar).
- O contrato com o bridge está em [`docs/CONTRACTS.md`](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md) e nos `.proto` de
  [`proto/modbridge/v1`](https://github.com/evmach-os/modbridge/blob/main/proto/modbridge/v1) (gerados em `com.evmach.modbridge.protocol.v1`).

## Como rodar

Pré-requisitos: JDK 25 e o bridge (`modbridge-bridge`) rodando, escutando o Game Link em
`127.0.0.1:47800` (sem o bridge o mod funciona normalmente e só fica tentando reconectar).

```bat
cd conectores\minecraftjavaedition\fabric
gradlew runClient                 :: cliente de desenvolvimento (singleplayer = lado cliente + servidor integrado)
gradlew runServer                 :: servidor dedicado de desenvolvimento (só o lado servidor)
gradlew runClient -PwithFabricApi :: o mesmo, com o Fabric API no runtime de dev (testa /modbridge status)
gradlew build                     :: gera build\libs\modbridge-<versão>.jar
```

Para instalar num Minecraft normal, copie `build\libs\modbridge-<versão>.jar` para a pasta `mods`
de uma instalação com Fabric Loader 0.20.1 (o Fabric API pode ou não estar presente).

## Configuração

| O quê | Como | Padrão |
| --- | --- | --- |
| Endereço do Game Link | `-Dmodbridge.gamelink=host:porta` ou variável `MODBRIDGE_GAMELINK` (aceita `tcp://host:porta`) | `127.0.0.1:47800` |
| Endereço nos runs do Gradle | `gradlew runClient -Pmodbridge.gamelink=127.0.0.1:47801` (repassado como `-D`) | — |
| Raio de rastreamento do snapshot | `-Dmodbridge.trackRadius=<metros>` | `64` |
| Limiar de mudança de posição | `-Dmodbridge.positionEpsilon=<metros>` | `0.01` |
| Limiar de mudança de rotação | `-Dmodbridge.rotationEpsilon=<graus>` | `0.5` |
| Efeitos na voz (parede abafa, eco do lugar) | `voiceEffects` em `config/modbridge-client.json` (criado na primeira fala; vale sem reiniciar) | `true` |

Logs vão pelo SLF4J do Minecraft, sempre com o prefixo `[ModBridge]`.

## Arquitetura

### Dois lados, uma sessão

O mod abre **duas conexões** Game Link com o mesmo `instance_id` (um UUID por JVM); o bridge junta as
duas numa única sessão `minecraft`:

| Lado | Quando abre | Capacidades | Onde roda |
| --- | --- | --- | --- |
| `SIDE_SERVER` | quando um `MinecraftServer` (integrado ou dedicado) termina de iniciar; fecha quando ele para | `player.query`, `player.teleport`, `world.*`, `npc.*`, `companion.*`, `perception.*`, `events.*` | thread do servidor, no fim de cada iteração do laço (`processPacketsAndTick`) |
| `SIDE_CLIENT` | quando há um `LocalPlayer` num mundo; fecha 2 s depois de sair do mundo | `player.movement`, `player.look` (`convention = minecraft`), `player.jump`, `player.use_item`, `player.attack`, `player.chat`, `player.inventory`, `player.equip` (`hotbar_size = 9`), `player.autopilot` (protocolo 1.7, [piloto automático](#piloto-automático-cliente)) | thread do cliente, no início de `Minecraft#tick` |

Num servidor multiplayer sem o mod, só o lado cliente existe; num servidor dedicado, só o lado
servidor. O lado cliente não manda `TickSnapshot` (o estado vem do servidor) — exceto no **relé
multiplayer** (servidor remoto com o ModBridge), descrito em [Multiplayer](#multiplayer).

### Threads e rede (`link/GameLinkConnection`)

- Protocolo 1.1: `updateCapabilities(...)` troca as capacidades do link a qualquer momento (manda
  `ShimMessage.capabilities` se conectado; senão vale no próximo `Hello`). Thread-safe.
- Thread de conexão/leitura (daemon): conecta (TCP_NODELAY), manda `Hello` (protocolo 1.1, versão do
  jogo, lado, capacidades, `shim_version 0.1.0`, PID), espera o `HelloAck` (rejeitado → registra o
  motivo e tenta de novo depois) e lê `BridgeMessage` em laço (`parseDelimitedFrom`).
- `LinkPing` é respondido com `LinkPong` **na hora, na thread de rede** — nunca espera o tick.
- Thread de escrita (daemon): esvazia a fila de saída (`writeDelimitedTo` + flush em lote) e manda o
  próprio `LinkPing` quando fica ociosa por `heartbeat_interval_ms`.
- Sem mensagem do bridge por `link_timeout_ms` (do `HelloAck`) a conexão cai; reconexão com backoff
  0,5 / 1 / 2 / 4 / 5 s, para sempre.
- `Command` vai para uma fila thread-safe consumida pela thread do jogo (até 64 comandos ou 2 ms por
  tick). Comando que expirou na fila responde `TIMEOUT`. `ResyncRequest` faz o próximo snapshot ser
  completo. `Goodbye` é enviado ao parar (servidor parando, saída do mundo, JVM encerrando).

A thread do jogo nunca bloqueia: só enfileira e consome filas.

### Lado servidor (`server/`)

- `ServerCommandRouter` — tabela operação → `ServerCommandHandler`. O núcleo registra os padrões com
  `registerDefault` (não sobrescreve); a parte features registra os dela com `register`. Operação sem
  handler → `UNSUPPORTED`; exceção → `ERROR` (ou `INVALID_ARGUMENT` para `IllegalArgumentException`);
  entidade inexistente → `NOT_FOUND`.
- `CommandContext` (protocolo 1.7) — contexto do comando em execução: `actor()` (o jogador do relé que mandou;
  null no link servidor) e a **resposta adiada**: o handler que calcula em pedaços por vários ticks devolve
  `CommandContext.PENDING` e responde depois pelo `replier()` (já com o `request_id`), dentro do prazo do
  comando. O `ServerRuntime` (link servidor) e o relé montam o `replier` e não respondem nada ao receber
  `PENDING`. Usado pelo piloto automático (`features/player/`).
- Handlers padrão (`server/handlers/`):
  - `get_players` (tags `player` e `local` para o dono do mundo integrado), `teleport` (qualquer
    entidade; troca de dimensão com `world`; `Entity#teleportTo(ServerLevel, x, y, z, Set<Relative>, yaw, pitch, true)`).
  - `get_world`; `set_time` (ms → ticks /50; dia = 24 000 ticks = 1 200 000 ms; no 26.x a hora vem do
    relógio `WorldClock` da dimensão, ajustado via `ServerClockManager#setTotalTicks`, mantendo o
    número do dia); `set_weather` (`clear`/`rain`/`thunder` + duração; o clima é global no 26.x);
    `set_block` (id + propriedades do estado em `extra`); `spawn_entity` (tipo, posição, rotação,
    nome; `extra`: `persistent`, `no_ai`, `finalize`, `name_visible`); `despawn` (`discard`).
  - `list_npcs` (Mobs, exceto jogadores e `modbridge:companion`; filtros `near`/`radius_m`/`type`/`limit`/`include_goals`),
    `get_npc`, `move_to` (`PathNavigation#moveTo` com multiplicador de velocidade e distância de
    parada; reaplicado se um goal vanilla roubar a navegação), `follow` (ordem por tick, re-path a cada
    10 ticks; `max_distance_m` > 0 teleporta o NPC para perto do alvo quando passa disso, como os
    pets vanilla; `stop` encerra), `attack_target` (`Mob#setTarget`), `look_at` (LookControl + cabeça,
    por 3 s), `play_animation`, `say` (`<Nome> texto` como mensagem de sistema para jogadores a até
    `radius_m`, padrão 32 m).
  - Animações genéricas → vanilla: `swing`/`attack`/`wave` (balançar a mão), `swing_offhand`, `hurt`
    (animação de dano), `jump`, `sit` (pets sentam; outros recebem a pose `SITTING`), `crouch`/`sneak`,
    `celebrate` (raiders comemoram; aldeões ficam felizes; outros pulam e balançam), `love`/`heart`,
    `angry`, `happy`, `poof`. `stop`/`none` encerram. Nomes sem efeito no vanilla ficam só como rótulo
    em `EntityState.animation` durante `duration_ms` (padrão 1 s, ou indefinido com `loop`).
- `EntityMapper` — `EntityState` com ref (`game = minecraft`, `session` do `HelloAck`, `id` = UUID),
  tipo (id de registro), nome, posição, rotação (graus, convenção do Minecraft), velocidade em m/s
  (`deltaMovement * 20`), vida, tags (`player`, `local`, `npc`, `companion`, `hostile`, `passive`),
  pose genérica, animação, alvo, goals de IA (nome da classe, prioridade, rodando) e `extra`
  (`head_yaw`, `on_ground`, `in_water`, `held_item`, `armor`...). Para os reflexos (pacote de
  aprendizado do Minecraft no host): todo mob traz `angry` (`NeutralMob#isAngry()`, enderman
  `isCreepy()` ou, para os outros, ter um alvo) e o creeper traz `swelling` (`getSwellDir() > 0` ou
  `isIgnited()`: chiando/aceso). Só o companheiro traz também os arredores (`Surroundings`, varredura
  pequena de blocos): `in_lava`, `water_near` + `water_pos` (água mais perto a até 8 blocos, de 3 abaixo
  a 1 acima dos pés), `lava_near` (até 3 blocos) e `drop_near` (buraco de 4+ blocos a 1–2 blocos).
- `SnapshotBuilder` — rastreia jogadores, entidades vivas a até 64 m de algum jogador e todos os
  companheiros; manda só entidades novas/alteradas (estado completo), `removed`, o mundo quando muda
  (clima, dimensões, salto de hora > 1 s, ou a cada 20 ticks) e os eventos do tick. Snapshot completo
  na primeira vez e depois de `ResyncRequest`. Deriva `entity.spawned`, `entity.removed` e
  `entity.goal_changed`.
- Eventos via mixins: `entity.died` (`cause`, `type` do morto, `killer_type`), `entity.damaged`
  (`amount`, `cause` = id do tipo de dano, `health`, `health_lost`, `type` do atingido,
  `attacker_type`, `direct`/`direct_type`), `entity.target_changed` (`type` do mob, `target_type`,
  `previous`), `player.chat`. Os tipos servem aos filtros por categoria dos impactos dos reflexos.

### Protocolo 1.8: primitivas (o jogo só traduz)

O mod virou API: lê estado, aplica comandos e emite eventos; **decidir** (onde cavar, formato do túnel, que blocos
servem, o caminho) é do host C#. Esta seção vale por cima do que as seções abaixo ainda descrevem de `mine`,
`explore`, `obtain`, `staircase`, `scan` e da construção de caminho.

- **`World.GetBlocks`** (op `get_blocks`, payload `blocks`, capacidade `world.blocks`; `server/BlockReader`): região
  inclusiva (cada eixo arredondado para baixo, min/max podem vir trocados), até 32768 células (senão
  INVALID_ARGUMENT). `palette[0]` = `minecraft:air` (todo ar, inclusive o de caverna); `""` = chunk não carregado ou
  fora da altura do mundo; `cells[x + size_x*(z + size_z*y)]`. Com `include_info`, um `BlockInfo` por entrada da
  paleta: `solid` (colisão de bloco cheio), `passable`, `liquid`, `dangerous` (lava, fogo, fogueira, cacto, magma,
  arbusto de frutas, neve fofa, rosa do wither, espeleotema), `falls` (`FallingBlock`), `replaceable`, `hardness`,
  `tool` (tags `mineable/*`; `shears`/`sword` para teia e afins), `tier` (`needs_diamond_tool` 4, `needs_iron_tool` 3,
  `needs_stone_tool` 2, exige ferramenta 1, senão 0), `drop` (o item mais comum da tabela de saque com a ferramenta do
  tipo e nível certos: pedra → `minecraft:cobblestone`, minério de ferro → `minecraft:raw_iron`) e `tags`. Mundo vazio
  = o do jogador que pediu (relé) ou o do principal. No relé é leitura (como `get_world`).
- **Companheiro `break_block`** (capacidade `companion.dig`, `CompanionBreakTask`): quebra UM bloco como um jogador
  (ferramenta do tipo, tempo de quebra, rachaduras, durabilidade, drops; `collect` recolhe). Não anda: além de 5 m
  (olhos → centro do bloco) termina com `too_far`. Ar na posição → NOT_FOUND na hora. Fim: `block`, `position`
  (canto do bloco), `drop` ("id xN"), `collected`, `tool`; falhas `no_block`, `too_far`, `missing_tool` (+`needed`),
  `protected` (+`protection`: regra de quebra, permissões do dono, block entity), `unbreakable`, `unsafe`
  (+`danger`), `inventory_full`, `timeout`, `interrupted`. No relé exige `companion.mine` (como place/craft).
- **Companheiro `walk`** (`companion.control`, `CompanionWalkTask`): segue os pontos sem pathfinding
  (`MoveControl`/`JumpControl`, nado pelo `FloatGoal`), com as regras do walk do cliente: ponto a 0,5 m (último:
  `arrive_m`, 0 = 0,5), pulo de degrau, `unsafe` (lava/fogo/dano/queda > 3 à frente por 0,5 s), `stuck` (~3 s sem
  avançar), `timeout` (2 s por ponto + 10 s). `companion.task_progress` por ponto ("ponto", "i/n"); fim com
  `position`, `reached`, `points`.
- **`place.face`**: encosta na face pedida do bloco de apoio (`posição - face`; sem apoio → `no_support`); vazio = a
  melhor (chão, paredes, teto). Face inválida → INVALID_ARGUMENT.
- **`follow`**: só a navegação do jogo (sem construir nem cavar); corre quando fica a mais de 8 blocos
  do alvo e, além de `max(64, max_distance_m)`, teleporta para perto dele na hora.
- **Aposentado** (código removido): `mine`, `explore`, `obtain`, `staircase` do companheiro (UNSUPPORTED,
  capacidades `companion.mine`/`companion.explore` não são mais declaradas), `player_task` `scan` (UNSUPPORTED) e
  `allow_build`/`allow_dig` do `path` (ignorados: sem caminho a pé, `reachable = false`).

### Protocolo 1.9: companheira humana e Skyrim (CONTRACTS.md §22)

O Minecraft implementa a parte da §22 que faz sentido nos dois jogos; só executa, sem decidir.

- **`wait`** (`CompanionController.waitHere`, ação principal `WAIT`): parado no ponto (`position` opcional; volta se
  empurrado a mais de 1,5 m) ou, com `sandbox`, um passeio curto a cada 4–8 s para um ponto em pé a até `radius_m`
  (0 = 6 m, `Capabilities.COMPANION_WAIT_RADIUS`). Resposta imediata (`mode`, `position`, `radius_m`).
- **`interact`** (`CompanionInteractTask`, capacidade `companion.interact`): alvo resolvido no comando
  (`CompanionTaskCommands.interact`: `entity_id` → `position` → o mais perto à frente, 4 m); recusa na hora com
  `accepted = false` + `action_finished` (não interrompe a ação atual). A tarefa anda (`createPath` com precisão 1;
  5 falhas = `unreachable`) até 3 m e usa: `DoorBlock.setOpen`, alçapão/portão pelo `OPEN` (portão vira para longe
  dela, como no vanilla), `LeverBlock.pull`, `ButtonBlock.press`, contêiner pela tampa (`blockEvent` 1 no baú/ender/
  shulker, `BarrelBlock.OPEN`) por 30 ticks. Tipos e `state` em `server/Interactables` (comum ao `activate`).
- **`appearance`** (`companion.appearance`, `params.avatars` = `CompanionSkins.avatars()`): `setSkin`; nome
  desconhecido → INVALID_ARGUMENT com `data.reason = "unknown_avatar"`. `use_ability` → UNSUPPORTED (não declarado).
- **Regra de controle** (`CompanionControl`): o estado vem de `isPoweredOff()` (desligado/inicializando = `game`,
  `cause = "downed"`), então sobrevive a recarregar o mundo. `CompanionVitals.shutDown` emite, depois do
  `companion.shutdown`, `companion.downed` e `companion.control_released`; `finishBoot`, depois do
  `companion.rebooted`, `companion.recovered` e `companion.control_restored`. Ordens com o jogo no controle →
  `CompanionControl.unavailable` (UNAVAILABLE, `data.cause`, `data.control`, `data.powered = false`).
  `extra.control`/`extra.control_cause` no `EntityState` do companheiro (list, spawn, respostas).
- **`companion.lost`** (`CompanionLostWatch`, a cada 20 ticks no `tick` da entidade): limite
  `CompanionController.lostDistance()` (`max(64, max_distance_m)` do follow, senão 64); `far` ou `other_cell`, uma vez
  por afastamento (rearma a menos de limite − 8 m na mesma dimensão).
- **`activate` do jogador** (`features/client/autopilot/ActivateTask`, cliente): resolve o alvo no `begin` (UUID ou
  nome de jogador; `position`; `minecraft.hitResult`), confere alcance (`isWithin*InteractionRange`), à vista (clip) e
  `locked`; mira suave e, assentada, `useItemOn`/`interact` nas duas mãos como o vanilla. Termina logo depois do clique
  (tela de baú aberta não vira `screen_open`). No servidor (`PlayerTaskServer`) e no relé é UNSUPPORTED (lado cliente).
- **Relé**: `interact` com `entity_id` passa pela checagem do alvo secundário (`RelayGuard.controlCompanion`).

### Protocolo 1.10: voz da companheira (CONTRACTS.md §25)

O mod só toca o som que o host manda; não escolhe texto, voz nem volume.

- `server/relay/VoiceRelay`: ação `voice`. Confere tamanho, ritmo, duração e falas ao mesmo tempo, escolhe quem ouve (tem o mod
  com voz, enxerga a companheira, está no alcance) e repassa `McVoice`. No relé, exige o grupo `companion.voice` e só aceita a
  própria companheira. O dono do mundo integrado recebe sem handshake.
- `client/voice/VoicePlayer`: toca no OpenAL do jogo, uma fonte mono por fala na posição da entidade; `ImaAdpcm` decodifica. O
  volume é o da categoria **Voz/Fala** das opções de som. `AudioLibraryMixin` solta as fontes antes de o jogo fechar o som.
- Cliente ou servidor com mod anterior: sem voz pelo jogo e sem erro.
- **Protocolo 1.11**: `mouth` (a viseira segue o ponto do áudio que está tocando em cada cliente; sem ela, o padrão fixo),
  `emotion` (os olhos durante a fala) e `set_volume` (rampa de ~50 ms, também no que já está na fila) passam pelo relé.
- `client/voice/VoiceAcoustics`: com EFX no OpenAL, três raios até a boca a cada 100 ms abafam a voz atrás de parede, e
  três raios em volta de quem ouve escolhem o eco (aberto, sala, caverna, salão). Sem EFX, a parede só
  abaixa o volume (até 0,45) e não há eco.

### Companheiro (`features/companion/`)

`modbridge:companion` ("player 2": `CompanionEntity` + `CompanionController`, IA vanilla vazia). Ações de
`control_companion`: principais e exclusivas (`move_to`, `follow`, `attack`, `pick_up`, `give`, `mine` e, no
protocolo 1.6, `craft`, `place`, `explore`, `obtain`, `staircase`; uma nova interrompe a anterior com
`companion.action_finished` reason `interrupted`) e instantâneas (`say`, `look_at`, `play_animation`, `equip`,
`rename`, `expression`, `stop`). `stop` encerra a ação com reason `stopped` (a `mine` e as da 1.6, com
`interrupted`). Capacidades (lado servidor): `companion.spawn`, `companion.control`, `companion.inventory`
(protocolo 1.4: `get_companion_inventory` e a ação `equip`; `params.backpack_size = 36`), `companion.mine`
(protocolo 1.4: a ação `mine`; `params.default_radius_m = 12`, `max_radius_m = 64`, `categories`),
`companion.craft` (1.6: `craft` e `place`; `params.table_radius_m = 4`, `max_count = 64`) e `companion.explore`
(1.6: `explore`, `obtain`, `staircase`; `params.max_distance_m = 64`, `shapes`, `max_stairs_depth = 48`,
`max_tool = stone_pickaxe`).

**Itens (protocolo 1.4).** Ele carrega mão principal, mão secundária, armadura (cabeça, peito, pernas, pés)
e uma mochila de 36 slots (o dono abre agachado + clique com a mão vazia); tudo persiste no save (o equipamento pelo vanilla, a mochila em
`ModBridgeBackpack`, o último item coletado em `ModBridgeLastItem`) e cai no chão quando ele morre ou é
removido. A armadura vestida protege (atributos vanilla), mas o modelo ainda não desenha armadura (só os
itens das mãos).

- Ao receber ou coletar um item ele **equipa sozinho**: arma corpo a corpo (`kinds` `melee` de `ItemKinds`:
  espada, machado, lança, maça, tridente) com mais dano que a da mão (soma dos modificadores
  `ATTACK_DAMAGE` do item) → mão principal; armadura com mais defesa que a vestida (`ARMOR`, desempate por
  `ARMOR_TOUGHNESS`) → corpo; escudo → mão secundária, se vazia; o resto → mochila. O que sai do slot vai
  para a mochila. Uma maçã nunca tira a espada da mão.
- `attack` equipa antes a melhor arma que ele carrega.
- `give` sem `item` entrega o último item coletado/recebido que ele ainda carrega (senão o da mão
  principal); a resposta traz `data.item`. A retirada procura primeiro na mochila, depois nas mãos e na
  armadura; um slot que esvazia é reequipado com o melhor da mochila.
- **Passar um item a ele**: agachado + clique direito com um item na mão → a pilha inteira vai para ele (no
  criativo, uma cópia: o jogador não perde nada); item **jogado (Q)** por qualquer jogador a até 3 m dele,
  depois do atraso de coleta, quando ele está parado ou seguindo → ele pega. Os dois emitem
  `companion.item_received`. Agachado com a mão vazia, o dono abre a mochila (sem evento); de outro jogador, e o clique normal, emitem
  `companion.interact` como antes (agachado com um item que não coube: `companion.interact` com
  `inventory_full = true`). Ele nunca pega sozinho o que ele mesmo soltou ou entregou (o item que não coube
  no inventário do dono cai com o companheiro como "quem jogou").

**`equip`** (`CompanionEquip`): `item` vazio + `slot` `auto` (ou vazio) → o melhor que carrega em todos os
slots; `item` vazio + um slot → o melhor para aquele slot; `item` + `auto` → o slot natural (armadura no
corpo, escudo na secundária, o resto na mão principal); `item` + um slot (`main`, `off`, `head`, `chest`,
`legs`, `feet`) → aquele slot (nas mãos qualquer item; no corpo só o que é equipável ali). O que estava no
slot vai para onde o item estava. Resposta OK com `data.slot`, `data.item` e `data.changed` (lista
`"slot=item"`); item que ele não carrega → `NOT_FOUND`; slot desconhecido ou incompatível →
`INVALID_ARGUMENT`; sem espaço na mochila para o item trocado → `UNAVAILABLE`.

**`get_companion_inventory`** → payload `inventory` (`InventoryState`, o mesmo formato do `get_inventory` do
jogador): `player` = o companheiro, `hotbar` vazio, `main_hand` e `off_hand` (slot -1), `armor` (só a
vestida, slot -1, `extra.equipment_slot`), `backpack` (índices 0-7, só os ocupados), `max_food` 0; `extra`:
`backpack_size`, `last_collected`, `action`. Os itens têm `kinds`, durabilidade e extras de `ItemKinds`.

**`follow`** (`CompanionFollow { target_id, min_distance_m, max_distance_m, speed }`; `CompanionController` +
`CompanionPathBuilder`): segue o alvo (vazio = o dono). Para ao chegar a `min_distance_m` (padrão 4,5 m) e, parado,
só volta a andar quando o alvo passa de min + 2,5 m (fica a ~4,5–7 m, sem colar e sem recalcular a cada passo). É
**relutante em teleportar**: prefere andar, procurar outro caminho e, só sem nenhum, construir. A ordem:

1. **Andar**: o caminho do jogo até o alvo, recalculado a cada 10 ticks; longe (mais de 36 blocos), por trechos de
   ~29 blocos com waypoint (como o `CompanionWalker`).
2. **Caminhos alternativos**, quando o caminho é nulo, não chega, ou "chega" mas ele não sai do lugar por 5 s (até
   2 rodadas a cada progresso): trechos mais curtos e desvios com waypoints (0°, ±40°, ±80°, a até 18 blocos);
   destinos vizinhos ao dono (raio 3, chão firme e seco, sem bloco de dano), os mais perto dele primeiro; e o
   próprio alvo **aceitando nadar** (a água custa 8 em vez dos 24 de sempre; lava, fogo e blocos de dano continuam
   proibidos). Nenhuma chega: vai o mais perto que dá. Se, parado ali, já está a até min + 2,5 m (o dono num telhado,
   numa ilhota), espera onde está.
3. **Construir o caminho**, só quando as alternativas falharam e ele está parado sem progresso há ~3 s, com blocos
   baratos da mochila na ordem da torre (terra, pedregulho, pedregulho de ardósia, andesito, diorito, granito,
   netherrack e, por fim, tábuas), colocados como um dispensador (`CompanionWork.placeBlock`). Na direção do dono
   (o eixo principal; o outro também, se o dono estiver na diagonal):
   - **vão ou buraco** (2+ blocos de fundo) à frente → **ponte**: bloco no chão à frente, anda para cima, repete em
     linha reta até acabar o vão; com o dono 2+ blocos mais baixo do outro lado, os blocos descem um por vez;
   - **água** à frente → **ponte em linha reta** sobre a água (só depois de tentar nadar);
   - **parede de 1 bloco** → pula (cava antes o bloco acima da cabeça, se for preciso e puder);
   - **parede mais alta** (até 7 blocos) de terreno natural → **torre encostada nela** (pula e põe um bloco embaixo de
     si, até a parede ficar com 1 bloco) e pula; mais alta, ou sem blocos → **cava degraus no barranco** (tira os dois
     blocos acima do degrau e o de cima da cabeça);
   - **dono no alto e inacessível**, quase em cima (2+ blocos acima, até 2,5 m na horizontal, em pé) → **torre
     embaixo de si** até a altura dele;
   - teto baixo à frente (passagem de 1 bloco) → cava o bloco da cabeça.

   Limites: até **24 blocos colocados** (e 24 cavados) por travessia — zera quando ele chega perto do alvo, teleporta
   ou anda 20 s sem construir; sem nada a fazer, tenta de novo a cada 5 s. Ele **não desfaz** as pontes, torres e
   degraus (servem de caminho de volta). Sem blocos baratos quando precisava, avisa (`step` `sem_blocos`, no máximo a
   cada 30 s) e segue tentando o resto; longe, acaba teleportando.
4. **Teleporte** (o de sempre, `teleportNear`: ao lado do alvo, chão firme, sem fluido), só a **mais de 64 blocos**
   do alvo (ou do `max_distance_m` do pedido, se maior; abaixo de 64 vira 64 — os scripts já mandam 64) **e** "sem
   caminho" há **~10 s**: o caminho direto não chega, ele não se aproximou nem 1 bloco, e já passou pelas
   alternativas e pela construção (sem nada aplicável, sem blocos, no limite ou falhando); 30 s sem progresso nenhum
   também valem. A até 64 blocos ele nunca teleporta: fica tentando. O padrão de `max_distance_m` (pedido sem valor,
   spawn com `follow`, religar) também é 64.

Seguranças da construção: nunca coloca bloco onde há entidade (viva, barco, carrinho), em lava ou encostado nela, nem
onde ficaria em pé ao lado de lava ou fogo; nunca cava no nível dos pés ou abaixo (não abre buraco para baixo); só
cava terra, areia, cascalho, argila e pedra comum (dureza até 3) que a regra de quebra deixa
(`CompanionWork.canBreak`: nada do jogador, de construção, de zona protegida ou colado numa construção), sem lava
encostada nem água por cima/dos lados e sem areia/cascalho em cima; não escala cerca, muro, construção nem parede que o
jogador pôs; não constrói nadando, no ar, nem com o dono voando ou planando. Colocar e cavar respeitam as permissões
do dono no mundo, as mesmas do `mine`/`place` (`CompanionWork.allowed`: `mayInteract`, `blockActionRestricted`, borda
do mundo, altura). No relé, o `follow` exige só a permissão `companion` (não a `companion.mine` das ações que mexem no
terreno). Os blocos colocados ficam "dele" na regra de quebra só até a próxima ação.

Andamento pelo evento `companion.task_progress` (source = o companheiro; `action` = `follow`; `detail` em português):
`step` `construindo_caminho` no começo de cada tipo de construção da travessia (ponte, ponte sobre a água, descida,
torre, parede, degraus cavados), `sem_blocos` e `teleporte` (com a distância). O `follow` não emite
`companion.action_finished` ao teleportar nem ao construir: continua até `stop`, outra ação ou `target_lost`.

**`mine`** (`CompanionMine`, `CompanionMining`): `target` = ID de bloco (`minecraft:iron_ore` ou `iron_ore`),
tag (`#minecraft:iron_ores`) ou categoria — `ore` (tag `minecraft:ores` + detritos ancestrais), `stone`
(`base_stone_overworld` + `base_stone_nether`), `wood` (`logs`), `dirt` (`substrate_overworld` + `dirt`),
`sand`, `gravel`, `any` (qualquer bloco cheio) —; aceita também `iron`, `coal`, `copper`, `gold`,
`diamond`, `emerald`, `lapis`, `redstone`, `quartz`, `netherite` e os nomes em português (`minerio`,
`pedra`, `madeira`, `terra`, `areia`, `cascalho`, `ferro`, `carvao`, `cobre`, `ouro`, `diamante`...). Alvo
desconhecido → `INVALID_ARGUMENT`. `count` 0 = 1 (máximo 256); `radius_m` 0 = 12 m (máximo 64, a visão), em
volta de onde ele está ao receber a ordem.

- **Visão até 64 blocos, a frente primeiro, sem pesar.** A varredura é progressiva, em anéis de 16 blocos
  (16 → 32 → 48 → 64, até o `radius_m`; casca esférica entre um raio e o seguinte), espalhada por vários ticks
  com um orçamento de ~12 mil leituras de bloco por tick. Seções de 16³ só de ar (`LevelChunkSection#hasOnlyAir`)
  ou sem o alvo na paleta (`LevelChunkSection#maybeHas`) são puladas inteiras; chunk não carregado não é visto.
  Dentro de cada anel, o setor da frente vem primeiro: até 60° para cada lado de onde o dono está olhando (se
  estiver a até 16 blocos dele; senão, de onde o próprio companheiro olha). Para no primeiro anel com
  candidatos; quando eles acabam (minerados ou inalcançáveis), olha o anel seguinte; olhou tudo e algo mudou
  desde então (quebrou blocos) → lê tudo de novo a partir do primeiro anel. Na escolha do próximo, o que já
  está ao alcance vem primeiro e o da frente tem uma vantagem pequena (4 blocos de distância).
- Só blocos **expostos**: alguma face encostada em ar ou em algo sem colisão (no primeiro anel) ou em ar (nos
  anéis maiores). Pula bedrock e outros inquebráveis, blocos com block entity (baús, fornalhas...), blocos
  encostados em lava, o bloco em que ele ou o dono está pisando e o que o dono não poderia quebrar
  (`ServerLevel#mayInteract`: proteção do spawn e borda do mundo; modo aventura/espectador do dono,
  `Player#blockActionRestricted`). Não cava túneis até um bloco escondido (os vizinhos que ficam expostos
  depois de uma quebra viram candidatos).
- **Mundo de agora.** Tudo o que ele decide sai do mundo lido no momento; nada do terreno fica guardado entre
  ações (o cache de seções vale só durante uma leitura). Antes de ir e a cada passo da aproximação o alvo é
  conferido: se sumiu (alguém minerou, a árvore caiu), segue para o próximo na hora.
- **Alcançar**: anda até um ponto de onde o bloco fica ao alcance (4,5 m do olho ao centro do bloco, com linha
  de visão): longe (mais de 24 blocos na horizontal), por trechos (`CompanionWalker`) até ficar a 16; perto,
  `PathNavigation#createPath(BlockPos, 3/2/3)`; alvo alto (3+ blocos acima do chão embaixo dele), até o chão
  embaixo do alvo (a coluna dele ou uma vizinha; não em cima de folhas). Se o caminho termina sem chegar mais
  perto, o bloco fica inalcançável na hora (sem esperar os 20 s); sem caminho em 3 tentativas ou em 20 s
  também.
- **Bloco no caminho** (ao alcance, mas sem linha de visão): folha ou planta mole sai na hora (como antes);
  bloco sólido — com ele parado — é quebrado no fluxo normal da quebra, marcado como "desobstruindo"
  (`CompanionDigger`: tempo do jogador, ferramenta do tipo, rachaduras), só se for seguro: permitido ao dono,
  sem lava encostada nem água por cima ou dos lados (`safeToBreak` estrito), ninguém pisando nele nem nos 2
  blocos acima (não cava para cima de onde há gente) e saindo em até 5 s (pedra sem picareta, obsidiana: não);
  até 4 por alvo. Não conta em `mined`; os drops vêm junto para a mochila (`cleared_items`) e depois o alvo
  volta a ser o atual.
- **Bloco no alto — torre**: alvo acima do alcance com ele embaixo (até 2 blocos na horizontal), no chão e fora
  d'água: pula (`LivingEntity#jumpFromGround`, subindo reto) e, já acima do bloco onde estava, põe ali um bloco
  barato da mochila como um dispensador (`BlockItem#place` + `DirectionalPlaceContext`, sem jogador; terra,
  pedregulho, pedregulho de ardósia, andesito, diorito, granito, netherrack, tábuas — nessa ordem). Repete até
  alcançar, no máximo 6 blocos, e só com 2 blocos de ar acima da cabeça (folha em cima da cabeça ele tira; teto
  sólido → segue o caminho normal). Sem bloco barato, ou alto demais mesmo com 6, desiste daquele alvo. Ao
  terminar lá em cima (o próximo alvo não se pega de cima, ou acabou), **desce quebrando a torre** de cima para
  baixo (o bloco embaixo dos pés) e recolhe os blocos; empurrado para fora dela, alguém em cima ou 30 s sem
  conseguir, desiste e segue (o resto fica). O fim da ação espera a descida.
- **Ferramenta pelo tipo do bloco** (`CompanionWork#chooseTool`, também na escada, na mesa e no
  "desobstruindo"): pelas tags do jogo (`data/minecraft/tags/block/mineable/*.json`) — `mineable/axe` → machado,
  `mineable/pickaxe` → picareta, `mineable/shovel` → pá, `mineable/hoe` → enxada (folhas, feno, esponja,
  sculk...); folhas (e teia, lã, cipó) também aceitam tesoura, a melhor para elas. Entre as do tipo certo, a
  mais rápida (`ItemStack#getDestroySpeed`), desempate pela que tem mais durabilidade sobrando; nunca uma
  ferramenta com ~5% ou menos de durabilidade (não usa até quebrar: prefere outra, senão a mão). Arma
  (espada, tridente, maça, lança) nunca serve para quebrar bloco. A ferramenta escolhida vai para a mão
  principal (trocando com a mochila). Bloco sem tipo, ou sem a ferramenta do tipo: **mão vazia** — o que
  estiver na mão (arma, bloco, tocha, comida, ferramenta do tipo errado) vai para a mochila; mochila cheia →
  troca com um entulho da mochila (terra, cascalho, pedras decorativas; depois pedregulho), que fica na mão;
  sem como, segue com o item na mão, mas na velocidade da mão e sem gastar a durabilidade dele. Os drops são
  sempre recolhidos, qualquer que seja o item na mão. No fim (do `mine`, do `obtain`, da escada, do `craft`)
  ele volta à melhor arma que carrega (`CompanionEntity#restoreWeapon`); sem arma, ao que segurava antes do
  trabalho; e um `attack` no meio põe a arma na mão (`equipBestWeapon`).
- **Regra de ferramenta do jogador**: se o bloco exige a ferramenta certa
  (`BlockState#requiresCorrectToolForDrops`) e nada que ele carrega serve (`ItemStack#isCorrectToolForDrops`),
  ele não minera esse bloco; se só sobrarem blocos assim, termina com `missing_tool` + `needed` (a ferramenta
  mais simples que serviria, ex. `stone_pickaxe`), `needed_item` (`minecraft:stone_pickaxe`) e `block`.
- **Tempo de quebra do jogador**: progresso por tick = velocidade (da ferramenta, + `MINING_EFFICIENCY` da
  eficiência; × `BLOCK_BREAK_SPEED`; × `SUBMERGED_MINING_SPEED` com o olho na água; ÷ 5 fora do chão) /
  dureza / 30 (ferramenta certa ou bloco que não exige) ou / 100; sem efeitos de poção. Rachaduras com
  `Level#destroyBlockProgress` e o braço com a animação `attack`. Quebra com
  `Level#destroyBlock(pos, false, companheiro)` + `Block#dropResources(..., companheiro, ferramenta)`
  (fortuna e toque de seda valem; minérios soltam experiência) e gasta a durabilidade
  (`Tool#damagePerBlock`, `ItemStack#hurtAndBreak`). Recolhe para a mochila os itens recém-caídos (sem
  "quem jogou", com menos de 5 s) a até 3 m do bloco.
- Fim: `companion.action_finished` com `action = "mine"`, `success` (true só se quebrou os `count`),
  `target`, `mined` (blocos quebrados), `items` (o que recolheu, lista de texto `"minecraft:raw_iron x3"`,
  como o `extra.inventory` do `EntityState`), `unreachable`/`not_allowed` (quando > 0), `cleared` +
  `cleared_items` (blocos tirados do caminho e o que deram, quando houve), `tower_blocks` (blocos postos em
  torres, quando houve) e `reason` na falha:
  `no_block_in_radius`, `missing_tool` (+ `needed`, `needed_item`, `block`), `inventory_full` (o que não
  coube fica no chão), `timeout` (30 s + 20 s por bloco, máximo 1 h), `interrupted` (outra ação principal
  ou `stop`), `not_allowed` (todos os candidatos estavam protegidos para o dono) e `protected` (só sobrou
  bloco do jogador, de construção ou em zona protegida; + `protected_blocks`, `protection`; ver
  [O que o parceiro pode quebrar](#companheiro-featurescompanion)).
- Pelo relé multiplayer, `mine` exige também o grupo `companion.mine` (ver [Multiplayer](#multiplayer)). No
  singleplayer/LAN (o dono do mundo integrado) e pelo link servidor do dedicado é sempre permitido (vale só a
  proteção do dono acima).

**`rename`** (protocolo 1.5, `CompanionRename`): troca o nome exibido em cima dele, na hora, sem mexer na ação
em andamento. O nome é aparado (espaços nas pontas) e tem no máximo 32 caracteres (mais → `INVALID_ARGUMENT`);
`setCustomName(Component.literal(nome))` + `setCustomNameVisible(!vazio)` — vazio tira o nome visível. O
nome persiste no save (`CustomName` vanilla) e o `EntityState.name` (resposta, `list_companions`, snapshots)
passa a mostrar o novo. Resposta OK com `data.name` (o nome aplicado); não gera `companion.action_finished`.
Capacidade `companion.control`; pelo relé, a mesma regra das outras ações (o próprio companheiro: grupo
`companion`; o alheio: `npc.any`).

**Parceiro autônomo** (protocolo 1.6; `CompanionTask` e as tarefas `CompanionCraftTask`, `CompanionPlaceTask`,
`CompanionExploreTask`, `CompanionObtainTask`, `CompanionStaircaseTask`, com `CompanionCrafting` (receitas),
`CompanionTerrain` (varredura do terreno), `CompanionDigger` (quebrar um bloco), `CompanionWalker` (andar longe),
`CompanionWork`/`CompanionTargets` (utilidades) e `CompanionTaskCommands` (pedido)). Todas são ações principais,
respondem na hora (`accepted`) e terminam com `companion.action_finished` (`action` = `craft`, `place`, `explore`,
`obtain` ou `staircase`). O andamento das longas chega pelo evento **`companion.task_progress`** (source = o
companheiro; data `action`, `step`, `detail` em português, `progress` 0..1 quando há), emitido a cada mudança de
etapa: `madeira`, `mesa`, `picareta_madeira`, `pedra`, `picareta_pedra`, `tochas`, `explorando`, `caverna`,
`ravina`, `montanha`, `a_caminho` (indo até um alvo à vista na superfície), `escada`, `minerando`, `voltando`,
`pausa_distancia` (e, no `craft`, `preparando` e `fabricando`). Os blocos quebrados seguem as regras do `mine`
(tempo do jogador, ferramenta pelo tipo do bloco, drops, rachaduras, proteção do dono
`mayInteract`/`blockActionRestricted`, bloco em que alguém pisa).

- **Segurança** (explore, obtain, staircase): nunca além de 64 blocos do dono — se o dono se afasta mais que
  isso, ele pausa (`step` `pausa_distancia`), vai até o dono (a até 8 blocos) e retoma (o explore/obtain olham o
  terreno de novo em volta do dono; a escada para com `owner_too_far` se ficou longe dele); com vida < 40% volta
  para perto do dono e termina com `low_health`; mochila cheia: larga entulho (terra, cascalho, granito,
  diorito, andesito, tufo... e pedregulho além de 16; lista em `dropped`) e, se ainda cheia, volta e termina com
  `inventory_full`. Não quebra bloco com lava encostada nem com água por cima (na escada, nem dos lados); não
  anda em lava e não desce mais de 3 blocos de uma vez (o pathfinder do jogo sem alvo de ataque); a escada não
  desce para um vão (caverna embaixo do próximo degrau = para). O tempo parado/voltando não conta no timeout;
  preso na volta (buraco, desmoronou), teleporta para perto do dono como os pets. Desligado (vida 0), a ação
  termina com `shutdown`.
- **`craft`** (`CompanionCraft { item, count }`, capacidade `companion.craft`): fabrica `count` (0 = 1, máximo
  64) unidades do item pelas receitas de bancada do jogo (`RecipeManager`, `ShapedRecipe`/`ShapelessRecipe`,
  `CraftingInput` + `matches`/`assemble`/`getRemainingItems`) com o que carrega (mochila e mãos), fabricando
  antes os intermediários (tábuas ← troncos, gravetos ← tábuas; até 4 níveis; compactar/descompactar —
  barra ↔ bloco — só vale como o próprio pedido). Receita 3x3 (largura/altura 3 ou mais de 4 ingredientes)
  usa uma mesa de trabalho a até 4 blocos (anda até alcançá-la); sem mesa por perto, coloca a que carrega (ou
  fabrica uma, se der) ao lado dele e a **recolhe** no fim (quebrando, como o jogador). Item sem receita →
  `INVALID_ARGUMENT`. Fim: `item`, `count`, `crafted` (`"minecraft:torch x4"`), `intermediate` (lista),
  `table` (`near` | `placed` | `temporary` | `none`); falha `missing_materials` + `missing` (lista `"id xN"` do que
  falta, já descontando o que dá para fabricar), `unreachable`, `no_space_for_table`, `cannot_place_table`,
  `timeout` (40 s + 2 s por unidade, máximo 5 min), `interrupted`.
- **`place`** (`CompanionPlace { block, position, pick_up_after }`, capacidade `companion.craft`): coloca um
  bloco que carrega (item de bloco; não carrega → `INVALID_ARGUMENT`). Sem `position`: à frente dele no chão
  (senão dos lados/atrás, a 1–2 blocos). Com `position`: anda até alcançá-la (4,5 m). Coloca como um dispensador
  (`BlockItem#place` + `DirectionalPlaceContext`, sem jogador: orientação do jogo, tochas no chão ou na parede).
  `pick_up_after`: o bloco fica temporário — o próximo `craft` que usar essa mesa a recolhe no fim; senão ele o
  recolhe quando se afasta mais de 5 blocos (ainda a até 8) ou depois de 1 min parado/seguindo. Fim: `block`,
  `position`, `placed`, `pick_up_after`; falha `no_space`, `occupied`, `cannot_place`, `unreachable`,
  `not_allowed`, `invalid_position`.
- **`explore`** (`CompanionExplore { target, max_distance_m }`, capacidade `companion.explore`), o "procurar em
  volta": `target` = o que o `mine` aceita (ID, `#tag`, categoria: `iron`, `ore`, `wood`, `stone`...), um item de
  drop (`raw_iron` → ferro, `cobblestone`) ou uma forma (`cave`/`caverna`, `ravine`/`ravina`,
  `mountain`/`montanha`/`paredão`); vazio = `ore`. Varre, a partir do DONO e no raio (`max_distance_m`, 0 = 64,
  máximo 64), o mapa de alturas (`Heightmap MOTION_BLOCKING_NO_LEAVES`, de 2 em 2 blocos, em pedaços por tick;
  as colunas da mais perto para a mais longe, em faixas de 16 blocos, e em cada faixa a frente do dono — até 60°
  para cada lado de onde ele olha — primeiro): **ravinas** (vale de até 16 blocos de largura e 8+ de fundo com
  paredes de pedra; relevância 1.0), **entradas de caverna** (ar no subsolo ligado à superfície por busca em
  largura, 40+ blocos de espaço; 0.9), **paredões** (subida de 7+ blocos em até 4, face de pedra; 0.6) e o alvo à
  vista no topo das colunas (`surface`, ex.: troncos; 0.5). Conta os blocos do alvo expostos em cada lugar,
  ranqueia (alvo visível + relevância + tamanho − distância, + um bônus pequeno aos lugares à frente do dono) e
  vai até o melhor alcançável (tenta 3; põe uma tocha se lá estiver escuro). **Lugares mudam**: o lugar é
  revalidado com o mundo de agora antes de sair, a cada 2 s no caminho e ao chegar (superfície: o alvo na coluna
  e vizinhas; ravina/paredão: alvo exposto na área; caverna: só entrando); se o alvo que estava à vista sumiu
  (alguém minerou, a árvore foi cortada), segue para o próximo sem perder tempo. Fim: `found` (lista de mapas
  `{kind, x, y, z, relevance, visible, distance, size}`, até 10, o melhor primeiro), `best_kind`,
  `visible_targets`, `position`, `distance`, `reached`, `visited` (lista de mapas `{kind, position, found}`: os
  lugares visitados ou revalidados; `found = false` → não havia mais o alvo lá, e os scripts podem esquecê-lo da
  memória; com alvo, um lugar sem alvo à vista conta como `false`; só forma, `true`); falha `nothing_found`
  (nenhum lugar, ou todos sem o alvo) ou `unreachable`.
- **`obtain`** (`CompanionObtain { target, count, max_distance_m, collect_extras }`, capacidade
  `companion.explore`), a ação COMPLETA: `target` = minério/bloco (como no `explore`, sem as formas) ou um item
  fabricável (`torch`, `stone_pickaxe`, `crafting_table`...; os itens de drop viram o minério); `count` 0 = 1
  (máximo 64; blocos do alvo, ou unidades do item). Planejador por metas: (1) garante a picareta que o alvo
  exige pela cadeia madeira → tábuas → mesa (coloca, usa, recolhe) → gravetos → picareta de madeira →
  pedregulho → picareta de pedra (pedra/carvão exigem madeira; ferro/cobre/lápis exigem pedra; diamante, ouro,
  esmeralda e redstone exigem ferro → falha `missing_tool` + `needed` sem tentar, pois não há fornalha);
  faltando material, busca troncos (árvores à vista; só na superfície) ou pedregulho (à vista ou cavando a
  escada); (2) com carvão, faz tochas e as põe no escuro; (3) procura o alvo: o que está à vista perto dele (o
  primeiro anel de 16 da visão do `mine`), depois os lugares do terreno com o alvo à vista (ravina > caverna >
  paredão, pelo ranking do `explore`), olhando em volta do dono em anéis de 16 em 16 (16 → 32 → 48 → 64, até
  `max_distance_m`; recomeçam do 16 quando ele volta para perto do dono) e sem voltar a um lugar já tentado
  nesta tarefa (essa lista vale só dentro da tarefa); cada lugar é revalidado antes de sair, a cada 2 s no
  caminho e ao chegar — se o alvo sumiu, o próximo, sem perder tempo; sem nada, cava a escada (até achar
  minério/caverna; 48 degraus no total, vira de direção diante de lava/água); (4) minera o alvo (alcançando como
  o `mine`: desobstruindo, torre) e, com `collect_extras`, os outros minérios por perto (carvão, cobre...); (5)
  volta para perto do dono. Tudo sai do mundo lido no momento: nada do terreno fica guardado entre tarefas.
  Fim: `target`, `count`, `mined`, `obtained` (o principal, `"minecraft:raw_iron x3"`), `obtained_items`,
  `extras` (lista), `steps` (etapas feitas, na ordem), `stairs_depth`, `dropped`, `visited` (lista de mapas
  `{kind, position, found}` dos lugares do terreno visitados ou revalidados; `found` = ele achou o alvo lá — viu
  candidatos ou minerou; `false` → não havia mais nada, e os scripts podem esquecer o lugar), `position`;
  falha `missing_tool` (+ `needed`), `missing_materials` (+ `missing`), `not_found`, `partial` (achou menos que
  `count`), `inventory_full`, `low_health`, `cannot_craft_tool`, `timeout` (12 min + 2 min por unidade,
  máximo 40 min), `interrupted`, `shutdown`. `collect_extras` é um `bool` do proto3: o SDK manda `true` por
  padrão; um pedido cru sem o campo chega como `false`.
- **`staircase`** (`CompanionStaircase { depth }`, capacidade `companion.explore`): cava uma escada para baixo
  no padrão 1x2 com degraus (por degrau: os dois blocos à frente e o de baixo; dá para voltar subindo) na
  direção em que ele olha (ou outra segura), até `depth` degraus (0 = 16, máximo 48), até expor minério ou
  abrir numa caverna, ou até 5 blocos do fundo do mundo. Exige a ferramenta certa para o que for quebrar (pedra
  sem picareta → `missing_tool`); põe tochas a cada 6 degraus no escuro (se tiver); recolhe só drops de minério
  e até 16 pedras de ferramenta (o resto fica no chão). Fim: `dug` (blocos quebrados), `depth` (degraus),
  `found` (`depth`, `ore`, `cave`, `bottom`, `bedrock`, ou o motivo da parada), `block`/`found_position`
  (minério/caverna), `position`, `direction`, `torches`, `items`; falha `lava`, `water`, `blocked`,
  `missing_tool`, `not_allowed`, `protected` (bloco protegido à frente e nenhuma direção para desviar;
  + `protected_blocks`, `protection`), `owner_too_far`, `inventory_full`, `low_health`, `timeout` (30 s + 12 s por
  degrau).
- Pelo relé multiplayer, todas exigem também o grupo `companion.mine` (mexem no terreno; chave
  `companionMine`); companheiro alheio, também `world`.

**O que o parceiro pode quebrar (blocos do jogador)** (`CompanionBreakRules`, `PlacedBlocks`, `ProtectedZones`).
Ele quebra o que existe naturalmente no mundo para chegar ao que quer. Construção de jogador, inclusive as feitas antes do
mod, é a última ideia: só para abrir passagem, quando o host não achou outro caminho e pediu `allow_building`. Mesmo assim,
nunca baú (ou outro bloco com conteúdo), cama, porta nem zona protegida (camada 3). Uma regra única (`canBreak`), com estas camadas:

1. **Bloco do jogador** (`PlacedBlocks`): todo bloco que um jogador colocou com um item fica anotado por
   dimensão e salvo com o mundo (`<dimensão>/data/modbridge/player_placed_blocks.dat`, posições agrupadas por
   bloco). A anotação inclui a outra metade de portas, camas e plantas altas. O registro sai quando o jogador
   quebra o bloco, quando algo o destrói ou, na consulta, quando a posição ficou vazia (ar, fluido, fogo).
   Outro bloco sólido no lugar continua sendo do jogador: cobre que oxidou, terra que virou grama, tronco
   descascado. O que o parceiro coloca (torre, mesa, tocha) não entra. A consulta é O(1). Só com `allow_building`.
2. **Bloco de construção**: o que não existe solto na natureza. Inclui tábuas, escadas, lajes, cercas,
   portões, portas, alçapões, vidro, tijolos, lã, tapetes, concreto, terracota tingida (a do planalto é natural),
   camas, baús, barris, fornalhas, bancadas, bigorna, tochas, lanternas, placas, trilhos, redstone, vasos,
   prateleiras e blocos de minério compactados. A lista sai das tags do jogo (`planks`, `stairs`, `slabs`, `doors`,
   `beds`, `wool`, `concrete`...), completada por ids e pedaços de nome (`brick`, `polished_`, `glass`...). Só
   com `allow_building`, também nas construções geradas (vila, mina abandonada). A exceção é o
   que ele mesmo colocou na ação atual (torre, mesa de trabalho).
3. **Zona protegida**: a até 12 blocos da cama, âncora ou ponto de renascimento pessoal do dono, e as zonas do
   host (`ProtectedZones.add/remove/list`, por dimensão, salvas em `protected_zones.dat`). Ainda não há comando de
   protocolo para as zonas.
4. **Bloco natural colado numa construção**: tronco, pedra, terra etc. a até 2 blocos (cubo 5×5×5) de um bloco de
   construção ou do jogador faz parte da construção, como a parede de troncos de uma casa com porta ou o piso de
   pedra ao lado do vidro. O teste só lê as seções 16³ cuja paleta pode ter bloco de construção, sai no primeiro
   achado e guarda o resultado na ação (renovado a cada 30 s).

Na prática:
- `mine`/`obtain` ignoram o candidato protegido ("pega madeira" não pega tronco de casa), e o `obtain`/`explore`
  não escolhem como lugar a coluna cujo alvo é protegido.
- A desobstrução, as folhas no caminho e o teto da torre não abrem bloco protegido: ele tenta outro lado ou
  desiste do alvo.
- A escada muda de direção (até 3 vezes) ou para.
- O `CompanionDigger` recusa bloco protegido como última barreira.
- Quando só sobra coisa protegida, o fim vem com `reason` `protected`, `protected_blocks` (contagem) e
  `protection` (`player_placed`, `building`, `protected_zone`, `near_building`). Nas outras saídas,
  `protected_blocks` aparece quando for maior que 0.

Desempenho: nenhuma tarefa do parceiro deve passar de ~5 ms por tick. As varreduras do `mine` e do terreno
param em ~3 ms e continuam no tick seguinte, e o índice de receitas é montado em pedaços ao abrir o servidor.
O `CompanionPerf` registra no log (no máximo 1x/min por rótulo) qualquer passo acima de 20 ms, com rótulos
como `mine.scan`, `terrain.caves`, `obtain.primeiro_tick` e `plano`.

**Aparência — viseira e antena** (protocolo 1.6; `CompanionFace` no servidor, `CompanionVisorLayer` +
`CompanionFaceTextures` no cliente). A viseira é uma tela com expressões em pixel art e brilho próprio:
`neutral` (pisca), `happy`, `angry`, `resting` (um "Z" subindo), `thinking` ("…" animado), `focused` (pisca),
`surprised`, `hurt` (pisca), `sad` (lágrima), `love` (coração pulsando) e `talking` (boca mexendo); mais as
internas `booting` (barra "inicializando") e `off` (apagada).

- **Automáticas** (servidor, a cada tick): a mais recente entre as temporárias — forçada pelo script, `hurt`
  ao levar dano (0,6 s), `surprised` ao receber um item (1,5 s; minério → `love`), `love` ao curar com minério
  (2,5 s) e `talking` enquanto dura a fala de `say` (a animação `talk`) —; sem nenhuma, pela ação/estado:
  `attack` → `angry`; vida < 35% → `sad`; `mine`/`craft`/`place`/`explore`/`obtain`/`staircase`/`pick_up` →
  `focused`; nada acontecendo há 30 s (ele parado, o dono parado ou longe, sem monstro a 12 blocos, sem conversa) → `resting`; `follow`/`give` → `happy`; senão
  `neutral`.
- **`expression`** (`CompanionExpression`, capacidade `companion.control`; vale também desligado): `face` vazio
  = não muda, `auto` = volta ao automático, uma das 11 = força por `duration_ms` (0 = até `auto` ou outra);
  `antenna` vazio = não muda, `on` (ponta acesa verde-ciano: IA conectada), `blink` (piscando: IA pensando) ou
  `off` (cinza, o padrão); `skin` (cor do corpo, campo 4, novo e opcional — o protocolo continua 1.6) vazio = não
  muda, `default` = padrão ou uma de `azul`, `vermelho`, `verde`, `amarelo`, `roxo`, `laranja`, `rosa`, `grafite`
  (`CompanionSkins`). Nome desconhecido → `INVALID_ARGUMENT` (validado antes de mudar qualquer coisa). Resposta OK
  com `data.face` (a forçada ou `auto`), `data.expression` (a efetiva agora), `data.antenna`, `data.skin` e
  `data.powered`; não gera `companion.action_finished`. A antena e a cor persistem no save (`ModBridgeAntenna`,
  `ModBridgeSkin`); a expressão forçada, não.
- **Cores do corpo**: só o corpo/roupa muda (macacão, emblema do "2", calça, luvas, faixa das botas, mochila); a
  cabeça, a viseira, as expressões e a antena são iguais em todas. O `CompanionRenderer` escolhe a textura no
  `extractRenderState` (`CompanionRenderState.skinTexture`, que o `getTextureLocation(state)` devolve):
  `textures/entity/companion_<cor>.png`, ou `companion.png` (a de sempre, azul) sem cor ou com uma desconhecida. A
  camada da viseira não muda. **Resource pack**: troque `assets/modbridge/textures/entity/companion_<cor>.png` para
  personalizar cada cor (e `companion.png` para o parceiro sem cor escolhida); 64x64, o mesmo layout de UV.
- **Sincronização**: dados da entidade `DATA_FACE` (efetiva), `DATA_FACE_SINCE`/`DATA_FACE_UNTIL` (game time
  de início/fim), `DATA_ANTENNA`, `DATA_POWER`/`DATA_POWER_SINCE` e `DATA_SKIN` (a cor) — outros jogadores com o
  mod veem igual. O cliente escolhe o quadro pelo tempo de jogo (piscadas com desvio pelo id da entidade). Como
  são campos novos, o relé não manda o companheiro a clientes com mod anterior ao protocolo 1.6 nem a um mod 1.6
  de antes da cor (cairiam ao recebê-los): o cliente declara no handshake os dados que conhece
  (`McClientHello.extra["companion_data"]`, `CompanionEntity.SYNCED_DATA_VERSION`: 1 = 1.6, 2 = + cor; sem a chave
  = 1) e, se for menor que a do servidor, os companheiros ficam ocultos para ele com um aviso para atualizar.
- **Render**: camada `CompanionVisorLayer` com `RenderTypes.eyes(textura)` (emissiva, translúcida, `order(1)`,
  como os olhos da aranha) sobre o mesmo modelo; texturas 64x64 `companion_face_<quadro>.png` (só a tela do
  rosto: linha de cima e as duas de baixo na frente da cabeça, as do meio na frente do cubo `visor`) e
  `companion_antenna_on.png` (só a ponta). A textura base `companion.png` (e cada `companion_<cor>.png`) tem a
  viseira e a tela apagadas e a ponta da antena cinza: sem camada = desligado. Tudo gerado por código em
  `blockbench/tools/` (`gen_texture.py` — as 8 cores na tabela `SKINS` — e `gen_face_textures.py`; ver
  `blockbench/README.md`).
- `EntityState.extra`: `expression`, `expression_mode` (`auto` | `forced`), `antenna`, `skin` (`""` = padrão),
  `powered`, `power_state`.

**Vida — desligar em vez de morrer e cura com minérios** (protocolo 1.6; `CompanionVitals`).

- **Desligar**: um dano que zeraria a vida deixa-a em 1 e o **desliga** (sem som de morte, sem drop, sem
  `entity.died`): senta no chão com a cabeça caída, viseira e antena apagadas, fica **invulnerável**
  (`isInvulnerableTo`) e **ignorado pelos monstros** (`canBeSeenAsEnemy() = false`: `Mob#getTarget` deixa de
  devolvê-lo; os que miravam nele perdem o alvo na hora), sem IA (`isImmobile`), com mochila e equipamento.
  `control_companion` → `UNAVAILABLE` `"desligado"` (menos `expression` e `rename`); a ação principal em
  andamento termina com `reason = "shutdown"` (o controlador consulta `CompanionEntity#isPoweredOff()`, que
  vale também durante o "inicializando"). Void (`fell_out_of_world`) e `/kill` (`generic_kill`) — a tag
  `bypasses_invulnerability` — continuam matando de verdade (e soltando os itens). O estado persiste no save
  (`ModBridgePower`, `ModBridgePowerSince`, `ModBridgeWasFollowing`).
- **Recarga e religar**: sozinho recupera 50% da vida em ~3 min de jogo (a cada segundo); minérios dados curam
  na hora. Aos 50% **religa**: tela "inicializando" na viseira (2 s, a cabeça levanta), levanta e volta ao
  automático — se seguia o dono ao desligar, volta a segui-lo.
- **Cura com minérios** (fração da vida máxima; minério e lingote valem igual, blocos não contam): carvão e
  carvão vegetal 10%, cobre cru/barra 15%, redstone 20%, lápis-lazúli 20%, ferro cru/barra 30%, ouro cru/barra
  50%, esmeralda 75%, diamante 100%, netherita (barra ou sucata) 100% + Resistência I por 30 s. **Dado pelo
  jogador** (agachado + clique, ou jogado a até 3 m) com ele ferido (ou desligado) → come na hora, um a um
  enquanto estiver ferido (expressão `love`, faíscas e corações, som de recarga); o que sobrar da pilha vai
  para a mochila como um item comum (desligado, fica com o jogador/no chão); com a vida cheia → só guarda.
  **Sozinho**: ligado, com vida < 40% e fora de combate imediato (sem levar dano há 3 s, sem `attack` e sem
  monstro mirando nele a até 8 m) → come da mochila o **menor que resolva**: o conjunto de menor valor total
  que o leva de volta a 40% (três carvões antes de um diamante), um item a cada 0,5 s.
- `EntityState`: `pose = "shutdown"` e `animation = "shutdown"`/`"booting"` enquanto desligado/inicializando;
  `extra.powered` (`false` desligado ou inicializando) e `extra.power_state` (`on` | `off` | `booting`).

**Eventos** (`events.companion`): `companion.interact` (source = o jogador, target = o companheiro; `hand`,
`item`, `item_count`, `sneaking`, `inventory_full`), `companion.action_finished` (source = o companheiro;
`action`, `success`, `reason` e os dados da ação) e `companion.item_received` (protocolo 1.4; source = quem
deu, target = o companheiro; `item`, `count`, `from`, `source` = `click` | `thrown`, `slot` = `main` |
`off` | `head` | `chest` | `legs` | `feet` | `backpack`, `equipped`). Protocolo 1.6 (source = o companheiro):
`companion.healed` (`item`, `count`, `amount` = vida recuperada, `health`, `max_health`, `source` = `given` |
`backpack`, `from` = quem deu, `powered`), `companion.shutdown` (`cause` = tipo de dano, ex.
`minecraft:mob_attack`; `attacker`/`attacker_type` quando há; `health`, `max_health`, `was_following`) e
`companion.rebooted` (`health`, `max_health`, `following` = voltou a seguir o dono).

### Piloto automático (servidor) (`features/player/`)

Protocolo 1.7, capacidade `player.tasks`: o lado servidor do piloto automático do protagonista — o
`player_task` com `path`, `craft`, `smelt`, `scan` e o `stop` delas (as ações que dirigem o personagem —
`walk`, `mine_block`, `place`, `eat`, `collect` — são do cliente, `player.autopilot`, e aqui respondem
`UNSUPPORTED`). O servidor calcula e mexe no inventário; o cliente anda e mira como um jogador. Reaproveita a
lógica do parceiro pela ponte `features/companion/CompanionShared` (alvos, regra de quebra, visão em anéis,
terreno, receitas e plano), sem duplicar regras.

- **Quem é "o jogador"**: pelo relé, sempre o próprio jogador da sessão (o pedido não tem alvo: ninguém comanda
  as tarefas de outro; grupo `self`, sempre concedido); no link servidor, o jogador principal (o dono do mundo
  integrado ou o primeiro conectado), como no `teleport`.
- **Nada trava o servidor**: `path`, `scan` e o `craft` que espera o índice de receitas são consultas em pedaços
  (`PlayerTaskServerJob`) — o primeiro já no tick do comando, o resto nos ticks seguintes — dentro de ~5 ms por
  tick **somando** todas as consultas (revezando entre elas; até 4 por jogador). A resposta é **adiada**
  (`server/CommandContext`: o handler devolve `CommandContext.PENDING` e responde depois pelo `replier`, que o
  `ServerRuntime` e o relé montam) e sai quando a consulta termina, em no máximo ~1,8 s (ou o prazo do comando
  menos 0,3 s, se menor); passou disso, sai o que houver com `partial = true`. Com o integrado pausado, a consulta
  corre de uma vez (até 50 ms) e as pendentes continuam respondendo.
- **`path`** (`PlayerPathfinder`): um **mob sonda** — um parceiro (`modbridge:companion`, 0,6 × 1,8, o tamanho do
  jogador) criado e **nunca adicionado ao mundo** — dá os custos do parceiro (água 24; lava, fogo, blocos de dano
  e neve fofa proibidos; vizinhança de fogo/dano e mel caros) e o avaliador de nós do jogo (`WalkNodeEvaluator`:
  degraus, quedas, portas, nadar); a queda segura é a do jogador (3 blocos). O A* é o do `PathFinder` do jogo
  (g + h × 1,5) reescrito para continuar de onde parou. Região: a caixa jogador ↔ alvo + 16 blocos (±24 na
  vertical), só chunks já carregados; alvo a mais de 128 m → o trecho até lá (`too_far`). Limites: 30 mil nós e
  distância andada de até ~2,5× a reta. Sem chegar, devolve o caminho até o nó mais perto do alvo.
  `data`: `points` (os nós: pés, centro do bloco), `reachable`, `length` (m), `needs_build` (a pé não chega e o
  alvo está ao alcance da busca), `reason` (`""`, `no_path`, `search_limit`, `too_far`, `no_start`),
  `remaining_m`, `end`, `partial`, `nodes_visited`, `elapsed_ms`, `target`, `arrive_m` (0 = 1 m).
- **Construção/escavação sugerida** (`PlayerPathBuildSteps`, só com `allow_build`/`allow_dig` e sem caminho a pé):
  do fim do melhor trecho, coluna a coluna (4 sentidos) até o alvo, num mundo simulado: anda se dá (reto, degrau,
  queda de até 3), senão **ponte** (bloco embaixo do próximo passo, sobre vão/água), **degrau** para subir,
  **torre** (pula e põe embaixo de si, até 6), **túnel** (cava pés e cabeça) e **degrau descendo** (cava cabeça,
  pés e chão, como a escada do parceiro). Consciência igual à do parceiro: só cava o que `canBreak` deixa (nada do
  jogador, de construção, colado em construção ou em zona protegida — a cama dele inclusive), nada com block
  entity, dureza até 3, nada que solte lava/água e nada com areia/cascalho em cima; nunca põe bloco em lava nem
  pisa em perigo da sonda; permissões dele no mundo (borda, spawn, aventura). Até 64 colunas e 48 ações.
  `data` a mais: `steps` [{`action` `place`|`dig`, `kind` `bridge`|`stair_up`|`pillar`|`tunnel`|`stair_down`,
  `position` (o bloco, coordenadas inteiras), `stand` (onde ficar), `block` (o que cava)}], `build_points`,
  `build_complete`, `build_reason` (`blocked`, `protected`, `hard_block`, `fluid`, `falling_block`,
  `not_allowed`, `tower_limit`, `too_many_steps`, `unloaded`, `too_far`), `blocks_needed`, `blocks_available`
  (blocos baratos + tábuas que ele carrega) e `block` (o bloco barato sugerido, a ordem do parceiro).
- **`craft`** (`PlayerTaskServerCraft`): o plano do parceiro (intermediários — tábuas, gravetos — e o limite de
  nós/tempo do planejador) e a fabricação real **no inventário do jogador** (principal e mão secundária; a
  armadura não entra; o resultado e as sobras entram no inventário, o que não couber cai, como no jogo; conta a
  estatística de "fabricado"). Receita 3x3 exige mesa a até 4 blocos; sem ela nada é fabricado e
  `missing = ["crafting_table_nearby"]` (quem põe a mesa é o host). Índice de receitas montando → espera em
  pedaços de ~1 ms por tick. Resposta OK com `success`, `reason` (`missing_materials`, `crafting_table_nearby`,
  `craft_limit`), `item`, `count`, `crafted` e `intermediate` (`"id xN"`), `missing`, `needs_table`, `table`.
  Item desconhecido ou sem receita → `INVALID_ARGUMENT`.
- **`smelt`** (`PlayerTaskServerSmelt`, ação longa): a fornalha (ou alto-forno/defumador, se a receita for do
  tipo deles) mais perto a até 4 blocos que funde o item e não está ocupada com outra coisa. Confere tudo antes
  de mexer: o item na mochila, o combustível (carvão, carvão vegetal, tábuas, troncos — só o que o jogo aceita;
  carvão funde 8, tábua/tronco 1,5; o que já está na fornalha conta). Põe a entrada e o combustível; a fornalha
  trabalha sozinha; a cada 4 ticks a tarefa recolhe o resultado (com a experiência da fornalha, como ao tirar
  pela tela; só com o jogador a até 8 m), completa a entrada/o combustível quando vagam e avisa o andamento
  (`player.task_progress`, etapas `fundindo`, `sem_combustivel`, `longe_da_fornalha`). Sem fornalha:
  `missing = ["furnace_nearby"]`; sem o item: `["id xN"]`; sem combustível: `reason = "missing_fuel"` e
  `["minecraft:coal xN"]`; ocupada: `reason = "furnace_busy"` (nada mexido, resposta na hora, sem evento).
  Aceita, a **resposta** sai quando termina ou no prazo do comando menos 1,5 s (com `done = false`, ainda
  fundindo); o **fim** sempre chega por `player.task_finished` (`action = "smelt"`, `success`, `reason`:
  `""`, `missing_fuel`, `missing_materials`, `interrupted`, `furnace_gone`, `player_gone`, `too_far`, `timeout`,
  `stopped`). Dados: `accepted`, `done`, `item`, `output`, `count`, `crafted` (`"id xN"`), `collected`,
  `missing`, `fuel` (o que pôs), `furnace`, `furnace_block`, `cook_time_s`, `estimated_s`, `step`. Uma
  fundição por jogador.
- **`scan`** (`PlayerTaskServerScan`): a visão do parceiro a partir do jogador — alvo como no
  `mine`/`explore`/`obtain` (id, `#tag`, categoria, `cobblestone`, item de drop; vazio = `ore`) em anéis de 16
  (16 → 32 → 48 → 64, até `max_distance_m`, padrão e máximo 64), a frente (até 60° de onde ele olha) primeiro,
  parando no primeiro anel com candidatos; só blocos expostos (nos anéis de fora, ao ar), quebráveis, sem block
  entity e sem lava encostada; seções sem o alvo na paleta são puladas; só chunks carregados. Alvo protegido
  (`canBreak`) não entra (camadas baratas na varredura, a vizinhança na escolha; anel só com protegidos → o
  próximo). Com `sites` (ou alvo que é forma: `cave`/`ravine`/`mountain`), o terreno do parceiro acha também os
  lugares. `data`: `target`, `blocks` [{`position` (bloco), `block`, `distance`, `ahead`}] (até 64, do mais perto;
  a frente ganha 4 blocos), `count`, `total_found`, `ring_m`, `protected_blocks`, `protection`, `sites`
  [{`kind` `ravine`|`cave`|`mountain`|`surface`, `position` (onde ficar), `focus`, `visible` (alvos à vista),
  `distance`, `size`, `relevance`, `ahead`}], `found`, `partial`, `max_distance_m`, `elapsed_ms`.
- **`stop`**: cancela as consultas em andamento do jogador (respondem `UNAVAILABLE` "cancelled") e a fundição
  (devolve ao inventário, se perto, a entrada que não fundiu e o que saiu; o combustível fica; fim com
  `reason = "stopped"`). Responde OK com `side = "server"`, `stopped` e `cancelled` (as ações canceladas).
- **Eventos** (source = o jogador; no relé, só ele recebe): `player.task_progress` (`action`, `step`, `detail`,
  `progress` 0..1) e `player.task_finished` (`action`, `success`, `reason` e os dados da ação).

### Lado cliente (`src/client/.../client/`)

`PlayerController` aplica: `set_movement` (substitui as teclas e o vetor de movimento logo depois de
`ClientInput#tick`; `strafe` positivo = direita; `duration_ms`), `look` (rotação absoluta, delta,
olhar para posição ou entidade; pitch limitado a ±90°), `jump` (pulo de 1 tick, o vanilla decide),
`use_item` (interagir com entidade/bloco ou usar o item na mão pedida; `hold_ms` segura o botão de
usar), `attack` (alvo por id, ou o que estiver na mira como o clique esquerdo) e `chat` (texto
começando com `/` vira comando).

Inventário do protagonista (protocolo 1.3; `player.inventory` e `player.equip`, sempre locais):

- `get_inventory` → payload `inventory` (`InventoryState`): `hotbar` sempre com os 9 slots (0-8; vazio =
  `id ""`, `count 0`), `selected_slot`, `main_hand` (o slot selecionado), `off_hand` e `armor` (vestida,
  só a ocupada, com `extra.equipment_slot` = `head`/`chest`/`legs`/`feet`) com `slot = -1`, `backpack`
  (9-35, só os ocupados), `food`/`saturation` do `FoodData` com `max_food = 20`; `extra`: `creative`,
  `spectator`, `using_item`. Cada item tem `id`, `name` (nome exibido), `count`, `max_count`,
  durabilidade restante/máxima e `kinds` (`server/ItemKinds`): comida (componente `FOOD`; `extra.nutrition`
  e `extra.saturation`), `sword`/`axe`/`arrow`/ferramentas pelas tags (`ItemTags.SWORDS`, `AXES`, `SPEARS`,
  `ARROWS`, `PICKAXES`, `SHOVELS`, `HOES`), arco, besta (`extra.charged`), tridente, maça, escudo
  (`ShieldItem` ou componente `BLOCKS_ATTACKS`), `BlockItem` → `block`, poções (`extra.potion`; as de
  arremesso também `throwable`), armadura (tags de armadura ou `EQUIPPABLE` num slot de armadura com
  modelo) e arremessáveis (bola de neve, ovo, pérola, carga de vento, frasco de experiência, bola de gelo).
- `select_slot` (0-8, senão `INVALID_ARGUMENT`): igual às teclas 1 a 9 (`Inventory#setSelectedSlot`),
  avisando o servidor na hora (`MultiPlayerGameMode#ensureHasSentCarriedItem`); dados `slot`, `item`,
  `previous_slot`. Espectador → `ERROR`.
- `swap_hands`: igual à tecla F — manda `ServerboundPlayerActionPacket(SWAP_ITEM_WITH_OFFHAND)`; quem troca é
  o servidor (o cliente não prevê, como no vanilla: o inventário local muda em 1 ou 2 ticks). Dados
  `main_hand`/`off_hand` (ids previstos depois da troca) e `slot`. Espectador → `ERROR`.

`look` com **mira suave** (`AimAnimation`, contas em `AimMath`): a câmera vai até o alvo acelerando e
freando (ease-in-out cúbica), avançada a cada quadro no fim de `MouseHandler#handleAccumulatedMovement`
(depois do mouse, então o script prevalece durante o giro) e também no tick (janela minimizada); o
tempo é por relógio. `duration_ms` ausente = automático, `100 + 150 × ângulo/180` ms (ângulo =
`min(180, √(dYaw² + dPitch²))`, yaw pelo caminho mais curto; abaixo de 0,5° é instantâneo); `0` =
instantâneo; `> 0` = esse tempo, até 5000 ms. Com `position`/`entity_id` o alvo é recalculado a cada
quadro (a mira acompanha a entidade; se ela sumir, vale a última posição). A resposta só vai quando a
mira termina (`yaw`, `pitch`, `duration_ms`); um `look` novo durante o giro responde o anterior com
`replaced = true` e parte da rotação atual; sair do mundo, trocar de jogador ou parar o link responde
`UNAVAILABLE`.

### Piloto automático (cliente)

Protocolo 1.7, capacidade `player.autopilot` (`features/client/autopilot/`): as ações do `Player.Task`
(`player_task`) que **dirigem o personagem como uma pessoa** — teclas, mira suave e os cliques do próprio jogador,
nunca mexendo no mundo por fora. `path`, `craft`, `smelt` e `scan` são do lado servidor (`player.tasks`; no relé,
repassadas ao servidor); o `stop` vai aos dois. O host combina: `path` (servidor) → `walk` (cliente), `scan` →
`mine_block`, etc. Uma ação por vez; uma nova interrompe a anterior (`reason = "interrupted"`,
`interrupted_by` = a nova ação); o `stop` termina a atual com `reason = "stopped"`.

**Respostas e eventos.** `walk`, `mine_block`, `collect` e `eat` respondem na hora (`action`, `accepted`/`started` e
os dados de início) e **sempre** terminam com `player.task_finished` (source = o jogador; `action`, `success`, `reason` na
falha/interrupção, `request_id` do comando, `duration_ms` e os dados da ação). Recusada na hora (bloco protegido, fora
do alcance, tela aberta, sem comida...) → resposta OK com `accepted = started = false` e `reason`, e o `player.task_finished`
com o mesmo motivo logo depois. O andamento vai em `player.task_progress` (`action`, `step`, `detail` em pt-BR,
`progress` 0..1, `request_id`; etapas `ponto`, `mirando`, `quebrando`, `recolhendo`, `comendo`, `coletando`): na
mudança de etapa e, numa etapa longa, no máximo 1–2 por segundo. O `place` é
curto e responde **o comando no fim** (como o `look` com giro): OK com `placed`/`placed_block`, ou erro com
`data.reason`. Os eventos saem pelo link do cliente num `TickSnapshot` só com eventos (fora do relé: completo e sem
entidades; com o relé: delta sem entidades), depois das respostas do tick.

**Como dirige.** As teclas do piloto (`PilotControls`) substituem as do teclado (e as do `set_movement`) logo depois
de `ClientInput#tick`, no mesmo ponto do `set_movement`: a direção pedida é do mundo e vira frente/lado pela rotação
real do jogador naquele tick (mais de 90° fora da frente, ele vira antes de andar: não anda de costas). A mira
(`PilotAim`) usa a mesma curva do `look` suave (`AimMath`: 100–250 ms pelo ângulo, acelera e freia), acompanhando um alvo que anda; avança a cada quadro (depois do mouse e do `look`:
prevalece) e no tick. Durante uma ação a câmera e as teclas são do piloto. Ao terminar (qualquer motivo), solta
todas as teclas, o botão de usar, a quebra em andamento e a câmera.

| Ação | Como dirige | Fim |
| --- | --- | --- |
| `walk { points, arrive_m, sprint }` | Os pontos são posições dos pés (os do `path` do servidor: centros de bloco; x e z inteiros são tratados como coordenadas de bloco e vão para o centro, +0,5). Vira para o ponto atual (na altura dos olhos; pitch ±35°) e anda; um ponto intermediário conta a ~0,5 m (ou já ultrapassado na direção do próximo). Pula degrau de 1 bloco e obstáculo baixo (`horizontalCollision`), segura o pulo na água (nada) e na escada de mão (sobe), corre com `sprint` (menos nos últimos ~2 m). **Antes de cada passo** olha as colunas à frente (~0,5 m e mais longe com a velocidade; lava/fogo também ±0,3 m para os lados): nunca entra em lava, fogo, fogueira, cacto, magma, neve fofa, e nunca anda para uma queda de mais de 3 blocos (cair na água ou numa escada é seguro). Diante do perigo para e agacha (o agachar não deixa cair da beira). | Sucesso a `arrive_m` (padrão 0,5; mínimo 0,3) do último ponto. `stuck` (sem avançar ~3 s; tenta pular a 1 s e 2 s), `unsafe` + `hazard` (`lava`/`fire`/`damage`/`fall`; o perigo não saiu da frente em 0,5 s), `timeout` (10 min). Dados: `points`, `reached`, `position`, `distance` (andada), `distance_left`. Andamento: etapa `ponto`, `detail` "i/n", `point`/`points` (no máximo 2 por segundo). |
| `mine_block { position, collect }` | Escolhe a ferramenta com a regra do parceiro (`ToolChoice`): pelo tipo do bloco (tags `mineable/*`: machado, picareta, pá, enxada; tesoura nas folhas), a mais rápida, depois a com mais durabilidade; nunca arma nem ferramenta gasta (~5%); procura na barra (1–9) e, se a do tipo estiver só na mochila, traz para a barra; sem a do tipo, mão vazia (slot vazio, senão um item que não é ferramenta nem arma). Mira suave no centro da face exposta mais de frente e à vista; com a mira assentada, segura o ataque pela via do clique esquerdo (`MultiPlayerGameMode#continueDestroyBlock` + balanço do braço, como `Minecraft#continueAttack`; o `continueAttack` do vanilla fica de fora enquanto isso, para a janela sem foco não cancelar). Confere que quebrou (espera 5 ticks; se o servidor desfaz, tenta mais uma vez). Com `collect`, anda por cima dos drops a até 3,5 m (até 8 s). | Sucesso quando quebrou (e recolheu). Recusas: `protected` (bloco de construção óbvio — portas, vidro, tábuas, camas, baús, escadas, lajes, cercas, tochas... — exceto o que o próprio piloto colocou nesta sessão; a consciência de verdade é do servidor/host), `too_far` (mais de 4,5 m dos olhos ao bloco, na hora ou no meio), `obstructed` (nenhuma face à vista; `blocked_by`/`blocked_at`), `missing_tool` (`needed` = a mais simples que serve, sem namespace: `stone_pickaxe`), `no_free_hand` (a barra só tem armas), `no_block`, `not_mineable` (líquido), `unbreakable`, `restricted` (aventura/proteção), `rejected`, `timeout`. Dados: `block`, `position`, `tool`, `tool_of_kind`, `face`, `items` (o que entrou no inventário, "id xN"), `collected` (algo entrou) e `drop` (o primeiro). |
| `place { position, block, face }` | Acha o item (o pedido; vazio = o bloco na mão) e, se não estiver na barra, traz da mochila pelo clique de inventário do jogador (`ContainerInput.SWAP` no `InventoryMenu`, sem abrir a tela); seleciona; agacha (apoiar numa mesa/baú coloca em vez de abrir); mira suave na face do bloco de apoio e usa (`useItemOn`, o clique direito). `position` = onde o bloco fica; `face` = a face clicada do apoio = a direção do apoio para a posição (`up` = apoia no de baixo: chão/torre; `north` = apoia no bloco ao sul: ponte, tocha de parede); vazio = a melhor à vista e ao alcance (chão, paredes, teto). Posição = os pés do jogador (torre): mira para baixo, pula e coloca no alto do pulo. | Responde o comando: OK (`placed`, `placed_block`, `block`, `position`, `face`, `support`, `slot`) ou erro com `data.reason` (`NOT_FOUND` sem o item; `INVALID_ARGUMENT` para ocupado, sem apoio, fora do alcance ou sem vista; `ERROR` no resto): `no_item`, `unknown_item`, `not_a_block`, `occupied`, `occupied_by_player`, `no_support`, `too_far`, `obstructed`, `cannot_select`, `rejected`, `timeout` (o prazo é o do comando), `interrupted`, `stopped`, `screen_open`. |
| `eat { item }` | Seleciona a comida (o `item`, ou a melhor: mais nutrição + saturação, sem as que fazem mal nem as maçãs douradas; da mochila vai para a barra), começa a usar (`useItem`, sem clicar no bloco da mira) e segura o botão de usar até comer; depois solta e volta ao slot anterior. | Sucesso quando a pilha diminuiu. `no_food`, `not_hungry`, `cannot_eat`, `interrupted`, `timeout`. Dados: `item`, `food`, `saturation`. |
| `collect { radius_m }` | Anda até os itens no chão a até `radius_m` (padrão 8, máximo 24) de onde estava, um por vez, o mais perto primeiro, com a mesma direção/segurança do `walk`; espera o pickup em cima do item; pula o item inalcançável (travou ~3 s, perigo, parado em cima sem pegar — inventário cheio —, 12 s). | Sucesso quando não sobra item alcançável e ao menos um foi pego; `nothing_found` (nenhum item no raio), `inventory_full` ou `unreachable` (havia itens, nenhum pego), `timeout` (3 min). Dados: `found`, `collected` (itens pegos), `skipped`, `items` (o que entrou no inventário, "id xN"). |
| `stop` | Interrompe a ação atual e solta tudo, inclusive o que o `PlayerController` segurava (`set_movement`, `use_item` com `hold_ms`, o giro do `look`). No relé com `player.tasks` concedida, o pedido segue também para o servidor (que responde). | A ação atual termina com `stopped`. Resposta: `stopped` e `autopilot_action` (a ação parada, ou ""), `keys_released` (no singleplayer o bridge junta com a resposta do servidor; as chaves que já vieram de lá ficam). |

Todas terminam também com `screen_open` (tela aberta: inventário, chat, pausa — inclusive a pausa por perder o foco
no singleplayer), `died`, `player_changed` (troca de dimensão), `left_world`, `link_lost` (o bridge fora por 2 s:
ninguém acompanha) ou `error`. No espectador, as ações respondem `ERROR`. Parâmetros da capacidade:
`actions`, `reach_m = 4.5`, `max_fall_blocks = 3`, `stuck_ms = 3000`, `default_arrive_m`, raios do `collect`,
`place_faces` e `events`.

### Mixins

| Config | Classe | Alvo |
| --- | --- | --- |
| `modbridge.mixins.json` | `MinecraftServerMixin` | `MinecraftServer#runServer()V` (INVOKE `buildServerStatus`), `#processPacketsAndTick(Z)V` (TAIL), `#stopServer()V` (HEAD) |
| | `LivingEntityMixin` | `LivingEntity#die(DamageSource)V` (HEAD), `#hurtServer(ServerLevel, DamageSource, F)Z` (HEAD/RETURN) |
| | `ServerPlayerMixin` | `ServerPlayer#die(DamageSource)V` (HEAD) |
| | `MobMixin` | `Mob#setTarget(LivingEntity)V` (HEAD/TAIL) |
| | `MobAccessor` | `Mob.goalSelector`, `Mob.targetSelector` |
| | `ServerGamePacketListenerImplMixin` | `ServerGamePacketListenerImpl#broadcastChatMessage(PlayerChatMessage)V` (HEAD); `#handleCustomPayload(ServerboundCustomPayloadPacket)V` (HEAD, cancela só o payload `modbridge:link`) |
| | `CustomPacketPayloadCodecMixin` | `CustomPacketPayload$1#findCodec(Identifier)StreamCodec` (HEAD, devolve o codec de `modbridge:link`) |
| | `ChunkMapAccessor` / `TrackedEntityAccessor` | `ChunkMap.entityMap`, `ChunkMap$TrackedEntity.seenBy` (escopo de leitura do relé) |
| `modbridge.client.mixins.json` | `ClientPacketListenerMixin` | `ClientPacketListener#handleCustomPayload(CustomPacketPayload)V` (HEAD, cancela só `modbridge:link`) |
| | `MinecraftMixin` | `Minecraft#tick()V` (HEAD) |
| | `MouseHandlerMixin` | `MouseHandler#handleAccumulatedMovement()V` (TAIL, todo quadro: mira suave do `look` e do piloto automático) |
| | `AutopilotMinecraftMixin` | `Minecraft#continueAttack(Z)V` (HEAD, cancela só enquanto o `mine_block` do piloto automático segura o ataque) |
| | `MinecraftAccessor` | invoker de `Minecraft#startAttack()Z` |
| | `MultiPlayerGameModeAccessor` | invoker de `MultiPlayerGameMode#ensureHasSentCarriedItem()V` (`select_slot`/`swap_hands`) |
| | `LocalPlayerMixin` | `LocalPlayer#aiStep()V` (depois de `ClientInput#tick()V`) |
| | `ClientInputAccessor` | `ClientInput.moveVector` |
| `modbridge.features.mixins.json` | `BlockItemPlaceMixin` | `BlockItem#place(BlockPlaceContext)InteractionResult` (HEAD/RETURN; só `ServerPlayer` no servidor: blocos do jogador) |
| | `LevelBlockChangeMixin` | `Level#setBlock(BlockPos, BlockState, I, I)Z` (HEAD; anota o que a colocação do jogador trocou), `#destroyBlock(BlockPos, Z, Entity, I)Z` (RETURN; esquece o bloco) |
| | `ServerPlayerGameModeMixin` | `ServerPlayerGameMode#destroyBlock(BlockPos)Z` (RETURN; o jogador quebrou: esquece o bloco) |

Mixins pequenos, com prioridade explícita (1100), só `@Inject`/`@Accessor`/`@Invoker`.

### Pacotes

```
com.evmach.modbridge
├── ModBridgeMod              ponto de entrada "main" do Fabric (adaptador fino)
├── core/                     núcleo sem tipos do loader: identidade, Hello, capacidades, logs
├── link/                     cliente genérico do Game Link (threads, fila, reconexão)
├── relay/                    payload modbridge:link, grupos de permissão -> capacidades, utilitários
├── server/                   runtime do lado servidor, roteador, mapper, ItemKinds (itens -> InventoryItem), snapshots, eventos
│   ├── handlers/             handlers padrão (jogador, mundo, NPCs)
│   └── relay/                relé multiplayer do servidor (handshake, config, permissões, dono, escopo)
├── hooks/ServerHooks         fachada chamada pelos mixins do servidor
├── mixin/                    mixins do lado servidor
├── compat/                   integração opcional com o Fabric API (/modbridge status)
├── features/                 companheiro e percepção (parte "features", ver CONTRACTS.md §10.2)
│   └── player/               piloto automático no servidor (player.tasks: path, craft, smelt, scan, stop)
└── client/                   (source set client) ModBridgeClient, ClientRuntime, PlayerController,
                              AimAnimation/AimMath (mira suave), hooks/ClientHooks,
                              relay/ (ClientRelay, ClientSnapshotBuilder) e mixin/;
                              features/client/autopilot/ (piloto automático: Autopilot, PilotControls,
                              PilotAim, Steering, tarefas walk/mine_block/place/eat/collect)
```

### Futuro ponto de entrada `-javaagent`

O código do shim é separado do ponto de entrada do Fabric: `core`, `link`, `server`, `hooks` e
`client` (exceto `ModBridgeClient`) não usam tipos do Fabric. `ModBridgeMod`/`ModBridgeClient` só
chamam `Features.init()`/`FeaturesClient.init()`, `ModBridgeCore.init(...)` e
`ServerRuntime.registerDefaultHandlers()`; os mixins só chamam `ServerHooks`/`ClientHooks`. Um agente
Java (`-javaagent`, sem loader) poderá ser adicionado depois: ele registra um `ClassFileTransformer`
que insere as mesmas chamadas (`ServerHooks.onServerStarted/onServerTick/onServerStopping`,
`ClientHooks.onClientTick/onInputTick/onFrame/autopilotOwnsAttack`, eventos) nos mesmos métodos listados na tabela de mixins, e
chama `ModBridgeCore.init("javaagent")` no `premain`. Os acessores (`MobAccessor`,
`ClientInputAccessor`, `MinecraftAccessor`, `MultiPlayerGameModeAccessor`) precisariam de equivalentes por reflexão nesse caso.

TODO(fase-8, minecraft): ponto de entrada `-javaagent` usando os hooks acima.

## Multiplayer

Protocolo 1.1 ([CONTRACTS.md §13](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md)). O **mesmo `.jar`** serve cliente e
servidor. Num servidor com o ModBridge, cada jogador (do PC dele, com o `ModBridge.exe` dele) cria e
controla as **próprias** entidades (companheiro, NPCs), visíveis para os outros; o controle do próprio
personagem nunca é bloqueado; jogadores **sem o mod podem entrar** (o companheiro fica oculto para eles).

### Como funciona

| Cenário | Links no PC do jogador | Operações de servidor |
| --- | --- | --- |
| Singleplayer / LAN aberto por você | cliente + servidor integrado | link servidor direto (acesso total, como antes) |
| Servidor dedicado (o `ModBridge.exe` do dono) | servidor | link servidor direto (acesso total = admin) |
| Você entrou num servidor remoto **com** ModBridge (inclui convidado de LAN) | cliente | **relé**: link cliente → payload `modbridge:link` → mod do servidor (com permissões) |
| Servidor **sem** ModBridge (ou vanilla) | cliente | nenhuma (só as capacidades de cliente) |

- **Canal próprio, sem Fabric API**: custom payload `modbridge:link` cujo corpo é um protobuf
  `modbridge.v1.McRelay` ([`proto/modbridge/v1/mcrelay.proto`](https://github.com/evmach-os/modbridge/blob/main/proto/modbridge/v1/mcrelay.proto),
  só do Minecraft). O codec é registrado por mixin em `CustomPacketPayload$1#findCodec`, o que vale
  para os três codecs de custom payload (jogo/configuração clientbound e serverbound). Com o Fabric API
  presente, o registro dele é consultado antes e, como não conhece o id, cai no codec vanilla, onde o
  mixin responde — os dois convivem. Servidor sem o mod descarta o payload; cliente sem o mod nunca
  recebe nada. Limites: cliente → servidor 32 000 bytes; servidor → cliente 1 000 000 bytes (listas
  grandes são truncadas com aviso no `message`; eventos são divididos em vários pacotes).
- **Handshake**: ao entrar num mundo remoto (sem servidor integrado) o cliente manda `McClientHello`
  (protocolo, versão do mod, id numérico local de `modbridge:companion`, se quer eventos). O servidor
  responde `McServerHelloAck` (grupos concedidos, capacidades, limites, escopo de leitura, se o id do
  companheiro bate). Sem resposta em 3 tentativas (5 s cada) o cliente conclui que o servidor não tem
  o mod. O cliente então manda ao bridge um `CapabilitiesUpdate` com as capacidades de cliente **mais**
  as concedidas; ao sair do servidor, volta só às de cliente (e manda um snapshot completo vazio).
- **Comandos pelo relé**: o bridge roteia as operações de servidor com `Prefer(Server)`; sem link
  servidor, elas chegam ao link cliente, que as embrulha em `McRelayCommand` (mapa `relay_id` →
  `request_id`, com timeout). O servidor aplica no tick (via `ServerCommandRouter`, com permissões,
  dono e escopo) e responde `McRelayResult`; o cliente devolve ao bridge com o `request_id` original.
  `set_movement`, `look`, `jump`, `use_item`, `attack`, `chat`, `get_inventory`, `select_slot` e
  `swap_hands` continuam locais (nunca passam pelo relé). O handshake do relé só compara o major do
  protocolo: mods 1.2 (0.3.0), 1.3 (0.3.3), 1.4 (0.3.4), 1.5 (0.3.5) e 1.6 (0.3.6) se entendem (operações novas
  só funcionam quando os dois lados as conhecem). Exceção do 1.6: o companheiro tem dados sincronizados novos,
  então um servidor 1.6 não o manda a clientes com mod < 1.6 (fica oculto para eles, como com id diferente).
- **Snapshots no relé**: o link cliente manda `TickSnapshot` (lado `SIDE_CLIENT`) montado do
  `ClientLevel` — jogadores e entidades vivas que o cliente conhece, no mesmo formato de `EntityState`,
  com a tag `local` no próprio jogador e `own` (+ `extra.owner`) nas entidades dele (lista mandada pelo
  servidor em `McOwnedEntities`). Deriva `entity.spawned`/`entity.removed`; os demais eventos vêm do
  servidor em `McRelayEvents` (agrupados por tick, só quando o link do jogador com o bridge está
  conectado — `McClientState`).
- **Companheiro oculto para clientes sem o mod**: `CompanionEntity#broadcastToPlayer` (chamado por
  `ChunkMap$TrackedEntity#updatePlayer`, o único caminho que pareia/envia uma entidade) só deixa
  passar jogadores que completaram o handshake com o mesmo id numérico de `modbridge:companion` (e o
  dono do mundo integrado). Quando o handshake termina depois do login, o servidor reavalia o
  rastreamento do jogador (`ServerChunkCache#move`) e o companheiro aparece. Id diferente → companheiro
  oculto para aquele cliente e aviso no chat.

### Config do servidor — `config/modbridge-server.json`

Criado com os padrões na primeira vez (servidor dedicado: ao iniciar; servidor integrado/LAN: quando o
primeiro convidado faz o handshake) e **recarregado sozinho** quando muda (checagem a cada ~5 s).
Mudança de permissão (config ou op/deop, reavaliado a cada ~1 s) vira `McPermissionsChanged` →
`CapabilitiesUpdate` no bridge do jogador.

```json
{
  "formatVersion": 1,
  "policy": "owner",
  "opLevelForGlobal": 2,
  "maxCompanionsPerPlayer": 2,
  "maxNpcsPerPlayer": 10,
  "readScope": "tracked",
  "hideCompanionFromVanillaClients": true,
  "companionMine": true,
  "companionVoice": true,
  "grant": { "NomeOuUUID": ["world", "npc.any"] },
  "deny":  { "NomeOuUUID": ["companion"] }
}
```

| Campo | Significado |
| --- | --- |
| `policy` | `owner` (padrão: todos têm `self`, `companion`, `companion.mine`, `companion.voice`, `npc.own`; ops com nível ≥ `opLevelForGlobal` têm tudo), `ops-only` (todos só `self`; ops tudo), `everyone` (todos tudo) |
| `opLevelForGlobal` | nível de op (1–4, pela API de permissões do 26.x: `MinecraftServer#getProfilePermissions`) que dá todos os grupos |
| `maxCompanionsPerPlayer` / `maxNpcsPerPlayer` | limites por jogador (entidades carregadas); `-1` = sem limite; quem tem `world` não tem limite |
| `readScope` | `tracked` (padrão: leituras só do que o servidor já manda ao jogador) ou `all` |
| `hideCompanionFromVanillaClients` | `false` manda o companheiro a todos (clientes sem o mod seriam desconectados) |
| `companionMine` | protocolo 1.4: `true` (padrão) dá o grupo `companion.mine` junto com os grupos base da `policy` (o dono pode mandar o próprio companheiro minerar e, no protocolo 1.6, fabricar, colocar blocos, explorar, obter e cavar escada); `false` desliga para todos, menos quem estiver em `grant` com `companion.mine`. Por jogador: `"deny": { "Nome": ["companion.mine"] }`. Arquivo sem a chave = `true` |
| `companionVoice` | protocolo 1.10: `true` (padrão) dá o grupo `companion.voice` junto com os grupos base da `policy` (a voz do próprio companheiro toca para quem está perto); `false` cala para todos, menos quem estiver em `grant`. Por jogador: `"deny": { "Nome": ["companion.voice"] }`. Arquivo sem a chave = `true` |
| `grant` / `deny` | por nome (sem diferenciar maiúsculas) ou UUID; lista de grupos (`"*"` = todos). `self` não pode ser negado |

### Grupos de permissão → capacidades

| Grupo | Permite | Capacidades declaradas ao bridge |
| --- | --- | --- |
| (sempre) leituras | `get_players`, `list_npcs`, `get_npc`, `get_world`, `list_companions`, `get_perception` (dos próprios), eventos | `player.query`, `world.query`, `npc.query`, `npc.goals`, `perception.vision`, `perception.hearing`, `events.entity`, `events.perception`, `events.companion` |
| `self` | o próprio personagem (sempre concedido): teleportar a si mesmo, parâmetros de percepção próprios; protocolo 1.7: as tarefas do piloto automático no servidor (`player_task` `path`/`craft`/`smelt`/`scan`/`stop`), sempre do próprio jogador | `player.teleport`, `player.tasks` (sempre) |
| `companion` | criar/controlar/remover os próprios companheiros; `equip` e `get_companion_inventory` (1.4); `rename` (1.5) | `companion.spawn`, `companion.control`, `companion.inventory` |
| `companion.mine` | protocolo 1.4: ação `mine` dos próprios companheiros; protocolo 1.6: também `craft`, `place`, `explore`, `obtain` e `staircase` (mexem no terreno) (junto com `companion`; companheiro alheio exige também `npc.any` e `world`). Padrão: concedido com `companion` (chave `companionMine`) | `companion.mine`, `companion.craft`, `companion.explore` (só com `companion`) |
| `companion.voice` | a voz do próprio companheiro (`voice`; junto com `companion`) | `companion.voice` |
| `npc.own` | criar NPCs (ficam com a tag `modbridge.owner:<uuid>`) e controlar/remover os que criou | `world.spawn`, `world.despawn`, `npc.move_to`, `npc.follow`, `npc.attack`, `npc.look_at`, `npc.animation`, `npc.say` |
| `npc.any` | controlar qualquer NPC (inclusive companheiros alheios) | `npc.move_to`, `npc.follow`, `npc.attack`, `npc.look_at`, `npc.animation`, `npc.say` |
| `world` | hora, clima, blocos, remover entidades dos outros, spawn de qualquer tipo/lugar, companheiro para outro dono, parâmetros de percepção globais | `world.time`, `world.weather`, `world.block`, `world.spawn`, `world.despawn` |
| `player.others` | teleportar/animar outros jogadores | `player.teleport` |
| `read.all` | ler além do rastreado (como `readScope: all` só para o jogador) | — |

As capacidades do relé levam `params["via"] = "relay"` (e `params["read_scope"]` nas de leitura).
Regras de dono: companheiro → dono do companheiro; NPC → tag `modbridge.owner:<uuid>`. Sem `world`, os
spawns pelo relé ficam no mundo do jogador, a até 64 m dele (sem posição = na posição dele), e
`spawn_companion` sempre usa o próprio jogador como dono. Os "padrões" do link servidor que significam
"jogador principal" (`teleport`/`get_perception` sem id, `spawn_companion` sem `owner_id`) viram o
próprio jogador.

Respostas: sem permissão → `RESULT_CODE_UNSUPPORTED` com `sem permissão: <grupo>` (`UNIMPLEMENTED` no
host); limite atingido → `RESULT_CODE_UNAVAILABLE` com a mensagem; entidade que o jogador não enxerga e
não pode controlar → `NOT_FOUND` (não revela que existe). O link servidor do próprio servidor nunca
passa por permissões.

### Escopo de leitura (`readScope: tracked`)

- `get_players`, `list_npcs`, `get_npc`, `list_companions`, `get_companion_inventory` só retornam entidades que o servidor já
  rastreia para o jogador (`ChunkMap$TrackedEntity.seenBy` — exatamente as que o cliente dele recebe),
  ele mesmo e as entidades dele; `get_perception` só para ele mesmo ou observadores dele; alvos
  secundários (seguir/atacar/olhar para) precisam ser visíveis. Em `get_players` o próprio jogador
  recebe a tag `local`.
- Eventos repassados: `entity.*` de entidades rastreadas por ele (ou dele, ou em que ele é a fonte/alvo),
  `companion.*` e `perception.changed` só das próprias, `sound.played` no mesmo mundo e dentro do
  alcance em que o vanilla manda o som (16 m × volume, mínimo 16 m), `player.chat` como o chat normal,
  `player.task_progress`/`player.task_finished` (protocolo 1.7) só os do próprio jogador.

### Clientes sem o mod e ganchos de teste

- Cliente vanilla (ou com o mod mas sem handshake) entra normalmente; o companheiro não é enviado a ele.
- `-Dmodbridge.client.handshake=false` (cliente): pula o handshake, para testar o companheiro oculto.
- Logs `[ModBridge]` em INFO: cada handshake (cliente e servidor), grupos concedidos/alterados, cada
  recusa do relé (sem permissão/limite) e cada recarga da config.

## Recursos sem Fabric API

O Fabric Loader sozinho não registra os assets dos mods (texturas, idiomas) como resource pack;
quem faz isso normalmente é o `fabric-resource-loader` do Fabric API. Para funcionar só com Loader
+ Mixin, o mod tem um carregador próprio (`client/resources/ModResourcePacks` + mixin em
`BuiltInPackSource#loadPacks`) que adiciona um pack obrigatório com a raiz do mod. Com o Fabric API
presente, o carregador próprio não faz nada e o do Fabric API assume.
