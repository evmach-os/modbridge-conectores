# As listas do Skyrim Special Edition

O formato e a regra de uso estão em [DADOS.md](../../../docs/DADOS.md).

- **De onde:** `Skyrim.esm`, `Update.esm`, `Dawnguard.esm`, `HearthFires.esm` e `Dragonborn.esm`, nesta ordem. O jogo não tem português: os nomes são os ingleses.
- **Extrair de novo, sem abrir o jogo** (20 segundos): `python conectores/theelderscrolls5skyrimspecialedition/dados/extrair.py`.
- **`numero`** é o que o console do jogo usa, em hexadecimal. Os dois primeiros algarismos são a posição do arquivo: com outros mods antes, eles mudam.

| Lista | De onde vem |
| --- | --- |
| `aliados` | Quem está no grupo dos que podem seguir o jogador |
| `inimigos`, `chefes` | Quem ataca sozinho: é de um grupo inimigo do jogador, ataca qualquer um, ataca quem chega perto, ou é dragão. `chefes` são os que só existem uma vez |
| `neutros` | O resto. Há quem só ataque por script, como o Alduin das cenas |
| `muda_de_lado` | `sim` para quem pode seguir o jogador, e para quem o ataca depois de um crime: a nota diz qual. Vazio é "não sei" |
| `grupos` | As facções, e quais são contra o jogador |
| `itens`, `itens-chave`, `armas` | Só o que tem nome. `itens-chave` são as chaves de porta |
| `missoes`, `mapas` | `mapas` tem os interiores, os mundos e os pedaços de mundo com código |
| `portas-no-mapa` | Cada porta: onde está, para qual leva, a tranca e a chave |

## Falta

- O conteúdo do Creation Club (`cc*.esm` e `.esl`).
- Animações, ações e baús.
