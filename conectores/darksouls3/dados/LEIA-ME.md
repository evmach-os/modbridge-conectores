# As listas do Dark Souls III

O formato e a regra de uso estão em [DADOS.md](../../../docs/DADOS.md). O que cada marca faz no jogo está em [MARCAS.md](../docs/MARCAS.md).

- **Versão do jogo:** 1.15.2. Nomes em português do Brasil, os do próprio jogo.
- **Extrair de novo** (10 segundos): `python conectores/darksouls3/dados/extrair.py <arquivo das chaves>`.
- **As chaves dos pacotes** só existem com o jogo aberto, e não vão para o repositório. Com save de prova e sem internet, rode
  `python tools/leitores/from_software.py chaves DarkSoulsIII.exe <saída>`, no ModBridge, e abra o jogo: ele as acha em poucos segundos.

| Lista | De onde vem |
| --- | --- |
| `aliados`, `neutros`, `inimigos`, `chefes` | `NpcParam`. O lado é o **time**, que o jogo guarda: 2, 8, 12 e 28 lutam ao lado de quem joga; 26 conversa; 6, 7, 16, 27 e 30 a 33 são contra. Chefe é quem tem nome de chefe |
| `muda_de_lado` | `sim` quando a mesma pessoa existe nos dados dos dois lados, como Eygon e Sirris. Vazio é "não sei": quem só tem o time 26 também pode virar contra, por script |
| `personagens-no-mapa` | Cada personagem posto no mapa: marca, modelo, a linha dele em `NpcParam` (`quem`) e o lugar |
| `itens`, `itens-chave`, `armas`, `magias` | As tabelas do jogo. O número de `itens` já tem o tipo no começo (armadura `0x10000000`, anel `0x20000000`, objeto `0x40000000`). Em `armas`, some 100 por infusão e 1 por reforço |
| `itens-no-mapa` | Cada tesouro: a marca que liga ao pegar, o lote e o que sai |
| `portas-no-mapa`, `pecas-no-mapa` | O que se aciona: a marca que liga, o objeto e o lugar. **Conferido:** `64000260`, `63000301` e `63000254` são as portas que já tínhamos visto no jogo |
| `fogueiras` | A marca, o objeto e o lugar |

## Falta

- **Os mapas das duas expansões** (`m45`, `m50`, `m51`): os pacotes `DLC1` e `DLC2` usam outras chaves, que não apareceram na memória até o menu. Os
  personagens, itens e nomes delas já estão nas listas; só falta o lugar.
- **Nome dos inimigos comuns:** o jogo não tem. Só o modelo (`c1100`).
- **Animações e ações.**
