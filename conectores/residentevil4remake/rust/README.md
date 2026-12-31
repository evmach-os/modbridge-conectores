# Resident Evil 4 (remake)

`modbridge_re4.dll`, carregada pelo `mb-proxy` como `dinput8.dll`. Só o que é deste jogo; o resto vem do Kit.

| Arquivo | O que faz |
| --- | --- |
| `saves.rs` | O jogo grava na pasta do ModBridge, e não na nuvem da Steam (`mb-loader::steam_saves_16`). Nada mais liga antes disto |
| `player.rs` | Quem joga: a câmera é a dele?, onde estão os olhos, vida; esconde rosto e cabelo em primeira pessoa |
| `camera.rs` | A câmera segue a cabeça, e o mesmo instante é desenhado uma vez para cada olho |
| `effects.rs` | Desliga em VR o que não serve a dois olhos e devolve na saída |
| `vr.rs` | Liga tudo ao `mb-vr-d3d12`. Configuração: `vr.toml`, na pasta `re4` dos dados do ModBridge |
| `image.rs` | O DLSS do ModBridge no lugar do FSR 2 do jogo, a baixa latência, e o que os quadros gerados pedem (`image/frames.rs`; a câmera de cada imagem em `image/scene.rs`). O tamanho é pedido ao motor: a opção da pessoa não muda |
| `gaze.rs` | A câmera do jogo olha para onde a pessoa olha, ou para onde a arma erguida aponta: portas, itens e andar seguem isso |
| `hands.rs` | Braços até as mãos da pessoa, tiro saindo do cano, duas mãos na arma. Num golpe, escada ou porta, os braços são da animação |
| `carry.rs` | Pistola, faca e granadas presas no corpo; a mão as pega e guarda onde se veem. A arma que o jogo trocou sozinho volta para a mão |
| `acts.rs` | Os gestos do `mb-vr-hands::moves` viram ações do jogo: recarga por tipo de arma, faca, defesa, granada, cura |
| `offers.rs` | O que o jogo oferece agora (golpe final, soltar-se, abaixar, ordem à Ashley) e o botão de cada movimento da pessoa |
| `magazine.rs` | As peças da arma seguem a mão: ferrolho, telha e tambor andam com ela, e o carregador some enquanto está fora |
| `arms.rs` | O mecanismo de cada arma e as juntas do modelo que a mão mexe. A que falta aqui fica com a recarga simples |
| `blade.rs` | A faca na mão: apara o golpe e finaliza, quando o jogo oferece, pelas funções dele. O gatilho dessa mão vira a lâmina (`flip` do `mb-vr-hands`) |
| `scope.rs` | A luneta: o jogo já amplia só no vidro; aqui a arma continua visível com ela no olho, e o analógico troca o zoom |
| `laser.rs` | Onde o tiro cai: a distância pela linha do cano, para o ponto do `mb-vr-d3d12`. Com luneta no olho, vale a cruz dela |
| `ray.rs` | O raio do cenário, com o filtro da bala do próprio jogo |
| `sights.rs` | A altura da mira de ferro de cada arma, para mirar sem laser |
| `wall.rs` | A parede na frente da arma: vale a da mão da pessoa, e não a da animação |
| `grenade.rs` | A granada sai da mão, com a força do arremesso |
| `rate.rs` | No mundo em 3D, o limite de quadros da pessoa sobe, porque cada quadro é de um olho só |
| `signs.rs` | Os avisos de ação e de item na distância do objeto, em cada olho; os outros, a 2 m |
| `hud.rs` | O HUD na mão, com os números do jogo |
| `menus.rs` e `scenes.rs` | Menus na tela grande; cenas em volta da pessoa ou numa tela parada |
| `coop/scenes.rs` | As cenas da história esperam os amigos por perto, até um minuto. O jogo aceita o pedido (`onRequestedPlay` do trabalho da claquete) e só o começo fica para depois; a pessoa continua andando |
| `bag.rs` | O inventário, pelas funções das telas do jogo |
| `pad.rs` | Os controles do headset como o controle de Xbox que o jogo lê; a vibração volta para as mãos |
| `proof.rs` | Só na compilação de testes: controle lido de um arquivo |
| `near.rs` | Só na compilação de testes: escreva o raio em metros em `perto.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`, e as malhas perto da câmera saem em `perto-resposta.txt`, com nome, materiais e de quem são |

- **O código do jogo não é alterado.** As etapas do quadro são trocadas numa lista em dados (`mb-re-types::stages`); os outros ganchos ficam em
  DLLs do Windows e da Steam. Por isso não foi preciso contornar a conferência que o motor faz do próprio código.
- **Assinaturas:** `RE4_EXE=…/re4.exe cargo test -p mb-re4-dll -- --ignored` confere, sem abrir o jogo, que cada função chamada existe.
