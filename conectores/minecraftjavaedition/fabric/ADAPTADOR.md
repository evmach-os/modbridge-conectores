# mb-adapter-minecraft — Minecraft

Adaptador Rust do Minecraft (v0.1). O shim é o mod Fabric em `conectores/minecraftjavaedition/fabric/`
(Minecraft 26.4.1, Fabric Loader 0.20.1, nomes oficiais da Mojang), que fala o Game Link
(`127.0.0.1:47800`, protobuf delimitado por varint) com o bridge.

## Dois lados, uma sessão

O mod abre **duas conexões** com o mesmo `instance_id` (UUID gerado uma vez por JVM):

| Lado | Quando conecta | Capacidades |
| --- | --- | --- |
| `SIDE_CLIENT` | entrypoint client, quando há `LocalPlayer` num mundo | `player.movement`, `player.look`, `player.jump`, `player.use_item`, `player.attack`, `player.chat`, `player.inventory`, `player.equip` (protocolo 1.3) |
| `SIDE_SERVER` | entrypoint main, quando um `MinecraftServer` inicia (integrado ou dedicado) | `player.query`, `player.teleport`, `world.*`, `npc.*`, `companion.*` (inclusive `companion.inventory` e `companion.mine`, protocolo 1.4, e `companion.craft` e `companion.explore`, protocolo 1.6), `perception.*`, `events.*` |

O core junta as duas conexões na sessão `minecraft-<n>`; as capacidades da sessão são a
união das declaradas pelos dois lados.

## Roteamento

`MinecraftAdapter::route` (função `side_for`):

- `set_movement`, `look`, `jump`, `use_item`, `attack`, `chat`, `get_inventory`,
  `select_slot`, `swap_hands` → **link cliente** (controlar o protagonista é trabalho do
  cliente; o inventário do protocolo 1.3 é o do próprio personagem);
- todo o resto → **link servidor** (NPCs, mundo, companheiro e percepção ficam no servidor),
  inclusive o protocolo 1.4: `get_companion_inventory` e as ações `equip` e `mine` do
  `control_companion` (o companheiro é uma entidade do servidor). Num servidor remoto, essas
  operações vão pelo relé do link cliente quando o servidor concede `companion.inventory` /
  `companion.mine` (a permissão `companion.mine` pode ser desligada pelo admin). O mesmo vale
  para as ações do protocolo 1.6 (`craft`, `place`, `explore`, `obtain`, `staircase` e
  `expression`): todas vão para o servidor.

Lado ausente → o core responde `UNAVAILABLE` (por exemplo, `Jump` com o jogo no menu
principal, sem `LocalPlayer`). Capacidade não declarada por nenhum lado → `UNIMPLEMENTED`.

A capacidade exigida pelo `control_companion` depende da ação (protocolo 1.4): `equip` →
`companion.inventory`, `mine` → `companion.mine`, as demais → `companion.control` (inclusive
a `rename` do protocolo 1.5, que troca o nome do companheiro e responde na hora). O `mine`
responde na hora ("aceito"); o fim chega no evento `companion.action_finished` com
`action = "mine"`, como o `pick_up`.

Protocolo 1.6 (parceiro autônomo): `craft` e `place` → `companion.craft`; `explore`, `obtain`
e `staircase` → `companion.explore`; `expression` (viseira, antena e cores do corpo) → `companion.control`. No
servidor, `companion.craft` e `companion.explore` mexem no terreno e por isso dependem da mesma
permissão `companionMine` da mineração. As ações longas respondem na hora e terminam no
`companion.action_finished` (`action` = `craft`, `explore`, `obtain` ou `staircase`); o
andamento chega pelo evento `companion.task_progress` (`action`, `step`, `detail`,
`progress`). Eventos novos da categoria `events.companion`: `companion.task_progress`,
`companion.healed` (cura com minérios), `companion.shutdown` e `companion.rebooted` (o
parceiro desliga em vez de morrer; `EntityState.extra.powered` = false e `pose` = "shutdown"
enquanto desligado).

## Constantes

- `GAME_ID = "minecraft"`
- `CLIENT_CAPABILITIES`, `SERVER_CAPABILITIES` e `CAPABILITIES` (união dos dois).

Este é o único crate Rust que pode citar o Minecraft pelo nome; `mb-core`, `mb-server` e
os protos continuam genéricos (CONTRACTS §11).
