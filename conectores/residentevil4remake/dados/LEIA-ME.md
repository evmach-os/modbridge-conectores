# As listas do Resident Evil 4 (remake)

O formato e a regra de uso estão em [DADOS.md](../../../docs/DADOS.md). O que cada coisa faz no jogo está em [MARCAS.md](../docs/MARCAS.md).

- **Versão do jogo:** executável `69A8F652-E405000`, compilação Steam 22377325.
- **Extrair de novo, sem abrir o jogo** (2 minutos): `python conectores/residentevil4remake/dados/extrair.py <cópia da memória> <versão>`.

| Lista | De onde vem |
| --- | --- |
| `principais`, `aliados`, `inimigos`, `chefes`, `neutros` | `chainsaw.CharacterKindID`. O jogo não diz o lado: ele sai do começo do código (`ch0` e `ch6` jogador, `ch1` e `ch4` inimigo, `ch2` companheiro), com as exceções e os chefes escritos em `extrair.py`. O nome é o da galeria de bonecos do jogo, ligado pelo modelo |
| `itens`, `itens-chave`, `armas` | `chainsaw.ItemID` e `chainsaw.WeaponID`; em `armas`, `item` é o número dela em `itens` |
| `mapas`, `capitulos` | `chainsaw.StageID` e `chainsaw.ChapterID`. O nome de um mapa é o que o mapa do menu escreve nele |
| `portas-no-mapa`, `pecas-no-mapa` | Cada peça posta nas 3 campanhas, lida das cenas: a marca (`ContextID`) com que o jogo a salva, a classe, o modelo, o mapa e o lugar. **Conferido** com 297 peças vistas na vila: 276 com a marca certa, nenhuma errada, e 21 fora da lista |
| `portas`, `pecas` | As classes que vêm de `chainsaw.GmBase`; em `portas`, as de nome de porta, cadeado ou escada. É o tipo da peça; cada uma está nas listas `-no-mapa` |
| `acoes` | As classes `ActionHash`. O número é calculado do nome, como o motor faz |
| `enderecos-<versão>` | As funções que o conector chama. Ele as acha pelo nome; o endereço serve para ler uma queda |
| `animacoes`, `pedidos` e `desafios` | Lidos com o jogo aberto: `extrair.py` não os refaz |

**Os nomes** vêm dos textos do jogo, em português. Um nome `visto` com o jogo aberto não é trocado pelo do arquivo: a extração só avisa da diferença.

## Falta

- **`muda_de_lado`:** vazio em todos. Não achei no jogo nenhum campo, classe ou tabela de time entre personagens: só quem é alvo de um golpe (jogador, companheiro, inimigo).
- **Nome** dos mapas que o menu não escreve (740 de 833, quase todos pedaços de um lugar com nome), dos capítulos e de quem usa o corpo dos aldeões (`c0`), que os divide.
- **Peças sem marca de save ou criadas na hora** (`GmCamera1Shot`, `GmDummyDoor`, `GmKeyHole` e as caixas que nascem no jogo): sem marca ou fora da lista.
- **Animações** de quem não é o jogador.
