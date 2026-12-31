# ModBridge — Cyberpunk 2077 (fase 11)

> Veja também: [guia de uso do Cyberpunk](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/cyberpunk/README.md) (o que já funciona e
> como rodar) e o [guia geral](https://github.com/evmach-os/modbridge/blob/main/docs/COMO-RODAR.md).

**Status:** a DLL carrega no jogo 2.51, lê jogador e NPCs e mostra o jogo em VR. Os scripts criam e comandam personagens e
agem com o jogador ([capacidades](#capacidades)). As partes estão no [README do adaptador](rust/README.md). Não há arquivos de conteúdo nesta pasta porque, sem
redscript, o Cyberpunk não tem uma linguagem de script nativa que um mod próprio possa usar: tudo
passa pela DLL e pelo RTTI do motor. As notas de engenharia reversa ficam em
[docs/rtti-notes.md](docs/rtti-notes.md).

O Cyberpunk é o último jogo porque é o que mais exige engenharia reversa.

## Regra: só código próprio

- **Sem** RED4ext, red4ext-rs, redscript, Cyber Engine Tweaks (CET), ArchiveXL, TweakXL ou
  qualquer outro extender/biblioteca de modding de terceiros.
- **Pode**: o próprio executável e os dados oficiais do jogo, o sistema de reflexão (RTTI) do
  motor acessado pelo nosso código, bibliotecas gerais em Rust.

## Abordagem técnica

```
 Cyberpunk2077.exe
   └─ importa hid.dll ── nossa proxy (mb-proxy) ── repassa ──► System32\hid.dll
        ├─ mb-loader ─────── versão do executável, pattern scan, hooks                 (fase 8, comum)
        ├─ acesso ao RTTI ── registro de tipos → classes, propriedades e funções por nome
        ├─ shim Cyberpunk ── hook no laço do jogo: drena comandos, aplica, monta snapshot
        └─ cliente Game Link ══ TCP 127.0.0.1:47800 ══► bridge sidecar (sessão "cyberpunk-1")
```

1. **Proxy DLL própria** carregada pelo executável; inicia o shim numa thread própria.
2. **RTTI da REDengine 4**: o motor registra em tempo de execução todos os tipos (classes,
   enums, structs), com nome, propriedades (nome, tipo, offset) e funções (nativas e de script).
   Achando o **registro de tipos** por pattern scan, o resto é resolvido **por nome**: offsets de
   propriedades e endereços de funções vêm do próprio jogo, o que sobrevive melhor a patches do
   que offsets fixos.
3. **Chamadas pelo RTTI**: a lógica de jogo que existe nos scripts oficiais (compilados em
   `r6\cache\final.redscripts`) pode ser **chamada** pela DLL através do RTTI, sem compilar
   script novo. Não adicionamos scripts (isso exigiria o compilador redscript, de terceiros).
4. **Tick**: hook num ponto de atualização por frame do jogo; comandos aplicados ali, rede em
   threads próprias.
5. **Companheiro**: NPC criado pelo sistema de spawn do próprio jogo a partir de um registro de
   personagem existente (TweakDB), com aparência existente. Modelo novo exigiria empacotar
   arquivos `.archive` com ferramentas não oficiais: fora do escopo.
6. **Game Link** igual ao do Minecraft (`Hello{game:"cyberpunk", side: SIDE_BOTH}`).

### Como o shim é carregado

| Item | Valor |
| --- | --- |
| Executável | `<jogo>\bin\x64\Cyberpunk2077.exe` |
| Proxy | `hid.dll` ([mb-proxy](https://github.com/evmach-os/modbridge/blob/main/bridge/crates/mb-proxy/README.md)). O executável 2.51 a importa, o Windows a procura primeiro na pasta do jogo, e nenhum carregador conhecido usa esse nome (`version.dll`: Ultimate ASI Loader; `winmm.dll`: RED4ext; `dxgi.dll`: ReShade) |
| DLL do jogo | `<jogo>\bin\x64\modbridge_cyberpunk.dll` (`conectores/cyberpunk2077/rust/dll`). Só liga na versão 2.51 (arquivo 3.0.88.65183); em outra, só escreve no log |
| Config | `%LOCALAPPDATA%\ModBridge\cyberpunk\modbridge.toml`, opcional (mesmo formato de `games/witcher3/modbridge.toml`) |
| Jogar com amigos | Desligado. Ligar: `%LOCALAPPDATA%\ModBridge\cyberpunk\coop.toml` ([mb-cyberpunk-coop](rust/coop/README.md)) |
| Log | `<jogo>\bin\x64\modbridge.log` |
| Conteúdo | Nenhum (sem scripts próprios, sem `.archive`) |

### Instalar

Pelo Studio, em **Jogar** ([guia](https://github.com/evmach-os/modbridge/blob/main/docs/STUDIO.md#cyberpunk-2077-tela-jogar)). Em desenvolvimento, o Studio usa as DLLs de
`conectores/cyberpunk2077/dist/`. O `scripts/deploy-dev.ps1` recusa uma pasta que o Studio instalou.

### Testar o carregador no jogo

Feche o jogo, o RED launcher e desligue as atualizações automáticas na Steam. Na raiz do repositório:

```powershell
python ferramentas/pacote.py cyberpunk2077
conectores/cyberpunk2077/scripts/deploy-dev.ps1 -GameDir "<jogo>"   # -Remove desfaz
```

1. Abra o jogo pela Steam e carregue um save.
2. `<jogo>\bin\x64\modbridge.log` deve ter, entre outras, estas linhas: `proxy carregada`, `Cyberpunk 2077 2.51: versão conhecida` e
   `modbridge_cyberpunk.dll ligada`. Sem o arquivo, a proxy não foi carregada.
3. Jogue 30 minutos: controle, teclado, sair e carregar outro save, viagem rápida.
4. Feche, apague só a `modbridge_cyberpunk.dll` e abra de novo: o jogo abre normal e o log diz que ela não está na pasta.

Para remover: apague `hid.dll`, `modbridge_cyberpunk.dll` e `modbridge.log`. Nenhum arquivo do jogo é trocado.

### Testar a tela virtual e o VR

Para jogar, veja o [guia do VR](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/cyberpunk/VR.md). Aqui é o roteiro de quem testa.

Vem **desligado**: a imagem e os controles só mudam ao ligar, pelo atalho, pelo Studio ou pelo `vr.toml`. Com o jogo em foco:

| Teclas | O que faz |
| --- | --- |
| **F8 + T** | liga ou desliga a **tela** virtual |
| **F8 + V** | liga ou desliga o **VR**: a câmera segue a cabeça |
| **F8** (um toque) | abre o menu; em VR, a primeira linha centraliza a vista |
| **F8** segurado por 3 s | troca entre o monitor e o VR |

As teclas e o resto da configuração estão no
[README do mb-vr-d3d12](https://github.com/evmach-os/modbridge/blob/main/bridge/crates/mb-vr-d3d12/README.md#atalhos).

1. No Virtual Desktop Streamer, escolha VDXR como runtime OpenXR e conecte o headset ao PC.
2. Abra o jogo pela Steam, carregue um save na tela normal e aperte **F8 + T**.
3. `modbridge.log` deve mostrar, em ordem: `VR ligado`, `imagem do jogo: LxA`, `sessão aberta` e `a imagem do jogo está no
   headset`.
4. Confira: cores e brilho iguais ao monitor, tela parada ao mexer a cabeça, menus, carregamento, viagem rápida, alt-tab,
   trocar a resolução, tirar e pôr o headset, e desligar e ligar algumas vezes.
5. Jogue 30 minutos. O log ganha uma linha por minuto com os fps do jogo e do headset.

### Testar a câmera pela cabeça

Comece parado, num lugar vazio, com um save de teste. Se enjoar, F8 + V desliga.

1. Antes do VR, com o jogo aberto num save: `cargo run -p mb-cyberpunk-camera --example camera -- jogo PID 60`. Parado,
   `imagem-jogo` deve ficar perto de zero.
2. Sentado, olhe para a frente, aperte **F8 + V** e depois **F8** e Enter (Centralizar a vista). A câmera fica igual à do jogo normal.
3. Vire a cabeça para os lados, para cima e para baixo e deite-a: a imagem vai para o mesmo lado, na mesma medida.
4. Incline-se para a frente, para os lados e para baixo, também virado para outro lado com o mouse e olhando para o chão.
5. Atire com a cabeça virada: a bala vai para onde o **mouse** aponta. A mira no centro da imagem não vale nesse caso.
6. Ande com a cabeça virada: a direção é a do mouse. Vire-se rápido: prédios e plantas não somem nas bordas.
7. Carro em 1ª e 3ª pessoa, conversa, cena, câmera de vigilância e modo foto. Em cenas, só a posição segue a cabeça.
8. Em pé: recentralize, agache e levante.
9. Ligue e desligue dez vezes, tire e ponha o headset, carregue outro save. Desligado, a câmera volta ao normal.

### Pegar e usar com a mão

Com o VR ligado e a mão vazia, feche o lateral perto da coisa. Só acontece o que o jogo oferece ali:

- **item, porta, aparelho:** uma mão usa ou pega; de longe, apontar e fechar também vale. As duas mãos num item bebem, comem ou
  equipam na hora;
- **corpo caído:** uma mão pega os itens; as duas o põem no ombro. Para largar, feche a mão esquerda no ombro esquerdo e puxe;
- **pessoa:** encoste, pare a mão e feche para falar; por trás, isso agarra. Passar a mão fechando não faz nada. Mão aberta e rápida contra ela é um empurrão;
- **botões do jogo:** continuam funcionando em tudo.

O que já foi visto no jogo e o que falta: [notas, §13](docs/rtti-notes.md).

### Responder diálogos com a mão

Com o VR ligado e respostas na tela, erga uma mão e aponte para a frente:

- subir ou descer a mão troca a resposta marcada, uma a cada 4 graus; o analógico esquerdo também troca;
- o **gatilho** dessa mão confirma. Enquanto ela responde, e até ser solto, ele não atira nem acelera;
- fechar o lateral não confirma nada. Com a mão abaixo do peito, nada acontece;
- dirigindo, tire a mão do volante e erga-a, aberta, até a altura dos olhos.

Anote o que falhar, com o `modbridge.log`. O que foi achado e o que ainda é hipótese: [notas, §8](docs/rtti-notes.md).

### Mapeamento previsto (genérico → Cyberpunk)

| API genérica | Cyberpunk |
| --- | --- |
| `Player` | `PlayerPuppet` do jogador local |
| `Npc` | `NPCPuppet` próximos; atitude, alvo e estado de IA em `extra` quando não couberem nos campos |
| `World` | Hora do dia e clima do jogo (sistemas de tempo e clima); spawn por registro de personagem |
| `Companion` | NPC de registro existente, controlado por comandos de IA do próprio jogo |
| Unidades | Metros; eixo vertical **Z** (documentar em `params["convention"]` de `player.look`) |

### Maior risco

O maior esforço de engenharia reversa dos quatro jogos: sem RED4ext, achar e usar o registro de
tipos, a chamada de funções pelo RTTI e um ponto de tick seguro é todo trabalho nosso, e cada
atualização do jogo pode quebrar assinaturas. Mitigação: resolver tudo por nome a partir do
registro de tipos (só o registro e poucas funções por assinatura), validar na inicialização,
modo só leitura em versão desconhecida e começar só por leitura de estado.

## Primeiro teste: `mb-media` (já funciona, sem shim)

O input virtual e a captura do `mb-media` atuam no sistema operacional e funcionam no Cyberpunk
hoje, sem nenhuma DLL. É a primeira coisa a testar:

1. Bridge sem `--mock`; jogo aberto.
2. `Media.StartScreenCapture { window_title: "Cyberpunk 2077" }` e leitura de quadros pelo SDK.
3. `Media.StartAudioCapture`.
4. `Input.SendKeys { focus_window: "Cyberpunk 2077", ... }`, `Input.SendMouse` e, com o driver
   ViGEmBus, `Input.SendGamepad` (o jogo tem suporte nativo a controle Xbox).

## Capacidades

`input.*` e `media.*` vêm do bridge. "Sim" = visto no jogo 2.51.

- **Só personagem criado por script recebe ordens.** Mexer num personagem de missão pode estragar a missão. `npc.say` vale para
  qualquer um.
- **Até 8 por vez.** Eles trazem `extra["spawned_by"] = "modbridge"` e `extra["spawned_as"]`, e somem quando o script remove,
  quando o projeto para, quando a conexão com o bridge acaba e quando outro save é carregado.
- **O jogo recusa** com o motivo: sem partida, menu aberto, cena, veículo (teleportar o jogador e trocar de arma), zona segura (sacar arma em casa e nas lojas).
- **Nada é trocado no jogo** até chegar o primeiro pedido de ação.

| Capacidade | Suporte | Ideia de implementação |
| --- | --- | --- |
| `player.query` | sim | Posição, orientação, vida e armas do jogador |
| `player.movement` | não | Input do jogo; avaliar |
| `player.look` | não | Câmera/orientação do jogador |
| `player.jump` | não | TODO(fase-11, cyberpunk): é entrada do jogador; hoje, `input.keyboard` |
| `player.teleport` | sim | O jogador, a pé, ou um personagem criado por script |
| `player.use_item` | não | TODO(fase-11, cyberpunk): falta um caminho seguro que não gaste item à toa |
| `player.inventory` | sim | Tudo o que o jogador carrega; a barra são os 3 espaços de arma |
| `player.equip` | sim | `SelectSlot` de 0 a 2 = armas 1 a 3. `SwapHands` não existe: V segura uma arma só |
| `player.attack` | não | Avaliar |
| `player.chat` | co-op | Só com o co-op ligado (`coop.toml`): mensagem na HUD |
| `world.query` · `world.objects` · `coop.*` | co-op | Só com o co-op ligado (`coop.toml`) |
| `world.time` | não | Sistema de tempo do jogo |
| `world.weather` | não | Sistema de clima do jogo |
| `world.block` | não | — |
| `world.spawn` | sim | Só personagens, pelo registro (`Character.Judy`), até 100 m. Aparecem no ponto pedido em 1 a 2 s; sem `position`, 2 m à frente |
| `world.despawn` | sim | Só os criados por script |
| `npc.query` | sim | Até 200 NPCs num raio de 100 m |
| `vr.status` · `vr.pose` · `vr.input` · `vr.haptics` | sim | Com o VR ligado. As posições no mundo do jogo e a mão ocupada só foram vistas em teste, não no jogo |
| `vr.gesture` | sim | Ainda sem dizer para quem o gesto foi |
| `vr.rules` | sim | A pé, com o VR ligado. Gestos e ações: `host/examples/cyberpunk/02-MeusGestosNoVr`. `scan`, `guard` e `support` só podem ser desligados |
| `npc.goals` | não | Estado de IA; avaliar |
| `npc.move_to` | sim | `speed`: até 1,5 anda; até 2,5 corre; daí em diante, corre muito |
| `npc.follow` | sim | No passo do alvo; `speed` a partir de 1,5 força a corrida. Para a cerca de `min_distance_m`, também com o alvo parado. Sem caminho até ele, fica onde está. `max_distance_m` não é usado |
| `npc.attack` | sim | Só quem sabe lutar (gangues, polícia). Judy e Panam não entram em combate, e a resposta diz isso |
| `npc.look_at` | sim | Vira o corpo e para de andar |
| `npc.animation` | não | TODO(fase-11, cyberpunk): as animações são por cenário e por esqueleto, sem um nome que sirva a todos |
| `npc.say` | sim | Legenda do jogo, com o nome do personagem, se o jogador estiver no raio. A voz é a do ModBridge |
| `companion.spawn` | sim | Até 2; `variant`: `iris`, `kael`, `moradora`, `mercenario` ou um registro do jogo |
| `companion.control` | sim | Seguir, ir, olhar, atacar, falar, parar e trocar o nome |
| `perception.vision` | não | Cálculo nosso ou sistema de percepção do jogo, se acessível |
| `perception.hearing` | não | Avaliar |
| `events.entity` | não | Hooks em funções de dano/morte resolvidas pelo RTTI |
| `events.perception` | não | Depende de `perception.*` |
| `events.companion` | não | Interação com o companheiro → `companion.interact` |

## Teste de fumaça

Conecta, faz `Hello` e lista o jogador. Fica fora do CI, porque exige o jogo aberto, com a DLL e um save carregado. Com o
Studio fechado, na raiz do repositório:

```powershell
$env:MODBRIDGE_AO_VIVO = "cyberpunk"      # "cyberpunk-npc" também cria e comanda personagens; "cyberpunk-vr" pede o VR ligado
cargo test -p provas --test cyberpunk_ao_vivo -- --nocapture
```

## TODOs

- TODO(fase-11, cyberpunk): animações (`npc.animation`), usar item, pular e andar com o jogador.
