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

- **Se a mudança é do vizinho, faça lá**, e não um remendo aqui. Código que serviria a outro jogo vai para o Kit (`modbridge/bridge/crates`), sem citar nenhum jogo.
- Antes de criar, procure no [KIT.md](https://github.com/evmach-os/modbridge/blob/main/docs/KIT.md) se já existe.
- **Achou algo do lado errado?** Código de um jogo que serviria a outro vai para o Kit; o que é de um jogo só sai do Kit e do programa. Muda **na mesma entrega**.
  Não deixe para a próxima versão.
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
- **Conector novo começa pelas listas do jogo**, em `dados/`: personagens, itens, mapas, portas, animações e endereços ([docs/DADOS.md](docs/DADOS.md), skill `novo-conector`).
  Depois, **olhe primeiro na lista**; se não estiver lá ou parecer errado, extraia de novo, quantas vezes precisar, e corrija a lista.
- O que o jogo tem e o ModBridge precisa saber vai no manifesto, e nunca no código do ModBridge.
- `connector` fica `0.0.0`: a versão vem da tag.
- Um conector não depende de outro. Se dois precisam da mesma coisa, ela é do ModBridge.

## 4. Antes de dizer que está pronto

- `python ferramentas/conferir.py`, `cargo fmt` e os testes do que mudou, uma vez. O GitHub confere o resto.
- Abra o jogo uma vez e veja se funciona, na área isolada e com saves de prova. Se não der, siga e diga que não foi visto.
- **VR é do começo ao fim no headset.** Mandar a pessoa passar um trecho no monitor não é solução: é defeito.
- Diga em poucas linhas o que foi visto no jogo, o que só passou em teste e o que falta.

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
- Agente só para uma parte grande sem arquivo em comum, trabalho longo já decidido, ou muita leitura para uma conclusão só. No máximo 2 ao mesmo tempo.
- Uma sessão só por pasta. O agente recebe por escrito o objetivo, os arquivos dele, o que já foi descartado e o que prova que acabou.

## 8. Do pedido ao pronto

É a regra 8 do `AGENTS.md` do ModBridge. São mods para jogar com amigos, e o processo é leve:

1. Faça, teste o essencial, abra o jogo uma vez e publique quando a pessoa pedir, somando 1 ao último número da versão, sem `-beta`.
2. Teste automático só para o que quebra fácil ou já quebrou: co-op, saves, instalação e atualização.
3. Sem lista completa, roteiro, ensaio ou bilhete obrigatórios. Uma regra para todos os parecidos continua melhor que um conserto por caso.
4. Falhou duas vezes: pare e conte à pessoa.
5. O que não pode falhar: saves, derrubar o jogo, instalar, remover e atualizar. O resto pode sair com defeito pequeno conhecido, dito nas notas.
