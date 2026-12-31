# Companheiro "player 2" — modelo, textura e animações

Este diretório guarda a fonte de arte do companheiro (`modbridge:companion`) do mod do Minecraft.
Nada aqui depende de GeckoLib ou de outra biblioteca de terceiros: o modelo é um modelo de entidade
vanilla (`MeshDefinition`/`CubeListBuilder`) e as animações rodam num sistema próprio do mod
(`KeyframeAnimation` + `CompanionAnimator`).

| Arquivo | O que é |
| --- | --- |
| `companion.bbmodel` | Projeto do Blockbench (formato **Modded Entity**, box UV, 64x64) com ossos, cubos, textura embutida e as 10 animações. |
| `tools/companion_def.py` | Definição original (ossos, cubos e animações) usada para gerar tudo da primeira vez. |
| `tools/gen_texture.py` | Gera as texturas 64x64 pintando as faces de cada cubo (só biblioteca padrão): `companion.png` (a padrão, azul) e uma por cor do parceiro, `companion_<cor>.png` (paletas do corpo/roupa na tabela `SKINS`; cabeça, viseira e antena iguais). `--preview arquivo.png` desenha frente e costas de cada cor lado a lado, sem gravar texturas. |
| `tools/gen_face_textures.py` | Protocolo 1.6: gera as camadas emissivas — expressões da viseira (`companion_face_<quadro>.png`) e a antena acesa (`companion_antenna_on.png`). |
| `tools/gen_bbmodel.py` | Monta `companion.bbmodel` a partir de `companion_def.py` + textura. |
| `tools/bbmodel_to_java.py` | Lê o `.bbmodel` e gera/atualiza o código Java (modelo e animações). |

Arquivos do mod gerados a partir daqui:

- `conectores/minecraftjavaedition/fabric/src/main/resources/assets/modbridge/textures/entity/companion.png` e
  `companion_<cor>.png` (`azul`, `vermelho`, `verde`, `amarelo`, `roxo`, `laranja`, `rosa`, `grafite`;
  `gen_texture.py`)
- `conectores/minecraftjavaedition/fabric/src/main/resources/assets/modbridge/textures/entity/companion_face_*.png` e
  `companion_antenna_on.png` (protocolo 1.6, `gen_face_textures.py`)
- `conectores/minecraftjavaedition/fabric/src/client/java/com/evmach/modbridge/features/client/CompanionModel.java`
  (só o trecho entre `// <bb-mesh>` e `// </bb-mesh>`, o método `createBodyLayer()`)
- `conectores/minecraftjavaedition/fabric/src/client/java/com/evmach/modbridge/features/client/anim/CompanionAnimations.java`
- `conectores/minecraftjavaedition/fabric/src/main/java/com/evmach/modbridge/features/companion/CompanionAnimationSpecs.java`
  (nomes, durações e modo de loop, usados pelo servidor)

## Ossos (não renomeie)

`root` → `body` → (`head` → `antenna`), `right_arm`, `left_arm`, `backpack`; `root` → `right_leg`, `left_leg`.

O código usa esses nomes: a cabeça segue o olhar (`head`), o item na mão é desenhado a partir de
`right_arm`/`left_arm` e as animações procuram os ossos pelo nome. Pode acrescentar ossos e cubos
novos à vontade; renomear ou remover os de cima quebra o olhar, o item na mão ou as animações.

## Editar no Blockbench

1. Abra o Blockbench (4.x ou 5.x) e use **File > Open Model** em `blockbench/companion.bbmodel`.
   O projeto já está em **Modded Entity** com box UV e a textura vem embutida.
2. Edite cubos, pivôs e UV. Mantenha a resolução 64x64 e o box UV (o layout de UV de cada cubo é o
   mesmo do Minecraft: topo/base em cima, lados/frente/costas embaixo, frente em `uv + (d, d)`).
3. Para a textura, pinte direto no Blockbench (aba **Paint**) e salve a textura em
   `conectores/minecraftjavaedition/fabric/src/main/resources/assets/modbridge/textures/entity/companion.png`
   (botão direito na textura > **Save As**). O caminho relativo já está configurado no projeto.
   As cores do parceiro (`companion_<cor>.png`) são cópias com outra paleta no corpo/roupa: para mudar uma cor,
   ajuste a tabela `SKINS` de `tools/gen_texture.py` e rode `python blockbench/tools/gen_texture.py` (grava
   `companion.png` e as 8 cores; confira antes com `--preview`). Um detalhe pintado à mão em `companion.png` precisa
   ser repetido nas cores (ou levado para o gerador).
4. Animações: aba **Animate**. Use só rotação, posição e escala de ossos; interpolação **Linear**,
   **Catmull-Rom** ou **Step** (Bezier vira linear). Molang não é suportado (use números).
   - **Loop mode** do Blockbench vira o modo da animação: `Loop` = repete, `Play once` = toca uma vez,
     `Hold on last frame` = para na pose final (ex.: `sit`).
   - **Override** marcado = a animação substitui a base procedural (idle/walk) em vez de somar a ela
     (usado em `sit`, `dance`, `celebrate`).
   - `idle` e `walk` são a base: `idle` toca em loop parado; `walk` é sincronizada com o balanço das
     pernas (o ciclo de 1 s equivale a uma passada vanilla).
5. Salve o projeto (**File > Save Model**, Ctrl+S) por cima de `blockbench/companion.bbmodel`.

## Levar as mudanças para o Java

Rode, na raiz do repositório:

```
python blockbench/tools/bbmodel_to_java.py
```

O script:

- reescreve `createBodyLayer()` em `CompanionModel.java` (entre os marcadores `bb-mesh`) no mesmo
  formato do export **File > Export > Export Java Entity** (versão "Mojang mappings 1.17+") do
  Blockbench — pivôs `(-x, 24 - y, z)` no osso raiz e relativos ao pai nos filhos, cubos
  `addBox(pivô.x - to.x, pivô.y - to.y, from.z - pivô.z, ...)`, rotação `(-rx, -ry, rz)`;
- regenera `CompanionAnimations.java` (keyframes) e `CompanionAnimationSpecs.java` (servidor).

Se preferir o export do próprio Blockbench para o modelo, copie só o corpo de `createBodyLayer()`
para dentro dos marcadores (a classe `CompanionModel` em volta é escrita à mão). Para as animações,
**não use** o export "Java animations" do Blockbench: ele gera classes vanilla
(`AnimationDefinition`), que este mod não usa. O formato de `CompanionAnimations` é o nosso:

```java
KeyframeAnimation.builder("wave", 1.6F, KeyframeAnimation.LoopMode.ONCE, false)
    .add("right_arm", ROTATION,
        kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
        kf(0.2F, 10.0F, 0.0F, 150.0F, CATMULLROM), ...)
    .build();
```

Os valores ficam exatamente como aparecem no painel de keyframes do Blockbench (graus, pixels,
multiplicador de escala); a conversão de eixos (X e Y invertidos no formato Modded Entity) é feita
em tempo de execução por `KeyframeAnimation.apply`. Ou seja: para traduzir à mão, copie os números
do Blockbench sem mexer nos sinais.

Animação nova: crie no Blockbench, salve, rode o script e ela já fica disponível em
`ControlCompanion.play_animation` (o servidor valida o nome por `CompanionAnimationSpecs`).

## Viseira e antena (protocolo 1.6)

A textura base deixa a viseira, a tela do rosto e a ponta da antena **apagadas** (vidro escuro e ponta
cinza): é o visual "desligado". O rosto aceso e a antena acesa são camadas emissivas desenhadas por cima do
mesmo modelo pelo mod (`CompanionVisorLayer`, render type `eyes`), uma textura 64x64 por quadro, transparente
fora da tela:

```
python blockbench/tools/gen_face_textures.py
```

As expressões ficam desenhadas como texto em `FRAMES` (grade 6x5: a linha de cima e as duas de baixo são a
frente da cabeça; as duas do meio, a frente do cubo `visor`), com a legenda de cores em `PALETTE`. Quadros
atuais: `neutral`/`neutral_blink`, `happy`, `angry`, `resting_0..4` ("Z" subindo), `thinking_0..3` ("…"),
`focused`/`focused_blink`, `surprised`, `hurt_0..1`, `sad_0..2` (lágrima), `love_0..1` (coração), `talking_0..2`,
`booting_0..5` (barra "inicializando"). O mod escolhe o quadro pelo tempo de jogo em
`conectores/minecraftjavaedition/fabric/src/client/java/com/evmach/modbridge/features/client/CompanionFaceTextures.java`: quadro novo
ou expressão nova precisam de uma linha lá (e, se for expressão aceita pela API, em `CompanionFace`). Mudou a
posição/tamanho do `visor` ou da cabeça? Rode o script de novo (ele lê o UV de `companion_def.py`).

## Regerar tudo do zero

```
python blockbench/tools/gen_texture.py     # textura a partir de companion_def.py
python blockbench/tools/gen_face_textures.py # camadas da viseira/antena (protocolo 1.6)
python blockbench/tools/gen_bbmodel.py     # .bbmodel a partir de companion_def.py + textura
python blockbench/tools/bbmodel_to_java.py # Java a partir do .bbmodel
```

Atenção: `gen_texture.py` e `gen_bbmodel.py` sobrescrevem a textura e o `.bbmodel` (perdem edições
feitas no Blockbench). Depois da primeira edição no Blockbench, o `.bbmodel` passa a ser a fonte da
verdade e só `bbmodel_to_java.py` precisa ser usado.

## Escala e tamanho

O modelo tem 32 px de altura (+5 px de antena) e o renderer desenha com escala 0,9, o que dá cerca
de 1,8 m — a caixa de colisão da entidade é 0,6 x 1,8 m, como a de um jogador.
