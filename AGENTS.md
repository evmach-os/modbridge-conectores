# Conectores do ModBridge: instruções para a IA que trabalha neste repositório

Valem para qualquer IA e qualquer jogo. Leia antes de planejar, de escrever código e de passar uma tarefa a outro agente (copie para ele o que se
aplica: ele não vê a conversa).

Aqui moram os mods que o [ModBridge](https://github.com/evmach-os/modbridge) baixa, um por jogo. **As regras de jogo novo, VR, imagem, saves e teste são as do
`AGENTS.md` do ModBridge, e valem inteiras aqui.** Este arquivo diz só o que é deste repositório.

## 1. O que mora onde

| Repositório | O que mora nele |
| --- | --- |
| `modbridge` | O programa, o bridge, o Studio e o **Kit**, que é tudo o que serve a mais de um jogo (`bridge/crates`, `proto`, `docs`) |
| `modbridge-conectores` (este) | Um conector por jogo: endereços, ganchos, nomes, botões, manifesto e o que ele aprendeu do jogo |
| `motor-llm` | A IA local: modelos, voz, transcrição, imagem e 3D |

**Os três nomes:** **ModBridge** é o programa que a pessoa abre. **Kit** são as peças que servem a mais de um jogo, e cada conector leva dentro dele as que usa. **Conector** é o que
é só de um jogo.

Os três repositórios ficam lado a lado, na mesma pasta.

- **Se a mudança é do vizinho, faça lá**, e não um remendo aqui. Código que serviria a outro jogo vai para o Kit (`modbridge/bridge/crates`), com teste e sem citar nenhum jogo.
- Antes de criar, procure no [KIT.md](https://github.com/evmach-os/modbridge/blob/main/docs/KIT.md) se já existe.
- **Achou algo do lado errado?** Código de um jogo que serviria a outro vai para o Kit; o que é de um jogo só sai do Kit e do programa. Muda **na mesma entrega**, com teste, e
  o que já estava provado no jogo é reconferido. Não deixe para a próxima versão.
- Procure só um nível acima, e só por esses nomes. Mais longe, só se a pessoa pedir.
- Confira pelo endereço do git (`git remote get-url origin`) que é o repositório certo, e siga o `AGENTS.md` dele.
- Ler, alterar e testar no vizinho já é permitido: avise a pessoa. Commit, push e publicação só a pedido, em cada um.
- Não desfaça nem misture o que estiver lá sem commit. Se o vizinho não estiver baixado, diga qual falta e como baixar ao lado; não baixe sem a pessoa pedir.

## 2. O ModBridge fica preso a um commit

- O `Cargo.toml` prende todos os conectores a **um** commit do ModBridge, que precisa estar na `main` dele. A CI usa sempre esse.
- Para testar uma mudança do vizinho sem publicar nada: `python ferramentas/vizinho.py ligar`. Antes do commit: `desligar`.
- Para passar a usar um commit novo: `python ferramentas/vizinho.py prender <commit>`, e o que mudou de todos os jogos é testado de novo.
- `needs.modbridge`, no manifesto, é a versão mínima do programa que a pessoa precisa ter. Mude só quando o mod passar a depender de algo novo dela.

## 3. Um conector

- Uma pasta em `conectores/<id>`, com `manifest.json`, desenho, `compilar.json` e o código. O `id` não muda depois de publicado. Guia: [docs/CONECTOR.md](docs/CONECTOR.md).
- O que o jogo tem e o ModBridge precisa saber vai no manifesto, e nunca no código do ModBridge.
- `connector` fica `0.0.0`: a versão vem da tag.
- Um conector não depende de outro. Se dois precisam da mesma coisa, ela é do ModBridge.

## 4. Antes de dizer que está pronto

- `python ferramentas/conferir.py --modbridge`, `cargo fmt --check`, `cargo clippy` sem avisos e `cargo test` do que mudou.
- O mod visto no jogo, pelas regras do ModBridge (área isolada, saves de prova, sem tomar mouse ou teclado). Diga o que foi provado no jogo, o que é só teste e o que falta.
- **Lista inteira, e não o começo do jogo.** Tenha a lista de tudo o que existe naquela parte (câmeras, veículos, armas fixas, chefes, cenas, quebra-cabeças,
  ações, itens), lida do jogo, com cada item numa das situações da regra 8. Uma regra por família. O método está em
  `docs/DESCOBRIR-O-JOGO.md` do ModBridge.
- **VR é do começo ao fim no headset.** Mandar a pessoa passar um trecho no monitor não é solução: é defeito.
- Não misture "falta fazer" com "falta conferir", nem diga que já dá para jogar o que nunca foi visto funcionando.

## 5. Cuidados

- **Nenhum arquivo de jogo ou da NVIDIA** no repositório ou no pacote. Só número, nome e descrição do que se achou.
- Código de terceiros só com licença que permita, e com crédito em `AVISOS-DE-TERCEIROS.md`.
- Commit, push e tag só quando a pessoa pedir. **Uma tag publica na hora para todo mundo** ([docs/VERSOES.md](docs/VERSOES.md)); a versão publicada nunca muda.
- Textos e comentários em português simples.

## 6. Que modelo usar

Definido por quem mantém o projeto, para qualquer computador. É uma preferência: se o modelo não estiver disponível, siga com o que houver e avise.

| Tarefa | Claude | Outra IA |
| --- | --- | --- |
| Difícil: achar a causa de um defeito, sincronizar o co-op, animação, VR, imagem, ler o jogo por dentro, decidir o desenho e conferir uma entrega | Opus 5.6 | O mais capaz para código |
| Bem definida: textos, documentação, notas da versão, rodar testes, juntar fotos e resultados, mudança repetida já decidida | Sonnet 5.6 | O rápido e mais barato |

- Esta tabela diz o modelo de quem **já foi escolhido** pela regra 7. Ela não manda abrir agente. No Claude Code: `tarefa-dificil` (Opus) e `tarefa-definida` (Sonnet).
- Na dúvida, ou se a causa ainda não é conhecida, é difícil. Se a tarefa definida travar ou a causa for outra, ela volta para o modelo mais capaz.
- Não troque o modelo de uma tarefa no meio: quem já conhece o problema termina. Quem confere a entrega é o modelo mais capaz.
- Saiu uma versão mais nova da mesma linha? Use a mais nova.

## 7. Quem faz: a principal ou um agente

É a regra 7 do `AGENTS.md` do ModBridge, inteira. Em resumo:

- **O normal é a principal fazer direto.** Achar a causa, decidir, juntar o código, abrir o jogo e conferir são sempre dela.
- Agente só para uma família inteira sem arquivo em comum, trabalho longo já decidido, ou muita leitura para uma conclusão só. No máximo 2 ao mesmo tempo.
- Uma sessão só por pasta. O agente recebe por escrito o objetivo, os arquivos dele, o que já foi descartado e o que prova que acabou.

## 8. Do pedido ao pronto

É a regra 8 do `AGENTS.md` do ModBridge, inteira, e a ferramenta é a dele (`../modbridge/tools/abertura.py`). Em resumo:

1. **A lista inteira da família, o código da família inteira, o teste sem o jogo**, e só então uma abertura para várias famílias prontas.
2. **O roteiro confere que a situação existe** antes de julgar. Se não existiu, o erro é dele, e não do código.
3. **Causa é o que um teste mostra:** falha com o defeito e passa com o conserto. O resto é suspeita, e só dá direito a medir.
4. **Duas tentativas por item**, e depois só com a causa. **Quatro falhas ao todo:** revisão de quem não tentou.
5. O que já foi provado não se repete, a não ser que o código daquela parte mude.
6. **Cada item numa situação só**, decidida pela ferramenta: falta fazer; feito, falta testar; recusado; corrigido, falta testar; provado; não se sabe. Anote na hora. As contas
   nunca voltam a zero: vezes recusado, consertos que não resolveram, aberturas perdidas. Conte à pessoa com esses nomes, uma tabela para cada um.
