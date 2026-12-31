# mb-cyberpunk-coop

Jogar Cyberpunk 2077 com amigos: o corpo de cada um no jogo dos outros, combate e saque divididos. As regras são do ModBridge
([CONTRACTS §26](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md)); aqui está o que o jogo faz com elas.

**Vem desligado.** Para ligar, crie `%LOCALAPPDATA%\ModBridge\cyberpunk\coop.toml` e abra o jogo de novo:

```toml
enabled = true
combat = true          # dano e saque divididos; sem isto, só os corpos
# body = "mulher-1"    # o mesmo corpo para todos; sem isto, um diferente para cada amigo

[friends]              # o corpo de cada um, pelo nome dele na sala
Bia = "mulher-2"
```

Corpos: `mulher-1` a `mulher-3`, `homem-1` a `homem-4`. São moradores sem nome nem história, que não aparecem em missão. Também vale um
registro do jogo (`Character.X` ou `0x...`).

Sem escolha, o corpo sai do número do amigo na sala e a roupa sai do nome dele: todos o veem igual, também quando ele renasce. Para
escolher a roupa, ponha o número dela: `Bia = "mulher-2:3"`, ou `Character.X:nome_da_aparencia` para outro registro. Outro registro sem a
aparência fica com a roupa que o jogo sortear.

| Arquivo | O que faz |
| --- | --- |
| `motion.rs` | Do que chega da rede ao próximo passo do corpo |
| `room.rs` | Quem está na sala, quem está protegido, que golpe houve |
| `loot.rs` | O que é saque, e o que pode ser dado ou tirado |
| `game.rs` | As chamadas ao jogo |
| `lib.rs` | Os pedidos do bridge |

## Saque

O corpo de um inimigo da sala, ou um baú sem dono, fica travado: o jogo não mostra nada para pegar, e quem entrega é a sala, uma vez só.
Para pedir, chegue perto e aperte F, X do controle ou X/A do headset, ou feche a mão do VR vazia em cima. Baú de missão só o host
abre; item de missão fica no save de cada um.

## Dano

Cada jogador enfrenta as cópias que estão no jogo dele: elas andam, atiram e ferem como qualquer inimigo. O golpe nelas vai para o host,
que decide a vida e a morte. No jogo de cada um, o corpo do amigo não é alvo, e o tiro perdido de um inimigo nele não conta.

## Limites

Três conjuntos separados: até 7 corpos de amigos, 8 cópias de inimigos e os 8 personagens dos projetos. Um não tira o lugar do outro.

Um corpo leva um segundo ou mais para nascer. Se nesse tempo o amigo sai, a sala fecha ou a mesma chave é pedida de novo, vale só o último
pedido: o corpo velho não fica em cena nem toma o lugar do novo.

## O que ele não faz

- Avançar missão pelo convidado: personagem de missão não morre pela mão dele, e item de missão não sai do save de cada um.
- Dividir a experiência (o jogo não informa quanto vale cada inimigo), a hora e o clima.
- Mostrar equipamento e gestos; levantar um amigo caído (o jogo não tem "caído").
- Pedir o saque por um controle que o Windows não veja como Xbox: nesse caso, use F.

## Testes

`cargo test -p mb-cyberpunk-coop` e `cargo test -p provas --test cyberpunk_coop_e2e` (dois bridges em `127.0.0.1`).
