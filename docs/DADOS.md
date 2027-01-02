# As listas do jogo

Cada conector guarda em `conectores/<id>/dados/` o que o jogo tem: números, códigos e nomes. Servem a quem escreve o mod, pessoa ou IA. Não vão no pacote.

## Quando usar

1. **Conector novo:** extraia tudo o que der **antes** de escrever o mod. O que não der fica escrito em "Falta", no `LEIA-ME.md` da pasta, e não trava o resto.
2. **Depois, olhe primeiro na lista:** `python ferramentas/listas.py procurar <número, código ou nome> [id]`.
3. **Não está lá, ou parece errado?** Extraia de novo ou abra o jogo, quantas vezes precisar, e **corrija a lista** na mesma entrega.

Um conector que já existe ganha as listas quando alguém for mexer nele e precisar.

## Formato

CSV em UTF-8, com vírgula e cabeçalho, uma linha por coisa. Só números, códigos, nomes curtos e notas nossas: nenhum arquivo, texto longo ou imagem do jogo.

| Arquivo | O que tem |
| --- | --- |
| `principais`, `aliados`, `inimigos`, `chefes`, `neutros` | Personagens, pelo lado em que começam. `muda_de_lado`: `sim`, `não` ou vazio, que é "não sei" |
| `itens`, `itens-chave`, `armas` | Tipo, e se o item sai uma vez só |
| `mapas`, `capitulos`, `portas`, `pecas` | Os lugares e o que há neles |
| `acoes`, `animacoes` | De que personagem é cada uma |
| `enderecos-<versão>` | Funções e estruturas. Um arquivo por versão do jogo: uma atualização muda os endereços, e quase nunca os números dos itens |

- Um jogo pode ter outras listas, ou não ter alguma destas. Toda lista tem `numero`, `codigo` ou `funcao`.
- **`como`** diz como se sabe: `lido` nos dados ou no código do jogo, `visto` com ele aberto, ou `suposto`. Não use um `suposto` sem conferir.
- O lado de um personagem na hora se lê com o jogo aberto. A lista diz só onde ele começa.

## Extrair

O `extrair.py` da pasta `dados/` diz o que é daquele jogo e grava com `listas.juntar`: o valor novo vale, o que só a lista sabia continua, e ele escreve o que mudou.
O que lê os dados de um **motor** mora no Kit, para servir ao próximo jogo do mesmo motor. Hoje há o da RE Engine (`mb-re-types`, exemplo `banco`), e o
[DESCOBRIR-O-JOGO](https://github.com/evmach-os/modbridge/blob/main/docs/DESCOBRIR-O-JOGO.md) ensina o caminho nos outros. Exemplo inteiro: `conectores/residentevil4remake/dados`.
