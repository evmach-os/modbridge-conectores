# Cyberpunk 2077: o código em Rust

O bridge não tem nada deste jogo: valem as capacidades que a DLL anuncia ao conectar.

**Regra:** só código próprio. Nada de RED4ext, redscript, Cyber Engine Tweaks, ArchiveXL, TweakXL ou outro extender.

## As partes dentro do jogo

| Crate | O que faz |
| --- | --- |
| [`dll/`](dll) | `modbridge_cyberpunk.dll`: confere a versão, liga as outras partes e entrega o VR à API `vr.*` |
| [`cyberpunk-rtti`](rtti) | Lê jogador e NPCs pelo sistema de tipos do jogo e publica no bridge. Não escreve no jogo |
| [`cyberpunk-camera`](camera) | A câmera segue a cabeça |
| [`cyberpunk-stereo`](stereo) | O jogo desenha os dois olhos; profundidade; efeitos de tela desligados no VR |
| [`cyberpunk-hud`](hud) | O HUD no mesmo lugar para os dois olhos; entregue à parte, em resolução cheia, para ir por cima da imagem de cada um |
| [`cyberpunk-call`](call) | Chama funções do jogo na thread dele |
| [`cyberpunk-act`](act) | As ações dos scripts: criar e comandar personagens, agir com o jogador |
| [`cyberpunk-coop`](coop) | Jogar com amigos: o corpo de cada um, combate e saque. Vem desligado |
| [`cyberpunk-hands`](hands) | Os controles do headset no jogo |
| [`cyberpunk-reach`](reach) | A mão pega e usa as coisas, dirige, atende o telefone e responde diálogos |
| [`cyberpunk-touch`](touch) | O dedo aperta os botões das telas do mundo |

Quem carrega a DLL é a proxy [`mb-proxy`](https://github.com/evmach-os/modbridge/blob/main/bridge/crates/mb-proxy/README.md). Numa versão do jogo que não esteja na tabela,
nada liga.

- O que cada capacidade faz: [conectores/cyberpunk2077/README.md](../README.md#capacidades).
- Teste de fumaça com o jogo aberto: `provas/tests/cyberpunk_ao_vivo.rs`.

Notas de engenharia reversa: [`rtti-notes.md`](../docs/rtti-notes.md).
