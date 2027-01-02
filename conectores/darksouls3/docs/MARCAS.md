# Dark Souls III: marcas de evento

O jogo guarda o que já aconteceu na partida em **marcas**: um número por coisa, ligado ou desligado. É o que o co-op com
progresso compartilhado precisa ler e escrever.

Tudo aqui é da versão **1.15.2** (arquivo 1.15.2.0), visto num jogo sem internet, com uma partida criada só para testes.
Os endereços são contados do começo do `DarkSoulsIII.exe` na memória. Código: `conectores/darksouls3/rust/dll/src/flags.rs`
(ler, escrever, chefes) e `params.rs` (fogueiras), com testes numa memória de mentira.

## Onde estão

| O quê | Endereço | Como achar em outra versão |
| --- | --- | --- |
| Variável com o objeto das marcas | `0x4752F68` | Não tem nome de classe. Trecho único do código: `48 C7 05 ? ? ? ? 00 00 00 00 48 8B 7C 24 38 C7 46 54 FF FF FF FF 48 83 C4 20 5E C3` (deslocamento em +3, a instrução acaba em +11) |
| Variável com as áreas (`FieldArea`) | `0x475ABD0` | Pelo nome da classe, com cuidado: enquanto carrega, o jogo guarda o mesmo endereço também em variáveis passageiras |
| Função do jogo que lê (objeto, número) | `0x4C5350` | — |
| Função do jogo que escreve (objeto, número, valor, registro) | `0x4C5E20` | — |

As duas funções foram lidas, e não chamadas: a DLL faz a mesma conta.

## A conta

Para a marca `id`:

```text
grupo  = id / 10.000.000 % 10
área   = id / 100.000    % 100
parte  = id / 10.000     % 10
milhar = id / 1.000      % 10
n      = id % 1.000

lugar  = 0, se área ≥ 90 ou área e parte são 0; senão, 1 + o número que o jogo deu ao mapa (área, parte)
grupos = [objeto + 0x218]
dados  = [[grupos + grupo × 0x18] + lugar × 0xA8 + milhar × 16]
bit    = 31 − n % 32 da palavra dados + n / 32 × 4
```

O número do mapa vem de `[FieldArea + 0x10]`: quantidade de áreas em `+8`, lista em `+0x10` (0x38 bytes cada; número da área
em `+0xB`, quantidade de mapas no byte `+0x20`, lista de mapas em `+0x28`). Cada mapa tem 0x70 bytes: o código em `+8`
(área no byte mais alto, parte no seguinte) e o número dele em `+0x20`.

O byte `objeto + 0x228` diz se as marcas estão prontas. Zero = menu ou carregando.

Grupos que existem: 0, 1, 2, 5, 6 e 7.

## O que foi provado

| Prova | Resultado |
| --- | --- |
| Ler | 136 marcas ligadas na partida de teste, sem nenhuma fora de lugar |
| Acender a fogueira "Cemitério das Cinzas" | Ligou `14000001`, o número que a tabela do jogo dá a ela |
| Derrotar o Iudex Gundyr | Ligou `14000800` (e, junto, 274, 6104, 6319, 9319, 14000816, 14005800, 24005000, 50002180) |
| **Escrever** `14000800` com o chefe vivo | O jogo reagiu na hora: entregou a Espada Serpentina, e a porta do fundo da arena passou a oferecer "Abrir" |
| Fechar e abrir o jogo depois de escrever | `14000800` continuou ligada: foi para o save |
| Escrever a marca de um mapa não carregado (`13000800`) | Ligou e o ModBridge avisou "Vordt do Vale Boreal". Desligada 1,5 s depois, **voltou ligada** numa abertura seguinte: o jogo já tinha salvo. Desligada de novo, ficou desligada |
| Abrir essa porta | Ligou `64000260`, o número que o mapa dá a ela |

### O que ainda não foi provado

- Marcas de porta de outros mapas: `63000301` e `63000254`, da Muralha de Lothric, ligadas com a pessoa no cemitério, estavam abertas quando ela
  chegou (visto no jogo; o portão do Vordt e um item, também). As dos demais mapas, não. A `64000260` foi testada à parte. Ela vai para o save: ligada e salva pelo menu do jogo, continuou
  ligada na abertura seguinte. Fechado à força antes de salvar, o jogo a perde.
- As recompensas de chefe foram **lidas** nos scripts do jogo; na prática, só as do Iudex e do Vordt foram vistas.
- Os scripts dos outros mapas só ficam na memória com eles carregados: podem reagir às marcas de outro jeito, além do que está abaixo.

## O que cada marca entrega (co-op)

A marca só chega a quem **não** derrotou o chefe. Quem lutou junto já a tem, pelo próprio jogo, e nada é escrito de novo: é o que
evita a recompensa em dobro.

**Os itens vêm com a marca.** O evento comum `970` espera a marca do chefe ligar e entrega o lote dele, uma vez. Se ela já estava ligada
ao abrir a partida, ele não faz nada. **As almas não vêm**: são de outra instrução (`2003[12]`), que o evento da luta usa.

| Chefe | Vem com a marca | Só na vitória (almas) |
| --- | --- | --- |
| `14000800` Iudex Gundyr | Espada Serpentina | 3.000 |
| `13000800` Vordt do Vale Boreal | Alma de Vordt do Vale Boreal | 3.000 |
| `13100800` Grande Madeira Apodrecida | Alma da Grande Madeira Apodrecida, Fornalha de Transposição | 7.000 |
| `13300850` Sábio de Cristal | Alma de Sábio de Cristal | 8.000 |
| `13300800` Vigilantes do Abismo | Cinzas de um Lorde, Alma de Sangue de Lobo | 18.000* |
| `13500800` Diáconos das Profundezas | Boneco Pequeno, Alma dos Diáconos das Profundezas | 13.000 |
| `13800800` Alto Lorde Wolnir | Alma do Alto Lorde Wolnir | 22.000 |
| `13800830` Antigo Rei Demônio | Alma do Antigo Rei Demônio | 25.000 |
| `13700850` Pontífice Sulyvahn | Alma do Pontífice Sulyvahn | 28.000 |
| `13900800` Yhorm, o Gigante | Cinzas de um Lorde, Alma de Yhorm, o Gigante | 36.000 |
| `13700800` Aldrich, o Devorador de Deuses | Cinzas de um Lorde, Alma de Aldrich | 50.000 |
| `13000890` Dançarina do Vale Boreal | Alma do Dançarino | 60.000* |
| `13010800` Armadura do Matador de Dragões | Alma da Armadura do Matador de Dragões | 64.000 |
| `13000830` Oceiros, o Rei Decaído | Alma de Oceiros, o Decaído | 58.000 |
| `14000830` Campeão Gundyr | Alma do Campeão Gundyr | 60.000 |
| `13410830` Lothric, Príncipe Mais Jovem | Cinzas de um Lorde, Alma dos Príncipes Gêmeos | 85.000 |
| `13200800` Wyvern Ancião | Pedra da cabeça de dragão | 70.000 |
| `13200850` Rei Sem Nome | Alma do Rei Sem Nome | 80.000* |
| `14100800` Alma das Cinzas | Alma dos Lordes | 100.000 |
| `14500800` Irmã Friede | Alma da Irmã Friede | 72.000 |
| `14500860` Grande lobo guardião de túmulo | Ossos do campeão, Coração valente (escudo) | 60.000 |
| `15000800` Príncipe Demônio | Alma do Príncipe Demônio | 100.000* |
| `15100800` Meialuz, lança da igreja | Placa de titanita, Ornamento da lança de Filianore | 80.000 |
| `15100850` Midir, o Devorador da Escuridão | Alma de Midir, anel Lanças da Igreja | 150.000 |
| `15110800` Gael, o Cavaleiro Escravo | Alma de Gael, Sangue da Alma Sombria | 120.000 |

**Se o jogo não entregar.** Com a derrota já ligada ao abrir a partida, o `970` termina sem dar nada. A marca de recebido de cada chefe é o lote dele
mais 50.000.000 (`50002180` = Espada Serpentina). A DLL compara as duas: derrota ligada e item não recebido por 15 s, ela pede o lote ao jogo
(`gifts.rs`). A função do jogo confere a marca antes, e ninguém recebe duas vezes. **Visto no jogo** em 29/12/2026 com a espada: o jogo tentou entregá-la
de novo, uma vez só. A partida de teste já tinha uma, e a mensagem foi a de limite do inventário.

**As outras marcas da vitória.** O roteiro da luta liga três juntas: a da derrota, uma `93xx` e uma `63xx`. A história olha a segunda. O evento comum `710`,
que leva a pessoa até a Dançarina, espera a do Aldrich (`9314`) e a do Yhorm (`9318`), com ela numa das duas arenas; o `230`, o `9011`, o `9015` e o
`9105` também olham algumas. Quem recebia só a derrota ficava sem elas, e a campanha pararia ali. A DLL liga as que faltam nos 25 chefes, também em
partidas antigas (`won.rs`). **Visto no jogo** em 29/12/2026: o
amigo venceu o Aldrich, com o Yhorm já vencido, e a pessoa recebeu a Cinza e foi levada à capela da Dançarina. A partida antiga, só com a derrota do Yhorm,
foi consertada ao ligar o progresso dividido. A Alma das Cinzas liga também a `14101100`, que a escolha do final espera (`8260` no Aldrich); isto só foi lido nos
roteiros. Uma comparação automática dos roteiros com a nossa lista não achou outra marca de vitória faltando.

**Itens-chave fora dos chefes**: saem de lotes com marca, e a sala os divide (`gifts.rs`). Conferida a tabela do
jogo: dos itens-chave com lote, só o `2159` fica de fora, porque a marca dele (`6831`) é das curtas, da pessoa.

Itens: `ITEMLOT_PARAM_ST`. Almas: `GAME_AREA_PARAM_ST`, linha = marca menos 10.000.000. Com `*`, a linha é a de um número logo acima (1 a
9). Nomes no idioma do jogo de teste.

**Conquista.** O evento comum `250` também espera as marcas dos 18 chefes do jogo principal (todos menos a Alma das Cinzas e os das
expansões) e chama a instrução que dá a conquista. Ela **sai de verdade**: em 29/12/2026, escrever a marca `13010800` num teste
deu a conquista da Armadura do Matador de Dragões na conta da Steam. O jogo offline e os saves separados não impedem isso. Por isso, em
teste, só escreva a marca de um chefe cuja conquista a conta já tem. No co-op, quem recebe do amigo a derrota do chefe ganha a conquista.

**A vitória.** `2003[12]` (entidade) e `2003[74]` (entidade, mensagem) chamam a mesma função: `0x47E3D0`(`[[0x4751B08] + 8]`, 4050, entidade,
mensagem), com 1 para "Herdeiro do Fogo destruído" e 22 para os Lordes das Cinzas. Ela mostra a mensagem e restaura o braseiro. Chamada para um chefe
que só sumiu, ela também dá as almas dele. O roteiro da luta (`14005800`) volta ao começo junto e termina. A DLL a usa em `victory.rs`. As entidades de
todos os 25 chefes foram lidas nos roteiros.

**As almas, uma vez por chefe.** Quando um chefe cai, `0x485740`(sem uso, entidade) calcula as almas, já com o ajuste do Novo Jogo +, e as deixa separadas em
`[[0x47572B8] + 0x10] + 0xD8` (número com vírgula). O jogo só as paga quando a mensagem de vitória sai da tela: uns 8 s depois, ou mais de 49 s com a cena da
Dançarina no meio. Por isso um prazo não serve para saber se já foram pagas. Com a sala aberta, a DLL as tira dali e paga na hora (`souls.rs`). Cada chefe tem um
**registro** no save: a marca do milhar dele mais 900 e a dezena (`14000800` → `14000980`). Nenhum roteiro de mapa do jogo usa esses números. O jogo e a sala ligam o mesmo
registro, e o segundo é recusado a qualquer tempo. Outra marca, a do registro menos 10 (`14000970`), liga junto com a derrota que veio de um amigo: se o jogo
salvar e fechar antes de as almas saírem, a próxima abertura as paga. Ao abrir uma partida, o registro de um chefe que está de pé sai: é da jornada anterior.
**Visto no jogo** em 29/12/2026: Aldrich 50.000 e Iudex 3.000, uma vez cada, também depois da cena; o
registro do Aldrich continuou no save depois de reabrir. A recusa depois de reabrir, o Novo Jogo + e a dívida paga na abertura seguinte só têm teste.

**Tirar a espada.** O `14005811` oferece "Remover espada" e só confere a derrota ao começar. O descanso não o recomeça, e ele ficava com o aviso na tela
depois da vitória do amigo. Apertar o botão tocaria o gesto sem o Iudex ali e ligaria a `14000802`; nada mais espera por ela com o chefe derrotado. Agora ele volta
ao começo e termina: **visto no jogo**, o aviso sumiu, e o botão não fez nada. Nos outros 24 chefes nenhum roteiro tem esse caso.

**Do Iudex ao Santuário.** O `14000816` espera a `14000800` e então libera a porta, também para quem recebeu a vitória ("Abrir" já foi visto).
A fogueira do Santuário (`14005101`) tem um roteiro próprio, que gasta a espada e liga a `14000101`. **Visto no jogo** em
29/12/2026, com a espada que veio da vitória do amigo: a porta abriu pelo botão e, depois de fechar e abrir o jogo, a fogueira acendeu e assim ficou. O botão da
porta pede a pessoa a até 1,2 m dela; o da fogueira, a até 2 m e de frente. O `14005101` só espera o
botão, e roda uma vez a cada vez que o mapa é aberto. Na mesma partida da vitória, sem recarregar, a fogueira também acendeu. Num teste anterior ela não ofereceu
o botão porque o próprio teste já a tinha acendido antes. A `14000101` só liga uns segundos depois de "Fogueira acesa".

**Porta** (`64000260`): não entrega nada. Escrita a marca com a porta na tela, ela **continuou fechada**, também depois de descansar.
Ao sair para o menu e continuar, estava aberta.

**Chefe já na arena** (Iudex vivo, marca escrita): ele continua no lugar até uma destas duas.

| O que a pessoa faz | O chefe | Almas e braseiro |
| --- | --- | --- |
| Descansa na fogueira | Some | **Vêm**: 3.000 almas e "Braseiro restaurado". Para o jogo, ele caiu agora |
| Sai para o menu e continua | Some | Não vêm |

## Almas no co-op

Código: `souls.rs`.

| O quê | Endereço |
| --- | --- |
| Entregar almas (quem recebe, quantas, sem uso, bônus) | `0x8B7860` |
| Somar na ficha e mostrar na tela (quem recebe, quantas) | `0x8C2B80` |
| Quanto um inimigo vale | `[[inimigo + 0x1FB0] + 8] + 0x28` |

- O jogo **não diz por quem** paga: medido em 29/12/2026, o terceiro valor vem zerado num golpe da pessoa. Contar com ele fazia o jogo pagar
  e a sala pagar de novo. Com a sala aberta, toda entrega com bônus espera, e o `mb-coop` acha o inimigo que acabou de cair e valia aquilo.
- As de um chefe vêm de outra instrução, sem inimigo, e têm um registro por chefe (acima). Quem recebeu a marca em **outra** área ganha as da tabela. Na
  área do chefe, a sala espera ele sumir ou cair; se o mapa recarregar antes, ou se passarem 90 s, ela paga assim mesmo.

## Itens no co-op

Lido no executável e nas tabelas da 1.15.2; **ainda não visto no jogo**. Código: `gifts.rs`.

- Cada lote de `ITEMLOT_PARAM_ST` (repositório `+ 0x5C8`) pode ter, em `+0x80`, a marca de "já recebido". Nos mapas ela é o lote mais
  50.000.000: o lote `4000010` liga `54000010`.
- Entregar um lote: `0x7C10F0(itens do mapa em [0x4769240], lote, 0)`. A função consulta a marca antes, liga-a depois e mostra o item.
- Itens à espera no mundo (`treasure.rs`; visto no jogo em 29/12/2026: entregue o item, ele saiu do mundo na hora): três listas nos itens do mapa, `+0x18` (largados no
  chão), `+0x28` (dos objetos: brilho no chão e baús) e `+0x38` (dos corpos). Em cada um: próximo `+0`, corrente do mesmo tesouro `+0x10` e
  `+0x18`, número `+0x20`, marca `+0x28`, dono `+0x2C`, estado `+0x48` (`0x40` = dá para pegar, `0x80` = ainda nascendo).
- A marca só é olhada quando o item é posto no mundo (`0x7C13D0`, os dos objetos; `0x7C0D30`, os dos corpos). Pegar (`0x7C0B30`) tira o item
  da lista e entrega sem olhar a marca: por isso, o que a sala entrega tem de sair do mundo.
- Tirar um item do mundo: `0x7C4670(itens do mapa, número, liga a marca)`. É a que o jogo usa ao pegar; ela mostra o seguinte da corrente.
- Entram os lotes de mapas e de inimigos que só caem uma vez, e os itens-chave de conversas (tipo 1 em `+0x3A` do bem). Ficam de fora os
  lotes dos chefes (o evento `970` já os entrega) e as marcas curtas, que são da pessoa.

## Morte e volta no co-op

Código: `fallen.rs`. A espera e a volta numa fogueira escolhida pela sala funcionaram numa partida de verdade entre dois computadores, em
29/12/2026 (`0.8.1-beta.6`). A câmera que acompanha o amigo foi conferida em foto.

| O quê | Endereço |
| --- | --- |
| Pedir para recarregar depois da morte: liga a marca 8 do `GameMan` (`[0x475AC00] + 8`). O estado em `[[0x4752F80] + 0x10] + 8` vira 4 quando a pessoa morre | `0x4D1BB0` |
| Quem olha esse estado a cada quadro e recarrega | `0x8F5D20` |
| Guardar a última fogueira (número do lugar de sentar) | `0x628960` |
| Escolher o mapa pela última fogueira, antes de recarregar | `0x4859B0(não usa, -1)` |
| Lugar que vale no lugar da última fogueira (-1 = nenhum) | `GameMan + 0xAD0` |
| Quem desenha a cena (`GameRend`, tabela `0x27D9ED0`) | `[FieldArea + 0x18]` |
| Câmera livre do jogo: ligada (1), controles dela desligados (1), e a câmera | `GameRend + 0xE0`, `+0xE4`, `+0xE8` |
| Há um menu aberto por cima do mundo (2; 0 = nenhum), em quem cuida deles (`MenuMan`) | `[0x4763258] + 0x54` |
| Câmera que segue o personagem (`ChrExFollowCam`, tabela `0x279DAD0`, conta de cada quadro `0x515790`) | `[[FieldArea + 0x28] + 0x60]` |
| Nela: inclinação e giro; mira travada (1); quanto alcança do lugar certo por quadro, e por quanto tempo ainda; por quanto tempo anda o mesmo que o personagem, sem girar em volta dele | `+0x140` e `+0x144`; `+0x2B0`; `+0x130` e `+0x134`; `+0x168` |
| Essa câmera sai sozinha de perto das paredes (1) | `0x455BA10` |
| Numa câmera: direita, cima, frente e lugar; depois a lente | `+0x10` a `+0x4F`; `+0x50` a `+0x5F` |
| Pose do corpo (`hkaPose`): esqueleto, juntas em relação à de cima (`+0x8`) e ao corpo (`+0x18`), 48 bytes cada | `[[módulos + 0x28] + 0x28] + 0x38` |
| Esqueleto (`hkaSkeleton`): ossos, nome e mais 8 bytes cada; a pessoa tem 110, e `Head` é o 78 | `+0x28` |
| Em janela, o jogo só oferece os tamanhos que cabem no monitor: as duas comparações | `0xEF9414` |
| A janela do jogo (`CSWindowImp`) e, nela, a resolução pedida em janela, a de tela cheia e o modo (0 = em janela) | `[0x489F118]`; `+0x68`, `+0x70`, `+0x78` |
| Compara, a cada quadro, o pedido (`+0x68`) com o que está em uso (`+0xB0`) e aplica o que mudou | `0xEF5590` |
| Corpo desenhado, com a armadura (`ChrAsmModel`), no personagem; nele, as matrizes de cada osso | `+0x20B0`; `+0x60` e `+0x78` |
| Monta essas matrizes a cada quadro, com as proporções do corpo | `0xC37670` |
| Ossos do modelo desenhado (136; `Head` é o 57): quantos e a lista, com o nome em `+0x20` de cada 0x30 | `[[corpo + 0x10] + 8]` `+0x18`, `+0x20` |

## Dois jogos no mesmo computador

Não dá. O jogo cria `Global\DarkSoulsIIIMutex` ao abrir e, se ele já existe, fecha. Visto: a segunda cópia fechou sozinha em menos de 1
segundo. A trava não foi contornada.

## Personagens criados (co-op)

| O quê | Onde (1.15.2) |
| --- | --- |
| Criador de personagens do jogo (`CSDebugChrCreator`) | `[WorldChrMan + 0x3018]`; pedido em `+0x110`, passo em `+0x48` e `+0x4C`, criado em `+0x1C8` |
| Identificador do criado | `0x1007000N`; lista em `WorldChrMan + 0x68` |
| Remover | `0x8DBC30(WorldChrMan, personagem)`: some na hora, e o lugar serve para outro |
| Não morrer por golpe | bit `0x1` em `[módulos + 0x18] + 0x1C0`. Vida 0 escrita direto mata assim mesmo |

- **Corpo com o rosto da pessoa** (`person.rs`, visto no jogo): o passo que monta o personagem (`0x89E020`) recebe uma ficha
  (`PlayerGameData`) vazia, preenchida pela classe e depois com o rosto, o sexo e a roupa do amigo. Tipo de personagem 0.
- **Invisível até dar um passo** (visto no jogo em 29/12/2026, `0.9.1`): o jogo tira do chão em que o personagem pisa o que desenhar. Quem
  nasce parado fica com o chão (`+0x38`) em -1 e as máscaras de desenho (`+0x1A5C`, `+0x1A7C`, `+0x1A9C`) em zero: tem corpo e colisão, mas não
  aparece. Ao andar, tudo se preenche. Por isso o amigo sem chão dá um passo sozinho (`friends.rs`, `first_step`).
- **Um inimigo nota alguém**: `0x41F590(alvos, personagem)`, com `alvos = [inteligência + 0x7AB8]`. Em `alvos + 0xCC`, 0 = não viu
  ninguém e 3 = em combate.
- **Quem um inimigo pode ver** (visto no jogo): a lista em `[0x4750A98]` (começo e fim), refeita por `0x4179B0` a cada 5 s só com o grupo da
  pessoa e as criaturas dos mapas. `0x4184B0` acrescenta um personagem. Fora dela, o amigo era invisível para todos (`awake.rs`).
- **Longe da pessoa**, os inimigos quase não pensam: `0x8DDFA0` decide quem atualiza no quadro; o bit 2 de `personagem + 0x1A08` é "sempre".
- **Emboscadas** (visto no jogo; `ambush.rs`): os roteiros comuns `200051xx` e `200052xx`, e os de cada mapa que fazem só isso, acordam o inimigo pela distância da pessoa.
  `0x4568F0` avalia um roteiro (número em `+0x28`), e `0x52E380(lista, número, conferência)` acha um personagem pelo número; 10000 é a pessoa.
  A ficha que os roteiros leem fica em `personagem + 0x2090` (`EventChrEntity`: tabela, número, dono); o amigo não tem uma.
- **O que o corpo do amigo faz** (visto no jogo; `asks.rs`): `0x991100` lê os pedidos em `+0x18` (antes) e `+0x10` (agora). O jogo só o chama
  para quem é controlado; para o amigo, nós chamamos. Rolar é `0x202000`; magia, `0x8000` e `0x10000`.
- Sem a ficha, o corpo do amigo é o `c1280`, no time 2. A 1 m de um vazio ativo, os golpes dele não tiraram vida.
- Ele só anda para onde olha, e leva até 1 s para dar meia-volta.
- **Vida 0 escrita num inimigo** é uma derrota normal: o jogo toca a queda e dá as almas a quem está jogando.
- Personagem com animação `-1` está **desligado**: aparece na lista, mas não no jogo, e golpe nenhum o acerta. Não serve para teste.
- Os golpes da pessoa são as animações `23030000`, `23030010` e `23030020` (os três da sequência com a espada).

## Chefes

O número é o da tabela `GAME_AREA_PARAM` do jogo mais 10.000.000. Só o do Iudex foi visto ligar numa vitória. Os outros 24 estão no
evento comum `970`, e o item que cada um entrega (quase sempre a alma com o nome do chefe) confere com o nome da nossa lista.

A lista está em `flags::BOSSES`, com o código do nome de cada um: a DLL mostra o nome no idioma do jogo.

### Como cada luta começa

Lido nos roteiros (EMEVD) dos mapas. A marca da derrota não acorda ninguém: cada luta tem o seu começo.

| Começo | Chefes | No co-op |
| --- | --- | --- |
| Tirar a espada | Iudex Gundyr | A marca `14000802` é dividida (`wake.rs`). **Visto no jogo** |
| A pessoa entra na arena ou chega perto | Vordt, Grande Árvore, Sábio de Cristal, Vigilantes do Abismo, Diáconos, Velho Rei Demônio, Sulyvahn, Yhorm, Aldrich, Armadura do Matador de Dragões, Oceiros, Campeão Gundyr, Wyvern Ancião, Alma das Cinzas, Guardião da Tumba, Príncipe Demônio, Halflight, Midir, Príncipes Gêmeos, Gael | Cada jogo começa a luta quando a sua pessoa entra. Só lido |
| Conversa, objeto ou sino, com uma cena que leva a pessoa junto | Dançarina, Wolnir, Friede, Rei Sem Nome | Não é dividido: cada um precisa fazer no seu jogo |

**Iudex.** O evento `14005810` espera a `14000802` e que ele se levante. Quem o levanta é a animação do gesto da pessoa, e por isso a marca
sozinha o deixava de joelhos. A DLL liga a marca e pede a animação 20002; uns 4 s depois o roteiro liga a `14000801`, a barra de vida e a
inteligência, e fecha a névoa. Isto só acontece com a pessoa dentro da região `4002805`: longe dali, a DLL guarda o pedido. O pedido fica só na memória:
fechar o jogo antes de entrar o perde, e a sala manda a marca de novo quando a pessoa volta para ela (visto no jogo, com um host de verdade: de joelhos ao
reabrir, de pé uns segundos depois). Ao pô-lo de joelhos, o
roteiro pode passar por cima da animação: por uns 15 s, a DLL a pede outra vez enquanto a luta não começa.

**Se o outro começar a luta.** Nestes chefes, quem não fez o gesto vê a arena sem o chefe, ou com ele parado, sem barra de vida, e o corpo do
amigo lutando sozinho. A derrota é dividida no fim. O que começa cada um, só lido:

| Chefe | O que começa |
| --- | --- |
| Príncipes Gêmeos | Entrar na região `3412846`, com a cena `34010010`; nas outras vezes, a `3412830` |
| Gael | Chegar a 120 m dentro da região `5112801`, ou acertá-lo: cena `51010005`. Depois, entrar na arena |
| Dançarina | A história da Emma (`13000881`, `13004890`), com a cena `30000010`. A marca mexeria na história dela |
| Wolnir | Tocar o cálice, com uma cena que leva a pessoa a outro lugar, em cada tentativa |
| Friede | Conversar (`74500300`) e usar o objeto, com a cena `45000000`. A marca sozinha fecharia a névoa com ela dormindo |
| Rei Sem Nome | O sino (`13200445`), e entrar na região `3202850` |

**O sino não é dividido.** Com a pessoa em outro mapa, a marca `13200445` e a versão 10 do pico foram ligadas e ela foi levada para lá: o chão de
nuvens não apareceu, e a luta não começou. Assim, ela ficaria com o sino já tocado e sem a luta.

### O chefe que um amigo derrotou com o mapa aberto aqui

O roteiro que esconde o chefe ou começa a luta só confere a derrota quando **começa**: ao carregar o mapa ou no descanso. Com a marca chegando
depois, o Vordt ficava de pé no portão, e a cena dele ainda tocava (visto no jogo). `beaten.rs` faz os roteiros que conferem essa marca, e que
o descanso faz recomeçar, voltarem à primeira instrução. Nunca no meio de uma cena; e só o que esconde o chefe não espera a pessoa sair de uma
luta. A regra foi conferida nos roteiros dos 25 chefes: acha o que esconde ou apresenta 24 deles, e a Dançarina fica de fora. No jogo, só o
Vordt foi visto. Como o chefe some sem cair, as almas dele vêm com a mensagem de vitória que a DLL mostra.

| Lugar | O quê |
| --- | --- |
| `0x4567A0` (roteiro) | Volta ao começo e limpa as condições. É a terceira função da tabela da classe `SprjEmkEventIns` |
| roteiro `+0x28`, `[+0x80] + 0x8`, `+0x88`, `+0xA0` | O número, o arquivo, a linha dele no arquivo e a **próxima** instrução (parado na 9, mostra 10) |
| instrução `+0x0`, `+0x4`, `+0x10` | O grupo, o número e onde estão os valores |
| linha `+0x8`, `+0x10`, `+0x28` | Quantas instruções, a primeira e se o descanso o faz recomeçar (1) |
| arquivo `+0x28`, `+0x78` | Onde ficam as instruções (`0x20` bytes cada) e os valores delas |

Se a luta daqui já tinha começado, esse roteiro acabou. O chefe então cai com vida 0, como numa derrota comum. Sabemos que ela começou porque a
pessoa está lutando ou porque ele saiu do lugar. O modelo dele vem do código do nome: 902240 é o c2240, de tipo 224000. Conferido no Vordt e no
Iudex; a Meialuz não segue essa regra.

## Fogueiras

A lista é do próprio jogo: tabela `BONFIRE_WARP_PARAM_ST`, em `SoloParamRepositoryImp` (variável em `0x4798108`, com nome
de classe) `+ 0xF10`, com 82 linhas. Em cada linha: a marca (`+0`), a entidade (`+4`) e o código do nome (`+8`; textos 200, e
232 e 272 nas expansões). A DLL lê a tabela ao abrir a partida.

A última fogueira usada está em `GameMan + 0xACC` (variável em `0x475AC00`): o número da entidade mais 1000. Sentado nela, a
pessoa está numa animação entre 68000 e 68999, que só o rodízio de animações mostra: em `+0xD0` fica 0 (medido em 29/12/2026).

**Um mapa, duas versões.** O cemitério (`m40_00`) é também o cemitério escuro, do Campeão Gundyr. O evento comum 231 deixa a escura valendo (10)
sempre que a pessoa está em outro mapa. Quem morria longe e voltava numa fogueira de lá caía na versão errada (visto no jogo). A viagem do próprio
jogo (`0x486A20`) grava a versão pedida em `GameMan + 0x10`, e a DLL agora faz o mesmo: `40000000` para as fogueiras `4001950` a `4001952`, e
`40000010` para `4001953` e `4001954`. A versão de cada mapa fica em `[[FieldArea + 0x10] + 0x20]`, `0x70` bytes por mapa (número em `+0x8`,
versão em `+0x64`), e em `GameMan + 0xC6E`, 2 bytes por mapa.

## A suavização de bordas (lido no executável 1.15.2; falta ver no jogo)

| Onde | O quê |
| --- | --- |
| `0xCED9A0`, chamada a cada quadro por `0xDFDD20` | Leva as opções de imagem pedidas a quem desenha |
| `0x23660(quem desenha, doze números)` | Recebe as opções (`+0x5320`); o quadro seguinte aplica as que mudaram (`+0x52F0`). É onde a DLL entra (`smooth.rs`) |
| Os números | 0 textura, **1 suavização (0 ou 3)**, 2 SSAO, 3 profundidade de campo, 4 borrão, 5 sombra, 6 luz, 7 efeitos, 9 reflexo, 10 água, 11 sombreado |
| `0xEF80A0` | Traduz o `GraphicsConfig.xml` nesses números (suavização em `+0x20` das opções lidas) |

Ela roda em listas montadas à parte, depois que o pós-processo termina e antes do HUD. Por isso o Kit copia a imagem sem o HUD de novo depois delas
(visto no jogo): antes, a do headset ia sem suavização, e os contornos claros apareciam no painel do HUD.

## Mapas carregados juntos

`WorldChrManImp + 0x20` tem uma área por mapa (`0x138` bytes cada; o código do mapa em `[área + 0x8] + 0x8`). Só as que o jogo carregou têm
personagens (`+0x80`). O log diz quais são cada vez que mudam: `mapas carregados: m30_00 + [m30_01]`. **Falta medir no jogo** quais ficam
juntos em cada portão.

## Portas, atalhos e baús

Não há uma tabela só: cada mapa traz a sua lista, e o jogo a guarda enquanto o mapa está carregado.

- Mapa carregado: `[MsbRepositoryImp]` (variável em `0x47970B8`, com nome de classe), até um bloco que começa por `MSB `.
- Parte `EVENT_PARAM_ST`, linhas do tipo 7 (`+0xC`). Em `[linha + 0x20]`: entidade (`+0`), a peça do mapa (`+4`), a ação
  (`+8`) e a **marca** (`+0x10`; 0 = não fica guardada).

Do mapa inicial (`m40_00`):

| Marca | O quê | Peça |
| --- | --- | --- |
| 64000260 | Porta da arena do Iudex, pela frente (provada) | `o400005_1000` |
| 64000261 | A mesma porta, por trás | `o400005_1001` |
| 64000250, 64000251, 64000252 | Portas da torre do sino | `o400340_1000` a `1002` |

Os elevadores e baús desse mapa têm marca 0 nessa lista: o estado dos elevadores fica no roteiro do mapa (abaixo), e o do baú, na marca de
recebido do tesouro que está dentro dele. As listas dos
outros mapas só aparecem com eles carregados.

### Abrir um baú (lido no executável 1.15.2; falta ver no jogo)

| Onde | O quê |
| --- | --- |
| `0x27884E8` | A classe `SprjObjActOneState`, dos que se usam uma vez. Porta `0x27885B8`, vai e volta `0x2788688`, porta de um lado `0x2788758` |
| Nela | `+0x8` posição, `+0xC` número do evento, `+0x50` corpo, `+0x54` estado (0 fechado, 3 na animação, 4 usado), `+0xA9` tipo, `+0xAC` lado |
| `0x4BB710` | "Outro jogador usou isto", o tratamento da rede do jogo. É a que usamos (`open.rs`) |
| Usável (linha do tipo 7) | `+0x4` peça, `+0xC` tipo: 0 uma vez, 1 porta, 2 vai e volta, 3 porta de um lado |
| Tesouro (linha do tipo 4) | `+0x8` peça, `+0x10` lote, `+0x40` dentro de um baú |

Ao carregar, o jogo cria todo baú fechado e o roteiro reabre os que a pessoa abriu. A regra (`chests.rs`): baú fechado com o tesouro já recebido se
abre. Ela não entrega nada, e por isso o item não vem duas vezes.

### Elevadores, alavancas, paredes falsas e celas

Lido nos roteiros dos mapas (`event/*.emevd`). As listas inteiras estão em `conectores/darksouls3/rust/dll/src/levers.rs`.

- **Elevadores e pontes que giram** (26): a marca diz de que lado estão, e o roteiro espera que ela mude para tocar o movimento. Gravar a
  marca leva a plataforma. Exemplo: `14000400`, a da torre do sino. O do Assentamento (`13100250`, roteiro `13105210`) só grava a marca depois que a pessoa
  chega e sai: a DLL avisa a sala pelo passo do roteiro, na partida (`levers.rs`).
- **O que acontece uma vez** (110): portas de roteiro, celas, paredes falsas, alavancas, escadas e pontes. O roteiro confere a marca ao
  começar; por isso, quando ela vem de um amigo, ele volta ao começo. As de porta (como `14000410`) só tiram o aviso de botão: quem abre a
  porta é a marca dela mesma (`64000252`), e o aviso à pessoa sai só desta.
- **De fora**: a cena da Dançarina (`13000881`, `885`, `896`), a da bandeira (`13100330`, `331`), a de Friede (`14500620`) e o sino
  (`13200440`, `445`), que mexem em mais do que uma peça.

### Personagens da história

Cada um tem vinte marcas seguidas, de `1000` a `1999` (`tale.rs`). As quinze primeiras dizem em que ponto da história ele está, e só uma fica
ligada. Das cinco seguintes, a segunda e a terceira são a raiva, e a quarta é a morte. A sala divide o ponto e a morte; a raiva e as conversas são de cada um.
Quatro mortes ficam de fora, porque eles voltam depois de mortos: a Guardiã do Fogo (`1018`) e Ludleth (`1038`), que o roteiro traz de volta ao
carregar, e André (`1178`) e a Serva (`1198`), que voltam bravos. O nome de quem morreu vem dos textos do jogo (`NAMES`, em `tale.rs`).
Vale a partir do próximo carregamento ou descanso. Se o host passou por vários pontos antes de alguém entrar, vale o de número maior.

### Abrir e acender na hora

Executável 1.15.2; vale o endereço a partir do começo dele. Visto no jogo, em quem só recebeu a marca: o portão `64000250` abre e a pessoa
passa; a fogueira `14000001` acende, e ela descansa. Só lido: as portas e fogueiras dos outros mapas, e a fogueira de um mapa não carregado.

**Objetos que se usam.** Numa porta, a marca **é** o estado: ligada, o jogo já a trata como aberta, mas só a desenha aberta ao
carregar o mapa. Por isso a marca sozinha não abria a porta do amigo.

| Endereço | O quê |
| --- | --- |
| `0x4752F20` | Quem cuida deles: quantos blocos (`+0x20`) e a lista (`+0x28`, `0xC0` bytes cada) |
| bloco `+0x78`, `+0x80` | Os objetos (`0x130` bytes cada) e quantos são |
| objeto `+0x50`, `+0x54` | O corpo (-1 = nenhum) e o que faz (0 parado, 3 na animação, 4 terminou) |
| objeto `+0x88`, `+0xAC` | O estado, com a marca em `+0x10`, e o lado (0 = o principal) |
| `0x27885B8`, `0x2788688`, `0x2788758` | Os estados que guardam a marca. O de `0x27884E8` não a guarda |
| `0x4BB710` | "Outro jogador usou": bloco, posição, personagem (-1 = ninguém), estado novo. É a que usamos |
| `0x4B39B0` | O que o jogo faz ao carregar o mapa: põe direto na posição final, sem avisar os roteiros |
| `0x4BE7B0` | A pessoa usa: troca o estado. Com a marca já ligada, **fecharia** a porta |

**Fogueiras.** A marca só libera a viagem. O que acende é o nível da fogueira, que o save guarda à parte.

| Endereço | O quê |
| --- | --- |
| `[0x4756E48] + 0xBB0` | O nível de cada fogueira, pela entidade |
| `0x545C30` | Lê o nível (0 = apagada) |
| `0x546D50` | Pede que a fogueira (entidade) se acenda no próximo quadro: faíscas, chama, nível e marca. Só com o mapa carregado. É a que usamos |
| `0x546C30` | Só põe o nível (entidade, 0). Usada quando o pedido não acende em 2 s: o mapa não está carregado |
| `0x546D30` | Pede às fogueiras do mapa que se desenhem de novo no próximo quadro |
| `0x770440` | Depois de acender, liga a marca da tabela de viagem |

Sozinho, o texto do botão continua "Acender a fogueira" até o primeiro toque, que já abre o descanso. O texto vem da linha 6100 da tabela de
botões (`SoloParamRepositoryImp + 0xAD8`, texto em `+0x30`): perto de uma fogueira que um amigo acendeu, a DLL põe ali o da linha 6101,
"Descansar na fogueira" (`notice.rs`), e desfaz ao sair de perto. Quem já estava com o aviso na tela continua lendo o antigo até dar alguns passos e
voltar (visto no jogo); o toque, nos dois casos, já abre o descanso.

**Muralha Alta, duas viagens com o mesmo nome.** `13000000` (fogueira 3001960, escondida) é a provisória, de quem chega pela espada; `13000009` (3001950) é
a de verdade. O roteiro `13000210` desliga a primeira quando a segunda liga. A sala a ligava de novo, e a lista de viagem mostrava as duas (relatado em
29/12/2026). Nos roteiros lidos, é a única fogueira que outra desliga.

## O mapa de quem morreu e assiste

O jogo mostra os pedaços do mapa em volta de `[mundo + 0x150]` ou, se for 0, da pessoa (`0x8D9D70` faz essa escolha para os outros). É o lugar próprio
do jogo para dizer quem é seguido, e ele mesmo o zera quando esse personagem sai do mundo (`0x8E6760`). Enquanto a pessoa caída assiste, `fallen.rs` põe
ali o corpo do amigo e, no fim, tira. O corpo caído, a mancha e as almas ficam onde estão. E a sala mede as distâncias a partir de quem é assistido
(`Room::watched`): antes, um amigo a mais de 90 m do corpo caído ficava parado para quem assistia.

Provado no jogo em 29/12/2026: com a pessoa morta na primeira fogueira da Muralha Alta e o amigo a 113 m, o lugar dele apareceu inteiro, com chão; ao
voltar, o jogo seguiu a pessoa de novo.

## A escada, beber e aparar: os eventos do corpo

Todo movimento começa por um evento com nome (`W_LadderUpLeft`, `W_ItemDrinkStart`, `W_DamageParryEnemy1`), e todos passam por uma função só. Por isso
não há lista de animações: a sala ouve o nome e o repete no outro jogo (`events.rs`, `mb-coop::Deeds`).

| Onde | O quê |
| --- | --- |
| `0xD913E0(fila, evento)` | Todo evento de todo personagem; o evento começa pelo número dele, de 4 bytes, e tem 24 |
| `[[[personagem + 0x1F90] + 0x28] + 0x10] + 0x28` | O gráfico de movimentos do personagem |
| Nele | `+0xB8` a fila; `+0xA0` os nomes: `+0x40` os endereços (o bit 0 é uma marca), `+0x48` quantos são. O número é a posição do nome |

O corpo do amigo repete só `W_Item...`, `W_QuickItem...` e `W_Ladder...`; um inimigo, só `W_DamageParry...`, uma vez a cada 1,5 s. Na escada quem move o corpo são os
próprios degraus, 0,5 m cada, e a sala não o empurra. Quando o amigo sai dela e o corpo daqui não, vale `W_Idle`.

Provado no jogo em 29/12/2026, pelo caminho da sala: beber estus (50110, 50111, 50112, com o brilho da cura), entrar na escada (28100), subir e descer
degrau a degrau (28012, 28011, 28022, 28021) e sair em pé; o amigo que apara atordoa o inimigo daqui na hora (8500), e a pessoa que apara manda o aviso
uma vez. Escorregar na escada foi ouvido, mas não repetido até o fim. Os outros itens usam a mesma regra e não foram vistos um a um.

As escadas de cada mapa são registradas pelo roteiro dele: instrução (2009, 0), com o número da peça no terceiro valor.

Em lugar apertado, a câmera do jogo olha reto para baixo (-90°) e a frente dela não aponta para lado nenhum. Em VR, a direção da vista sai do lado direito dela.

## O inimigo que vira outro

Os roteiros comuns `20005415` e `20005417` (Muralha Alta, Castelo de Lothric e Cemitério das Cinzas) escondem o monstro, esperam a pessoa chegar perto e a
luta começar, tocam `3010` no soldado e, no efeito 100 dela, trocam um pelo outro. Valores recebidos: a marca da derrota, o soldado, o monstro, as duas
animações de levantar, a casa, as marcas "levantou" e "virou". Cada jogo decidia isso só pela própria pessoa: no de quem hospeda virava antes (relatado em
29/12/2026). Agora um amigo conta neles, e em todo roteiro que só acorda, mostra ou troca inimigos (`ambush.rs`): `13105230`, `13205330`, `13205340`,
`13415350` e `13505270` entraram pela mesma regra. Ainda sem prova no jogo; pode sobrar a diferença da conexão.

## De quem cada inimigo vai atrás

Visto no jogo em 29/12/2026 (`prey.rs`). O inimigo guarda uma lista de quem conhece e ataca o de maior nota; quem já é o alvo ganha perto de 50 a mais,
e por isso ele quase não troca.

| Endereço | O quê |
| --- | --- |
| `0x4213B0` | A escolha: recebe `alvos + 0x10` e devolve o conhecido de maior nota (a partir do `+0x20` dele) |
| conhecido `+0x10`, `+0x30`, `+0x50` | O próximo, a nota e o número do personagem |
| `0x2760500` | A classe de um adversário; as outras são sons, lugares e companheiros |

Entre a pessoa e os amigos, a DLL troca o escolhido pelo mais perto (`mb_coop::prey`), só se o inimigo já o conhece. Com o amigo mais perto, os
golpes para o lado dele passaram de 26 em 255 para 155 em 182.

**A nota do jogo** (`0x41A3C0`, lida em 02/01/2027): (1 - distância / 1000) x (1 + ferimentos recentes) x (1 + tempo como alvo), mais 50 para quem já é o alvo, mais a coluna
`+0xF8` de cada efeito preso na pessoa (quase sempre 0; 10 no efeito 5600).

**Ver alguém** (`0x41F5D0`): o inimigo confere, de cada um da lista, a distância, o ângulo, o redutor dos efeitos (`+0xFC`), o chão escuro (`personagem + 0x1AC1`), o tamanho do
corpo e a posição. Medido lado a lado, tudo é igual no corpo da pessoa e no do amigo. Em 7 inimigos, 2 viram os dois juntos, 1 viu a pessoa antes, 2 viram só o
amigo e 2 ninguém: não há vantagem para quem hospeda.

**A vida com mais gente:** o efeito recém-posto fica pendente (`+0x1C`, bits `0x800C0003`) e a conta da vida o pula. Por isso ela é refeita um passo depois. Visto no jogo:
68 → 85 e 130 → 163 com duas pessoas.

## Os invasores que o jogo manda (`invaders.rs`, `acts.rs`)

O invasor (modelo `c0000`) já está no mapa de todo mundo, desligado (bit 1 de `[personagem + 0x18] + 0x20`). O roteiro comum `20005750` só o chama para
quem está em brasa (efeito 490) e entra na área dele; por isso, antes, o outro jogo ficava com ele invisível. Ligar a marca "chamado" basta para o roteiro
`20005721` ligar o corpo, no lugar certo, com a mensagem do jogo (visto em 02/01/2027 com Heysel e Hodrick).

- **Marcas dos comuns**, a partir da de "morto" (`13300180`): chamado `+4000`, foi embora `+5000`. Personagens: 3300180 e 3300182 Heysel, 3300184 e 3700194 Sombra
  Pálida, 3500194 Kirk, 3700193 Creighton, 3800196 Tsorig, 3900192 Alva, 4000197 Kriemhild.
- **Hodrick** tem roteiros próprios: 3100190 (começa 13105160, está aqui 13105161, morto 13100720, sair 13105162) e 3300170 (13305160, 13305161, 13300160,
  13305162). **Ariandel:** 4500176 (14505185, 14505186, 14500176; não vai embora).
- O número de um personagem nos roteiros: `[personagem + 0x2090] + 0x08`. Hodrick luta nos times 30 a 32, e os outros no 16.
- **Golpes:** ele luta com os movimentos de quem joga (`W_AttackRightHeavy1Start`, `W_MagicFireRight`), que dependem da arma na mão. Cada golpe viaja com o número do
  movimento, a arma de cada mão, o jeito de segurar e o feitiço. A inteligência dele aperta os mesmos botões que uma pessoa (`asks.rs`): na cópia, só defender e correr passam.
- **Os ajudantes de sinal branco** (`20005701` e `20005720`) tinham o mesmo problema, e seguem a mesma regra: são 30, em 12 mapas. O lado deles é o de quem joga, e a
  cópia não deve tirar vida dos inimigos (pelo código; falta ver no jogo). Visto em 02/01/2027 com Albert (`3000190`), num computador só: ligar, repetir golpes e ir embora. Falta ver com dois.

## As armas que não estão na mão (`worn.rs`)

Lido no executável 1.15.2 e visto no jogo em 02/01/2027.

- O jogo carrega o modelo das seis armas. `0xC39B50` monta cada uma no corpo e desfaz as que não estão escolhidas. O nosso gancho entrega uma cópia das armas da
  pessoa com aquela como a escolhida, e depois põe a peça no lugar do `carry.rs`.
- **A peça guarda o endereço dessas armas e o lê a cada quadro** (`0xC39300` chama `0x868E70`): a cópia tem de durar para sempre. Com uma que sumia, o jogo caiu em
  `0x868E81`. Com a fixa, 24 trocas de arma em dois mapas passaram.
- O ponto do corpo de cada arma está em `WepAbsorpPosParam`, na linha dada por `EquipParamWeapon + 0x170`: **`+4` é a mão direita e `+6` é a esquerda** (`0xE3F9D0`).
- O chute é `W_AttackRightLightKick`, a animação `030100` de cada família de arma: frente e golpe leve ao mesmo tempo, com o analógico solto antes.

## A defesa e a morte do amigo

Visto no jogo em 29/12/2026, com o corpo de um amigo:

- Os 64 escudos do jogo, no pedido `0x4`: pequenos 19020, médios 19000, grandes 19010 e tochas 19030 (alguns escudos usam a de outro grupo). Com as duas mãos, 15019000 e 10019000. Nos
  escudos, armas e estilos provados na mão da pessoa, o botão dá sempre o `0x4`.
- Com a proteção tirada (`world::mortal`) e a vida em zero, ele cai com a 17002 e fica no chão.

## O inimigo que só existe no jogo de quem hospeda

Criado aqui a pedido, ele nasce no time certo (6) e obedece ao nosso rumo, mas **sem a inteligência do jogo** (`[personagem + 0x58] + 0x320` vazio).
Por isso `Being::hostile` não exige inteligência de quem nós criamos: exigindo, a DLL dava sempre o golpe 3000 no lugar do certo (medido em
29/12/2026: 6 de 19 golpes iguais aos do host; depois, 26 de 26).

## Mais de uma pessoa, e a jornada (lido no executável 1.15.2; falta ver no jogo)

| Onde | O quê |
| --- | --- |
| `SoloParamRepositoryImp + 0x1588` | `MultiPlayCorrectionParam`: em cada linha, o efeito para dois, três e quatro jogadores (`+0`, `+4`, `+8`) |
| linha do personagem `+0x1D0` | A linha dele nessa tabela |
| `0x8856C0(personagem)` | Quem põe o efeito com a rede do jogo ligada. Só lida: ela conta as pessoas da sessão, que aqui não existe |
| `0x88F710(quem recebe, efeito, quem dá)` | Prende um efeito. É a que usamos (`terms.rs`) |
| `0x9FE270(lista de efeitos, tipo)` | Acaba com os de um tipo (`+0x156` na linha do efeito). O de mais jogadores é `0x11A` |
| `0x9E4AE0([[personagem + 0x1F90] + 0x18], 1)` | Refaz a vida cheia, mantendo a proporção |
| `GameDataMan + 0x78` | A jornada da pessoa (0 = a primeira). Vai para o save: a DLL só lê |
| `0xE27CD0(resposta)` | Quanto a jornada multiplica (`ClearCountCorrectParam`), consultado na hora. Desviado para a de quem hospeda |
| `0x7A1C83` | A pergunta "está nesta jornada?" dos roteiros: põe no mundo quem só existe a partir da segunda. Desviada também |

Os itens (`0x7BCAA0`) e o efeito da jornada na própria pessoa (`0x8B7A10`) continuam na jornada de cada um.

## O golpe do corpo do amigo

O efeito permanente `139990` do corpo aponta para uma linha da tabela de efeitos (`SoloParamRepositoryImp + 0x4A8`). No corpo do amigo, a DLL
troca esse ponteiro por uma cópia da linha com o ataque em 0 (`gentle.rs`); a tabela do jogo e a pessoa não mudam.

| Lugar | O quê |
| --- | --- |
| personagem `+0x11C8`, depois `+0x8` | O primeiro efeito dele |
| efeito `+0x68`, `+0x78` | A linha e o próximo efeito |
| linha `+0x48`, `+0x4C`, `+0x50`, `+0x54`, `+0x1E4` | Multiplicadores do ataque físico, mágico, de fogo, de raio e de trevas |

Medido a cada 5 ms: mesmo com a cópia em 1, a espada e o arco do corpo do amigo não tiraram vida nem fizeram o inimigo reagir. A cópia é só uma
garantia, e o efeito dela não pôde ser medido. Feitiço (catalisador `13060000`, magia `1300000`, pedido `0x8000` por uns 0,8 s): o corpo ergue o
catalisador e o brilho sai (visto no jogo). Solto em 0,1 s, nada acontece.

A animação de agora está em `[módulos + 0x10] + 0xD0`. De `+0x20` a `+0xB0` há um rodízio com as últimas dez
(16 bytes cada: a animação, de onde a onde neste quadro e a duração; `+0xC4` = a posição da última), de várias camadas do corpo. Só ele mostra o que não é
golpe nem andar, como o rolamento (27115, 27117), e é dali que saem os gestos da pessoa. Um golpe não serve: lido
ali, um golpe às vezes some e aparece 40000 ou 20010 no lugar.

## O que o corpo de um jogador faz por ordem do jogo

O número pedido em `[módulos + 0x58] + 0x20` toca uma animação. Os números que o corpo aceita estão na memória do jogo, como nomes `W_Event<número>`
(lidos em 29/12/2026; tocá-los no corpo do amigo só tem teste de unidade): 60000 a 62999, portas, alavancas, pegar item; 63000 a 63070, sumir e surgir numa
viagem (não são repetidas); 68000 a 68101, a fogueira; 80000 a 85601, os gestos. Chefes: 20000 a 20029 e 7000 a 7522, cenas e mudanças de forma. A cópia de qualquer inimigo repete essas duas
faixas, menos quando já está na mesma animação (`friends::lacks`).

**Os golpes e as esquivas de um inimigo** (lido e medido em 02/01/2027). A lista de nomes é uma só para o jogo inteiro: 61 tipos de criatura de 14 mapas têm os
mesmos 3.945. Os golpes são `W_Attack<número>` (3000 a 4700) e as esquivas `W_Step<número>` (6000 a 6200). Num corpo com variação (a zarabatana, 124011), a animação
aparece com milhões na frente (1003005), mas o pedido é sempre o número sem eles: com eles, nada toca. Pelo número, a esquiva não sai, e 46 golpes (3050 a 3082, 3105 a
3125, 3300, 3900...) não têm `W_Event`. Por isso a cópia dispara o nome (`world::enemy_move`), como a inteligência do jogo.
O golpe pelas costas e o contra-ataque depois de aparar não têm número nessa lista: são agarrões (abaixo).

**O golpe pelas costas** (um, medido em 29/12/2026): a pessoa faz o golpe comum (pedido `0x1`) e, uns 0,26 s depois, passa à 20030400 (arma 20, 30400), que só o
rodízio mostra, por 3 s; no mesmo instante o inimigo (110080) passa à 11000. Quem decide é cada jogo, pelo lugar dos dois corpos: por isso, em dois
mundos, o mesmo inimigo podia ser agarrado duas vezes. A saída está em "Os agarrões".
O contra-ataque depois de aparar também sai do pedido `0x1`: o corpo do amigo aparou (150032100) e, 1,2 s depois, no jogo do host, deu só o golpe comum
(23030000), sem passar a uma animação de agarrar. Os números de quem o faz e de quem o sofre ainda não foram lidos.

**Os agarrões** (lido no executável 1.15.2 e provado no jogo em 29/12/2026). Todo golpe que prende dois corpos passa por aqui, com qualquer arma:

| Onde | O quê |
| --- | --- |
| `[módulos + 0x88]` | O módulo de agarrões do personagem (`SprjChrThrowModule`); em `+0x28`, o agarrão dele (`ThrowNode`) |
| No agarrão | `+0x00` o dono, `+0x10` a linha da tabela, `+0x18` o papel (0 livre, 1 agarra, 2 é agarrado), `+0x20` o outro |
| `0x5FB0C0` | Prende os dois: (agarrão de um, agarrão do outro, linha, 0, 0, -1). Devolve a linha, ou -1 |
| `0x9ED6F0` | A escolha do próprio jogo, pelo lugar dos corpos; termina chamando a de cima |
| `0x7F73C0` | O endereço de uma linha: `+0x00` e `+0x04` = o corpo de cada um (`personagem + 0x6C`), `+0x24` e `+0x28` = as animações |
| `[0x475A7A8]` | Quem cuida de todos (`ThrowMan`) |

Quem decide é o jogo da pessoa envolvida; o outro prende os mesmos dois (`grab.rs`). Enquanto dura, a sala não move nenhum deles.

**Quem morre preso no golpe** fica no chão, sem levantar, só se o jogo souber que foi o golpe que o matou: `0x9EC2D0([módulos + 0x88])` muda os papéis para
5 (matou) e 6 (morreu). É a função que o jogo chama nas próprias partidas pela rede. Sem ela, a vida zerada durante o golpe levava o inimigo da 11000 à 10000:
levantava e caía de novo. Com ela, da 11001 à 10001. As duas foram medidas com o corpo do amigo agarrando, em 29/12/2026 (`grab::dies`).

**Os pedidos ao corpo são 25**, um por bit (o laço de `0x991100` vai até `0x19`). Os que a sala não manda, fora usar e pegar, vão para o log.

**Os que rezam na Muralha Alta.** Os roteiros `13005200` a `13005240` e `13005510` do `m30_00` os levantam (20000 a 20002) e terminam. Eles ficam parados
na 30000, mesmo com o alvo a 1,5 m (medido em 10 deles). Os que lutam se levantam com 17xx.
Os cinco primeiros esperam a pessoa (10000) chegar perto de cada um, no jogo dela: visto numa partida, ele se levantou só para quem chegou perto, e mais tarde
para o host. Agora um amigo vale como a pessoa em todo roteiro que só
acorda inimigos, de qualquer mapa: `ambush.rs` lê as ordens dele, e aceita só animação, inteligência, efeito, gravidade e colisão. Conferido nos roteiros comuns
e nos da Muralha Alta: pega estes e mais o `13005025` e o `13005535`, e nenhum de chefe, névoa, porta ou conversa. Ainda não visto no jogo.

**A fogueira do Santuário.** A `14000101` é dividida, e o `14005101` volta ao começo quando ela vem de um amigo (`levers::SHRINE`). Ainda não visto no jogo.

## O dragão da Muralha Alta

Entidade 3000850, tipo 314110. Lido nos roteiros do `m30_00`; ainda não visto a dois no jogo.

| Roteiro ou marca | O quê |
| --- | --- |
| `13005480`, `13000480` | Pousa (20003) quando a pessoa entra na região 3002620, ou quando a marca liga. A marca é dividida |
| `13005485` | O fogo (20001) com a pessoa na região 3002621 |
| `13005486` a `13005494` | Conforme a região da pessoa, põem nele os efeitos 11003 a 11011, que guiam o fogo |
| `13005481`, `13000481` | Com pouca vida, vai embora (20007) e dá o lote 31410000. A marca não é dividida |

Nesses roteiros um amigo vale como a pessoa (`ambush.rs`).

## Correr e disparar

O rumo de um personagem (`+0x10` e `+0xA0` de quem decide o movimento dele) tem a força no comprimento: 1 = correndo (animação 22100, 3,9 m/s),
2 = disparando (22200, 5,8 m/s). O pedido `0x20` sozinho não faz o corpo do amigo disparar. O pulo é o
pedido `0x4000`, por um quadro, com o `0x20` apertado (animação 27410, visto em 4 pulos da pessoa); rolar é `0x202000`. Um rolamento sai para onde o corpo olha no
começo dele. Medido em 29/12/2026.

### Marcas que o jogo liga sozinho

Na primeira vez em que a pessoa chega a alguns mapas, um roteiro liga marcas sem ninguém ter feito nada. No Calabouço de Irithyll, o `13900465` liga 14 celas; nas
Catacumbas, o `13801200` liga a ponte. Elas saíram da lista dividida: avisariam "abriu uma cela" sem ninguém ter aberto. Os elevadores são postos no
lugar de partida por roteiros (`13000410`, `13100200`, `13300400`, `13500400`, `13500410`, `13700220`, `13900410`, `14000401`, `15100519`), que ligam a marca com o
próprio número ao terminar. Antes disso, a DLL não conta o lado daquele elevador (`levers.rs`): a primeira visita de um não mexe no mundo do outro. Lido nos
roteiros e coberto por teste, não visto no jogo.

## O que o jogo tem na tela

Nossos avisos e a vida dos amigos saem da frente nessas horas (`screen.rs`); os avisos novos esperam (`notice::hold`).

| O quê | Onde |
| --- | --- |
| Uma cena está tocando | `[[0x4791248] + 8] + 0x154`, primeiro bit. É o que o jogo pergunta em `0xCE2790` |
| O mundo rodou no último quadro; 0 = tela de carregamento, ou menu | `[0x47884A8] + 0x4D` |
| A opção de HUD da pessoa; 0 = desligado | `[[0x47572B8] + 0x58] + 0x11` |

## Os braços e a arma (1.15.2, visto no jogo)

| O quê | Onde |
| --- | --- |
| Gerar a pose, a cada quadro | `0x9A3CF0` gera, `0x9A3960` copia para a `hkaPose`; a física, o acerto e o desenho leem depois |
| Os ossos do braço direito | clavícula 79, braço 81, antebraço 83, mão 86, arma 103; esquerdo: 48, 50, 52, 55, 72 |
| Quantas vezes mais depressa o corpo se anima | `SprjChrBehaviorModule + 0xA58` (1,0 é o normal) |
| Como as armas são seguradas | ficha da pessoa `+ 0x2B8`: 1 uma em cada mão, 2 a esquerda com as duas, 3 a direita com as duas |
| O tipo de dano de um golpe | `AtkParam_Pc + 0x75`: 1 corte, 2 pancada, 3 estocada, 4 comum; `+ 0x77` o que se ouve: 0 corte, 1 pancada, 2 estocada |
| Que golpe é cada um | `BehaviorParam_PC`, linha 100000000 + variação da arma (`EquipParamWeapon + 0x00`) x 1000 + o golpe; em `+ 0x0C`, a linha do dano. O que a variação não tem vem da família (a centena dela) |
| O ataque físico da arma | `EquipParamWeapon + 0xC4` |
| Criar um projétil | `0x980F60` (gerente, resposta, pedido); flecha e feitiço passam por ele. No pedido: dono `+0x00`, linha `+0x10` (feitiço; a flecha traz -1), ponto do corpo `+0x18` (58 arco, 10180 cajado), matriz 3x4 do lugar `+0x40`, a do corpo `+0x70` |
| A direção do projétil | com um ponto do corpo, o jogo refaz o lugar e a direção a partir do personagem (`0x9727B0`), e a matriz do pedido não vale; com -1, vale ela |
| Os itens rápidos | ficha da pessoa `+ 0x490`: dez de 8 bytes (o punho, que começa com `0xB` e traz o código embaixo; o lugar na mochila); `+ 0x4E0`: o escolhido |
| Os feitiços preparados | ficha `+ 0x470`, e nele a lista em `+ 0x18` (14 de 8 bytes) e o escolhido em `+ 0x88`. Nomes nas tabelas de texto 14, 214 e 254 |
| O osso que leva a arma | `L_Weapon` e `R_Weapon`, filhos da mão: movê-los leva o modelo, sem mudar o equipamento |
| Um cajado, e não talismã, sino ou chama | `EquipParamWeapon + 0x00` = `0x1005` (todos são da família 41) |
| A família da arma (`wepmotionCategory`) | `EquipParamWeapon + 0xE3`; é o começo do número das animações dela |

Famílias: 20 adaga, 23 espada reta, 25 espada grande, 26 espada enorme, 27 rapieira, 28 curva, 29 katana, 30 machado, 32 machado grande, 33 martelo,
35 martelo grande, 36 lança, 38 alabarda e foice, 41 cajado, talismã e sino, 42 punho e garra, 43 chicote, 44 arco, 45 arco grande, 46 besta,
47 escudo grande, 48 escudo, 49 tocha. Lidas da tabela do jogo e cruzadas com os nomes das 296 armas.

## As partes do corpo dos chefes (`parts.rs`)

O roteiro dá vida própria a uma parte do corpo com `2004[22]` (personagem, número, parte, vida), a refaz com `2004[23]` e espera que ela acabe com `4[6]`. Essa
vida fica fora da do chefe; antes, cada pessoa quebrava tudo no jogo dela. Lido no executável 1.15.2 e nos roteiros.

| Onde | O quê |
| --- | --- |
| `[[0x4752F80] + 0x20]` | `SprjEventPartsDamageCtrl` (tabela `0x278E168`): 40 partes a partir de `+0x08` |
| parte `+0x00`, `+0x04`, `+0x08`, `+0x0C`, `+0x10` | A vida dada pelo roteiro, a cheia, a de agora, o número e o personagem |
| `0x4682A0` (parte, dano, proteção) | O golpe: desconta de `+0x08` |

| Chefe | O que quebra |
| --- | --- |
| Grande Madeira Apodrecida (3100800) | 8 partes com ovos, 150 a 780 |
| Alto Lorde Wolnir (3800800) | Pulseiras, 211 a 634 |
| Yhorm (3900800) | 2, de 400 |
| Dançarina (3000899), Antigo Rei Demônio (3800830), Oceiros (3000830) | 1, de 400, 282 e 193 |
| Rei Sem Nome (3200850), Midir (5100850) | 1, de 350 e 1024 |

Vidas de 9999 para cima só mudam o dano: a parte não quebra. Há outras em inimigos comuns (3010830, 3010831, 3700240 a 3700242), que seguem a mesma regra.
A sala conta cada décimo perdido. Quem entra ou volta no meio da luta só recebe o que for tirado dali em diante.

## Os sorteios dos chefes (`draws.rs`)

`2003[17]` chama `0x4759A0` (marcas, primeira, última, lado), que liga uma marca ao acaso. Nos 25 chefes, dois usam: os Diáconos (`13504810` a `13504842`, quem fica
com a alma) e o Sábio de Cristal (`13304870` a `13304884`, onde reaparece). Com a sala aberta, o próximo sai do anterior, e a ordem muda com o dia. Quem entra
no meio da luta pode ficar com uma ordem diferente até ela recomeçar.
