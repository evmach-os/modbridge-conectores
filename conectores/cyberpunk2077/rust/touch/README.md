# mb-cyberpunk-touch

Tocar as telas do mundo do Cyberpunk 2077 com o dedo: máquinas de venda, computadores, elevadores, teclados e painéis. Liga
e desliga junto com o VR.

| Parte | O que faz |
| --- | --- |
| `glass` | Do dedo no mundo ao ponto na tela, com três raios |
| `finger` | Apertar, soltar e arrastar, sem a mão trêmula apertar duas vezes |
| `ink` | Lê os botões e as listas que o jogo desenhou na tela, aos poucos |
| `tip` | Onde está a ponta do indicador: a do esqueleto, ou uma estimativa pelo controle |
| `press` | Aperta: o mesmo que o jogo faz quando se clica no botão |
| `world` | Junta tudo a cada quadro |

A mão só diz qual botão foi tocado. Preço, dinheiro, senha, permissão, som e animação são do jogo.

- **Apertar:** atravessar a tela com a ponta do dedo. Para apertar de novo, afastar 2 cm.
- **Rolar uma lista:** encostar e andar mais de 8 mm. Encostar e soltar sem andar aperta.
- **Ajuste:** `finger_ahead`, em `[comfort]` do `vr.toml`, põe a ponta mais à frente ou mais atrás (padrão 0 m).
- **Vibração:** fraca ao chegar num botão ou encostar na tela, forte ao apertar.
- Não funciona com arma na mão, num veículo, nem com um menu do jogo aberto.

## Para outras partes do VR

`touching()` diz que dedos (esquerdo, direito) estão a menos de 6 cm de uma tela: o lateral e o gatilho dessa mão não devem
fazer outra coisa.

`set_index()` recebe quem sabe onde estão os indicadores desenhados no jogo. Com ela, a ponta é a de verdade e só o indicador
reto aperta; numa mão sem essa informação vale a estimativa pelo controle.

## Custo

As telas em volta são procuradas 2 vezes por segundo, aos poucos. Os botões só são lidos com o dedo a 1,2 m do meio da tela, em
pedaços de até 0,25 ms por quadro, e são relidos a cada 1 a 2 s ou logo depois de um aperto. A cada quadro só a posição do dedo
é refeita. O resumo escrito ao desligar o VR traz a média, 99% e o pior quadro.

## Segurança

Não há gancho novo no jogo: as duas funções que acham o ponto da tela são só chamadas. O SHA-256 delas é conferido antes;
numa versão desconhecida, nada liga.

Elas usam o que a tela mostra sem conferir se ainda existe. Por isso o componente e o que ele mostra ficam seguros durante a conta,
e elas recebem uma cópia do componente. Tela já desmontada = nenhum ponto; o resumo diz quantas vezes aconteceu.

## Testes

`cargo test -p mb-cyberpunk-touch`. No console de desenvolvimento, `telas` mostra as telas, os botões e onde os dedos estão.
Endereços e o que já foi visto com o jogo aberto: `conectores/cyberpunk2077/docs/rtti-notes.md`, §15.

## Créditos

Código próprio. O caminho (as funções do jogo que acham o ponto da tela e a ação de cada tipo de botão) foi achado com a
ajuda de [cyberpunk-vr-port](https://github.com/dariulone/cyberpunk-vr-port), © 2026 dariulone, licença MIT, e conferido no
executável.
