# ModBridge — Dark Souls III

> Para jogar: [guia do Dark Souls III](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/darksouls3/README.md).

Só uma DLL nossa, em Rust, sem outros mods. Conhece a versão 1.15.2 (Steam). O código fica em `bridge/adapters/darksouls3`
(o lado do bridge) e `conectores/darksouls3/rust/dll` (dentro do jogo).

## Como entra no jogo

1. O jogo carrega a `dinput8.dll` da pasta `Game`, que é a nossa proxy (`mb-proxy`) e repassa tudo à do Windows.
2. A proxy carrega a `modbridge_darksouls3.dll`.
3. A primeira coisa que ela faz é **fechar a internet para o jogo** (`mb-loader::offline`). Sem essa garantia, ou numa versão
   desconhecida, ela se desliga sem tocar em nada.
4. Depois, ela lê em `Game\modbridge-dados.txt` onde fica a **pasta de dados** do ModBridge (`mb-loader::home`). Quem escreve esse arquivo
   é o ModBridge, ao instalar e ao abrir o jogo. Sem ele, ou se a pasta não existir, ela se desliga: não há pasta reserva.
5. Por fim, ela **separa os saves** (`mb-loader::saves`). Se não conseguir, também se desliga.

Na pasta de dados: `saves\darksouls3` tem os saves, e `darksouls3` tem a configuração, o log e os arquivos da NVIDIA.

## VR (em desenvolvimento)

A vista fica nos olhos do personagem (`vr.rs`), presa à junta da cabeça dele, que some do corpo só nessa hora (`head.rs`). O jogo desenha uma
imagem, maior que o monitor (`video.rs`), e a do outro olho sai da profundidade dela. Numa cena do jogo ou no
carregamento, a imagem vai para uma tela parada.

Quando um golpe começa, e quando a pessoa defende parada, o corpo vira para onde ela olha: o jogo o deixaria virado para onde andou por último.
Com a mira travada, o próprio jogo leva o golpe ao inimigo.

A câmera do jogo gira sozinha em volta de quem anda de lado e para sair de perto das paredes. Em VR, não (`steady.rs`): só giram a vista o analógico
direito, a cabeça e a mira travada.

Os controles do headset fazem as vezes do controle comum (`hands.rs`): gatilho direito = golpe, lateral direito = golpe forte, gatilho esquerdo =
defender, lateral esquerdo = habilidade ou aparar. O analógico direito para cima e para baixo troca feitiço e item; menu segurado com o analógico
esquerdo é o direcional inteiro, e num menu basta o analógico. Andar para a frente é andar para onde a pessoa olha.

A arma e o escudo ficam nas mãos da pessoa (`arms.rs`), e o acerto é contado neles. Numa escada, num agarrão ou numa cena, os braços voltam à
animação do jogo.

Golpear e defender é com os braços (`swings.rs`, sobre o `melee` do Kit): um movimento rápido = golpe; armar a arma no alto ou atrás e soltar = golpe
forte; com a ponta na frente = estocada, que vale como tal se a arma tiver uma (`kinds.rs`); escudo atravessado à frente = defender; um tapa para o lado com ele = habilidade da mão esquerda, que na maioria dos escudos é aparar. Cada família de arma tem o seu
jeito, lido da tabela do jogo. Com a mão do escudo à frente, empurrá-lo = o golpe de escudo, se a
habilidade dele for essa, ou o chute do jogo. A besta é pelo gatilho: aponta como uma pistola e, com a outra mão debaixo dela, a mira é a linha entre as duas. Os botões continuam valendo para tudo, menos para puxar o arco longe dele. O preparo do golpe passa depressa, porque
a pessoa já o fez, e o corpo não avança sozinho. A escolha "Golpes em VR" desliga os gestos.

As armas ficam no corpo (`carry.rs`, sobre o `belt` do Kit). Leve a mão ao lugar e aperte o lateral para pegar; leve de volta e aperte para guardar:

| Lugar | O que fica ali |
| --- | --- |
| Costas, lado da mão da arma | arma enorme, lança, alabarda, cajado |
| Costas, outro lado | escudo, arco, besta |
| Quadril | espada, machado, martelo, katana; talismã, sino e chama |
| Peito | adaga |
| Cinto, na frente | Frasco de Estus: pegue e leve à boca para beber |

Com "Segurar a arma" em "Enquanto aperto" (o padrão), abrir a mão a guarda, de qualquer lugar; o lateral deixa de ser golpe forte e habilidade, que
ficam nos gestos. Em "Até eu guardar", ela fica na mão e o lateral volta a ser o botão do jogo.

Guardar não mexe no equipamento nem no save: só o osso que leva a arma sai da mão. As armas dos outros lugares do equipamento também aparecem no corpo
(`worn.rs`), cada uma onde se pega. Só a própria pessoa as vê: no jogo do amigo, o personagem dela segue como no original. Na mão, o escudo é virado para o topo ficar do lado do polegar (`arms.rs`).

O HUD (`hud.rs`) é o do Kit com a cara do jogo. Vire a palma da mão esquerda para o rosto e olhe para ela: vida, foco, vigor, feitiço, item, armas e almas.
Tocar num dos quatro lugares troca o que há nele. Embaixo da vista, vida e vigor aparecem quando mudam, e a vida do chefe fica durante a luta. O resto do HUD
do jogo, com as mensagens e os menus, continua num painel à frente.

Visto só com o headset simulado, com espada reta e escudo. Falta testar num de verdade, com as outras armas, e em chefes, escadas, cenas e co-op.
Com o arco nas duas mãos, a mão direita fecha (gatilho = primeira flecha, lateral = segunda) perto do arco, puxa e solta; a flecha vai da mão da
corda para a do arco. Com cajado, talismã, sino ou chama, a estocada lança o feitiço. Flecha, virote, feitiço e o que mais sair das mãos vai para onde
elas apontam (`shots.rs`); com a mira travada, quem mira é o jogo. O que cai do céu ou brota do chão fica como no jogo.

Depois de aparar, um golpe de perto é o contra-ataque do jogo. Com a arma nas duas mãos, a esquerda vai ao cabo quando a da pessoa chega perto dele.
Falta fazer: o peso das armas enormes.

Compilar as duas:

```powershell
python ferramentas/pacote.py darksouls3   # na raiz do repositório: compila e deixa em dist/
```
