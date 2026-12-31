# Cyberpunk 2077 — notas de RTTI (fase 11)

Como o ModBridge lê o Cyberpunk **sem RED4ext, red4ext-rs, redscript ou CET**. O código está em
`conectores/cyberpunk2077/rust/rtti`.

Cada item tem uma confiança:

- **estático**: lido no código do executável 2.51, com o jogo fechado. O formato está certo no código,
  mas nenhum valor foi visto com o jogo aberto;
- **visto no jogo aberto**: o valor lido bateu com o que o jogo mostrava;
- **hipótese**: dedução que só o jogo aberto confirma (§6).

Endereços são RVA (somar a base do módulo). `CName`, `TweakDBID` e nomes de classe são os do próprio jogo.

## 0. Princípios

- **Por nome, não por offset.** Classes, propriedades e enumerações saem do registro de tipos. Offset fixo só
  no que o motor não registra (posição, câmera, vida, item na mão).
- **Validar antes de usar.** Versão pelo SHA-256; depois 9 classes conhecidas (nome, tamanho, herança), as
  classes de script e a barra `Health`. Se algo não bate, a leitura não liga e o log diz o motivo.
- **Ler não escreve.** A leitura usa `ReadProcessMemory` no próprio processo: endereço inválido vira erro, não queda.
  Escrever e chamar funções do jogo só em `mb-cyberpunk-call`, na thread dele e com os tipos conferidos (§12).
- **Leitura fora da thread do jogo.** Tem thread própria (20 vezes por segundo).

## 1. Fontes de evidência

- **Executável**: `.text` legível, 6,52 bits por byte, 256.120 funções; não está cifrado nem compactado.
  Assinatura digital da CD PROJEKT RED válida.
- **`bin/x64/cyberpunk2077_addresses.json`**: é do próprio jogo. O cabeçalho traz a data de compilação
  `6b0dcf48`, a mesma do executável. São 1.007.628 entradas (917.366 símbolos distintos), só 76 com nome. O campo
  "secondary hash" é o SHA-256 do nome decorado do MSVC: quem sabe o nome acha o endereço
  (ex.: `??_7ClassType@rtti@@6B@`). Ajuda muito, mas a leitura não depende dele em tempo de execução.
- **`tools/redmod`**: scripts e dados oficiais da CDPR; deles vieram os nomes dos campos de equipamento.

Para refazer tudo numa versão nova (só lê o disco, leva uns 2 s):

```
cargo run --release -p mb-cyberpunk-rtti --bin mb-cyberpunk-rtti-scan -- "<jogo>/bin/x64"
```

## 2. Sistema de tipos

| O quê | Onde / formato | Evidência | Confiança |
| --- | --- | --- | --- |
| Hash de `CName` | FNV-1a 64, com o sinal de cada byte estendido; vazio e `None` = 0 | função `0x29ACD0`; 10.061 pares texto + hash no código | estático |
| Pool de nomes | `0x56D4780`; 0x80000 baldes em `+0x18`; nó: hash `+0`, próximo `+8`, tamanho (byte) `+0x10`, texto `+0x14`; nós sem alinhamento de 8 | busca `0x29C1E0` | visto no jogo aberto |
| Sistema de tipos | `0x5B08188`; byte "pronto" `0x563AD87` | `ITypeSystem::GetInstance` `0x30A5D0` | estático |
| Tipos por nome | mapa em `+0x10`, chave `CName` | `GetType` `0x364F40` | estático |
| Mapa do motor | baldes `+0`, quantidade `+8`, capacidade `+0xC`, nós `+0x10`, tamanho do nó `+0x1C`; nó: próximo, hash, chave `+8`, valor `+0x10` | várias buscas | estático |
| Vetor | dados `+0`, capacidade `+8`, quantidade `+0xC` | `GetProperties` `0x2FEED0` | estático |
| Espécie do tipo | função 4 da tabela virtual (`mov al, N; ret`): 2 classe, 5 enumeração, 13 bits | `GetERTTITypeString` `0x30B620` | estático |
| Classe | de cima `+0x10`, nome `+0x18`, propriedades `+0x28`, funções `+0x48`/`+0x58`, tamanho `+0x68`, flags `+0x70` | construtor `0x2FE4E0` | estático |
| Propriedade | tipo `+0`, nome `+8`, offset `+0x20`, flags `+0x28`; bit 21 = valor de script, em `[objeto+0x38]` | construção `0x3088A0` | estático |
| Enumeração | tamanho do valor `+0x20`, nomes `+0x28`, valores (i64) `+0x38` | | estático |
| Função | nome `+8`, nome curto `+0x10`, retorno `+0x18`, parâmetros `+0x28`, flags `+0xA8`; nativa: índice `+0xF8` nas tabelas `0x4F41E30` (global/estática) e `0x4F81E30` (de objeto) | construtor `0x30BE20` | estático, ainda sem uso |
| Classe de um objeto | `[objeto+0x30]`; sem ela, a função 0 da tabela virtual | `ISerializable` | estático |

## 3. Jogador, câmera e NPCs

`GEngine` (`0x4FC5C20`) → `+0x348` sessão → `+0x10` instância do jogo. `GetSystem` (`0x395D250`): mapa em `+8`,
classe → sistema; classe abstrata passa antes pelo mapa em `+0x48`.

| O quê | Formato | Confiança |
| --- | --- | --- |
| Jogador local | `cpPlayerSystem` `+0x60580` | visto no jogo aberto |
| Entidade | id `+0x48`, estado `+0x156` (3 ou 4 = posição válida), transformação `+0xB0` | visto no jogo aberto |
| Posição | inteiros de 32 bits em `+0xE0` da transformação, em 1/131072 m | visto no jogo aberto (falta medir a escala) |
| Orientação | quaternion i, j, k, r em `+0xF0`; +Y frente, +X direita, +Z cima | leste visto no jogo aberto (falta o sinal do `pitch`) |
| Registro de entidades | instância `+0x78` → `+0xD0`, mapa `+0x50`, chave = id, valor = referência fraca | visto no jogo aberto |
| Câmera ativa | `gameCameraSystem`: posição `+0x500`, orientação `+0x510`, campo de visão `+0x520` | visto no jogo aberto (campo de visão 59,2 a pé e 51 no carro; falta comparar com o menu) |
| Vida | `gameStatPoolsSystem`, mapa `+0xA8` por (entidade, barra): máximo `+0x1B8`, porcentagem `+0x1C0`; chave em `0x2097280` | visto no jogo aberto; barras inativas (mapa `+0x78`) não são lidas |
| Item na mão | `gameTransactionSystem`, mapa `+0x80` por instância → vetor `+0xB0` de 0x90 bytes; espaço `AttachmentSlots.WeaponRight`; `ItemID` em `+0x288` do item | visto no jogo aberto |
| Espaços de equipamento | `EquipmentSystem` → `ownerData` → `equipment` → `equipAreas` → `equipSlots` (scripts, por nome) | visto no jogo aberto (`Weapon` 3 de 6, com 3 armas equipadas) |

**Quantas armas?** Os dados do jogo definem **6 espaços** na área `Weapon`, mas a tela de inventário só usa os 3
primeiros como mão direita (`RightSlot_1..3`) e os outros 3 como mão esquerda (`LeftSlot_1..3`). `ArmsCW` e
`SystemReplacementCW` usam o padrão da área de implante. O total que o jogador vê se confere com o jogo aberto.

**No contrato** (`EntityState`): id = 64 bits em hexadecimal; `type` = classe; posição como no jogo (metros, Z para
cima); `yaw` 0 = +Y, 90 = +X, horário; `pitch` negativo = para cima (igual ao Skyrim). A orientação do jogador é a
da câmera quando ela está a menos de 6 m dele. Em `extra`: `camera`, `weapon`, `equipment`, `record` (`TweakDBID` em
hexadecimal; o texto não está no executável) e `health_known = false` quando a vida não pôde ser lida.

Ainda não lidos: atitude (`hostile`), velocidade, nome mostrado na tela, hora e clima.

## 4. Spawn de NPC e animações

Criar e comandar já funciona: §14. O que segue é o plano de antes; das animações, nada foi feito.

- **Spawn**: usar o sistema de spawn dinâmico de entidades do próprio jogo (presente nas versões
  2.x, a confirmar), com um registro de personagem do TweakDB (`Character.*`), posição,
  orientação e tags; remover pelo mesmo sistema (`world.despawn`, `companion.spawn`).
- **Comandos de IA**: os scripts oficiais têm comandos de IA (mover, seguir, combate) enviados ao
  componente de IA do NPC. Montar o comando pelo RTTI (instanciar a classe do comando, preencher
  propriedades por nome) e enviar pela função do componente.
- **Animações**: candidatos: workspots (sistema de animações contextuais) e "anim features" do
  controlador de animação. Começar pelo que tiver menos estado.
- **Companheiro**: NPC de registro existente + comandos de seguir/mover; interação do jogador
  detectada por hook na interação (`companion.interact`).

## 5. Ponto de tick

`CBaseEngine::ProcessBaseLoopFrame` em `0xE05A00` (objeto do motor em `rcx`, tempo do quadro em `xmm1`): um dos 76
nomes do mapa oficial. Contador de quadros em `GEngine+0x28`. A leitura não precisa de hook. Os comandos (L3) vão
precisar: drenar a fila ali, sem nunca esperar a rede.

## 6. Conferir com o jogo aberto

Com uma DLL de debug, `Options.dump_dir` grava todos os tipos em texto (o arquivo é do usuário, não vai para o
repositório).

1. No log: "tipos conferidos" antes do menu. "leitura desligada" traz o motivo.
2. Ao carregar um save: "jogador encontrado". Se não, a linha "esperando o jogador" diz em que passo parou.
3. Posição: andar para o norte do mapa soma em `y`; subir uma escada soma em `z`.
4. `yaw` perto de 0 olhando para o norte e 90 para o leste; `pitch` negativo olhando para cima.
5. Vida igual à do menu, depois de um dano e de uma cura.
6. `weapon` aparece ao sacar, troca ao trocar e some ao guardar.
7. `equipment.Weapon`: total e usados contra a tela de inventário; depois `ArmsCW` e `SystemReplacementCW`.
8. NPCs: contar pessoas numa rua, matar uma (`alive` falso), afastar 100 m (some da lista).
9. Fotos, câmeras de vigilância, veículos, cenas de Johnny e carregamento de save: nada trava nem fica preso ao
   personagem antigo.
10. Tempo de cada leitura num lugar cheio e queda de quadros com a leitura ligada e desligada.

**26/12/2026, 2.51, lendo de fora do jogo** (`examples/ao-vivo.rs`): confirmados os itens 5 e 6, `Weapon` no 7, a
morte de um NPC no 8, e carro e viagem rápida no 9. Leitura completa, com varredura e equipamento: pior caso de 27,5 ms em
compilação de debug, fora da thread do jogo. **Dentro do jogo**, no mesmo dia: 8 minutos, menu, dois carregamentos e saída sem falha; 296 estados em 15 s, da captura ao script
2,0 ms (p50) e 3,8 ms (p95). Faltam: 30 minutos seguidos, 3 (norte e altura), 4 (`pitch`), implantes no 7, sair do raio no 8,
fotos e Johnny no 9, e os quadros por segundo no 10.

## 7. Registro por versão do jogo

Versão fora da tabela → nada liga.

| Versão | SHA-256 do executável | Compilação | Conferido |
| --- | --- | --- | --- |
| 2.51 (arquivo 3.0.5832351) | `d9e567071cf23b4d7ba2cc6c2e9c2333da43292aba3a5a5405c4752b90d299b2` | `6b0dcf48` | analisador: tudo bateu; jogo aberto: em parte (§6) |

Os endereços ficam em `conectores/cyberpunk2077/rust/rtti/src/version.rs`. Versão nova: rodar o analisador, copiar os
endereços, rodar de novo até "Tudo bateu" e repetir a §6.

## 8. Câmera pela cabeça (VR)

Código em `conectores/cyberpunk2077/rust/camera`. Endereços em RVA, da 2.51. Confiança: **E** = lido no executável;
**H** = hipótese; **J** = visto com o jogo aberto.

### Caminho da câmera

```text
pilha de câmeras (+0x48) ─► 0x23E8CF0 mistura ─► pose do jogo (+0x500) ─► 0x23E6770 ─► câmera de imagem (+0x60)
                                                   └─► mira, movimento             ▲ gancho
```

| O quê | Onde | |
| --- | --- | --- |
| Atualização do `CameraSystem` por quadro, registrada como `CameraSystem/Tick` | 0x23E46B0 (slot 0x1D8) | E |
| Monta a câmera de imagem da câmera ativa: `(sistema, saída) -> saída` | **0x23E6770** (slot 0x2E8) | E |
| Monta a câmera de imagem a partir de uma pose: `(sistema, saída, dados)`; calcula as matrizes | 0x23E8640 | E |
| Dados: posição em 3 inteiros (1/131072 m), rotação +0x10, campo de visão +0x20, lentes até +0x8C | sistema +0x500 | E |
| Pilha: dados +0x48, quantidade +0x54, 0x20 por câmera, componente em +0 | sistema | E |
| A última da pilha é a que manda | | H |
| Câmera especial (referência fraca) que toma o lugar da pilha | sistema +0x5E0 | E |
| ... é o modo foto e semelhantes | | H |
| Preenche os dados do quadro de desenho com +0x60 e com a visibilidade em +0x440 | 0x23E4290 (slot 0x1D0) | E |
| ... e esse é o quadro principal. O chamador do slot 0x1D0 **não foi achado**; o formato é igual ao das câmeras virtuais (0x3381B50) | | H |
| Tabelas virtuais, conferidas pela classe que a primeira função devolve: `gameFPPCameraComponent` 0x47AE3F8, `vehicleTPPCameraComponent` 0x482AC68, `vehicleVehicleProxyBlendCamera` 0x4821BE0 (manda por uns 0,3 s na troca entre primeira e terceira pessoa no carro) | | J |
| `gameFPPCameraComponent.headingLocked` (+0x3F6, nome do RTTI) = o jogo prende o olhar nas cenas | | H |

### Por que ali

0x23E6770 também é chamada fora do desenho, então o desvio olha **para onde ela volta** e só mexe em dois casos:

| Quem chama | Volta para | Recebe a cabeça |
| --- | --- | --- |
| Atualização da câmera | 0x23E49CC | sim |
| Visibilidade da vegetação | 0xEA3D91 | sim, a mesma do quadro |
| Origem da mira (0x39A21C0), usada pela seleção de alvos e pelas armas | 0x39A23EF | **não** |
| Teste de interação na tela (0x1CB0C40), retângulo na tela (0x254FD50) | | não |

Nada é escrito no `CameraSystem`: o desvio copia os dados de +0x500, soma a cabeça na cópia e chama 0x23E8640 com ela. A
direção da mira vem de +0x500 (slot 0x228).

Também leem a câmera de imagem, e portanto seguem a cabeça: efeitos de impacto de bala (0x2380DB0), carga do mundo
(0xFA4BF0) e a conversão entre mundo e tela (slots 0x2C8 a 0x2E0). Efeito em jogo não conferido.

### Conferir

```powershell
cargo run -p mb-cyberpunk-camera --example camera -- arquivo "<jogo>\bin\x64\Cyberpunk2077.exe"
cargo run -p mb-cyberpunk-camera --example camera -- jogo PID 60   # só lê, de fora do jogo
```

`arquivo`, em 26/12/2026: as quatro funções conferem, sem relocações dentro delas.

`jogo`, no mesmo dia, com o VR desligado: `imagem-jogo` = 0 parado e girando (a relação entre +0x500 e +0x60 é **J**), e a pé
quem manda é o jogador. Falta anotar quem controla a câmera no carro (1ª e 3ª pessoa), numa conversa, numa cena, numa câmera de vigilância e no modo foto.

## 9. Dois olhos e profundidade (VR)

Código em `conectores/cyberpunk2077/rust/stereo`. RVA da 2.51. **E** = lido no executável; **P** = escrito em
`cyberpunk-vr-port` ((c) 2026 dariulone, MIT), não conferido por nós; **H** = hipótese; **J** = visto com o jogo aberto.

### O modo de dois olhos do jogo

O jogo tem um modo para o monitor Samsung Odyssey 3D: uma simulação, a cena percorrida uma vez, e cada olho numa metade da
mesma imagem. Nós fazemos o papel do monitor.

| O quê | Onde | |
| --- | --- | --- |
| Construtor do objeto do monitor (0x13E0 bytes); guardado em plataforma +0x4680 | 0x345D0B0 | E |
| ... abre o monitor pela fábrica e cria os buffers, se o byte +0 não for zero | 0x345D670 | E |
| Plataforma de vídeo | `[0x4FC2BE0]` | E |
| Trava, por vista e por quadro: interruptor ligado **e** função 10 do monitor responde sim | 0x342A74F | E |
| ... vira o recurso 98 do quadro (vista +0x25B8, bit 34) | 0x342ADD9 | E |
| Interruptores: usar o nosso valor / dois olhos / lado a lado, sem entrelaçar | 0x4CE1418 / 0x4CE1498 / 0x4CE1518 | E |
| Produtor da vista: 4 planos de 0x3E0 bytes a partir de vista +0xE0; o 2 é a arma | 0x34642E0 | E |
| Distância entre os olhos, do mundo e da arma (plataforma, slots 0x440 e 0x448) | 0x33DC320, 0x33DC380 | E |
| Copia a câmera para os olhos, em ± metade da distância | 0x5E5D40 | E |
| Monta as matrizes de uma câmera | **0x5E3A90** | E |
| Nós de ray tracing próprios: `PrepareStereoRayTracing`, `MergeStereoRayTracing`, buffers `_RightView` do RTXDI | textos | E |
| Path tracing certo nos dois olhos | | H |
| Ligar e desligar com o jogo aberto: a trava é lida a cada quadro | | J |
| Preparar depois de o vídeo existir não funciona | | H |
| Telas do mundo e câmeras virtuais (0x3381B50) ficam com um olho só: elas zeram a marca | | E |

Câmera de desenho (E): campo de visão vertical em graus +0x20, aspecto +0x28, zoom +0x2C, deslocamento +0x30/+0x34, perto
+0x40, longe +0x44, projeção +0x190, olho +0x398 (1 esquerdo, 2 direito), marcas +0x399 (bit 0 = tem olhos, bit 1 = é um
olho), distância +0x3C0, convergência +0x3C4, bordas calculadas +0x3C8/+0x3CC (saída), olhos +0x3D0 e +0x3D8.

**Lente de cada olho.** 0x5E3A90 soma o deslocamento depois de montar a projeção (`x += desloc · w`), então a projeção
assimétrica do OpenXR cabe nos campos da câmera, com as tangentes l, r, u, d:

```text
fov = 2·atan((u-d)/2)   aspecto = (r-l)/(u-d)   desloc = (-(r+l)/(r-l), -(u+d)/(u-d))   convergência = 1e6 (paralelos)
```

A câmera do meio decide o que é visível e cobre os dois olhos. As bordas +0x3C8/+0x3CC são calculadas antes do
deslocamento; quem as usa não foi achado.

Limites:

- O campo de visão passa a ser o do headset: o zoom da mira deixa de existir (E).
- DLSS e Ray Reconstruction rodam uma vez sobre a imagem inteira, com um histórico e a câmera do meio (E). Pode borrar
  mais do que com um histórico por olho, e errar na emenda (H).
- Reflexos usam a direção do meio, a 3 cm de cada olho (P).
- HUD, menus e telas de carga ocupam a imagem inteira, não cada metade (P).
- O gerador de quadros do jogo não serve ao headset: com ele ligado chegam só as imagens de verdade, e elas caem de 58 para 51 por
  segundo (J).
- Em 2560x1440 cada olho recebe 1280x1440.

### Profundidade

O jogo marca os buffers do DLSS um a um com `slSetTag` (0x34A7390) e em seguida chama `slEvaluateFeature` (0x34A822B), na
mesma thread e na mesma lista de comandos.

| O quê | Valor | |
| --- | --- | --- |
| Tipos | 0 profundidade, 1 vetores de movimento; iguais com DLSS (0) e Ray Reconstruction (1001) | J |
| Com Ray Reconstruction, 12 marcas por quadro. A do tipo 0x28 vem vazia e com a **lista de comandos nula**: não apaga as outras | | J |
| Estado | 0xC0 (leitura por shader) | J |
| Tamanho | o de desenho, antes do DLSS: 1715x965 para 2560x1440 em Qualidade | J |
| Validade | até o Present; com o recurso 88 ligado, só naquele instante | E |
| ... o recurso 88 é o gerador de quadros | | P |
| Sem DLSS, DLAA nem Ray Reconstruction | não há marca nenhuma | E |
| Formato | R32_TYPELESS com uso de profundidade; confirmar com `GetDesc` | P |
| Objeto do DLSS; nele, a cópia do que vai em `slSetConstants` | plataforma +0x4658; +0x200 | E |
| Tamanho de desenho e de saída | objeto do DLSS +0x3D0 e +0x3E0 | E |
| Campo de visão em `slSetConstants` | em **graus**, não radianos | E |
| Profundidade invertida (perto = 1), perto 0,02 e longe 16000 | | J |
| Braços e arma | no mesmo buffer e com a conta normal: caem no mesmo lugar que no modo de dois olhos. O port os vê espremidos perto de 0,906; aqui não aconteceu | J |
| Partes translúcidas da arma | não gravam profundidade: vem a do que está atrás | J |
| HUD | fora: é desenhado depois do DLSS | J |
| Vetores de movimento | na mesma lista de marcas, do tamanho de desenho; vão do ponto de agora ao de antes, com o movimento da câmera dentro | J |
| ... escala em `slSetConstants` (`mvecScale`) | 1 e 1 com uma imagem; **0,5 e 1 com os dois olhos**: cada metade tem os vetores dela | J |
| DLSS com os dois olhos | uma avaliação só, na imagem inteira, com Ray Reconstruction | J |
| ... girando a 170°/s, o que passa de um olho para o outro na emenda | 1 a 2 pontos na última coluna; a margem da lente esconde | J |

Metros saem da projeção que o jogo informa (`cameraViewToClip`), sem supor a convenção: `eyes::metres`.

### Uma câmera que cobre os dois olhos

Para o modo de um olho só (`wide.rs`). O jogo desenha uma imagem do lugar do olho principal, e a lente cobre os dois.

| O quê | Onde | |
| --- | --- | --- |
| Monta a câmera da vista de quem joga: saída, dados, posição anterior. Só o produtor 0x34642E0 a chama | 0x5E2CD0 | E |
| ... dados: rotação +0, posição +0x10, deslocamento +0x30/+0x34, campo de visão +0x38, aspecto +0x3C, zoom +0x48, marcas +0x4C (bit 2 = dois olhos) | | E |
| Põe a lente própria de um plano (a arma) na câmera | 0x5E26E0 | E |
| ... lente: campo de visão +0, zoom +4, deslocamento +8/+0xC, escala e soma da profundidade +0x10/+0x14, perto e longe +0x18/+0x1C | | E |
| ... a câmera do plano nasce como cópia da do mundo; 0x5E26E0 só roda se o plano tem lente própria | vista +0x2470 + 0x10 por plano | E |
| ... e grava na câmera a escala e a soma da profundidade, em +0x38 e +0x3C, usadas ao montar a projeção | | E |
| ... depois refaz as câmeras dos olhos a partir da do meio (0x5E4960), o que pode tirar a distância entre os olhos da arma | | P |
| Lente que o jogo pede para o plano 2, carregando um corpo com arma na mão: campo 59,2, zoom 1, profundidade com escala 1 e soma 0, perto 0,02, longe 4000. Não espreme a profundidade | | J |
| Não chamar 0x5E26E0 para o plano 2 (`layer.rs`): sem diferença visível no olho esquerdo, a -45 e -70°. Olho direito não conferido | | J |
| Os pés do corpo carregado cobrem o peito, que está mais perto: botas a uns 0,85 m e a borda do tecido a 0,22 m, pela diferença entre os olhos | | J |
| O plano da peça (+0x9D, copiado ao construí-la em 0x359A7D0) é lido por duas montadoras de listas: 0x35CF748 e 0x35A308B. A ideia vem do estudo de `cyberpunk-vr-port` (dariulone, MIT) | | E |
| 0x35CF748 só viu peças de outros planos, em rajadas: nenhuma da primeira pessoa, com arma na mão e carregando um corpo | | J |
| Lista de desenho = plano + 10 * passada, com o plano no quarto argumento. Oito chamadas, entre elas as das duas montadoras | 0x349D9B0 | E |
| A lista própria do plano 2 é a causa dessa ordem errada | | H |
| Trocar os dois dados por cópias muda só a vista de quem joga: uma chamada de cada por quadro, 0 falhas | | J |
| A lente pedida volta em `cameraViewToClip`: dá para saber com que lente cada imagem foi feita | | J |
| A lente só vale com a câmera do jogador: no menu principal a cena apareceria alargada numa tela plana | `FOLLOWING` | P |

**Cuidado com funções pequenas do jogo.** Quem chama 0x5B5500 (em 0x3598DF8) conta com r8, r9 e r10 intactos na volta, porque a função
só usa rax e xmm0. Um gancho comum ali derrubou o jogo duas vezes, sempre em 0x3598E27 (J). Antes de enganchar uma
função assim, leia o que quem chama usa depois.

**O driver parou uma vez no modo `depth` (26/12/2026)**, com a geração já desligada: evento 153 do `nvlddmkm`, sem 4101, e `DEVICE_HUNG`
(`0x887A0006`) no despejo do jogo. O principal suspeito é o headset simulado dos testes, que soltava cópias com a placa ainda usando
(corrigido), mas a causa não está provada. O modo e a geração nele voltaram depois de sessões limpas no jogo e da validação do Direct3D
12. Se o driver parar de novo, trave os dois antes de procurar a causa.

**O nome de cada quadro.** No Streamline o jogo alterna só dois endereços de `FrameToken` (J). Pelo endereço, um quadro que ficou sem a sua
câmera ou profundidade recebe a de dois quadros antes. O número de dentro do `FrameToken` não se repete: é ele que junta cor, câmera,
profundidade e vetores (`mb_framegen::number_of`), e o que não bater é recusado (`dll/src/pairing.rs`). O HUD é uma camada à parte: se
só ele faltar, a imagem nova sai com o último HUD de até meio segundo, ou sem HUD. Se o jogo já o desenhou na imagem, nenhum vai por cima.

### Conferir

```powershell
cargo run -p mb-cyberpunk-stereo --example estereo -- arquivo "<jogo>\bin\x64\Cyberpunk2077.exe"
cargo run -p mb-cyberpunk-stereo --example estereo -- jogo PID 10   # só lê, de fora do jogo
```

`arquivo`, em 26/12/2026: os 11 trechos conferem, sem relocações dentro deles.

## 10. HUD e menus (VR)

Código em `conectores/cyberpunk2077/rust/hud`. RVA da 2.51; marcas **E**, **P**, **H** e **J** como na §9.

### Como o jogo desenha a interface

| O quê | Onde | |
| --- | --- | --- |
| Monta a câmera plana da interface: contexto, largura, altura, estágios, buffer, olho (0 imagem só, 1 esquerdo, 2 direito) | **0x3487940** | E |
| ... bloco de 0x360 bytes. Matriz `[2/w,0,0,-1; 0,-2/h,0,1; 0,0,1,0; 0,0,0,1]` em +0, +0x80, +0xC0, +0x100 e +0x1C0; tamanho em +0x2F0; olho em +0x354 | | E, J |
| Abre o buffer, fecha, liga nos shaders (posição 1) | 0x38E9320, 0x38E94A0, 0x38E8C80 | E |
| Passe da interface: chama a câmera com olho 1, 2 ou 0 | 0x3596340; retornos 0x35966CA, 0x359688F, 0x35969A7 | E |
| A tela tem sempre o tamanho da janela, e nos olhos 1 e 2 é espremida em meia janela: mesmo ponto em cada metade | | J |
| Telinhas internas: a mesma câmera, olho 0, tela pequena | 0x35A0E16 | E |
| O HUD vai para uma superfície própria, do tamanho da janela, alfa pré-multiplicado, limpa no começo do passe | número em 0x35AC4A0 | E |
| ... e é composto depois, num passe de compute com sombra, halo e curvatura | 0x3598050 | E |
| Ponto do mundo para a tela, e a volta: marcadores, nomes, mira | 0x1A6B380, 0x1A6B430, 0x1A6B3E0 | E |
| ... com a câmera do meio, a mesma da §9 | | J |
| ... 0x1A6B430 tem um quarto argumento (r9b): 1 = câmera do olho esquerdo, 2 = direito, outro = a do meio. **Repassar no gancho** | 0x23E65E0 | E |
| Em estéreo, o marcador é projetado duas vezes, pelo meio e pelo olho esquerdo; a diferença vai para o elemento (+0x200), que anda isso para a direita no olho esquerdo e para a esquerda no direito | 0x309ED79, 0xB0EBE0 | E, J |

### O que fazemos

Trocamos a matriz da câmera plana, por olho, por uma que põe a tela num painel a 2 m, com 3,1 m de largura (±38°), segundo
a lente de cada olho. Os pontos do mundo passam pela conta inversa e saem na direção em que estão.

Mesmo elemento do HUD, em graus a partir do centro de cada olho:

| Elemento | Antes: esquerdo / direito | Depois: esquerdo / direito |
| --- | --- | --- |
| Minimapa | 35,3 / 52,7: separa 17,4, impossível de juntar | 33,0 / 31,7: converge 1,3 (1,95 m) |
| Vida | -51,0 / -32,2: separa 18,8 | -29,3 / -30,7: converge 1,4 (1,95 m) |
| Ícone do telefone | | -34,5 / -35,7: converge 1,2 (1,95 m) |

Na vertical, 0 ponto de diferença em todos (J).

**A distância dos marcadores.** A diferença entre as duas projeções trazia também a lente do olho: cada olho levava o
marcador 0,6 de tangente para um lado. Agora ela é só o que falta da distância do painel até a do ponto. Três marcadores a
10 m, em tangente a partir de cada olho (J; também com a cabeça virada e no scanner):

| Marcador | Antes: esquerdo / direito | Depois | Certo |
| --- | --- | --- | --- |
| 12° à esquerda | 0,323 / -0,751 | -0,204 / -0,218 | -0,209 / -0,216 |
| No centro | 0,623 / -0,621 | 0,006 / -0,005 | 0,003 / -0,003 |
| 12° à direita, 2 m acima | 0,917 / -0,490 | 0,219 / 0,210 | 0,216 / 0,209 |

**A curvatura.** O jogo curva a tela ao compor, em volta do meio da imagem inteira; no alto, isso dava 7 a 14 pontos de
diferença vertical entre os olhos. Tiramos a curva dos ajustes durante a composição e a devolvemos depois.

| O quê | Onde | |
| --- | --- | --- |
| Composição do HUD sobre a imagem; só chamada por tabela (0x49A7090) | **0x3598050** | E |
| ... o bloco dela tem 528 bytes nesta versão, não 432; curvatura em +0x30 e +0x34, tamanho em +0x108 | 0x3599E7C | J |
| ... ajustes: vista +0xF90 ou, se nulo, [[vista +0x168] +0x58] +0x10; mesmas posições do bloco | 0x35981FF | E |
| Copia os ajustes para o bloco. **Não pôr gancho**: 0x3598DF8 conta com r8 a r10 intactos na volta, e o jogo cai | 0x5B5500 | J |

No modo de uma imagem só (`turn_on_single`, `set_single`), a mesma troca é feita no olho 0, só para a tela inteira. Menu,
mapa e carregamento usam o mesmo caminho: quem chama tem de desligar neles.

### O HUD à parte

`apart.rs` entrega a superfície do HUD logo depois de desenhada. Quem a recebe copia; ela é limpa, e o jogo não mostra nada.

| O quê | Valor | |
| --- | --- | --- |
| Passe da interface, por quadro | **0x3596330**, só chamada por tabela (0x49A7CC0); uma vez por quadro | E, J |
| Superfície | 2560x1440, `R8G8B8A8_UNORM_SRGB`, sempre a mesma; nome `0x31CF52F9 ^ (camada << 24)`, camada 0 | J |
| ... na tabela `[0x4FD3DB8] + (número - 1) * 0xB0`: recurso +0x2F1D8, vista +0x2F1F0 ou [[+0x2F218]], tamanho +0x2F226 e +0x2F228 | | E, J |
| Troca de estado do jogo; fica na espera do contexto (+0x528 e +0x534) até ser gravada | 0x3902590 | E, J |
| Contexto de desenho: variável de thread +0x198; lista de comandos em +0x30 | | E, J |
| O HUD e o DLSS do mesmo quadro são gravados **ao mesmo tempo**, em threads e listas diferentes, em qualquer ordem | | J |
| Copiar por quadro e compor nós mesmos | | J |
| Com os dois olhos, a mesma superfície já traz o HUD de cada metade no lugar | | J |
| Ponto do mundo para a tela com uma imagem só: conta com a lente que o jogo **pediu** (59,2° na vertical, muda com a mira), e não com a larga | | J |
| ... o zoom da mira vem à parte, em +0x48 dos dados da câmera: 1,2 com um fuzil (59,2° viram 50,7°) | | J |

**Nos dois olhos, em resolução cheia.** O passe desenha o olho 1, muda a área de desenho e desenha o olho 2, cada um em
meia janela. Damos a cada olho a superfície inteira: a do olho 1 é copiada e limpa antes de o olho 2 começar. As duas cópias
ficam uma embaixo da outra numa textura de 2560x2880, e cada olho do headset lê a sua metade, já no tamanho dele. Os
marcadores continuam com a distância certa, porque cada olho tem o seu HUD.

| O quê | Valor | |
| --- | --- | --- |
| Área de desenho: x, y, largura, altura, perto, longe | 0x3900590 | E, J |
| Imagem de cada olho no headset, com o HUD à parte | 2064x2208, e não 1280x1440 | J |
| Relógio do minimapa, o menor texto do HUD | antes ilegível, agora se lê | J |
| Mirando com fuzil (`UpperBody` 6, `ZoomLevel` 1,5), marcadores a 10 m em tangente: 12° à esquerda (só o olho esquerdo), centro (só o direito), 12° à direita | -0,206; -0,002; 0,217 / 0,210, iguais a sem mirar | J |
| Custo de compor os dois olhos em 2064x2208 | 0,10 ms por quadro; sem a camada, 0,04 | J |

Um fundo que chega à beira do painel (o do celular) continua para fora dele e escurece a vista toda, em vez de terminar num
retângulo (J).

**Uma imagem só quando não há o que ver em dois olhos.** Sem a câmera do jogador (tela inicial, cenas) ou no carregamento, o
interruptor de dois olhos do jogo (§9) vai a 0, e a imagem inteira aparece na tela virtual. O carregamento cobre um mundo que
já está sendo desenhado; quem avisa é `ScriptGameInstance.IsSavingLocked()`, com `LoadingScreen` entre os motivos (J).
Nos menus a câmera também para de seguir a cabeça: a tela fica parada, com o mesmo tamanho em todos os casos (J). O menu
principal não acende `IsInMenu`; ele é reconhecido por não haver jogador.

### Opções e menus, pelas funções do jogo

| O quê | Como | |
| --- | --- | --- |
| Há um menu aberto (pausa, mapa, inventário) | `UI_System.IsInMenu`, no blackboard; ler custa uns 15 µs | J |
| Carregamento (`IsSavingLocked`) | ler custa 72 a 81 µs: perguntamos a cada 100 ms | J |
| Geração de quadros escolhida | `GetSettingsSystem()`, `GetVar("/graphics/presets", "FrameGeneration")`, `GetIndex()`: `Off`, `DLSS`, `FSR3` | J |
| ... mudar pede reinício (`NeedsRestartToApply`): começando em `Off`, a biblioteca da DLSS-G nem é carregada | | J |
| Modo do DLSS (`GetVar("/graphics/presets", "DLSS")`) | `SetIndex` e `ConfirmChanges` mudam só a opção, **não o vídeo**. O que vale é o campo `0xD0` das opções de vídeo (`0x34E13D0`), comparado a cada quadro com o aplicado, `0x140`: 0 automático, 1 DLAA, 2 qualidade, 3 equilibrado, 4 desempenho, 5 ultra | J |

### O que chega ao headset

| Tela | O que o jogo desenha | |
| --- | --- | --- |
| HUD, celular, mensagens | Um em cada olho, no painel | J |
| No carro, por dentro | O mesmo HUD, no lugar. A velocidade está no painel do carro | J |
| Modo foto | Idem à pausa; `IsPhotoModeActive` acende e `IsInMenu` não. No headset: menu segurado e um clique do analógico direito | J |
| Pausa, mapa, inventário, menu principal, carregamento | Uma imagem só, inteira, na tela parada de 3,2 m a 2,4 m | J |
| Tela inicial | Idem. As faixas pretas são do jogo: ele desenha o vídeo em 2560x1088, com o aviso para continuar na borda de baixo | J |
| Cenas e braindance | não vistos; sem a câmera do jogador, devem cair na mesma regra | H |

### Luneta

O vidro do jogo é transparente: mostra a cena em 1:1, e o zoom dele aumentaria a vista inteira. Nós ampliamos só a imagem
dentro do vidro, em volta do ponto que o tiro atinge.

| O quê | Valor | |
| --- | --- | --- |
| Mirando | `PlayerStateMachine.UpperBody` = 6; fator em `ZoomLevel` (1,5) | J |
| Lugar da arma | `GetLocalToWorld()` de qualquer peça: todas têm a mesma origem, e o vidro só existe na malha | J |
| Vidro do Grad (`w_att__scope_sniper_01_5183`), a partir da arma | 0; -0,112; 0,149 m; 6,7 cm de largura, altura 0,38 dela, em forma de óculos | J |
| O cano fica 19 cm abaixo do olho | a menos de uns 5 m o tiro cai fora do vidro: a marca some, a ampliação fica | J |
| O que o tiro atinge | `SyncRaycastByQueryPreset` com `"Bullet logic"`, a partir de 1 m; mais perto, ele bate na própria pessoa | J |
| Tiro e marca, pilar a 13,2 m, ampliação 2 | furos a uns 5 e 18 cm da marca (0,2° e 0,8°); medido em fotos de antes e depois do tiro, e a arma balança até 1° entre elas | J |
| Custo, só enquanto se mira | 50 a 65 µs por quadro | J |

### Limites

- Sem a superfície à parte, cada olho tem 1280 pontos de largura e o texto pequeno não se lê.
- Marcador preso à borda fica na borda do painel (P).
- Luneta: só a do `Preset_Grad_Default` amplia; as outras mostram a vista em 1:1. Só o olho atrás do vidro vê ampliado.
- Luneta: só em `full`. Numa foto logo depois do tiro a marca não apareceu, e a causa não foi achada (J).
- Ao voltar de `depth` para `full`, o HUD some por uns 0,15 s, até as cópias dos dois olhos ficarem prontas (J).
- Aviso ou HUD na frente de um braço: sai por cima dele, mas a 2 m de distância, e os olhos estranham.
- O que o jogo não projeta por essas funções, como a mira no centro, fica a 2 m.

## 11. Mãos (VR)

Código em `conectores/cyberpunk2077/rust/hands`. Só o 2.51. Confiança: **E** lido no executável, **J** visto no jogo aberto (com
headset e controles simulados), **P** vem do projeto MIT `dariulone/cyberpunk-vr-port` e foi conferido no executável, **H**
hipótese.

### Controle e vibração

| O quê | Onde | |
| --- | --- | --- |
| Ponteiros de importação de `XInputGetState` e `GetForegroundWindow` | 0x425FF78, 0x425FC78 | E, J |
| Entrega dos botões só com a janela na frente; retorno da pergunta | 0xA7FB13 | E, J |
| Vibração: o som do jogo procura o controle e manda a força | 0x3DB24F0, 0x3DB2570 | E, J |

- O controle 0 é o de verdade somado ao do headset. Teclado e mouse seguem valendo, e os ícones trocam sozinhos (J).
- Sem controle de verdade, desligar o VR deixa um parado no lugar até o jogo fechar. Sem ele o jogo pausa com "Controle
  desconectado" (J).
- A vibração não vem do XInput, e sim do som (Wwise): tiros e vida baixa vibram as duas mãos (J).

### O que o lateral e o gatilho fazem

RB lança a granada, arremessa quem é carregado e atira com a arma do veículo; RT saca a última arma, bate e atira (E, na
configuração de botões do jogo). RB com as mãos vazias lançou uma granada na rua (J). Por isso, fechar a mão no ar não é botão (J, com cada mão e com as duas,
lateral sozinho e com gatilho):

| | Mão vazia, a pé | Arma de fogo ou branca | Implante de braço ou punhos | Dirigindo | Menu ou cena |
| --- | --- | --- | --- | --- | --- |
| Lateral no ar | nada | nada; à frente da arma, firma | nada | volante ou guidão; fora dele, 0,4 s sacam ou guardam | LB, RB |
| Lateral no corpo | coldre, granada, injetor | o mesmo, e recarga | o mesmo | como no ar | LB, RB |
| Gatilho da mão da arma | nada | ataca | nada | acelera; fora do volante e com arma sacada, atira | RT |
| Gatilho da outra mão | nada | mira ou bloqueia | bloqueia | freia | LT |
| Lateral + gatilho nas duas mãos: punhos juntos à frente do peito, 0,3 s, ou o botão de baixo da outra, 0,5 s | implante, ou lança-projéteis | o botão de baixo | recolhe | nada | os botões |

- Guardar a arma: soltar o lateral que a sacou, ou parar com ela num coldre (J). A que veio da roda ou de um botão não é guardada ao
  soltar. Na troca de implante (`UpperBody` 2) os braços continuam com os controles (J).
- Granada: pegar no peito, do lado oposto ao da arma, e abrir a mão num arremesso para a frente (2 m/s). RB só é apertado ali;
  abrir a mão parada, devagar ou no peito não aperta nada.
- Ao volante (`inputContexts.xml`): Y saca (`EnterCombatMode`), RB atira ou golpeia, LB mira, RT continua acelerando, e B duas
  vezes guarda (`ExitCombatMode`), mas também é pular do veículo andando (E). Por isso o gesto guarda a arma de mão pelo sistema
  de equipamento e não guarda a do veículo (H). Um aperto do gatilho que começou acelerando nunca vira tiro.
- Onde o jogador está: quadro `PlayerStateMachine` do jogador, `Vehicle` (1 dirige, 6 dirige com arma) e `BodyCarrying` (2 e 5,
  carregando alguém: ali o gatilho, sem fechar a mão, arremessa) (E).
- Golpe: 3 m/s e 30 cm de caminho. Punhos, só com eles erguidos no jogo.
- Um lateral apertado jogando nunca vira botão, nem se um menu abrir; e só vale como botão 0,3 s depois de sair do jogo, para um
  engasgo da câmera não parecer um menu.

### Tiro

| O quê | Onde | |
| --- | --- | --- |
| Raio do disparo (`gameEffectObjectProvider_PhysicalRay`), posição 0x128 da tabela 0x4753E68 | 0x1E33050 | P, E, J |
| Quadro de dados do disparo, em efeito +0x48: nomes +0x48, quantidade +0x54, valores +0x58 (24 bytes cada) | 0x19F0990 | P, E, J |

- `playerOwnedWeapon` e `weaponItemRecord` dizem que o tiro é do jogador; `position` e `forward` são a origem (a câmera) e a
  direção, já com a abertura de cada chumbinho (P, J).
- O mesmo quadro passa duas vezes pela função: só a primeira pode girar (J).
- Mão a 15° para o lado e 22° para baixo: o raio virou 26,4°, que é a conta certa (J).
- Armas que lançam projétil (granadas, foguetes, armas inteligentes) usam outro caminho e seguem a câmera do jogo, sem a cabeça (P, H).
- Outros que perguntam onde está a câmera (`[objeto]+0x2E8`): 0x5EAB80, 0x607470, 0x6AEC40, 0x6DEF50, 0xB97320, 0xEA3D10,
  0x1CB0C40, 0x1F09790 e 0x1F0A150. Todos continuam com a câmera original, sem a cabeça (E). O papel de cada um é H.

### Recarga da pistola

Os nomes vêm dos scripts compilados do jogo (`r6/cache/final.redscripts`).

- Balas: `GetSharedData()` da arma, campos `MagazineAmmoCount` e `MagazineAmmoCapacity` do quadro `Weapon`. `GetTotalAmmoCount()` conta
  também as do carregador: 12 e 252, e 9 e 249 depois de 3 tiros (J).
- Vazia, o jogo recarrega sozinho depois de 0,3 s (`NoAmmoDecisions.ToReload`), menos com `PlayerStateMachine.ShootState` em 4, 5 ou 6, os
  estados em que as duas mãos atiram (E). Com 4 escrito no quadro, ela ficou vazia por 2,5 s; com o valor de antes de volta, o jogo
  recarregou (J).
- `StartReload()` e `StopReload()` seguidos enchem o carregador na hora, como em `HandleWeaponUnequip`. De 9 e de 0 foi a 12, com o
  total igual (J).
- `gamedataItemType`: pistola 82, revólver 92 (E; a pistola, J).

### Braços

| O quê | Onde | |
| --- | --- | --- |
| Copia a pose animada para o esqueleto: `(grafo, contexto, pose, nível de detalhe)` | 0x38AC3B0 | P, E, J |
| Esqueleto em grafo +0x40: ossos pai +0x40, nomes +0x50, quantidade +0x5C; ossos em pose +0x30, 48 bytes cada | | P, E, J |

- O do jogador é o único com `Torso_fppCamera_Aim_JNT` e os dois braços; tem 152 ossos (J).
- Mudam só os giros de ombro, cotovelo e pulso, e a pose do jogo volta depois da cópia. Pistola, katana e rifle vão até a mão,
  com a outra mão junto na arma (J).
- Canhoto: o jogo só tem animações de destro. As mãos trocam por um espelho em pé ao longo da arma, os dedos junto, e o osso
  `WeaponRight`, onde a arma fica presa, vai para a mão esquerda sem espelhar (J).
- Pose de repouso, contada a partir do corpo: esqueleto +0x60, quantidade +0x6C. Braços abertos, palma para baixo, dedos
  esticados em leque (J). Dela saem os eixos da mão e de cada dedo, sem depender dos eixos dos ossos.
- De mãos vazias, os braços vão até os controles e os dedos seguem o toque (J). A ponta do indicador anda com o controle: 10 cm à
  frente deram 9,8. Com pistola, só o indicador muda: reto ao lado da arma, ou no gatilho (J).
- Correção da câmera, ainda não vista no jogo: a inclinação dele só passa para a imagem depois de 1° (`Steady`, em
  `cyberpunk-camera/src/view.rs`). O giro, a posição e a mira das armas não mudam.
- A câmera do V respira, e a mão vai junto com a imagem. Tirada a inclinação, sobra a altura: 7 mm no mundo, iguais com a cabeça
  parada ou virando; na imagem a mão fica parada (J). Com a câmera ignorando 5 mm de altura, a mão parada varia menos de 0,01 mm (J).
- Além do alcance do braço do V, a ponta do indicador continua com o controle: de 25 a 85 cm à frente, a distância entre a palma e
  a ponta variou 2 mm, com o pulso desenhado até 35 cm atrás. Só o indicador reto apertou a tela (J).
- Osso `WeaponRight`: o cano é o +Y e o topo, o +Z. Com a arma pronta ele aponta exatamente para a frente da câmera; relaxada
  (uns segundos sem atirar), fica 30° à esquerda e 5 a 10° para baixo (J). Agora o cano segue a mão nos dois casos (J).
- Num carro, em primeira pessoa, o corpo do jogador fica virado para a frente do carro, com a inclinação dele. O analógico gira só a
  câmera: 19° a mais, e o corpo parado (J). As mãos soltas do volante e a arma usam essa direção; a mão que fecha no volante
  volta para a animação (J). O lateral longe do volante sacou a arma (`Vehicle` 1 para 6), sem abrir o rádio (J).
- `RightWeapon` = 6: arma baixada, depois de alguns segundos sem atirar. Três vezes seguidas, com esse estado lido antes, um
  aperto de 100 ms não atirou: só a levantou (volta a 5) (J). Mais tempo assim e o jogo guarda a arma sozinho (J).
- O jogo guarda a hora em que a arma ficou pronta (`RightTurnOffPublicSafeTimeStamp`; o nome veio do estudo do
  cyberpunk-vr-port). Renovada a cada segundo por `gamestateMachineeventPostponedParameterFloat`, a arma continuou pronta em
  duas esperas de 15 s; depois de cada uma, um aperto de 100 ms gastou uma bala. O último tiro saiu 45 ms depois do aperto (J).
  Essa classe não tem `handle:` próprio: a referência usada é a de uma classe mãe.
- Uma arma já baixada (`RightWeapon` 6) não sobe com a hora renovada: o primeiro aperto de 100 ms só a levantou, sem gastar bala
  (J). `PublicSafeDecisions.ShouldLeaveSafe` aceita o parâmetro permanente `ForceReadyState` (E, `final.redscripts`). Ligado por
  `gamestateMachineeventPostponedParameterBool` quando o dedo encosta no gatilho, e desligado quando ela sobe, o primeiro aperto
  deu tiro 3 vezes em 3, e 20 encostadas (sacada, baixada, pronta, andando, recarregando) não gastaram nenhuma bala (J). As de
  60 ms ou menos nem sempre a levantam (J). A mesma função tem uma recusa antes dele, talvez a das zonas sem arma (H).
- Ameaça: a reação de pedestre descarta o estímulo `AimingAt` se `UpperBody` não for 6 e a pessoa não for o `CurrentVisibleTarget`
  de `UI_TargetingInfo` (estudo do cyberpunk-vr-port, MIT, (c) 2026 dariulone) (H). `DelayedCrowdReactionEvent` direto à pessoa,
  com `vehicleFearPhase` 2 e estímulo `SpreadFear`, não passa por esse filtro: com a arma apontada pela mão ela foi a `Fear` e
  `Surrender`, com `UpperBody` 0 e sem combate; com a arma pronta e baixada, ou a mão vazia, ficou calma (J).
- Giro em passos: `Teleport` para o mesmo lugar zera a velocidade vertical (de +2,56 para -0,25 m/s no meio do pulo) (J). Por isso
  o giro pedido no ar espera o pouso: 6 pulos com giro ficaram iguais a 3 sem, 668 a 691 ms e 1,02 a 1,03 m (J). Subindo uma
  escada, 5 giros não desviaram a altura nem o passo (J). Num elevador andando não giramos; falta medir (P):
  não há `LiftDevice` a menos de 250 m do apartamento de V (J).
- Esquema de controle: `/controls/controller`, `InputSchemesMode` (`Legacy`, `Agile` e `Alternative`, nesta ordem e o último de
  fábrica) (J). O quadro `InputSchemes.Scheme` é `Uint32` e também deu 2 (J). `inputUserMappings.xml` só dá outro botão a
  quatro ações: em `Legacy` e `Agile`, agachar, mergulhar e esquivar são B, e o golpe rápido, o analógico direito apertado; em
  `Alternative`, agachar e mergulhar são o analógico direito apertado, o golpe rápido é LB e esquivar segue em B (E). Granada
  RB, cura para cima, recarregar X, trocar de arma Y, scanner LB e, com arma num veículo, golpe RB são iguais nos três (E).
- Em `Alternative`, B não agacha, e o analógico direito apertado agacha e levanta (`LocomotionDetailed` 1 e 3) (J). O golpe com a
  arma apertava esse botão e agachava V; agora aperta o do esquema ativo: 3 golpes entregaram LB, `RightWeapon` foi a 3 e V
  continuou em pé (J). Em `Legacy` e `Agile` só há teste automático (P).
- Um clique de analógico de 80 a 180 ms perdia os primeiros 80, à espera do outro analógico, e um de 100 ms não chegou ao jogo.
  Agora o botão dura pelo menos 100 ms: 6 cliques de 60 a 120 ms, 6 trocas (J).
- V agachado, a 0, -45, -70 e -85°: tronco inteiro, sem buraco (J). Abaixar o corpo de verdade só desce a câmera: não aperta botão
  e, para o jogo, V continua em pé (P).
- Segurar Y abre a roda de armas e soltar não a fecha (J). O Y vai de `8000` a `0000` na entrega, então não é perda nossa. Ao
  abrir, o jogo troca para o contexto `UI_DPad_Wheel` e dá por solto todo botão que ele não tem (`inputContexts.xml`:
  `BUTTON_RELEASE_IF_TO_DOESNT_CONTAIN`) (E); nele só A escolhe (`SelectWheelItem`) e B sai (`ExitWheel`). B fecha (J). Por
  isso a soltura do Y vira A, com um item apontado, ou B. Com B a roda fechou e o tempo voltou ao normal; toques curtos no Y
  trocaram de arma 3 vezes em 3 (J). O ponteiro da roda segue o analógico esquerdo, e não o direito (J): com ela aberta, o
  direito faz o papel dele, porque o polegar esquerdo está no Y. Apontando com ele para cima, à esquerda e na diagonal direita, vieram três
  armas diferentes; a vista ficou parada com a roda aberta e voltou a girar depois de soltar (J). A 24° acima da direita V
  ficou sem arma 2 vezes em 2 (J): ali fica a vaga de guardar a arma (a pistola vermelha), espelhada com a dos braços de
  gorila, que sai a 24° acima da esquerda (J), e a foto a mostra
  destacada (J).
- Olhando 45° para baixo com a cabeça virada a 0, 90, 135 e 180°, o tronco e as pernas ficam virados para onde se olha (J).
- O analógico direito para cima inclinava a câmera do jogo e entortava o horizonte (J). A pé, só o lado dele passa (P).
  Não usar `RadialWheelCloseRequest`: só o contexto cai (`UIRadialContextRequest` falso); a roda fica na tela, o tempo continua
  lento (`radial`) e nem B a fecha mais (J).
- Tronco: `Hips`, `Spine`, `Spine1` a `Spine3`, `Neck`, `Neck1`, `Head`. O osso da câmera não é filho da coluna (vem de
  `Torso_COG_Control_JNT`), e os 152 ossos não têm os `shadow_*`. Dos olhos à base do pescoço, para trás: 19 cm em pé, 8 com
  alguém no ombro, 7 no carro e 5 ao pegar a pessoa, qualquer que seja a inclinação da cabeça (J). Pela diferença entre os dois
  olhos, até o decote são uns 22 cm em pé e 14 carregando (J). Com 7 ou 8 cm o buraco do pescoço aparece olhando para baixo
  (J). O nosso tronco recua até 26 cm: conferido sobre 1.200 poses gravadas (P), falta ver no jogo.
  Para a mão continuar no lugar, a clavícula gira até 30° e só o resto estica o braço, até 10%: nessas poses a mão fica a
  menos de 1 cm (P). No jogo, carregando a -45, -70 e -85°: antes se via o pescoço por dentro, depois só o peito por fora
  (J). Sem notícia da câmera por 250 ms o ajuste saía por um quadro; agora ele repete a última por até 30 poses (P).
  Ao erguer alguém, V se agacha por 0,6 s: o quadril sobe a 11 cm dos olhos e a coluna dobra a 30% do tamanho (J). Só recuar
  rasgava a malha em uns 3 quadros (J); agora o quadril fica abaixo e a coluna abre até 74% ou mais (P). Ao erguer, 14 imagens seguidas a -70° sem malha
  rasgada (J). Os joelhos dobram e os pés não saem do lugar (P). O
  mesmo vale para quem se agacha de verdade com V em pé, até uns 80 cm (P; J a 30 e 60 cm, -70 e -85°); mais que isso a coluna volta a dobrar (P). No carro o pescoço
  por dentro sumiu a -70 e -85° (J), mas a 26 cm o encosto cortava o peito a -85° (J): lá o recuo é de 20 cm,
  sem buraco nem corte a -70 e -85° (J).
  O corpo desenhado e os coldres usam o mesmo rumo, que espera até 34° da cabeça: com 50°, quem vira o
  corpo inteiro de uma vez erra o coldre do quadril por 19 cm, e a zona tem 17 (P).
- Largar: uma Nova comum, dada para o teste, saiu da mão e ficou no chão com o rótulo dela (J).
- Mão na têmpora: o scanner abriu (J).
- No lugar do injetor, a mão fecha em volta dele (J). Perto de um item ou de uma tela, os dedos se preparam (H).
- Num veículo a câmera não conta como a do jogador. Por isso o lateral virava RB, que segurado 0,3 s abre o rádio (visto 2
  vezes no jogo). Agora, em veículo, os gestos valem mesmo assim (H: falta ver no jogo). A mão continua da
  animação em recarga, item em uso, escalada, escada, nado, golpe final, corpo nos braços, cena, volante e troca de veículo.

### Coldres e tipo de arma

- Arma na mão: `gameTransactionSystem.GetItemInSlot(jogador, AttachmentSlots.WeaponRight)` (J). Espaços:
  `EquipmentSystem.GetItemInEquipSlot(jogador, Weapon, 0 a 2)` (J).
- `gameItemData` não aceita chamadas de fora. O tipo da arma na mão sai de `GetWeaponRecord` →
  `ItemType` → `Type` (J); o das outras, das marcas `MeleeWeapon` e `OneHandedRangedWeapon`.
- Sacar e guardar: `EquipmentSystemWeaponManipulationRequest` para `EquipmentSystem.QueueRequest`, como os atalhos do jogo
  (P). Quadris e ombro sacam a arma do espaço certo, e o mesmo gesto guarda (J).
- Mão na têmpora abre o scanner (J).

### Giro em passos

- `gameTeleportationFacility.Teleport(jogador, posição atual, EulerAngles{Yaw})`. À direita, o `Yaw` diminui. Passos de 30° e
  45° saem exatos parado, agachado e andando (a velocidade continua a mesma), sem mudar a posição nem salvar o jogo (J).

### Volante e guidão

- O analógico esquerdo dirige: volante à direita vira o carro à direita, guidão à esquerda vira a moto à esquerda. A zona morta
  do jogo não atrapalha (J).

### Arma apontada e largar a arma

- `StimBroadcasterComponent.SendDrirectStimuliToTarget(jogador, AimingAt, pessoa)` é o estímulo de arma apontada do jogo, e
  `StopedAiming` o fim dele (E). Sozinho, o jogo só o usa com a mira aberta e a pessoa no centro da câmera (P). O estímulo sai
  (J), mas a única pessoa testada, de costas e presa a uma animação, não reagiu a ele nem à mira do próprio jogo.
- Largar do inventário: `DropAction` com `ItemAction.Drop`, executor e item, e `ProcessRPGAction` (H). Por gesto, só se
  `comfort.drop_weapon` estiver ligado, e nunca uma arma icônica (`GetIsIconic`, `IsItemDataIconic`) ou de missão (J: pistola e fuzil icônicos recusados; largar uma comum ainda é H).
- Não há função para entregar uma arma a um personagem fora de uma conversa (E).

### Objetos do jogo guardados por nós

- A thread do jogo termina quando ele fecha. Soltar um objeto do jogo nessa hora para em "Tried to acquire non-existing job
  scope allocator" (J). O que ficar guardado por thread nunca pode ser solto.

## 12. Chamar funções do jogo

Código: `conectores/cyberpunk2077/rust/call`. Visto no jogo aberto (26/12/2026) em mais de 30 funções, nativas e de script, com
objetos, estruturas, vetores e parâmetros de saída.

### Onde

| Item | RVA | O que é |
| --- | --- | --- |
| Quadro do jogo | `0xE05CD0` | `(motor, tempo)`, chamado pelo estado "em andamento" (`red::GameAppRunningState::OnTick`, `0xE03B70`) |
| Chamar nativa | `0x30D280` | `(função, pilha, nulo) -> bool` |
| Chamar script | `0x30C230` | a mesma assinatura (`rtti::Function::InternalCall`) |
| Segurar objeto | `0x2A0700` | `(referência, objeto)`: soma 1 no contador |
| Criar texto | `0x298220` | `(texto, bytes com zero no fim)` |
| Tabela da pilha | `0x441AC28` | 7 funções conferidas |

`CBaseEngine::ProcessBaseLoopFrame` (`0xE05A00`) parece o quadro do jogo pelo nome, mas só roda enquanto ele abre.

### Formatos

- **Pilha (0x58 bytes):** tabela +0, objeto +0x18 e +0x20, classe `IScriptable` +0x28, valores +0x30, quantidade +0x38,
  resultado +0x40. Cada valor é `{tipo, endereço}`.
- **Função:** nome completo +8, nome curto +0x10, retorno +0x18, parâmetros +0x28, marcas +0xA8 (1 = nativa, 2 = estática).
- **Parâmetro:** tipo +0, marcas +0x28 (bit 9 = saída, bit 10 = opcional).
- **Classe:** funções +0x48, estáticas +0x58, mãe +0x10.
- **Tipo (funções virtuais):** nome +0x08, tamanho +0x10, alinhamento +0x18, espécie +0x20, criar +0x38, destruir +0x40,
  copiar +0x50; nos vetores, tipo do item +0xC0.
- **Referência:** `{objeto, contador}`; o contador tem fortes e fracas, 32 bits cada.
- **O jogo em andamento** (`ScriptGameInstance`): `{instância, 1, 0}`, 0x18 bytes.
- **`script_ref`:** `{0, 0, tipo, valor, 0}`.

### Regras

- Só na thread do jogo e com partida em andamento. No menu, os objetos existem mas não respondem direito.
- O tipo de cada valor é conferido antes; a forma da função é escolhida pelos tipos.
- Todo valor é criado, copiado e destruído pelas funções do próprio tipo.
- **Opcionais de função nativa:** a pilha vira uma lista de códigos: `1B tipo valor` por parâmetro e `26` no fim (`0x3588A0`,
  256 bytes). Opcional não informado precisa ir como `00`; sem isso a função lê o `26` como parâmetro e o jogo cai (visto em
  26/12/2026). As funções de script conferem a quantidade sozinhas.

### Criar personagem

Ver a §14. `gameCompanionSystem.SpawnSubcharacter*` existe e aceita a chamada, mas não criou nada.

### Console de desenvolvimento

Nas compilações com `debug_assertions`, as linhas de `%LOCALAPPDATA%\ModBridge\cyberpunk\chamar.txt` são executadas e as
respostas saem em `respostas.txt`. A linguagem está em `mb_cyberpunk_call::script`. Sozinho, `?` lista todas as funções.

## 13. Usar as coisas com a mão (VR)

Código: `conectores/cyberpunk2077/rust/reach`. A mão escolhe o alvo; o aviso, o som, a animação e as regras são do jogo.

- **Coisas em volta:** `gametargetingTargetingSystem.GetTargetParts`, com `TargetSearchQuery` (`testedSet = Complete`).
- **Olhar do jogador:** o motor pede a câmera e monta o raio em `0x24FC8D7..0x24FC977`. O gancho fica em `0x24FC911`, logo
  depois de a câmera ser escrita em `[rbp-0x70]` (posição e rotação). `rsi` é o dono do olhar; o objeto está em +0x10.
- **Onde se toca:** `GetComponent(alvo).GetLocalToWorld()` dá o painel ou a porta (visto no jogo: máquina de venda a 1,09 m do
  chão). `GetWorldPosition` da coisa é a base dela. `HasAnyDirectInteractionActive` diz se há ação, mesmo de longe.
- **Visto no jogo (26/12/2026, headset simulado):** mão na porta, cabeça virada 110°, lateral apertado: a porta abriu.
- **Criar um veículo para testar:** `gamePreventionSpawnSystem.RequestUnitSpawn(t"Vehicle.v_standard2_archer_hella", WorldTransform)` (moto:
  `Vehicle.v_sportbike2_arch`), fora da vista do jogador. `GetObjectClosestToCrosshair` devolve o carro, e
  `MountingFacility.Mount` com `slotId` `seat_front_left` senta o jogador ao volante. Funciona até onde `GetVehicleRestrictions()`
  proíbe chamar o carro.
- **Volante e guidão pelas mãos:** vistos no jogo. Volante à direita virou o carro 23°, guidão à esquerda virou a moto 14°.
- **Item no chão:** a mão pega, mas o jogo só oferece o que está à vista (cabeça uns 25° para baixo, num item a 70 cm).
  Item de teste: `gameLootManager.SpawnItemDropOfManyItems(jogador, lista de gameDropInstruction, n"", ponto)`.
- **Telefone:** `PhoneSystem.QueueRequest(PickupPhoneRequest)` com `CallInformation` e `shouldBeRejected` atende. O fato
  `phonecall_<quem>_with_player` diz o estado: 0 acabou, 1 tocando, 2 conversando, 3 recusada. Sem resposta, acaba em 5 s.
  Visto no jogo pela mão no ouvido: 1, depois 2, e o scanner não abre enquanto a mão fica ali (J).
  Um toque no direcional para baixo não atendeu; segurar 0,5 s abre os contatos, e com alguém ligando recusa. Ligação de teste: `questTriggerCallRequest`.
- **Quem escolhe é a mão:** com a porta a 45° e a 90° da frente do corpo, o quadro `UIInteractions.InteractionChoiceHub` só fica
  `active` com a mão nela. A 135° o jogo não oferece nada, com ou sem a mão.
- **Máquinas de venda** têm tela de toque própria: o botão de usar não faz nada nelas. Tocar com o
  dedo: §15.
- `GetLookAtObject` segue o corpo do jogador, não a câmera: não serve para conferir o olhar da mão.
- **Respostas de um diálogo:** quadro `UIInteractions`: `DialogChoiceHubs` (um `Variant` com `choiceHubs[]`, cada um com `id` e
  `choices[]`), `ActiveChoiceHubID` e `SelectedIndex` (-1 = nenhum). A mão troca a resposta pelo direcional; o
  gatilho dela confirma, com o botão de usar, e não chega ao jogo (`claim_triggers`). O lateral não confirma: faz parte da
  pose de apontar.
- **Botões da conversa** (`r6/config/inputContexts.xml`): `ChoiceScrollUp`/`Down` = direcional, ao apertar;
  `ChoiceApply` = X, ao apertar; `ChoiceScrollAxis` = analógico esquerdo, que também troca a resposta. Vale a pé e no veículo.
  O telefone (`PhoneInteract`) usa o mesmo direcional para baixo, com segurar de 0,5 s: segurar recusa (`PhoneReject`).
- **Visto no jogo (26/12/2026, headset simulado)** com o barman do El Coyote Cojo (-1256,6 / -999,0 / 12,2; o jogador em
  -1257,2 / -999,3 / 12,1, giro -146), 5 respostas: cada 4° da mão andou uma linha, para baixo e para cima; passar do fim e
  voltar respondeu na hora; tremer 0,8° no limite não trocou. Confirmar (naquele dia, pelo lateral) disse a resposta marcada ("Quais são as
  novidades?"), pediu a bebida e, sentado ao bar, saiu dele pela última linha.
  Depois, com o gatilho: ele confirmou, o lateral não fez nada e a mão baixa também não.
- **O gatilho que confirma não atira nem acelera:** com uma lista de mentira escrita no quadro e a pistola na mão, o pente
  ficou em 10 com o gatilho preso até a lista sumir. Solto e fora da lista, voltou a atirar (10, 9, 8, 7). Ao volante, com a
  mão erguida acima de 2 cm abaixo dos olhos, o carro ficou parado; com ela no volante, o gatilho acelerou. Quem fecha a mão
  no volante e a ergue não responde. O X da confirmação também recarrega a arma se não houver conversa de verdade.
- TODO(fase-11, cyberpunk): falta ver respostas com tempo (`timeProvider`) e uma conversa de verdade ao volante.
- **Telefone:** quadro `UI_ComDevice`, `PhoneCallInformation.callPhase` (1 = tocando). Vazio enquanto ninguém ligou.
- **O que o jogo oferece:** `UIInteractions.LootData` (`isActive`, itens e corpos) e `InteractionChoiceHub` (`active`, o
  resto), cada um com `choices[]`: `inputAction` e `isHoldAction`. `Choice1` = X, `Choice2` = Y, `_Hold` no fim = por 0,3 s
  (`Choice1_Hold` numa caixa pega tudo; `Choice2_Hold` num corpo o carrega).
  Vazio = a mão não aperta nada, porque o X sozinho recarrega a arma e o Y segurado abre a roda de armas.
- **Pessoas e corpos** só oferecem algo com o olhar do jogo neles. `HasAnyDirectInteractionActive` diz falso mesmo com
  a oferta na tela; por isso o olhar vai para quem a mão toca, sem perguntar antes.
- **Carregar um corpo:** `PlayerStateMachine.BodyCarrying` = 2. Largar é X por 0,3 s (`BodyDrop_Button`).
- **Esbarrão:** `gameinteractionsBumpEvent` mandado à pessoa com `QueueEvent`. Um policial
  parado de costas, empurrado pelo gesto, se virou e empurrou V de volta. Gente sentada ou fora do chão não reagiu.
- **Rádio do carro:** RB por 0,3 s ao volante (`VehicleInsideWheel`). O lateral fechado virava RB porque, no carro, a câmera
  não contava como a do jogador. Agora ele saca e guarda a arma (`Vehicle` de 1 para 6, e de volta para 1).
- **Criar pessoas para testar:** `RequestUnitSpawn` com `Character.tyger_claws_gangster1_ranged1_nue_wa` deixa um corpo com itens
  depois de `Kill(nada, nao, nao)`. A espera varia: de poucos segundos a mais de um minuto.
- **Antes de mover V pelo console**, confira o piso (`SyncRaycastByCollisionGroup`, `Static`): ele já caiu do prédio e morreu.

- **Mão passando:** fechada no meio da passagem (uns 2 m/s), ela agarrava a pessoa; já fechada antes de chegar, não. Agora
  fechar em alguém só vale com a mão parada: menos de 0,5 m/s contra a pessoa, até 300 ms e 10 cm depois de fechar.
- **Baú e guarda-roupa:** o único ponto deles fica no chão, e olhar para o chão não dá a oferta. Para os dois, a
  mão vale em qualquer altura e o olhar vai 1,5 m acima do ponto.
- **Diálogo perto:** com uma resposta na tela (guarda-roupa), o jogo não oferece o item do chão.
- **Apartamento do H10:** V em -1379,0 / 1272,0 / 123,1. O piso só existe depois de uns 2 s: repita o lugar até o raio achá-lo.

### O que a mão faz

"Visto" = no jogo, em 26/12/2026, com o headset e as mãos simulados.

| Interação | Gesto | Estado |
| --- | --- | --- |
| Item no chão | Fechar a mão perto | visto |
| Beber, comer ou equipar o item na hora | Fechar as duas mãos nele | visto bebendo; comer tem a mesma oferta; arma não vista |
| Porta | Fechar a mão a até 60 cm da maçaneta | visto a 48 cm |
| Vasculhar um corpo | Fechar uma mão nele | visto |
| Carregar um corpo | Fechar as duas mãos nele | visto |
| Largar o corpo | Fechar a mão esquerda no ombro esquerdo e puxar 22 cm | visto |
| Deixar um objeto num lugar da casa | Fechar a mão no lugar | visto |
| Falar com alguém | Encostar e fechar a mão | visto: a pessoa respondeu 0,7 s depois |
| Agarrar alguém por trás | Encostar, parar e fechar a mão | visto (`Takedown` = 2); com a mão passando, devagar ou depressa, não agarra |
| Empurrar | Mão aberta e rápida contra a pessoa | visto |
| Responder um diálogo, pedir bebida no bar | Apontar e puxar o gatilho | visto |
| Caixa, mala, gaveta | Fechar a mão nela | visto (com itens postos pelo console); vazia, não oferece nada |
| Rádio e outros aparelhos | Fechar a mão neles | visto com um rádio |
| Baú da casa | Apontar para ele, em qualquer altura, e fechar a mão | visto |
| Guarda-roupa e espelho da casa | São respostas de diálogo: apontar e gatilho | visto |
| Cabo pessoal | O mesmo de qualquer aparelho | não visto: o computador da casa tem o encaixe, falta ver se o oferece |
| Carinho no gato | O mesmo | não visto: não há gato neste save |
| Comer e beber da mochila | nenhum | o jogo não põe a comida na mão; é pelo inventário |
| Entregar algo a alguém | nenhum | não achei ação do jogo fora de missão: só o ponto de entrega, com itens de missão |
| Arremessar arma, granada ou quem se carrega | Ver §11 (mãos) | fora desta parte |
| Corpo no espelho | O espelho da casa, pela resposta | visto: V inteira, com os braços na pose do jogo |
| Dançar, acenar | nenhum | fora: não há comando nem função para isso. Uma animação de cena (`gameWorkspotGameSystem`) tomaria o corpo e a câmera de V |

- O lugar do gancho foi achado com o código MIT de `dariulone/cyberpunk-vr-port`.

## 15. Tocar as telas com o dedo (VR)

Código: `conectores/cyberpunk2077/rust/touch`. RVA da 2.51. **E** = lido no executável, **J** = visto no jogo aberto (headset e
mãos simulados), **P** = vem de `dariulone/cyberpunk-vr-port` (MIT) e foi conferido no executável.

| O quê | Onde | |
| --- | --- | --- |
| Onde um raio cai numa tela com malha própria: `(_, &componente, &raio, &saída, &espelhado) -> bool` | 0x1A317D0 | P, E, J |
| O mesmo para uma tela retangular (recusa as que têm malha) | 0x1A32630 | P, E |
| Guarda a resposta e solta as referências da anterior | 0x1A300F0 | E |
| Raio: origem e direção, 3 números cada. Alcance: 2,5 m, ou o do componente (+0x378, se o byte +0x37C) | | E |
| Resposta (0x38): tela e componente (referências fracas), ponto na tela +0x20 | | E, J |
| Componentes de uma entidade: vetor de referências em +0xA0 | | P, J |
| O que o componente mostra: referência forte em +0x140; zerada quando o jogo desmonta a tela | | E, J |
| Uma cópia forte dela, ou nada: `(componente, &saída)` | 0x1A2D830 | E |
| Solta uma referência forte | 0x288DE0 | E |

- **Sem gancho.** As duas funções são só chamadas. Elas não dizem a distância: ela sai de três raios (`glass.rs`).
- **As duas usam +0x140 sem conferir** (0x1A3230A e 0x1A328D2): com a tela desmontada, leem o endereço 0x198 e o jogo cai (J: V
  teletransportada com a mão perto do computador). Quem chama confere antes, e segurar o objeto não basta: elas releem o campo, que
  outra thread pode zerar no meio. Por isso `pick.rs` segura o componente e o que ele mostra e entrega uma cópia do componente
  (0x390 bytes: tudo o que elas leem dele; só leem, E).
- **Achar as telas:** `GetTargetParts` (§13) dá os aparelhos em volta, inclusive o elevador com o jogador dentro; as telas
  são os `WorldWidgetComponent` deles com `sceneWidgetProperties.isInteractable` (J). A frente é o -Y do componente, ou
  `faceVector` se `useCustomFaceVector`.
- **Medidas:** `inkWidgetUtils.LocalToGlobal` e `GetChildSize` × escalas dão o retângulo nas mesmas medidas do ponto (J). O
  jogo troca a resolução da tela com o jogador chegando perto (de 115 para 922 medidas por metro numa máquina de venda):
  tudo muda junto, a partir do canto (J).
- **Referências a peças:** há um tipo para cada tipo de peça (`inkCompoundWidgetReference`...) e `Get` só aceita o mais
  geral. O campo `widget` existe em todos (J).

| Botão (classe do controlador) | O que o clique faz |
| --- | --- |
| `DeviceActionWidgetControllerBase` | `CallCustomCallback(OnExecuteButtonAction)` na peça |
| `KeypadDeviceController`: `0` a `9`, `Cancel`, `AuthorizeUser` | `HandleButtonClicked(peça)` |
| `DeviceThumbnailWidgetControllerBase` | `ExecuteAction(GetAction(), jogador)` na tela |
| Voltar (`GetReturnButton` do terminal) | `GoUp` e `ResolveBreadcrumbLevel` na tela: um nível acima (E). O evento `RequestBreadCrumbBarUpdateEvent` apaga todos |
| Computador dormindo | `GoToMenuEvent` com `menuType = MAIN` e `wakeUp` para o dono |
| `ComputerMenuButtonController` | `GoToMenu(GetMenuID())` |
| `ComputerDocumentThumbnailWidgetController` | `OpenDocument(controlador)` |
| Fechar no computador | `HideWindow`, `HideMails`, `HideFiles`, `HideFullBanner` |
| `LinkController` | Na página: `lastClickedLinkAddress` e `CallCustomCallback(OnLinkPressed)`; fora dela, `LoadWebPage` |
| Lista (`inkScrollController`) | `SetScrollPosition`, de 0 a 1 |

**Visto no jogo** (26/12/2026, mão simulada, path tracing ligado):

- Máquina de venda: um toque, dinheiro de 120556 para 120545, e o produto caiu. Esta máquina ficou
  esgotada (SOLD OUT, sem botões): que tremer não compra de novo só está provado nos testes de `finger.rs`.
- Elevador: o toque em "17: Apartamentos" levou o jogador de Z 9,3 a 75,8. O painel de fora chamou o elevador.
- Ponta do indicador (`mb_cyberpunk_hands::index_tips`): o mesmo movimento contra a tela não apertou com punho nem com pinça, e
  comprou com o indicador reto. `touching()` ficou verdadeiro com o dedo na tela e falso com punho e pinça.
- O braço desenhado acaba antes do controle: com o controle de 25 a 85 cm à frente, faltaram até 35 cm ao pulso, e a ponta ficou
  sempre a 6 cm da palma. Sem somar essa falta, o dedo não chega à máquina.
- Ao testar: ligar o VR de novo muda o centro; as posições medidas antes não valem mais.
- Computador: acordou, trocou de aba, abriu uma mensagem, rolou a lista com arrasto, mostrou a rede, abriu uma página por um link e fechou a
  janela.
- Painel de porta: abriu a porta.
- Teclado numérico (computador com uma senha posta só na memória): 5, 0 e 3 apareceram no visor e `Cancel` limpou. A senha certa não
  foi digitada. Cada tecla também tem um controlador `DeviceActionWidgetControllerBase`, sem ação: o teclado vale primeiro.
- O "voltar" aceita o toque; o efeito dele não foi visto: o computador da casa tem um nível só (`mainMenu`, `mails`, `internet`), e
  abrir uma mensagem não cria outro.
- Custo por quadro, no mesmo lugar, antes e depois (média / 99% / pior, em µs): dedo na máquina de venda 132 / 610 / 990 e
  46 / 230 / 423; dedo no computador 81 / 580 / 1075 e 36 / 240 / 380; sem tela perto 28 / 360 / 587 e 12 / 280 / 361. A primeira
  leitura de uma tela chegou a 966 (e, com o jogo recém-aberto, a 3321; repartida em mais quadros, 1425). No quadro do aperto somam-se 0,7 a 1,2 ms da ação do próprio jogo.
- Cada leitura de memória é uma chamada ao Windows, e `Game::player` faz dezenas: `Inside` guarda a partida e o jogador por
  quadro, e os tipos para sempre.
- TODO(fase-11, cyberpunk): falta ver no jogo as miniaturas e o voltar dos terminais, e os anúncios do computador.
- Ao testar: levar o jogador para outro lugar pelo console pode fazer o jogo salvar sozinho. Antes, conferir que
  `ScriptGameInstance.IsSavingLocked` é verdadeiro.

## 14. Personagens e ações dos scripts

Código: `conectores/cyberpunk2077/rust/act`. O pedido vira uma ordem conferida (`order`), a ordem roda na thread do jogo (`world`,
`player`) e `crew` guarda quem foi criado. O gancho do quadro só entra no primeiro pedido de ação.

### Criar

- `gamePreventionSpawnSystem.RequestUnitSpawn(registro, WorldTransform) -> pedido`. **O jogo recusa, sem avisar, um ponto que
  o jogador esteja vendo**; fora da vista, o personagem aparece em menos de 1 s. Por isso ele nasce atrás do jogador e um
  `AITeleportCommand` o leva ao ponto pedido.
- O recém-criado é o que não existia antes, com o mesmo registro e `IsEntityRegistered(id)` verdadeiro.
- O id é dinâmico (`entEntityID.IsDynamic`), como o das pessoas da rua: não é uma entidade do mapa.
- `gamedataTweakDBInterface.GetCharacterRecord` não é estática e não há objeto para chamá-la: um registro que não existe só é
  notado porque ninguém aparece.

### Remover

`RequestDespawn(id)` não apaga quem está à vista. Antes, um `AITeleportCommand` leva o personagem para `0, 0, -200`; depois o
pedido funciona em menos de 1 s. Com o jogo pausado ninguém obedece: se a sessão acabar assim, `Actions::release` insiste a cada
2 s até todos saírem ou a partida ser outra.

Longe, ele sai da memória antes de ser apagado, e `GetEntity` já não o acha: o `RequestDespawn` tem de ser feito mesmo assim. E o jogo
reaproveita quem saiu: o próximo pedido do mesmo registro pode trazer o **mesmo id**, com outra aparência.

### Ordens

Um objeto de comando (`AICommand`) é criado, preenchido e entregue por `AIHumanComponent.SendCommand`. `GetCommandState` diz 1 =
na fila, 2 = fazendo, 5 = feito, 6 = cancelado ou falhou. `CancelOrInterruptCommand("AIMoveCommand", sim, não)` cancela todo
comando de movimento.

| Ordem | Como |
| --- | --- |
| Andar | `AIMoveToCommand` |
| Seguir | `AIFollowTargetCommand`. O papel `AIFollowerRole`, sozinho, não fez o personagem andar |
| Olhar | `AIRotateToCommand` |
| Teleportar | `AITeleportCommand`; o jogador, `gameTeleportationFacility.Teleport` |
| Atacar | Atitude `AIA_Hostile` entre os dois e `AddThreat` no `AITargetTrackerComponent` |
| Falar | `ShowDialogLine` no quadro `UIGameData`, com um vetor de `scnDialogLineData` dentro de um `Variant` |
| Trocar de arma | `EquipmentSystemWeaponManipulationRequest` com `RequestWeaponSlot1..3` |

- **`AIPositionSpec`** guarda, num byte sem nome, se é um ponto ou uma entidade. Preencher só `worldPosition` manda o
  personagem para o zero do mapa; o certo é `AIPositionSpec.SetWorldPosition`, que recebe a estrutura por referência.
- **Distância do seguir**, medida com o jogador parado e `desiredDistance` 2: de 4,5 e 6 m, parou a 2,0 m; de 10 m, a 2,6 m. De um
  ponto a 8 m sem caminho (`AINavigationSystem.CalculatePathForCharacter` devolve nada, mesmo com `IsPointOnNavmesh` verdadeiro),
  ela não sai do lugar, e o comando continua "fazendo". Se o alvo andar até onde haja caminho, ela vem.
- **Legenda:** ela não sai sozinha no fim de `duration`: é preciso `HideDialogLine` com um vetor de `CRUID`.
- **Voz:** `entGameplayVOEvent` com `voContext = "greeting"` fez a Judy dizer uma frase dela ("E aí, V?").
- **Combate:** Judy e Panam não entraram em combate; um membro de gangue e um policial, sim (`GetHighLevelStateFromBlackboard`
  = 2, arma na mão).

### Parceiros (`companion.*`)

Código: `companion` (a tradução para as ordens acima) e `partners` (o que acontece em volta deles).

- **Aliado:** `SetAttitudeTowards(jogador, AIA_Friendly)`, `GetStimReactionComponent().Toggle(false)`, para não fugir de tiro, e
  `Immortal`. **Nunca `MapReactionPreset`** em quem vai lutar: com `NoReaction` ou `Follower` ele não entra mais em combate, e
  `Toggle(true)` não desfaz. Medido trocando uma coisa por vez.
- `AIFollowerRole` por `SetAIRole` é aceito, mas `IsPlayerCompanion` continua falso e o grupo de atitude não muda.
- **Aparência:** o jogo sorteia uma a cada nascimento; `ScheduleAppearanceChange` fixa a de cada personagem.
- **Íris e Kael** (`mb-archive person`, `conectores/cyberpunk2077/rust/archive`): um `.archive` em `archive/pc/mod` com o corpo do jogo mais uma
  aparência, `modbridge_iris` ou `modbridge_kael`. Uma peça vira o nosso modelo e as outras, uma malha vazia.
  - A expansão troca o `.ent` de cada pessoa por outro. A aparência precisa entrar nos dois, ou o jogo não conhece o nome.
  - Os buffers em `parametersBuffer` do `.app` vêm junto, com o número novo. Um número sem buffer derruba o jogo
    ("Unknown file segment").
  - O molde precisa ter o nosso formato de vértice; por isso não são os mesmos da moradora e do mercenário.
  - O jogo não confere o SHA-1 do índice. Os pacotes de `mod` são lidos antes dos do jogo.
  - Sem o pacote, o parceiro usa alguém da cidade com o mesmo corpo.
- **Para trás:** a mais de 40 m, ou sem caminho por uns segundos, ele reaparece 4 m atrás do jogador e volta a seguir.
- **Inimigos:** `hostile` é quem está em combate e é hostil ao jogador, a até 45 m, só enquanto o jogador está em combate.
- **Cena:** com `SceneTier` de 3 em diante, o parceiro responde `control = game`, e quem decide sair dela é o script. Para testar,
  `SetInt(PlayerStateMachine.SceneTier, 4)` pelo console.
- **Carregando:** o jogador já existe, parado em `0, 0, 0`. Quem nasce ali some com a carga, então o pedido é recusado.

### Criar objetos e valores

- **Objeto:** `0x2FEB60`, `(classe, tamanho, zerar)`, já preenche os valores padrão.
- **Vetor:** a função +0x108 do tipo muda a quantidade.
- **`Variant` (0x18 bytes):** `{tipo | 1, valor de até 16 bytes}`; maior que isso, `{tipo, endereço do valor}`. Para criar um grande, basta
  montar esse par com o nosso valor e pedir ao tipo `Variant` que o copie: a memória da cópia é do jogo. Usado pelos avisos dos
  atalhos do VR (`OnscreenMessage`), que apareceram na tela (J).
- Estudados com o código MIT de `dariulone/cyberpunk-vr-port`.

### Quando recusa

Sem partida; com o menu aberto (`UI_System.IsInMenu`); em cena (`PlayerStateMachine.SceneTier` de 3 em diante); no veículo, para
teleportar o jogador e trocar de arma; em zona segura (`PlayerStateMachine.Zones` = 2: casa, lojas), para sacar arma. Só quem um script criou recebe ordens: mexer num personagem de missão pode estragar a
missão, e o save guarda isso.

## 16. Jogar com amigos (co-op)

Código: `conectores/cyberpunk2077/rust/coop`. As regras são as do ModBridge (CONTRACTS §26); aqui, só como cada pedido vira chamada do
jogo. Visto no jogo aberto com o segundo jogador simulado; **[?]** = só no jogo de mentira.

| Pedido | Como |
| --- | --- |
| Corpo do amigo | `SpawnEntity` do `cyberpunk-act`; `AIMoveToCommand` até 10 vezes por segundo, `AITeleportCommand` se ficou longe |
| Fora das brigas | `gameAttitudeAgent.SetAttitudeTowards`: amigo do jogador, neutro com cada inimigo por perto |
| Cabeça e mãos | `entLookAtAddEvent` e `entIKTargetAddEvent` com um `entIPositionProvider`, movido por `SetWorldOffset`. Para soltar, o evento `...RemoveEvent` com o `out...Ref` do primeiro; sem isso os braços ficam erguidos |
| Proteger (`guard`) | `gameGodModeSystem.AddGodMode(id, Immortal, "modbridge")`; a queda de vida lida vira `coop.hit` e é devolvida |
| Vida | `gameStatPoolsSystem`: `GetStatPoolValue` e `RequestSettingStatPoolValue` em %, `GetStatPoolMaxPointValue` em pontos. A memória só tem a vida de um inimigo depois que alguém a pergunta |
| Morte vinda da sala | `DisableKillReward(true)` e `ScriptedPuppet.Kill()`. O corpo morto não some com a queda da conexão: o jogo o recolhe |
| Saque | `gameTransactionSystem`: `GetItemList`, `GiveItemByTDBID`, `RemoveItemByTDBID`; dinheiro = `Items.money`. Visto com dinheiro e uma pistola, pelo X do headset e pela mão do VR |
| Travar o saque | Corpo: `gameSetLootInteractionAccessibilityEvent.accessible`. Baú: ver abaixo; travar foi visto, abrir pela sala **[?]** |
| Roupa do corpo | `ScheduleAppearanceChange(nome)`; `GetCurrentAppearanceName` já responde a nova no quadro seguinte. O nome sai de quem anda na rua com o mesmo registro |
| Corpo sem medo | `GetStimReactionComponent()`: `MapReactionPreset("NoReaction")` e `Toggle(false)`. Sem isso ele foge do tiroteio |
| Ícone sobre a cabeça | `RegisterMappinWithObject`, `Mappins.DefaultStaticMappin`, `CustomPositionVariant`. `CPO_RemotePlayerVariant` e `debugCaption` não aparecem |
| Nome sobre a cabeça | A mesma legenda dos avisos, do tipo `OverHeadAlwaysVisible`, com o corpo em `speaker` |

**Missões.** `IsQuest()` recusa ligar o personagem a um inimigo da sala e recusa a morte vinda dela; o golpe de um amigo o deixa com
1% da vida. Item com a etiqueta `Quest` nunca é criado nem tirado para o convidado. Hora e clima não são sincronizados: missões
esperam por eles.

**Invencível pelo console.** Com `AddGodMode` de `Invulnerable` e `Immortal` (contados por `GetGodModeCount` só no quadro seguinte), V
continua perdendo vida para inimigos e morre. Em teste, deixe-o longe da briga.

**Morte do jogador.** O jogo daqui não tem "caído": o jogador morre como sempre, e a tela de morte para o mundo dele.

**Ids.** `IsDynamic` é verdadeiro para toda pessoa, até a que vem do mapa; só baús e aparelhos dão falso. Mesmo assim, quem vem do
mapa tem sempre o mesmo id: em dois saves próximos, 78 ids iguais, todos com o mesmo registro e a maioria no mesmo lugar; em outra
abertura do jogo, também. Os outros recebem números que se repetem com outra pessoa. Por isso id, registro e distância têm de bater;
senão, no convidado nasce uma cópia.

**Baús e itens soltos.** `HUDManager.GetAllActors()` tem tudo o que está carregado (uns 270); `GetTargetParts` e
`GetEntitiesAroundObject` param em 128. O saque é mostrado pelo componente `interactions`: `Toggle(false)` o esconde. `SetLocked` e os
eventos de tranca ficariam no save.

Item solto (`gameItemDropObject`): `GetLootManager().SpawnItemDrop` o cria mesmo respondendo falso, e a trava é a mesma dos baús. Ele é da
partida de cada um: a sala não o divide.

**Avisos.** `UIGameData.ShowDialogLine`, a legenda do jogo, com "ModBridge" como quem fala. `OnscreenMessage` só coube no `Variant` depois: ver "Criar objetos e valores".

**Tamanho da imagem em VR.** `0x34E13D0` compara, a cada quadro, a resolução da opção com a aplicada, e `0x34E1D90` aplica. Trocar a
opção só durante a comparação basta (J). Depois, `0x5F1E30` procura na lista do jogo a opção igual ao tamanho aplicado e a grava; um
tamanho fora da lista vira o primeiro, 1024 x 768, então ali vai o do jogador. `0x342BFE9` centraliza a imagem na janela.

**Lugar do HUD.** Em 2560 x 1440 e em 4128 x 2208 os pedaços ficam quase nos mesmos lugares da tela (J): ver `WRIST`, em
`depth_eye.rs`.

## TODOs

- TODO(fase-11, cyberpunk): animações (`npc.animation`), usar item, pular e andar com o jogador (§14).
- TODO(fase-11, cyberpunk): fazer a §6 com o jogo aberto.
- TODO(fase-11, cyberpunk): se aparecer leitura pela metade, mover a coleta para o tick (§5).
- TODO(fase-11, cyberpunk): atitude, velocidade, nome, hora e clima.
- TODO(fase-11, cyberpunk): conferir a §8 com o jogo aberto, antes de confiar no gancho da câmera.
