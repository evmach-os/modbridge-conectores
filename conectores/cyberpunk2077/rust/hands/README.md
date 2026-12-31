# mb-cyberpunk-hands

As mãos do headset no Cyberpunk 2077. Liga e desliga junto com o VR.

| Parte | O que faz | Como entra no jogo |
| --- | --- | --- |
| `pad` | Botões, analógicos, volante e vibração | A leitura de controle do próprio jogo, só neste processo |
| `aim` | O tiro sai pela mão da arma | O raio do disparo, antes de o jogo o usar |
| `arm` | O braço e a arma vão até a mão | A pose animada, antes da cópia para o esqueleto |
| `fingers`, `hand` | De mãos vazias, os braços seguem os controles e os dedos, o toque e a pressão | A mesma pose |
| `body`, `holster`, `moves` | Coldres, golpes, bloqueio, recarga, granada, injetor, scanner e implantes | Viram botões do jogo |
| `rules` | Regras de gestos dos projetos (`vr.rules`): desligam, trocam ou criam gestos | Antes dos botões e dos movimentos, na mesma leitura |
| `weapons` | O tipo de recarga de cada modelo de arma e em que lugar do corpo ela cabe | Tabela, pelo nome do modelo |
| `worn`, `stowed`, `loose` | Os equipamentos à vista no corpo, só com a opção ligada | Objetos soltos, sem item, pela fábrica do jogo; a cada quadro vão para o osso deles |
| `loose` | Em estudo: o objeto de uma arma no mundo, sem item no inventário nem no save | A fábrica de objetos do jogo, a que as cenas usam |
| `places` | O lugar de cada uma das três armas, escolhido no painel da palma | Arquivo nosso, `lugares.txt` |
| `game` | A arma na mão e as balas dela, as dos coldres, a troca delas e encher o carregador | Funções do próprio jogo (`mb-cyberpunk-call`) |

Cada parte é independente: se uma não ligar, as outras ligam e o log diz o motivo. Antes de ligar, o SHA-256 de cada função
usada é conferido; numa versão desconhecida do jogo, nada é trocado.

## Para outras partes do VR

- `claim([esquerda, direita])`: a mão agora serve para pegar algo: nenhum movimento começa nela;
- `claim_triggers([esquerda, direita])`: o mesmo para o gatilho, até ele ser solto;
- `index_tips()`: a ponta dos indicadores no mundo do jogo, e se cada um está esticado; `pointing()`: só a segunda parte;
- `press_use(segunda ação, duração)`: segura o botão de usar, ou o da segunda ação;
- `use_now()`: aperta o botão de usar;
- `choose(baixo)`: passa para a próxima resposta de um diálogo;
- `driving(Some(tipo))`: as mãos seguram o volante ou o guidão;
- `act::set_fit(...)`: altura, largura e modo canhoto;
- `act::set_turn_step(graus)`: giro em passos; 0 = suave;
- `act::set_manual_reload(sim)`: cada arma se recarrega pelos passos do modelo dela (`mb_vr_hands::reload`, `src/weapons.rs`); senão, com o gesto simples.

Todas podem ser chamadas da thread do jogo.

## Movimentos

A lista está no começo de `src/moves.rs`. Apontar a arma por 1 s para um civil perto o assusta, como o jogo já faz com a mira
aberta (`src/threat.rs`).

Fechar a mão no ar é natural em VR e não faz nada: jogando, o lateral não é botão, e sem arma na mão o gatilho também não. Só
num menu eles voltam a ser LB, RB e RT. O que cada um faz em cada situação está em `conectores/cyberpunk2077/docs/rtti-notes.md`, §11.

## Regras dos projetos

Gestos e ações que um projeto pode mudar: `GESTURES` e `ACTIONS`, em `src/rules.rs`; o contrato é o §27.6 de `docs/CONTRACTS.md`.

- Só valem a pé, com o jogo aberto na mão de quem joga. Sem regra, nada muda na leitura do controle.
- Quem alcança algo do mundo (`claim`) ganha de uma regra que ainda não começou.
- **Gatilho:** com a mão num lugar que tem regra de gatilho, o jogo não vê o aperto que começa ali, nem se a regra não sair. O que começou
  fora continua do jogo até soltar.
- `scan`, `guard` e `support` duram enquanto a mão está ali: só podem ser desligados.
- Uma ação que não cabe na hora (recarregar sem arma de fogo) não faz nada.

## Conforto

Vem de `[comfort]` no `vr.toml` (chaves no README do `mb-vr-d3d12`) e vale com o jogo aberto. Sem arquivo: destro, em pé e giro
suave.

- **Giro em passos:** um por toque do analógico da mão da arma; ele volta ao centro antes do próximo. Num menu, na roda de armas
  e dirigindo, não gira. Pedido no ar, ele espera o pouso; num elevador andando, ainda não há giro.
- **Arma pronta:** ela não baixa sozinha na mão. Se o jogo a baixou, encostar o dedo no gatilho a levanta; isso nunca atira.
- **Canhoto:** a arma vai para a mão esquerda; botões, analógicos e coldres trocam de lado. O botão de menu continua onde está.

Os gestos apertam o botão que a ação tem no esquema de controle escolhido nas opções do jogo, lido uma vez por segundo. Se a
leitura falhar, vale o último lido, ou o de fábrica. Os três estão em `pad::Scheme`.

## Limites

- Abaixar o corpo de verdade desce a vista, mas o jogo não conta como agachar: para isso, aperte o botão de agachar.
- Armas que lançam projétil não seguem a mão: usam outro caminho no jogo.
- A arma presa ao veículo só se guarda pelo botão (B duas vezes).
- Com implante de braço só o golpe ataca, sem o ataque carregado.
- De mãos vazias, os braços são os da animação do jogo.

## Testes

`cargo test -p mb-cyberpunk-hands`. Os lugares e movimentos são testados com um usuário de mentira; os ganchos, com um jogo
de mentira. Endereços e o que já foi visto com o jogo aberto: `conectores/cyberpunk2077/docs/rtti-notes.md`, §11.

## Créditos

Código próprio. O papel de algumas funções do jogo (o raio do disparo, a cópia da pose e os nomes dos ossos) foi achado com a
ajuda de [cyberpunk-vr-port](https://github.com/dariulone/cyberpunk-vr-port), © 2026 dariulone, licença MIT, e conferido no
executável.
