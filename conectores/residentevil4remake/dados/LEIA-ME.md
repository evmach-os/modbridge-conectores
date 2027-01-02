# As listas do Resident Evil 4 (remake)

O formato e a regra de uso estão em [DADOS.md](../../../docs/DADOS.md). O que cada coisa faz no jogo está em [MARCAS.md](../docs/MARCAS.md).

- **Versão do jogo:** executável `69A8F652-E405000`, compilação Steam 22377325.
- **Extrair de novo, sem abrir o jogo** (1 minuto): `python conectores/residentevil4remake/dados/extrair.py <cópia da memória> <versão>`.

| Lista | De onde vem |
| --- | --- |
| `principais`, `aliados`, `inimigos`, `chefes`, `neutros` | `chainsaw.CharacterKindID`. O jogo não diz o lado: ele sai do começo do código (`ch0` e `ch6` jogador, `ch1` e `ch4` inimigo, `ch2` companheiro). Os chefes estão escolhidos em `extrair.py` |
| `itens`, `itens-chave`, `armas` | `chainsaw.ItemID` e `chainsaw.WeaponID`; em `armas`, `item` é o número dela em `itens` |
| `mapas`, `capitulos` | `chainsaw.StageID` e `chainsaw.ChapterID` |
| `portas`, `pecas` | As classes que vêm de `chainsaw.GmBase`; em `portas`, as de nome de porta, cadeado ou escada. É o tipo da peça, e não cada porta do mapa |
| `acoes` | As classes `ActionHash`. O número é calculado do nome, como o motor faz |
| `enderecos-<versão>` | As funções que o conector chama. Ele as acha pelo nome; o endereço serve para ler uma queda |
| `animacoes`, `pedidos`, `desafios` e os nomes em português | Lidos com o jogo aberto: `extrair.py` não os refaz |

**Nomes dos itens, com o jogo aberto** (perguntas de `MODBRIDGE_PERGUNTA`, formato em `mb-re-types/src/ask.rs`): `chainsaw.ItemIDDefine::getNameMsgID(<número>,0)`
dá o texto, que `via.gui.message::get` traduz. `isKeyItem`, `isUniqueItem` e `isTreasureItem` dão o tipo.

## Falta

- **`muda_de_lado`:** vazio em todos. Ainda não sei que campo do jogo diz o time de um personagem.
- **Nomes** de mapas, capítulos, animais, peças e da maioria dos companheiros. Dos inimigos e chefes, vários são supostos.
- **Cada porta do mapa**, com lugar e marca: só se lê com a área aberta.
- **Animações** de quem não é o jogador.
