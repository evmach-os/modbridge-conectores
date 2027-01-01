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
imagem, maior que o monitor (`video.rs`), e a do outro olho sai da profundidade dela. O HUD vai para um painel. Numa cena do jogo ou no
carregamento, a imagem vai para uma tela parada.

Quando um golpe começa, e quando a pessoa defende parada, o corpo vira para onde ela olha: o jogo o deixaria virado para onde andou por último.
Com a mira travada, o próprio jogo leva o golpe ao inimigo.

A câmera do jogo gira sozinha em volta de quem anda de lado e para sair de perto das paredes. Em VR, não (`steady.rs`): só giram a vista o analógico
direito, a cabeça e a mira travada.

Os controles do headset fazem as vezes do controle comum (`hands.rs`): gatilho direito = golpe, lateral direito = golpe forte, gatilho esquerdo =
defender, lateral esquerdo = habilidade ou aparar. O analógico direito para cima e para baixo troca feitiço e item; menu segurado com o analógico
esquerdo é o direcional inteiro, e num menu basta o analógico. Andar para a frente é andar para onde a pessoa olha.

Visto só com o headset simulado. Falta testar num de verdade, e em chefes, escadas, cenas e co-op. Falta fazer: golpear com o braço e ver a arma na mão da pessoa.

Compilar as duas:

```powershell
python ferramentas/pacote.py darksouls3   # na raiz do repositório: compila e deixa em dist/
```
