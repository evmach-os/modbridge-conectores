# As listas do Dark Souls III

O formato e a regra de uso estão em [DADOS.md](../../../docs/DADOS.md). O que cada marca faz no jogo está em [MARCAS.md](../docs/MARCAS.md).

- **Versão do jogo:** 1.15.2. Nomes em português do Brasil, os do próprio jogo.
- **Extrair de novo** (uns 25 segundos): `python conectores/darksouls3/dados/extrair.py <arquivo das chaves>`.
- **As chaves dos pacotes** só existem com o jogo aberto, e não vão para o repositório. Com save de prova e sem internet, rode
  `python tools/leitores/from_software.py chaves DarkSoulsIII.exe <saída>`, no ModBridge, e abra o jogo: ele as acha em poucos segundos.
- **As das duas expansões** (`DLC1` e `DLC2`) não aparecem na memória. São as chaves públicas que as ferramentas de mods já trazem, como o BinderTool: ponha-as no mesmo
  arquivo. Também não vão para o repositório.

| Lista | De onde vem |
| --- | --- |
| `aliados`, `neutros`, `inimigos`, `chefes` | `NpcParam`. O lado é o **time**, que o jogo guarda: 2, 8, 12 e 28 lutam ao lado de quem joga; 26 conversa; 6, 7, 16, 27 e 30 a 33 são contra. Chefe é quem tem nome de chefe |
| `muda_de_lado` | `sim` quando a mesma pessoa existe nos dados dos dois lados, como Eygon e Sirris. Vazio é "não sei": quem só tem o time 26 também pode virar contra, por script |
| `personagens-no-mapa` | Cada personagem posto no mapa: marca, modelo, a linha dele em `NpcParam` (`quem`) e o lugar |
| `itens`, `itens-chave`, `armas`, `magias` | As tabelas do jogo. O número de `itens` já tem o tipo no começo (armadura `0x10000000`, anel `0x20000000`, objeto `0x40000000`). Em `armas`, some 100 por infusão e 1 por reforço |
| `itens-no-mapa` | Cada tesouro: a marca que liga ao pegar, o lote e o que sai |
| `portas-no-mapa`, `pecas-no-mapa` | O que se aciona: a marca que liga, o objeto e o lugar. **Conferido:** `64000260`, `63000301` e `63000254` são as portas que já tínhamos visto no jogo |
| `fogueiras` | A marca, o objeto e o lugar |
| `animacoes` | Cada animação de cada personagem (`c0000` é quem joga, e os invasores e ajudantes), do TAE: `golpes` e `tiros` são os momentos em que ela acerta ou atira; `copia` é a animação de que ela tira tudo isso |
| `acoes` | Os nomes dos movimentos que o jogo aceita (`W_AttackRightLight1`), de `/action/eventnameid.txt` |

## Falta

- **Nome dos inimigos comuns:** o jogo não tem. Só o modelo (`c1100`).
- **O nome de cada animação:** o jogo só guarda o número.
