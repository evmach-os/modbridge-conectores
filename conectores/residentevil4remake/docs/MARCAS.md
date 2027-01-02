# Resident Evil 4 (remake): marcas, ações e o que sincronizar

O que o jogo guarda, que função ele chama em cada coisa, e quem deve decidir com mais de um jogador. Feito pelo método de
[DESCOBRIR-O-JOGO.md](https://github.com/evmach-os/modbridge/blob/main/docs/DESCOBRIR-O-JOGO.md). Só números, nomes e descrição: nenhum arquivo nem código do jogo.

- **Versão do jogo:** compilação Steam 22377325 (aplicativo 2050650), executável `69A8F652-E405000`.
- **Como foi lido:** pela base de tipos que o próprio executável carrega (162.644 tipos) e, depois, no jogo aberto, em monitor, sem
  internet, com cópia de um save da vila e a trava de conquistas ligada.
- Os endereços mudam a cada versão. Os nomes de classe e de função, não: o ModBridge procura pelo nome.

Cada linha diz de onde veio: **visto no jogo** (aconteceu com o jogo aberto), **lido** (está na base de tipos, não vi acontecer) ou
**suposto** (dedução; confira antes de usar). As formas (marca, etapa, entrega, escolha, valor, grupo) são as do
[plano](https://github.com/evmach-os/modbridge/blob/main/docs/propostas/PLANO-MODBRIDGE.md).

## 1. Agarrões e golpes que prendem dois

### Quem decide, e em que ordem

| Passo | O que o jogo faz | Prova |
| --- | --- | --- |
| 1 | O golpe acerta: `HitManager.requestGrapple(golpe, quem bate, quem leva)` | lido |
| 2 | Quem levou é avisado: `CharacterHeadUpdater.onHitGrapple` (virtual, lugar 50) | lido |
| 3 | **`EnemyHeadUpdater.requestGrapple(corpo do alvo, número da ação)`**: tem os dois corpos e qual agarrão. Não é virtual | visto no jogo, chamado por nós |
| 4 | O juiz (`OccupiedMediator`) diz se a pessoa está livre. Resposta ao inimigo: aceito `onAcceptGrapple` (60), negado `onDenyGrapple` (61), recusado `onRejectGrapple` (59) | lido |
| 5 | O inimigo entra na ação do agarrão, e o alvo entra em `Jacked` (`3738082944`) cerca de 10 ms depois | visto no jogo |
| 6 | Os dois corpos são movidos juntos por `via.motion.MotionJackFsm2` | lido |

**O próprio jogo decide sozinho.** Com dois jogos abertos, cada um decide por si: daí o mesmo inimigo preso duas vezes.

### Como prender dois corpos de propósito

| Pedido | Resultado | Prova |
| --- | --- | --- |
| `requestGrapple(corpo, 1385585625)` (`Hold`, pela frente) | Prendeu os dois, com a animação, o dano e a tela vermelha do jogo. O alvo foi puxado para o lugar certo | visto no jogo, com imagem |
| `requestGrapple(corpo, 2810108931)` (`HoldBack`, pelas costas) | Prendeu os dois. Aceitou trocar de um agarrão para o outro | visto no jogo, com imagem |
| `EnemyHeadActionDriver.forceApplyAction(2100914952, true)` (`KnifeKill_KneelDownBack`) no aldeão | A facada fatal do jogador: ele entrou em `Jacked` 60 ms depois, e o aldeão morreu (`onDead`) em 0,9 s | visto no jogo, com imagem |
| `EnemyHeadUpdater.requestFatalKill(jogador)` (virtual 180) e `PlayerHeadUpdater.requestFatal` | Devolveram falso: o primeiro com o aldeão andando, o segundo com ele ajoelhado | visto no jogo |
| `requestAction(2628910490)` (`FatalKick`) no jogador | O pedido foi aceito, mas a ação não apareceu | visto no jogo |

- O corpo do alvo é o de `CharacterContext.BodyGameObject`. Antes, `checkGrappleEnableGroundCondition(corpo)` diz se o chão serve.
- **Com o corpo do amigo no lugar do jogador, serve.** Para soltar: `forceApplyAction(StunSmall, 3678863348)` no inimigo. *Visto no jogo, com a amiga simulada.*
- **A facada fatal não serve para ele.** `set_GrappleTarget` com o corpo do amigo e `forceApplyAction` derrubam o jogo. O golpe dele vai pelo movimento copiado. *Visto no jogo.*
- Enquanto o jogador está preso, os outros inimigos esperam sozinhos (`RestraintWait`). *Visto no jogo.*

### Como saber que há dois presos

| Leia | No agarrão visto | Observação |
| --- | --- | --- |
| No inimigo: `GrappleTarget` | O corpo do jogador, já no mesmo instante do pedido | Fica preenchido depois de soltar: não basta |
| No inimigo: `TargetJacked` | verdadeiro em até 0,2 s | É o sinal certo, junto com a ação |
| No inimigo: ação atual | `1385585625` ou `2810108931` | Diz qual agarrão |
| No jogador: ação atual | `Jacked` | |
| No jogador: `IsInGrappleDamage` | verdadeiro só enquanto perde vida | |
| No jogador: `IsJacked`, `GrappleTarget` | falso e vazio o tempo todo | **Não use** |

Para soltar: `IReleaseGrapple.requestReleaseGrapple`, `PlayerBodyUpdater.RequestCancelGrappleAction` e
`EnemyHeadActionDriver.checkGrappleTargetRelease` (**lido**). O jogador se solta apertando sem parar ou com a faca (`EnemyEscapeGrappleTrack`,
**lido**; o aviso da faca apareceu na tela, *visto no jogo*).

### Aparar e avisos de botão

`PlayerHeadUpdater.onHitActionSign` (virtual 106) avisa que dá para reagir. *Visto no jogo* com os sinais `0` (comum) e `3` (aparar o que foi
arremessado). O inimigo aparado recebe `onParry(quem aparou, sinal)` (virtual 192, **lido**).

Sinais (**lido**): 0 comum, 1 e 2 Krauser, 3 arremesso, 4 arma 5811, 6 motosserra, 7 e 8 El Gigante, 9 Krauser transformado, 10 aldeão forte,
11 e 23 `ch1_f8z0`, 12 brutamontes, 13 Garrador, 14 inseto, 15 `ch1_f2z0`, 16 foice, 17 taco, 18 a 21 `ch1_f4z1` (tesoura), 22 `ch1_f5z1`, 24 pedra que
rola.

**Quem decide:** quem está sendo agarrado. O jogo dele é o único que sabe se apertou o botão. Os outros só mostram.
**Forma:** nenhuma das seis. É do momento, não vai para o save: vai como cena (`Grab`).

## 2. Ações do jogador, do policial e dos inimigos

### O número de uma ação

Conta: `murmur3_32` do nome em UTF-16 (dois bytes por letra), com semente `0xFFFFFFFF`. **Visto no jogo**: 1.070 nomes calculados, e quase todos os
números que o jogo chamou têm nome. O mesmo nome tem o mesmo número em todos os personagens. Exceção: `2914343837`, que aparece um quadro antes de `Dead`; não
encontrei o nome, e procurei em todas as listas de ação.

### A função que põe uma ação num corpo

| Corpo | Função | Prova |
| --- | --- | --- |
| Inimigo | `EnemyHeadActionDriver.forceApplyAction(número, true)` | visto no jogo: `StunSmall`, `KneelSmall`, facada. Só `StunSmall` solta quem está agarrado |
| Jogador | `PlayerHeadUpdater.requestAction(número)` | visto no jogo sem efeito com `FatalKick`; as próprias do jogador ficam por provar |
| Jogador, por assunto | `requestReloadAction`, `requestChangeWeaponAction`, `requestStepAction`, `requestDougeAction`, `RequestTerrainAction`, `requestDead` | lido |
| Companheiro e policial | `NpcActionUpdaterUnit.requestActionOrder(ordem, prioridade)` | lido |
| Qualquer um, no cenário | Pela peça: veja abaixo | visto no jogo |

Saber quando muda: `CharacterHeadUpdater.onTriggerExecuteAction(número)` (68) e `onReleaseExecuteAction(número)` (69). São virtuais, servem a todos os
personagens e foram chamadas em **todas** as ações vistas: é por elas que se lê o que o jogador faz.

### Portas, escadas, saltos: a peça move o corpo

Uma peça do cenário (`Gm…`) segura o corpo com `MotionJackSupplier.startJack(corpo, chave, …)`. O corpo entra em `Jacked` e volta a `Idle` no fim. Quem lê só a ação vê
`Jacked`: para o amigo repetir, mande também **o número da peça e a chave**.

| Coisa | Função | Prova |
| --- | --- | --- |
| Escada | **`tryUse(corpo, ponta, aviso)`** (virtual 57), ponta 0 ou 1. No fim, `onUseEnd` (54), com quem usou, a posição e o sentido | visto no jogo em três escadas de encostar: subiu ao telhado |
| Derrubar escada de encostar | `GmLeaningLadder.tryKick(corpo, aviso)` | lido |
| Salto, degrau, janela | `GmTerrainActBase.tryUse(argumentos, número)` (44); para o jogador, `startJack_JumpPl` e `startJack_StepDownPl` | lido |
| Cair e pousar | `Fall`, depois `TerrainAction` por cerca de 2 s | visto no jogo |
| Porta, por inimigo | Ação `OpenDoor` (`2791983377`), 0,3 s depois `GmDoor.requestOpenBase(lado, opções)` (50) e `setKickOpen` (53) | visto no jogo |
| Porta, pelo jogador | `GmGateBase.onInteracted` (36), `DoorOpen` (`1114939729`) | lido: o botão não abriu a porta nas minhas tentativas |
| Quebrar caixa | `BoxBreak` (`4272476858`); 0,44 s depois a marca da caixa liga | visto no jogo |
| Pegar item | Tela "item obtido" com o corpo parado. Não aparece ação própria | visto no jogo |
| Cena pequena | `MotionJackSupplierHelper` e `GmMiniDemoSupplierHelper`, um por corpo preso | visto no jogo: aldeão na fogueira |
| Trocar de arma | `Equipment.equipWeapon(mão, arma, …)` (33), depois `onEquipChange` (44); sem arma = `-1` | visto no jogo em inimigos e ao nascer; troca pelo botão, não |

- **Escada ocupada:** `GmLadderBase.CurrentUser` 2 (um inimigo) a fecha para a pessoa (`checkBanPlayer`); 0 a abre de novo. `endUse` solta quem ficou registrado. *Visto no jogo*, menos o `endUse` com um inimigo de verdade.
- **A escada no corpo do amigo:** os movimentos são do banco `1280`, que é da peça, e não do Leon. Entrar por baixo `220`; subir `223`, `224`; sair por cima `226`; descer `230` a `236`.
  Neles a camada 0 do Leon some, e tudo vai nas camadas 2 e 9. *Visto no jogo.*
- **Porta que se fecha sozinha:** enquanto `GmDoor._KeepOpen` for ligado a cada passo do jogo, ela recomeça a contar o tempo de se fechar. *Visto no jogo.*
- **Porta trancada:** a porta não guarda "destrancada". `GmDoorBase.get_IsLocked` avalia `LockRule`, uma lista de regras com condições sobre as marcas da história; vale a última que
  se cumprir. A do portão duplo `537659288`/`537659289` pede **duas** marcas: `Chapter0202_025` e a da peça `537659715` (`GmNpcMotionDoor`). Só com a primeira ele segue trancado; com as duas, destranca
  em até 2 s e se abre com o botão. *Visto no jogo, com foto.* `onUnlockUseKey` só toca o som. *Lido no jogo aberto.*
- **O que destranca:** as 75 regras olham 51 peças, e o co-op as lê do próprio jogo. 70 marcas só destrancam e são divididas; `537594584`, `537594829` e `539033841` também trancam, e ficam de fora.
- **Chave do Chalé do Caçador (`119281600`):** usada no buraco `537659345`, destranca a porta `537659344`. A marca do buraco chega à amiga. *Visto no jogo, com foto.* A Chave com Insígnia não serve nele.
- **Chave com Insígnia (`119204800`):** o buraco `537658551` (`GmKeyHole`) destranca a `537658550` (`GmDoor`, uma folha só), na casa ao lado da torre. Trancada enquanto a marca do buraco
  está desligada, e livre com `Chapter0202_000`. Trancada aqui e aberta no jogo da amiga, não se mexe. A marca ligada pela amiga a destranca em 0,5 s. *Visto no jogo, com foto.*
- **O tremor da 0.9.2:** com a sala mandando reabrir sempre que a folha começava a se fechar, `OpenValue` (`+0x1ac`) ia e voltava entre 96,8 e 100, 27 vezes em 20 s na `537659617` e 35 na
  `537658099`, também sem ninguém por perto. *Visto no jogo, com foto.*
- **Abrir à força uma trancada:** o jogo a fecha logo. Repetir `setOpen` a cada 1,5 s deu 12 idas e voltas em 11 s; com a regra de `mb-coop/doors.rs`, nenhuma em 24 s. *Visto pelo ângulo
  lido no jogo, com a amiga simulada, 75 ms e 0,5% de perda; sem foto da porta.*
- **Trinco ou barra de um lado só:** `_GateAttach` (`GmDoorLockBase`), com marca própria, que já é dividida. A `537659344` tem um. *Lido.*
- **Todas as que têm regra de tranca, no mapa inteiro (75):** lidas na memória do jogo. O nome da classe é certo só no primeiro grupo; nos outros é dedução pelo tipo do contexto.
  - `GmDoor`, 46 de 145: `537593156`, `537593721`, `537594153`, `537594181`, `537594476`, `537594599`, `537594828`, `537594835`, `537594899`, `537595190`, `537595463`, `537595466`, `537595478`, `537595649`, `537595834`, `537595860`, `537658101`, `537658312`, `537658315`, `537658387`, `537658388`, `537658391`, `537658480`, `537658527`, `537658550`, `537658622`, `537658778`, `537658863`, `537658864`, `537658995`, `537659069`, `537659079`, `537659288`, `537659289`, `537659344`, `537659507`, `537659617`, `537659647`, `537985743`, `537985842`, `539033845`, `539099571`, `539099727`, `539099844`, `539295801`, `539295815`.
  - Portão grande, 14 de 34: `537594918`, `537595073`, `537595423`, `537658117`, `537658119`, `537658330`, `537658448`, `537658525`, `537658563`, `539099761`, `539099813`, `539164858`, `539165079`, `541130837`.
  - Contexto `80_315`, 15 de 18: `539033765`, `539033766`, `539033771`, `539033772`, `539033888`, `539033889`, `539099207`, `539099208`, `539099210`, `539165046`, `539165047`, `539165104`, `539165297`, `539165478`, `539165479`.
  - Das 16 cujas condições foram traduzidas, todas olham marcas de `Chapter`, `EventTimelineStart`, `EventTimelineEnd` ou `RadioStart`, grupos que a sala já divide. As outras 59 não foram traduzidas.
- **Portão grande (`GmBigDoor`):** com a marca ligada por um amigo, o passo lido três segundos depois era `Closed`. Aberto pela pessoa (`Opened`), ele se fecha quando `IsAnyOneCloseToDoor` chega a zero, e só quem está perto neste jogo renova a conta; em `ForceOpened`, sem `_ForceOpen`, fica aberto. A abertura comum não liga a marca dele: por isso a sala o divide pelo passo. *Lido no código.*
- **Barco (`GmBoat`):** só aceita alguém depois da gasolina (`_UseGasoline`) e com o banco livre (`_CrewPL` vazio). No começo do capítulo 4 o barco `538902706` está escondido (`get_Draw` falso) e o `538902893` está pronto para usar. *Visto no jogo.*
- **Levar o barco a um lugar:** mudar o objeto não basta, porque a cada quadro o jogo parte de `_GameObjectPos` (no plano da água, contado a partir de um ponto do barco: some a diferença, não escreva o lugar) e tira o giro de `_LookVec` e `_BoatLook`. `_WorldBoatPos` é só resultado. *Visto no jogo.*
- **Embarcar por função:** `_KeyRide.execute(corpo do Leon, null)`. Só `onGimmickOccupiedReservedAcceptCh` registra quem dirige, mas não o faz entrar. Enquanto o rádio toca, a tecla não responde. Acelerar é o R2, e a ré, o L2. *Visto no jogo.*
- **Recursos do motor (`via.ResourceHolder`):** perguntar duas vezes pelo mesmo arquivo devolve objetos diferentes. Compare com `Equals`, e nunca pelo endereço. *Lido no banco.*
- **Escada dobrável (`GmFoldableLadder`):** passos 0 parada, 1 abrindo, 2 aberta. Escondida pela história (`_LastCheckHide`), a marca não a muda. *Visto no jogo.*
  Entrar: `onGimmickOccupiedReservedAcceptCh(quem, makeOccupiedAffix(1))`. `BoatCrewPL._DisableHarpoon` tira o arpão de quem está nele. *Lido.*
- **Arpão do barco:** é a arma `5406`. Erguer é **L1 (LB)**, e não L2; lançar é **R2**. Fora da luta ele fica travado (`_DisableHarpoon`): `BoatCrewPL.dispHarpoon(true)` solta e
  `GmBoat.requestHarpoon(true)` o põe na mão. Erguido: `get_IsHolding` verdadeiro e `PlayerMotState` 4. *Visto no jogo*, no controle comum e no headset.
- **O corpo de quem ergue uma arma num veículo vira para a mira.** O rumo do veículo **não** está
  nos objetos que ele registra em `VehicleCameraController` (`UserData[].User`): eles giram junto com o corpo, com o barco parado. *Visto no jogo.*

**Quem decide:** quem faz o movimento. Na escada, o dono da peça (veja 6).

### Ações do jogador: 93, lidas

Idle `3389212796`, Walk `2111799194`, Run `847302998`, QuickTurn `3209109388`, Hold `1385585625`, HoldIdle `1842661656`, HoldWalk `2166788068`,
Reload `2492591405`, ChangeWeapon `262052847`, Shoot `2624191046`, ShootTrigger `129164298`, Combat `2736506089`, CombatTrigger `3732294894`,
Fall `3944215113`, HoldStep `418949030`, Jump `2595772414`, Recovery `2618393633`, EludeMove `1869422161`, InventoryPause `1150036761`,
MapPause `3284200087`, Hang_Idle `293803438`, Hang_Climb `3963986109`, Hang_FanceOver `3500614035`, Hang_Fall `1321302637`, Jump_Hang `1270563905`,
Jump_Climb `3136115712`, Jump_StepUp1m `827306752`, Jump_FenceOver1m `2752265282`, Jump_FenceOver `2399705412`, Jump_2m `3721281640`,
Jump_3m `612453379`, SprintJump `2481205945`, StepUp_1m `569902158`, StepUp_2m `3064996400`, Ground_Hang `41809227`, FanceOver `2428845765`,
FanceOver_Fall `600397118`, HighFanceOver `1879573988`, FanceOver_Hang `1190506547`, StepDown_1m `3044339350`, StepDown_Fall `3607675903`,
StepDown_Hang `3698357633`, Dodge `3763127916`, Throwing `3260109019`, Parry `3873251877`, Dash `2490904261`, BoxBreak `4272476858`,
WindowThorugh `4239791476`, WindowBreakThorugh `3296809832`, WindowThorugh_Fall `1657299838`, WindowBreakThorugh_Fall `3326774411`,
Jacked `3738082944`, FatalKick `2628910490`, Acting `582250622`, UniqueActing `884473242`, Damage `2878922317`, Dmg_S `2055276217`, Dmg_M `583041052`,
Dmg_L `28687667`, Dmg_EX `2743284902`, Dmg_Down `2159571739`, Dmg_Blow `642325655`, Dmg_Gaurd `1558761928`, Dmg_GunDown `781936983`,
Dmg_Arrow `744890970`, Dmg_Burst `1353283021`, Dmg_Electric `789448562`, Dmg_Fist `832977249`, Dmg_Tripped `2002949212`, HoldStart `102164990`,
Burn `4179126236`, EquipMineSocket `2118873369`, BurnEnd `121426240`, Dead `1854607113`, Fatal `3502501052`, Sting `2067198776`,
TerrainActionWithPartner `873310791`, Jump_Low `3455854495`, Freeze `1103593042`, FreezeEnd `3730659230`, EarDamage `3001241867`,
DoorOpen `1114939729`, Egg `2657872115`, Dmg_Ladder `282804299`, LadderDead `488884484`, NormalFlameReaction `152496816`, Dmg_Armor `2088284952`,
Dmg_Armor_Light `3992536722`, Dmg_CanceledGrapple `1230393850`, ExReload `103388429`, BatEncounter `439945796`, TerrainAction `3868588426`,
PartnerDead `4063423547`.

### Ações do companheiro (Ashley, Luis, policial): 60, lidas

Idle `3389212796`, Talk `3798704984`, Follow `2018534892`, TalkMove `2475768476`, LeavePlayer `4057002337`, GunLineDodge `1583015590`,
BattleFollow `4221124693`, BattleWait `2161567471`, StealthMove `2901179352`, GunShotScared `4158072239`, GunAttack `1497808020`,
GunAttackWince `1951739090`, GunAttackDown `3349270246`, GunAttackGrappleSave `2389413612`, ChangeWeapon `262052847`, Reload `2492591405`,
LongFollow `3052363489`, AvoidCatapult `4174316602`, GunLineCrouch `2136979446`, AvoidHitPlayer `2246191021`, ClifMove `2715986933`,
BridgeMove `1685276029`, ChangeState `3033307802`, TargetMoveWait `1430274365`, TargetMove `2051888443`, TargetLookAt `2363850631`,
BattleTargetPoint `2904256861`, Ch1f4z1Battle `324298601`, Ch1f0z0Battle `1187156822`, GimmickUse `2471854905`, ItemGet `2355018870`,
LostPhone `792287563`, OrderCancel `2204772617`, Damage `2878922317`, Kidnapped `2607229666`, Dead `1854607113`, Down `2311674127`,
WatchWhile `3922731529`, PointingHint `2972449270`, CautionWait `1871566145`, Gutspose `2631542466`, BattleActing `1055930734`,
CoopMoveUpInteractWait `3465027949`, SurprisedByCadaver `2026821718`, PressDownSkirt `1264161406`, Backtracking `3609806433`,
AvoidFurnaceCover `2029188082`, ChangePositioning `1766300248`, ClosedPosition `1183937011`, ClosedPositionToOpenedPosition `3472889464`,
FatalKick `2628910490`, FatalKnife `3103505388`, GivingAmmo `3334865248`, ApproachFollow `2224177399`, DynamiteWait `1212746463`,
ShootingFieldWait `1636023683`, PlayerDead `3473890059`, ReactionBearTrap `871404038`, ReactionGrapple `3144249824`, Cute `1834945278`.

### Ações do aldeão: 210, lidas

As dos outros tipos saem da mesma lista (`chainsaw.character.<código>.ActionHash`) e da mesma conta.

Idle `3389212796`, SetStepTest2 `213206947`, GuestWait `2692048576`, SimpleWait `82961232`, Wait `3650792922`, EscapeMove `2098048677`,
EscapeWait `3794306353`, Attention `3459916657`, LostMove `2234560198`, GuestMove `622017585`, SimpleMove `2073395978`, LostTargetStart `1651209402`,
SimpleMoveRun `1130523689`, Move `876602883`, AdjustRelocationPointMove `3170726709`, HomecomingMove `4137694409`, FindingAround `3430118638`,
Finding `604844871`, FindingDEBU `3755393236`, HomeComingStart `1313878730`, BarrierWait `702389143`, AvoidLegHoldTrap `1118041135`,
GmTerrainAct `2814113175`, Accend_2m `3756041035`, ClimbLeaningLadder `1180363937`, ClimbLadder `284966945`, Descend_2m `674286510`,
Descend_1m `2374156692`, Accend_1m `23250358`, DoorThrough `481991533`, OpenDoor `2791983377`, KickOpenDoor `2151570839`,
AfterAttackBackMove `2963357563`, OntoCelling `3064030628`, RestraintWait `1845906534`, FlashMob `3285059501`, Fence_1m `3450366954`,
WindowThrough `1059667144`, SiegeWait `3221273097`, FixedWeapon `3739501878`, EquipWeapon `202530171`, KidnapStartMove `1263059102`,
DynamiteAssault `4097566775`, ScoopSwingRun `3986155694`, AttackStrikeRun `1268375712`, AttackHoldRun `3031444529`, AxeSwingRun `3191917720`,
AttackStrikeWithC `1504698158`, AttackFastHoldReborn `2019077365`, AttackHoldReborn `1114375193`, AttackFastHold `3699304436`, AttackHold `968008900`,
AttackFastHoldWeapon `807100259`, MolotovIgnite `925963911`, AttackPlagaShell `1850278183`, AttackPlagaOneShotKill `1066627075`,
AttackPlagaStrongSide `2075703158`, AttackPlagaPlural `1624435918`, AttackPlagaCloseSide `434875970`, AttackPlagaFarSide `3743640181`,
AttackPlagaCloseLength `3312444439`, AttackStrike `2163395049`, HatchetSwingFast `2626640859`, KnifeSwing `1547334047`, AxeSwingWithC `1839686265`,
AxeHold `3433949449`, DynamiteIgnite `1700109797`, AxeSwingFast `733462972`, AxeSwing `3815810310`, CrossbowShot `2081020047`,
SpadeSwingWithC `3068784139`, SpadeSwingFast `688367142`, SpadeSwing `3210522681`, KnifeSwingFast `292005240`, ShovelRush `2766001019`,
ShovelSwing `3426420742`, ShovelSwingFast `2568710758`, HatchetSwing `3839917630`, TorchSwing `2028407996`, SickleSwing `1015497213`,
SickleSwingFast `3447635247`, HatchetThrow `2055494097`, TorchThrow `994539252`, SickleThrow `2708725982`, AxeThrow `3008606588`, TrapSet `1483299993`,
MolotovThrow `3283387765`, MolotovDoubleThrow `1117590508`, DynamiteThrow `3975002286`, GimmickThrow `928096861`, ShovelSprinkleSand `4245843003`,
AttackWait `333931795`, AttackWalkMove `2330265208`, AttackZeroPush `19561867`, AttackPullOut `2194844321`, SpadeRush `2850013373`,
HoldLightly `3852685721`, KidnappingWait `1526192713`, KidnappingMove `142326624`, KidnapStranglingStart `2367751019`, KidnapStart `3037384528`,
KidnapStartCaution `2800712069`, KidnapWindowThrough `4112130153`, KidnapDescend_2m `592117817`, KidnapFence_1m `1423312051`,
KidnapDescend_1m `3840929731`, KidnapOpenDoor `1509752037`, KidnapAshleyDead `375478977`, HoldPlagaB `2573262179`, HoldPlagaA `1339033214`,
HoldAxe `3646008438`, HoldStrike `1638427841`, HoldBack `2810108931`, MultiHoldSpade `2571879454`, MultiHoldAxe `2850944103`, HoldSpade `586651717`,
Hold `1385585625`, HoldBackToChainsaw `3058298771`, ShovelSwingAvoid `3442942372`, MultiGrapplePartnerHelp `1220732103`, HoldPlagaBParry `1636992343`,
B2B `1876556211`, KnifeKill_KneelDownBack `2100914952`, KnifeKill_KneelDownFront `3557577490`, KnifeKill_KneelDown `2803666031`,
KnifeKill_FaceUp `2592508678`, KnifeKill_FaceDown `1008994943`, MultiBackStab `18174697`, StealthKill_A `345139573`, BackStab `92592155`,
BackStabDEBUWallHit `3060589151`, BackStabDEBUWallHitBack `4199331238`, PushBack `920192140`, ParryParasite `2190968183`, Parry `3873251877`,
StunSmall `3678863348`, StunLarge `2463475512`, ReactionAvoid `1673456863`, ReactionPush `4219939102`, ReactionSupport `888036839`,
ParasiteCRelease `2829198667`, CriticalParry `4291272998`, KneelSmall `541602114`, PushBackHeavy `336808343`, ArmBreak `2472229444`,
ParasiteAppearance `1872432239`, KidnapStranglingCancel `1394211631`, KidnapEnd `2995348799`, HoldBackRelease `741781999`, FlameDamage `1221526865`,
Flash `4109442718`, Standup `3600067305`, BrustCeiling `1671520832`, KneelDown `1041302437`, BlowLarge `1819128043`, BrustLadder `948350366`,
TiltLadder `812126853`, FenceBlow `2033530883`, Down `2311674127`, PlagaC_Parasite `406747973`, Revival `752662656`, BigFlameDamage `1675280192`,
LegBreak `3887951992`, CliffFall `4269402231`, KneelBurst `3232624958`, Dead `1854607113`, SetIdle `3727710285`, SetIdle_ThinkOff `3902165366`,
SetIdleUndiscovered `479599726`, SetIdleWarning `3152132219`, SetFlgDamageFindIdleUndiscovered `2556443864`, SetFlgDamageFindIdleWarning `3844052322`,
SetTorchWaitSee `3121338871`, SetWait `3928156189`, SetAction `3382829121`, SetCrouchingAction `837953101`, SetAxeThrow `2068605117`,
SetDynamiteSquatThrow `70820059`, SetCrossbowShot `859781668`, SetCrossbowShotFLG `2829894762`, SetHideCrossbowShot `1575651827`,
SetHideCrossbowShotR `3702917494`, SetHideCrossbowShotL `3216422111`, SetParasiteAppearance `1197858045`, SetIdleRevivalStand `2660364790`,
SetLoitering `1031985217`, SetStraw `3568033790`, SetWheelbarrow `3193454875`, SetBucketWater `1517316384`, SetHold `184950735`,
SetBurnedPray `3297624292`, SetChair `249967904`, SetSofa `2935686194`, SetChairFast `3000912842`, SetSofaFast `2589894607`, SetCloset `3533994076`,
SetCorpse `1615772969`, SetHammering `3429303588`, SetDoorOpenFind `3961557703`, SetFirstStealth `1099918798`, SetFirstParasite `83971245`,
SetChurch `944523502`, SetFireplace `3825122231`, SetIdlePatternA `356051243`, SetIdlePatternB `1998553920`, SetIdlePatternC `3228001840`,
HoldLegTrapAttackWait `4072571320`, KidnapStartWait `166685405`, FlashExtra `3255859159`, KidnapTakeDown `3609044573`.

## 3. Tipos de personagem e chefes

O número é o `CharacterKindID`. O jogo não guarda o nome ao lado: onde está "suposto", o nome vem das ações que só aquele tipo tem.

| Número | Código | Quem é | De onde veio |
| --- | --- | --- | --- |
| `100000` | `ch0_a0z0` | Leon (jogador) | visto no jogo |
| `110000` | `ch0_a1z0` | outro personagem de jogador | lido |
| `200000` | `ch1_c0z0` | aldeão | visto no jogo |
| `200001` | `ch1_c0z1` | ganado do castelo (fanático) | suposto |
| `200002` | `ch1_c0z2` | ganado da ilha (soldado) | suposto |
| `200003` | `ch1_d1z1` | homem da motosserra | suposto |
| `200004` | `ch1_d2z0` | cão infectado (Colmillo) | suposto |
| `200005` | `ch1_d3z0` | inseto (Novistador) | suposto |
| `200006` | `ch1_f0z0` | **El Gigante** | no nosso código, já reconhecido |
| `200007` | `ch1_f1z0` | **Del Lago** | no nosso código, já reconhecido |
| `200008` | `ch1_d0z0` | Garrador | suposto |
| `200009` | `ch1_e0z0` | parasita que sai do corpo e monta em ganado | suposto |
| `200010` | `ch1_c8z0` | brutamontes (tem tiro, chute e lariat) | suposto |
| `200011` | `ch1_b7z0` | **Krauser**, com faca | no nosso código, já reconhecido |
| `200012` | `ch1_d4z0` | Regenerador e Iron Maiden (núcleo e agulhas) | suposto |
| `200013` | `ch1_f7z0` | **Krauser transformado** | suposto: rasteira, investida com lâmina e chutes, e há uma peça "fim da luta" com o mesmo código |
| `200014` | `ch1_d5z0` | — | não encontrei |
| `200015` | `ch1_f2z0` | **Verdugo** | suposto: rabo, teto, dutos e congelamento |
| `200016` | `ch1_d6z0` | Armadura viva | suposto |
| `200017` | `ch1_f6z0` | **Ramón Salazar** transformado | suposto: mordida, mergulho e água |
| `200018` | `ch1_f8z0` | **Saddler** transformado | suposto: tentáculos, raio, chama insetos |
| `200019` | `ch1_b5z1` | grandalhão de chapéu que persegue a Ashley: provável Méndez antes da transformação | suposto: agarra, bate e leva a Ashley; tem chapéu que cai |
| `200020` | `ch1_f4z1` | **Méndez**, luta do galpão, uma das formas | suposto: garras em tesoura, dois andares, transformação |
| `200021` | `ch1_f5z1` | **Méndez**, a outra forma | suposto: ataques em segundo andar, barril e bomba |
| `200022` | `ch4_d7z0` | inimigo de Separate Ways que engole | lido o código; nome não encontrado |
| `200023` | `ch4_f9z0` | gigante de Separate Ways | suposto |
| `200024` | `ch4_faz0` | de Separate Ways, com garras, forma 1 | lido o código; nome não encontrado |
| `200025` | `ch4_faz1` | o mesmo, com lança, forma 2 | lido o código; nome não encontrado |
| `200026` | `ch1_fcz0` | chefe com agarrão final e chão que quebra: provável Saddler, último trecho | suposto |
| `200027` | `ch1_fdz0` | ligado a uma luta com seis poses de boneco parado | não encontrei o nome |
| `200028` | `ch4_fez0` | chefe de Separate Ways com bengala, tentáculo e raio: provável Saddler | suposto |
| `200029` | `ch4_fbz0` | chefe de Separate Ways com rabo e duas formas | suposto: do tipo do Verdugo |
| `200030` | `ch2_a1z0` | **Ashley** | no nosso código, já reconhecido |
| `200032` | `ch2_a3z0` | Luis | suposto |
| `200036` | `ch2_b0z0` | **policial que dirige** (o corpo do amigo hoje) | visto no jogo |
| `380000` | `ch3_a8z0` | mercador | suposto |

- De `200031` a `200047` são companheiros e pessoas da história, `600000` a `600005` são de Mercenários e `80000` a `81109` são animais (**lido**; `81105`, `ch8_g3z0`,
  foi visto na vila).
- Não encontrei os nomes de `200014` e `200027`, e procurei na lista de ações, nas classes e nas peças do cenário com o mesmo código. `200014`
  nem lista de ações tem: pode não ser usado.
- Falta ver no jogo cada chefe vencido. O jogo anota o começo e o fim em `OngoingStats.setBossStartTime` e `setBossEndTime` (**lido**).

**Quem decide:** a vida e a morte, quem comanda aquele inimigo na hora; a derrota vale para todos. **Forma:** marca.

### A morte de um inimigo (visto no jogo)

`Dead` → `dropItem`, uma a três vezes → `onDead`, de 2 a 3 s depois do golpe. O item que cai é sorteado em cada jogo.

**Quem conta e quem solta o item (lido no código):**

- `onDead` é a função inteira da morte: conta a derrota e chama `entryDeadAction`, que é só o movimento de cair. Pedir só `entryDeadAction` deixa a conta para depois.
- `externalDead` dos aldeões (`Ch1c0HeadUpdaterCommon`) é a morte sem golpe do próprio jogo: vida em zero e `onDead(null)`. Com o segundo argumento ligado, olha antes se a praga o levanta.
- O item é pedido por uma ação do movimento de cair (`EnemyBehabviorTreeAction_MFSM_DropItem`), que chama `dropItem`. Ela exige que `ItemDropCount` esteja abaixo do máximo do
  inimigo. Não olha o dono do golpe, nem `IsAutopsied`, nem `IsProcessedCharacterOnDead`.

**O contador de uma luta (`chainsaw.DeadEnemyCounter`, um componente da cena):** guarda quantos morreram (`CurrentCount`) e uma lista "tantas mortes → esta marca"
(`_DataList`). Pode começar e acabar por marca (`_StartFlag`, `_FinishFlag`) e contar só alguns inimigos (`_CountTargetIDs`, `_CountTargetSpawnControllers`). Só é avisado por
`EnemyHeadUpdater.onDead` → `EnemyManager.notifyDead`, e por dois chefes; não olha quem deu o golpe (**lido**). Um inimigo com `UpdateSelf` desligado que leva o golpe
final só conta quando volta a ser atualizado (*visto no jogo*).

**A luta da vila do capítulo 1** (*visto no jogo*, com a amiga na sala):

| Mortes | Marca | O que vem |
|---|---|---|
| 4 | `Chapter0101_011` | |
| 6 | `Chapter0101_005`, `Chapter0101_107` | também sem morte nenhuma, por volta dos 87 s |
| 9 | `Chapter0101_012` | |
| 10 | `Chapter0101_006` | a cena do Dr. Salvador (`scene:1:10008`); também sem morte nenhuma, aos 119 s |
| 13 | `Chapter0101_007` | |
| 15 | `Chapter0101_010`, `Chapter0101_017` | o sino, 11 s depois (uma prova, com o Leon matando) |

O sino é a cena `scene:1:10011`: os aldeões olham para ele e vão embora.

### Até onde os inimigos ficam ativos em volta do amigo

- **É por área do jogo (`StageID`), e não por distância.** *Visto no jogo:* na área 40502 não havia aldeão; ao entrar na 40510 nasceram dois. Com o
  jogador a mais de 75 m, continuaram com corpo, desenho e animação no ritmo normal. A área 40505 (centro da vila) trouxe até 13 personagens.
- Saindo da área, eles somem. Voltando, nascem de novo e com outra vida: o mesmo aldeão veio com 540, 720 e 900.
- Não mais de **30** inimigos ao mesmo tempo (`EnemySpawnNumLimit`). *Visto no jogo.*
- Um inimigo avisa os outros a 3, 5 ou 7 m, conforme o quanto está alerta (`getEnemyLinkRange`). *Visto no jogo.*
- **O que cada inimigo sabe de cada pessoa** (`coop/senses.rs`): de quem joga aqui, vale o jogo (`HateTargetInfo`: 0 perdeu, 1 atento, 2 achou, 3 procura); do amigo, a conta do Kit. *Visto no jogo:* um amigo na frente é notado em 1,4 s, e largado uns 12 s depois de sair da vista. `get_FindSource` diz como ele soube; nascer sabendo (1), ordem da cena (7) e território (8) são cerco: aí ele sabe de todos.
- **Os animais (`ch8_`; a vaca é `ch8_g3z0`) entram na lista de inimigos do jogo.** *Visto no jogo:* uma vaca avisada de alguém alerta a vila inteira, e por isso ficam fora da escolha do alvo.
- Consequência: para haver inimigos em volta de um amigo longe, a **área dele** precisa estar carregada também. Uma distância em metros não resolve.

### O que o cenário mostra, e por quem o jogo escolhe

Carregar a área não basta: partes da imagem seguem alguém, e quem assiste a um amigo precisa delas no lugar **dele** (`coop/stand.rs`).

| O quê | Classe | Segue | Carregadas na vila |
| --- | --- | --- | --- |
| Móveis e quebráveis de dentro das casas | `InsidePropsDrawController` | a distância da câmera do jogo | 18 |
| Luzes de dentro, por zona | `InsidePropsDrawColliderController` | a forma `VisualTarget` da câmera | 1 |
| Cor, névoa e exposição do lugar | `posteffect.SetPostEffectZone` | a forma `VisualTarget` da câmera | 12 |
| O ouvido do jogo | `SoundListenerApp` | a câmera | 1 |
| Chuva e molhado | `WeatherZoneParam` | o **corpo** de quem joga | 5 |

- A câmera do jogo fica num lugar com `MainCameraController.requestWarp` e volta com `releaseWarp`: são as funções que ele usa ao mudar a pessoa de área.
- As outras formas da câmera (as que não são da camada 20) ficam desligadas enquanto ela está com o amigo: são elas que acionam o resto.
- `LightProbesNetworkManager` parece cuidar da luz indireta, mas não tem ponto nenhum registrado e o jogo não o chama na vila.
- Com quem assiste caído a 250 m, a casa do amigo fica com o preto mais claro do que para quem está nela. A causa não foi achada.
- Quantas zonas há no jogo inteiro não se sabe: só se contam as carregadas.

## 4. Portas, caixas, alavancas e itens

### A marca de uma peça

`ContextID.get_Code()`: um número de 32 bits, igual em todos os computadores. Os três bits de cima dizem o que é: 1 cenário, 2 item, 5 criado na hora.
Ligou: `GmBase.onChangeGmFlag(ligada, …)` (virtual 26). *Visto no jogo* em caixa, cadeado, armadilha de urso, escada, janela, corvo e rato.

**A maioria das peças não reage à marca ligada por fora:** só a lê ao carregar. Com a área aberta, é preciso também levá-la ao passo de feita (`set_Routine` com `Opened`, `Moved`, `Cleared`…).
*Visto no jogo* no pedestal da igreja (`GmChurchEmblemHolder`, 537658991): só com a marca ele ficava em `Wait`, com o botão aceso; com o passo, vai a `Moved`. As que ouvem
(`onChangeGmFlag` com código dentro) mudam sozinhas. Em `GmBigDoor` essa função existe, mas é vazia. Antes de `get_HasInitialized`, a marca lida não vale.

**Bichos** (`GmCrow`, `GmChicken`, `GmFish`, `GmMouse`): o passo `Die`. Os três primeiros fogem com `runFrom(lugar)`, e ficam no passo `Run`. *Visto no jogo*
com corvos: dois morreram pela marca do amigo; dos dois que deviam fugir, um fugiu.

**No corvo e no rato a marca não quer dizer morto:** o jogo também a liga quando eles fogem (`GmCrow.updateRun`, `GmMouse.updateMove`). Morto é o passo `Die`, e os passos depois
dele são os de quem saiu de cena. Na galinha e no peixe a marca só vem com a morte.

**Piso da torre da vila** (`GmFallingFloorDown`, 537659602): a marca e a animação `Fall` o quebram à vista. *Visto no jogo.* `get_PlInCol` ficou falso com o Leon no alto:
não serve para saber se há alguém em cima. A erva (1073938892) continua no alto, a 5,5 m.

**Inimigo que espera com um papel:** `EnemySpawnParam.isRoleActionStart` e `isRoleActionEnd` só olham os jogadores da lista do jogo. O corpo do amigo não está nela
(`coop/roles.rs` pergunta também por ele). Lido no código; falta testar.

**Mina:** ponha o passo `Done` (4) **antes** da marca. A mina que ainda espera e se vê marcada estoura. **Armadilha de urso:** `requestSetClosed`. *Visto no jogo.*

**Cuidado:** a mesma função é chamada quando a peça **carrega**, com o valor já guardado. Só conte como feito o que mudar depois de carregado.

### O que o co-op já divide

As 45 famílias de `ONCE` e as 14 de `HOLDERS`, em `coop/things.rs`. As classes filhas entram junto.

Ligar a marca nem sempre move a peça: em algumas classes ela só apaga o botão, e quem chegasse depois ficaria preso diante de uma passagem fechada. Como cada uma fica feita à vista
de quem não a fez (*lido no código do jogo; no jogo, só o que está dito*):

| Classe | O que se faz |
| --- | --- |
| `GmMotionDoor` | `executeFSMAction(10)`, **sem a marca**: com ela, o jogo recusa abrir e carrega a porta fechada. Feita = passo diferente de 0. *Visto no jogo, com foto: a `537659277` se abre e o Leon entra* |
| `GmNpcMotionDoor` | só a marca, que é a que a tranca de outra porta olha. *Visto no jogo* |
| `GmAppearanceDoor` | marca e passo `Open`: o `End` não move a folha |
| `GmBigDoor` | marca e passo `ForceOpened`, o de quando o save carrega |
| `GmAtticAccessDoor`, `GmDoorPryopen`, `GmMotionHatch` | marca e a animação `Fsm_End`, `End` ou `Fsm_Open` |
| `GmBreakDoor`, `GmBreakWall`, `GmDrawbridge` | nada à vista: ficam como estão, com os golpes ou o botão valendo, e aparecem feitas quando o jogo as carrega de novo |
| `GmChurchEmblemHolder`, `GmCrestPuzzleDoor`, `GmHeptaPuzzle`, `GmVillageShrine`, `GmAttachWindowBoard` | marca e o passo de quando o save carrega |
| As outras | só a marca: elas a ouvem ou olham para ela a cada quadro, ou não são passagem |

### Peças que entraram em 02/01/2027

A regra de cada uma está em `ONCE`, em `coop/things.rs`. O teste `every_function_we_call_is_in_the_game` confere que todas existem no jogo.

| Situação | Peças |
| --- | --- |
| *Vistas no jogo*, feitas pela amiga simulada | `GmBlueCoin` (a marca e o passo; a foto não pegou a medalha), `GmFallPicture` (com foto), `GmHoldHandle` (com foto), `GmAtticLid`, `GmDialLock`, `GmSrRamon`, `GmWallClock` (estas quatro, só a marca e o passo) |
| Só lidas no código do jogo | `GmCatapult`, `GmCh1d3z0Generator`, `GmFreezingShowerPipe`, `GmMonitorRoomControlDevice`, `GmShiftStage`, `GmSwordWall`, `GmFallChandelier`, `GmFallTopBoard`, `GmKennel`, `GmManualMoveControllerBase`, `GmPuzzleBooks`, `GmPuzzleChair2Control`, `GmPuzzleLantern2`, `GmStainedGlassShutter`, `GmTimingShutter`, `GmWeighingWeight`, `GmWindow` |
| Vai e volta (`coop/lifts.rs`) | `GmElevator` de dois andares: *visto no jogo*, o pedido do amigo o leva e o traz. `GmBlastFurnaceCover`, a tampa da fornalha: só lida |

**Ainda sem regra:** `GmFreezingShowerButton`, `GmPowerSwitchingLever` (troca a luz das salas), `GmQuarryScaffold`, `GmStatueOfRamon`, `GmAntiAircraftGun`,
`GmIronBallCrane`, `GmGondola`, `GmLaserTurret`, `GmCh1d4z0Capsule`, `GmLiftPanel`, `GmLiftFloor`, `GmLiftHouse`, `GmGarbageDumpScaffold` e os elevadores de mais
de dois andares. `GmBreakDoor`, `GmBreakWall` e `GmDrawbridge` só aparecem feitas quando o jogo as carrega de novo.

**Fora de propósito:** `GmPortrayal`, `GmPitfall`, `GmThrone`, `GmPainting`, `GmHidingLocker` e `GmElevatorShootingGallery` são de cada um. `GmCrestButton` segue o
portão que ele abre. `GmImmediatelyShutter`, `GmFallShutter`, `GmOpenCloseShutter`, `GmPortOnOffFlag` e `GmObstacle` seguem condições do próprio jogo.
`GmCoopMoveUp`, `GmCoopJump2` e `GmPrincessCatchForce3` são ações com a Ashley.

### Outras classes fora do co-op: 380 (lido)

A lista é inteira, e a maior parte não precisa de nada (câmera, efeito, teste). As que **mudam o caminho** e merecem conferência:
`GmKeyHole`, `GmDialLock`, `GmUnlockNumberPuzzle`, `GmCrestButton`, `GmToggleLever`, `GmCardKeyRewriteDevice`, `GmCommunicationPanel`, `GmCodePuzzle`,
`GmLetterpress`, `GmShieldPuzzle`, `GmPuzzleBooks`, `GmPuzzleChair2`, `GmPuzzleLantern2`, `GmMarkMatchingPuzzle`, `GmPictMatchingPuzzle`, `GmBlastRock`, `GmBlastWall`,
`GmBreakCliff_Chp2_1`, `GmFallenShelf`, `GmDoorBrokenChainsaw`, `GmNpcMotionDoor`, `GmMultistageDrawbridge`, `GmDrawbridge_cp11`, `GmCannon`, `GmCatapult`,
todos os `GmElevator…`, e os veículos `GmBoat`, `GmJetSki`, `GmRailCar`, `GmGondola`.

`GmAIMapDisable`, `GmAbyssBlastWall`, `GmAbyssFallingFloor`, `GmActor`, `GmActorManager`, `GmAlwaysRigid`, `GmAlwaysRigidBase`, `GmAnimal`,
`GmArmoredMachineGun`, `GmArmoredMachineGunSearchAreaLightController`, `GmAshleyLantern`, `GmAtticLid`, `GmAutoDoorBase`, `GmAutoSaveIndispensable`,
`GmBackdraftDoor`, `GmBarricadeShelf`, `GmBat`, `GmBatGroup`, `GmBattleGimmickControl`, `GmBell`, `GmBelongingsItem`, `GmBigDoor_cp11`,
`GmBlastFurnaceCover`, `GmBlastFurnaceCoverLamp`, `GmBlastFurnaceCoverOpenLeverV2`, `GmBlastFurnaceEntranceCover`, `GmBlastRock`, `GmBlastWall`,
`GmBlastWall_cp11`, `GmBlueCoin`, `GmBoat`, `GmBonusObject`, `GmBottle`, `GmBreakBuilding`, `GmBreakBuildingShutter`, `GmBreakCliff_Chp2_1`,
`GmBreakFallenShelf`, `GmBreakStage`, `GmBrokenGate`, `GmBulletRushPlayerControl`, `GmBurningFloor`, `GmBuzzer`, `GmCamera1Shot`,
`GmCamera1ShotForIronBallCrane`, `GmCameraBase`, `GmCameraMultiShots`, `GmCannon`, `GmCannonLift`, `GmCannonV2`, `GmCar`, `GmCarPrototype`,
`GmCarPrototype2`, `GmCardKeyRewriteDevice`, `GmCardKeyRewriteDeviceCover`, `GmCardKeyRewriteDeviceWrench`, `GmCargoGondola`, `GmCargoGondola2`,
`GmCatapult`, `GmCh1c8z0BigDoor`, `GmCh1d2z0HedgeJump`, `GmCh1d3z0Generator`, `GmCh1d3z0LoopMoving`, `GmCh1d3z0Nest`, `GmCh1d3z0Set`,
`GmCh1d4z0Capsule`, `GmCh1d4z0RandomPop`, `GmCh1f7z0EventEnd`, `GmCh1f8BreakFloor`, `GmCh1fcBreakFloorLR`, `GmCh4faz1HedgeJump`, `GmChair`,
`GmChandelier`, `GmChurchEmblemHolder`, `GmCockroach`, `GmCodePuzzle`, `GmCommunicationBulkheadControl`, `GmCommunicationPanel`, `GmConfineFence`,
`GmCoopHelpJump`, `GmCoopJump2`, `GmCoopMoveUp`, `GmCoopTest`, `GmCorrelated`, `GmCorrelatedBigDoorLock`, `GmCorrelatedDoubleShutter`,
`GmCorrelatedTerrain`, `GmCorrelatedTerrain2`, `GmCountDownFallingFloor`, `GmCrestButton`, `GmCrestButton_AO`, `GmCrestDoorPadlock`,
`GmCrestPuzzleDoor_AO`, `GmCrow`, `GmCrumblingLedge`, `GmCubeCaseAttachment`, `GmDeadDoor`, `GmDetailSearch`, `GmDetailSearchFile`, `GmDialLock`,
`GmDialLockPrototype`, `GmDogCaughtInTrap`, `GmDoor`, `GmDoorBase`, `GmDoorBrokenChainsaw`, `GmDoorInAshleyHold`, `GmDoorPrototype`, `GmDoorSensor`,
`GmDoubleInteract`, `GmDrawBridge_MC`, `GmDrawbridgeButton`, `GmDrawbridgeButton_cp11`, `GmDrawbridge_cp11`, `GmDrillTrap`, `GmDrillTrap_cp11`,
`GmDuctEnemySpawn`, `GmDummyDoor`, `GmDummyUprightLadder`, `GmDumpster`, `GmDynamiteAction`, `GmElectricDynamo`, `GmElevator`, `GmElevatorAccessory`,
`GmElevatorAfterEvent`, `GmElevatorButton`, `GmElevatorButton_Cp11`, `GmElevatorControl_Campaign1021`, `GmElevatorDoor`, `GmElevatorSewage`,
`GmElevatorShootingGallery`, `GmElevatorStandby`, `GmElevatorTrouble`, `GmElevatorWithItem`, `GmEnemyKickOpenDoor`, `GmEnemyRideBoat`, `GmExtraLink`,
`GmFallChandelier`, `GmFallDown`, `GmFallPicture`, `GmFallPicture_cp11`, `GmFallShutter`, `GmFallThenRunning`, `GmFallTopBoard`, `GmFallenShelf`,
`GmFallenShelf_cp11`, `GmFallingFloorDown`, `GmFallingFloorTrap`, `GmFallingFloorTrap2`, `GmFallingPassage`, `GmFallingPillar`, `GmFatBreak`,
`GmFireGanadoAppearanceLocker`, `GmFireWall`, `GmFlagCollapsingObject`, `GmFloodlight`, `GmFloorBoard`, `GmFootStop`, `GmForcedStageChange`,
`GmFortBreakingDebri`, `GmForwardCrawl`, `GmFreezingShower`, `GmFreezingShowerButton`, `GmFreightElevator`, `GmGachaMachine`, `GmGameClearResult`,
`GmGarbageDumpScaffold`, `GmGarbagePileEnemySpawn`, `GmGateBase`, `GmGimickRandomPop`, `GmGoAlongIfThereIsNPC`, `GmGondola`, `GmGondolaCrossBow`,
`GmGondolaEnemyBase`, `GmGondolaRocketLauncher`, `GmGondolaRocketLauncherController`, `GmGrabbedCrane`, `GmGunTurret`, `GmHidingLocker`, `GmHitWall`,
`GmHoldHandle`, `GmHoldHandle_cp11`, `GmHookShot`, `GmHookShotEvent`, `GmIceAxeTrapControll`, `GmImmediatelyShutter`, `GmInstantStone`, `GmInterstice`,
`GmInterstice1Motion`, `GmIntersticeAndDeadBody`, `GmIntersticeWithEm`, `GmIronBallCrane`, `GmIronGrill`, `GmIronMaiden`, `GmIronPipeLockDoor`,
`GmItemBox`, `GmItemFollowJoint`, `GmItemSetTest`, `GmIterateMover`, `GmJackedEnemySpawnBase`1`, `GmJetSki`, `GmJetSkiDebri`, `GmJetSkiObstacle`,
`GmJetSkiSweeper`, `GmKeepBigDoor`, `GmKeepInCamera`, `GmKennel`, `GmKeyBundle`, `GmKickDoor`, `GmKickOpenDoor`, `GmLaborer`, `GmLadder`,
`GmLadderBase`, `GmLaserTrap`, `GmLeaningLadder`, `GmLetterpress`, `GmLeverKeep`, `GmLiftActing`, `GmLiftFloor`, `GmLiftHouse`, `GmLiftPanel`,
`GmLiftPlatform`, `GmLightBulb`, `GmLimitedAction`, `GmLoopMotion`, `GmLoopMotion2`, `GmMCGimmickRandomSet`, `GmMaintenanceShutter`,
`GmManualMoveControllerBase`, `GmMapIconOnly`, `GmMarkMatchingPuzzle`, `GmMatchingPuzzleBase`1`, `GmMeatPillar`, `GmMineMobileScaffoldingTest`,
`GmMiniAutoTurret`, `GmMiniDemo`, `GmMiniDemoBase`, `GmMiniDemoFsm`, `GmMiniDemoUserdata`, `GmMinimumInteractTest`, `GmMirageDamageWall`,
`GmMirageMoveObject`, `GmMirageMoveWall`, `GmMobileCraneDoor`, `GmMonitorEmCounter`, `GmMonitorRoomControlDevice`, `GmMonitoringCamera`, `GmMonorail`,
`GmMouse`, `GmMultiModify`, `GmMultiTerrainAct`, `GmMultiUse`, `GmMultistageDrawbridge`, `GmMysteryBagEnemy`, `GmMysteryBagSimple`, `GmNPCHelicopter`,
`GmNetTest`, `GmNetTest2`, `GmOMUnitBase`, `GmOMUnitSwordShutter`, `GmObstacle`, `GmOccupyAndJumpPos`, `GmOilDrum`, `GmOotheca`, `GmOpenCloseShutter`,
`GmPainting`, `GmPartnerNotice`, `GmPartnerNoticeParamHolder`, `GmPearlPendant`, `GmPeekThrough`, `GmPictMatchingPuzzle`, `GmPitfall`, `GmPlFalter`,
`GmPlayerMoveMotion`, `GmPortOnOffFlag`, `GmPortrayalAreaHit`, `GmPortrayalInteract`, `GmPowerOutage`, `GmPreLoading`, `GmPrincessCatchForce`,
`GmPrincessCatchForce2`, `GmPrincessCatchForce3`, `GmPushMove`, `GmPuzzleBooks`, `GmPuzzleChair2`, `GmPuzzleChair2Control`, `GmPuzzleDiningChair`,
`GmPuzzleLantern2`, `GmPuzzleShotgunKey`, `GmQTELaserTrap`, `GmQTELaserTrap2`, `GmQTELaserTrap3`, `GmQuarryScaffold`, `GmRCBuzzer`, `GmRail`,
`GmRailCar`, `GmRailCarBarricade`, `GmRailCarBreak`, `GmRailCarObjectDrawControl`, `GmRailCarSceneLoader`, `GmRailSwitch`, `GmRapidMovement`,
`GmReadFile`, `GmRoadBlock`, `GmRollingStone`, `GmRoomMaker`, `GmRotateCrane`, `GmRunSequence`, `GmRunSequence2`, `GmRunSequence3`,
`GmSaveLoadWoodBox`, `GmSavePoint`, `GmSensorBomb`, `GmShieldPuzzle`, `GmShieldPuzzleControl`, `GmShootObj`, `GmShootObj4DLC`, `GmShootObjBase`,
`GmShootObjContext`, `GmShootObj_ItemFollowJoint`, `GmShootPicture`, `GmShootingGalleryElevatorButton`, `GmShutter`, `GmSiegeBarricade`,
`GmSilverTagModule`, `GmSimpleMotion`, `GmSmokeBag`, `GmSofa`, `GmSpecialEye`, `GmStaggerWithCarriedPartner`, `GmStainedGlassShutter`, `GmStalactite`,
`GmStandFallenShelf`, `GmStatueOfRamon`, `GmSteamBoiler`, `GmStonePestle`, `GmStoredCanteraStatue`, `GmSwordWall`, `GmTapeRecorderV2`,
`GmTentacleAvoid`, `GmTerrainAct`, `GmTerrainActBase`, `GmTestRollingAvoid`, `GmThrone`, `GmThrowLantern`, `GmTimingShutter`, `GmTimingShutterGauge`,
`GmTimingShutterLever2`, `GmToggleLever`, `GmTokenHolder`, `GmTorchLight`, `GmTowerCrane`, `GmTripleIronFence`, `GmTwinTomb`, `GmTypeWriter`,
`GmUnicornShutter`, `GmUniqueEmAppearanceObjEnable`, `GmUnlockNumberPuzzle`, `GmUprightLadder`, `GmVanillaMapName`, `GmVibration`, `GmVictoryPose`,
`GmViewPoint`, `GmViewPoint_AO`, `GmVoicePipe`, `GmWallClock`, `GmWallTrap`, `GmWallUnseen`, `GmWaterVolumeEffect`, `GmWave`, `GmWaveDebri`,
`GmWaveDebriFlying`, `GmWaveMeshVisibleUpdate`, `GmWeaponMerchant`, `GmWeaponUpgrade`, `GmWeighingWeight`, `GmWeighingWeight_MC`, `GmWindActivator`,
`GmWindPoint`, `GmWindmill_CP11`, `GmWindowBarricadeBase`, `GmWorkbench`.

### Itens-chave: 44 com nome (visto no jogo: a lista e os nomes vêm dele)

Regra do jogo: `ItemIDDefine.isKeyItem(número)`.

Emblema Hexagonal `119203200`, Chave com Insígnia `119204800`, Roda de Halo `119206400`, Lanterna Rubra `119209600`, Cartão do Andar 1 `119211200`,
Cartão do Andar 2 `119212800`, Cartão do Andar 3 `119214400`, Bola de Cristal `119217600`, Chave Inglesa `119219200`,
Insígnia - Família Salazar `119220800`, Cabeça de Leão `119222400`, Cabeça de Bode `119224000`, Cabeça de Serpente `119225600`,
Cabeça do Blasfemo `119230400`, Cabeça do Apóstata `119232000`, Engrenagem de Madeira `119235200`, Dinamite `119236800`, Chave do Luis `119238400`,
Chave Pequena `119244800`, Manivela do Ponto `119246400`, Peça Hexagonal A `119248000`, Peça Hexagonal B `119249600`, Peça Hexagonal C `119251200`,
Chave da Masmorra `119254400`, Chave do Antigo Santuário `119256000`, Insígnia da Igreja `119257600`, Chave da Moto Aquática `119259200`,
Espada Dourada `119260800`, Espada de Ferro `119262400`, Litografia Misteriosa A `119265600`, Litografia Misteriosa B `119267200`,
Litografia Misteriosa C `119268800`, Litografia Misteriosa D `119270400`, Combustível do Barco `119273600`, Molho de Chaves `119275200`,
Dispositivo Cúbico `119276800`, Espada Ensanguentada `119278400`, Espada Enferrujada `119280000`, Chave do Chalé do Caçador `119281600`,
Chifre de Unicórnio `119283200`, Dial Azul `119284800`, Ficha Prateada `119286400`, Ficha Dourada `119288000`, Tábuas `119289600`.

Outros 29 respondem "sim" e não têm nome nesta campanha (provável Separate Ways): `119291200`, `118880000`, `118881600`, `118883200`, `118884800`, `118886400`, `118888000`, `118889600`, `118891200`, `118892800`, `118894400`,
`118896000`, `118897600`, `118899200`, `118900800`, `118902400`, `118904000`, `118905600`, `118907200`, `118908800`, `118910400`, `118912000`,
`118913600`, `118915200`, `118916800`, `118918400`, `118920000`, `118921600`, `118923200`.

### Tesouros: 46 com nome

Regra: `isTreasureItem`. Sem nome aqui, 7: `120480000`, `120481600`, `120483200`, `120484800`, `120486400`, `120960000`, `124008000`.

Espinélio `120800000`, Pingente com Pérola `120801600`, Pingente com Pérola Sujo `120803200`, Relógio de Bolso de Bronze `120809600`,
Adorno de Cabeça Elegante `120812800`, Cachimbo Antigo `120814400`, Bracelete com Pérola `120816000`, Anel com Gema Vermelha `120817600`,
Bracelete Dourado `120819200`, Pingente dos Iluminados `120820800`, Espelho com Pérolas e Rubis `120822400`, Ampulheta Dourada `120824000`,
Frasco Elegante `120825600`, Tabuleiro Elegante `120827200`, Cajado da Realeza `120828800`, Rubi `120830400`, Esmeralda `120832000`,
Safira `120833600`, Diamante Amarelo `120835200`, Alexandrita `120838400`, Barra de Ouro `120840000`, Barra de Ouro (G) `120841600`,
Lingote de Ouro `120843200`, Ídolo Depravado `120844800`, Bússola Vintage `120846400`, Estátua da Justitia `120848000`, Minério de Cristal `120849600`,
Besouro Adornado `120851200`, Olho Falso do Méndez `120852800`, Monóculo de Ouro `120854400`, Rouge de Lábios `120856000`, Berilo Vermelho `120857600`,
Câmera Antiga `120860800`, Veludo Azul `120864000`, Esmeralda Arranhada `120865600`, Cupom de Melhoria Exclusiva `120867200`,
Máscara Elegante `122400000`, Jarro `122401600`, Luminária de Borboleta `122403200`, Coroa Elegante `122404800`, Lince Dourado `122406400`,
Relógio Extravagante `122408000`, Bracelete Esplêndido `122409600`, Cálice da Expiação `122411200`, Colar Adornado `122412800`,
Bracelete Elegante `122416000`.

### Itens que se tem uma vez só: 62 com nome

Regra: `isUniqueItem`. São mapas, maletas, receitas e amuletos. Sem nome aqui, 19: `124192000`, `124193600`, `124332800`, `123683200`, `123684800`, `123686400`, `123688000`, `123689600`, `123691200`, `123692800`, `124640000`,
`124641600`, `124643200`, `124644800`, `124646400`, `124648000`, `126880000`, `127360000`, `127361600`.

Proteção `124001600`, Mapa do Tesouro: Vilarejo `124003200`, Mapa do Tesouro: Castelo `124004800`, Mapa do Tesouro: Ilha `124006400`,
Melhoria de Maleta (7x10) `124160000`, Melhoria de Maleta (7x12) `124161600`, Melhoria de Maleta (8x12) `124163200`,
Melhoria de Maleta (8x13) `124164800`, Melhoria de Maleta (9x13) `124166400`, Maleta: Prata `124176000`, Maleta: Preta `124177600`,
Maleta: Couro `124179200`, Receita: Munição para Pistola `124321600`, Receita: Cartuchos de Espingarda `124323200`,
Receita: Munição de Submetralhadora `124324800`, Receita: Munição para Fuzil `124326400`, Receita: Munição para Magnum `124328000`,
Receita: Virotes `124329600`, Receita: Virotes `124331200`, Receita: Minas Aderentes `124334400`, Receita: Granada Pesada `124336000`,
Receita: Granada de Atordoamento `124337600`, Rec.: Mix de Ervas (Vd+Vd) `124353600`, Rec.: Mix de Ervas (Vd+Vm) `124355200`,
Rec.: Mix de Ervas (Vd+Am) `124356800`, Rec.: Mix de Ervas (Vm+Am) `124358400`, Rec.: Mix Ervas (Vd+Vd+Vd) `124360000`,
Rec.: Mix Ervas (Vd+Vd+Am) `124361600`, Rec.: Mix Ervas (Vd+Vd+Am) `124363200`, Rec.: Mix Ervas (Vd+Vm+Am) `124364800`,
Rec.: Mix Ervas (Vd+Vm+Am) `124366400`, Rec.: Mix Ervas (Vd+Vm+Am) `124368000`, Don Jose `127200000`, Don Diego `127201600`, Don Esteban `127203200`,
Don Manuel `127204800`, Isabel `127206400`, Maria `127208000`, Dr. Salvador `127209600`, Irmãs Bella `127211200`, Don Pedro `127212800`,
Fanático com foice `127214400`, Fanático com escudo `127216000`, Fanático com besta `127217600`, Líder dos fanáticos `127219200`,
Soldado com dinamite `127220800`, Soldado com atordoador `127222400`, Soldado com martelo `127224000`, J.J. `127225600`, Leon com pistola `127227200`,
Leon com espingarda `127228800`, Leon com lança-foguetes `127230400`, Mercador `127232000`, Ashley Graham `127233600`, Luis Sera `127235200`,
Ada Wong `127236800`, Galinha `127238400`, Achigã `127240000`, Besouro-elefante `127241600`, Emblema dos Iluminados `127243200`, Striker `127244800`,
Urso Fofo `127246400`.

| Item | Quem decide | Forma |
| --- | --- | --- |
| Chave e peça de enigma | Quem pegou primeiro; todos recebem | entrega |
| Tesouro, mapa, receita, maleta | Cada um pega o do seu jogo | entrega, um para cada |
| Munição, erva, dinheiro | Cada um o seu | nada |
| Amuleto | Cada um o seu: sai de um sorteio | nada |

**O mesmo item pode ter duas marcas.** A Chave do Chalé do Caçador (`119281600`) está em dois lugares, `1073938846` e `1073938839`. *Visto no jogo.* Quem compara só
pela marca pode entregar duas vezes. `isDeleted` do item continua falso com a tela "item obtido" aberta: leia depois que ela fecha.

### Por que apareceu `porta=Refused`

**Não foi o RE4.** Quem recusou foi o jogo de mentira usado como amigo no teste (`conectores/darksouls3/rust/coop/tests/falso/mod.rs`, função `raise`): ele responde "não"
a toda marca que não está na lista de exemplo dele, que é do Dark Souls III. No mesmo registro, **todas** as marcas do RE4 vieram recusadas, e não só a porta. O
RE4 aceita sempre as de cenário (`coop/things.rs:442`). Correção: o jogo de mentira aceitar e guardar uma marca que não conhece. *Lido no código e nos
registros; falta repetir o teste já corrigido.*

## 5. Capítulos, pedidos, tesouros e desafios

### Capítulos (`ChapterID`, lido)

| Campanha | Números |
| --- | --- |
| Principal (`cp10`) | `20100` (0-1), `21000`, `21100`, `21200`, `21300`, `22100`, `22200`, `22300`, `23100`, `23200`, `23300`, `24100`, `24200`, `24300`, `25100`, `25200`, `25300`, `25400`; extras `26100`, `26200`, `26300` |
| Separate Ways (`cp11`) | `30000`, `30100`, `31100`, `31200`, `32100`, `32200`, `33100`, `33200`, `34100`, `34200`, `35100` |
| Mercenários (`cp12`) | `41100` a `41600`, e a partir de `42100` |

O número é parte e etapa: `22300` é 2-3. De `0` a `19000` são números antigos, de desenvolvimento. O nome que a pessoa vê sai do próprio jogo (`coop/story.rs`).
**Quem decide:** o host. **Forma:** etapa.

### Pedidos do mercador: 19 na campanha principal (visto no jogo)

O gerente é `QuestManager`; muda com `updateQuest(número, resultado)` e o andamento está em `getQuestOrder(número).Phase` (**lido**). Os de Separate Ways são
`11001` em diante: não encontrei os nomes com o save usado.

| Número | Nome | O que se faz | Com mais de um jogador |
| --- | --- | --- | --- |
| `10001` | Destrua os Medalhões Azuis | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10002` | Caçador de Víboras | vender ou entregar | **Entrega**: cada um vende o seu |
| `10003` | Ladrão de Túmulos | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10004` | Destrua os Medalhões Azuis 2 | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10005` | Controle de Pestes | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10006` | Mais Controle de Pestes | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10007` | Caça aos Ovos | vender ou entregar | **Entrega**: cada um vende o seu |
| `10008` | Pegue um Peixão Para Mim | vender ou entregar | **Entrega**: cada um vende o seu |
| `10009` | Um Cão Selvagem | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10010` | Destrua os Medalhões Azuis 3 | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10011` | Ladrão de Joias | vender ou entregar | **Entrega**: cada um vende o seu |
| `10012` | Destrua os Medalhões Azuis 4 | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10013` | Cavaleiro Impiedoso | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10014` | Ninho de Insetos | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10015` | Destrua os Medalhões Azuis 5 | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10016` | A Desgraça da Família Salazar | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10017` | Destrua os Medalhões Azuis 6 | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10018` | O Morto Andarilho | fazer | **Marca**: o que se faz no mundo conta para todos |
| `10019` | Ainda Mais Controle de Pestes | fazer | **Marca**: o que se faz no mundo conta para todos |

**Quem decide:** quem fez; feito vence não feito. O prêmio (espinélios) é de cada um: **entrega**, uma vez.

### Tesouros

A lista está na parte 4. O tesouro some só no jogo de quem o pegou, e os que encaixam pedras (como a Máscara Elegante) são montados por cada um. Não divida.

### Desafios e conquistas: 102 com nome (visto no jogo)

`GameRecordManager`, com o número abaixo; os de Separate Ways vão de `200` a `256`, sem nome neste save. Conquista da Steam: `AchievementServiceController.unlock`.

Tédio É de Matar `0`, Fazendo "Hora Extra" `1`, Missão Aceita `2`, Dom no Sangue `3`, Corpo Infestado `4`, A Primeira Filha `5`,
Lampejo de Esperança `6`, Adeus Vilarejo do Terror `7`, Sombras Interiores `8`, Reunião `9`, Situação Medonha `10`, As Profundezas do Inferno `11`,
Adios Caballero `12`, A Queda do Castelo `13`, Outro Resgate `14`, Deixando o Passado Para Trás `15`, Vou Fazer Meu Trabalho `16`,
A Escuridão Antes da Aurora `17`, Furtividade Básica `18`, Faca para Principiantes `19`, Assunto Crítico `20`, Lutador Aprendiz `21`,
Combinado à Mão `22`, Avaliação Amadora `23`, Vai Levar o Quê? `24`, Minha Peça Preferida `25`, A Peça Perfeita `26`, Obra-prima `27`,
Boa Estranho! `28`, Amuleto Adorável `29`, Uma Experiência de Quase Morte `30`, Revolta Contra os Revoltantes `31`, Aparência É Tudo `32`,
Diga Xis! `33`, Perícia com a Pistola `34`, Purê no Capricho `35`, Atirador de Elite `36`, Saraivada Geral `37`, Quem Poupa Bala Sempre Tem `38`,
Algum Problema Hein? `39`, Artista Marcial `40`, Tenta Usar Facas na Próxima `41`, Lá Vai Bomba! `42`, Mata-inseto `43`, Lança-arpão `44`,
Chefão no Chão `45`, Dê Tchauzinho Mão Direita `46`, Não Valeu! `47`, Você Já Foi um Cara Legal `48`, Você é Peixe Pequeno! `49`,
Assassino Furtivo `50`, Mestre das Facas `51`, Tapem os Olhos `52`, Engole Isso! `53`, Essa Bomba Que Estoure na Sua Mão `54`, Nem Ouviu Chegando `55`,
Serviço de Dedetização `56`, Não Precisa Passar Calor `57`, Dois Insetos com Uma Bala Só `58`, Mestre dos Arpões `59`, Batendo no Abatedouro `60`,
Já Tenho Sangue Frio `61`, Você Fala Demais! `62`, Quem É o Novato Agora? `63`, Você Convidou Essa Gente? `64`, Exagerado `65`,
Nem Toda Luz é Ouro `66`, Proteção de Propriedade `68`, Respeitando o Limite de Peso `69`, Strrrike! `70`, Cuidado Onde Você Balança Isso `71`,
Fuga Suave `72`, Avaliação Astuta `73`, Meu Corpo É um Templo `74`, Tamanho É Documento `75`, Fábrica Completa `76`, Fanático por Armas `80`,
Amante de Peças `81`, Pau Para Toda Obra `82`, Desenrolar da Revolução `83`, Bandido `77`, Assaltante `78`, Invasor `79`, Agente Promissor `84`,
Missão Cumprida A `85`, Missão Cumprida S+ `86`, Agente Proficiente `87`, Investigador Classe A `88`, Investigador Classe S+ `89`,
Agente Imbatível `90`, Agente Profissional `103`, Leon "A." Kennedy `91`, Leon "S+" Kennedy `92`, Maratonista `94`, Frugal `95`, Minimalista `96`,
Estranho Silencioso `97`, Atirador Amador `98`, Pontaria de Elite `99`, Mira Imbatível `100`, Mandou bem `101`, Jogo Perfeito `102`.

**Cada um ganha os seus. Nunca transmita**: seria dar conquista por algo que a pessoa não fez.

### Fim de jogo

Todo fim passa por `CharacterManager.requestGameOver(tipo, causa)`. Causa `1` é `Player_Normal`, e não "nenhuma"; `2` é `Player_Breast`. Barco afundado vem como `(1, 1)`. *Visto no jogo.*
Não repita no jogo do amigo a causa de outra pessoa: `NPC_Die` num trecho sem a Ashley fechou o jogo ao continuar (`TipsManager.updateDeadTipsData`). Use sempre `Player_Normal`. *Visto no jogo.*

### Salvar (visto no jogo)

`requestStartSaveGameDataFlow` → cerca de 2 s depois, no mesmo quadro, `ScenarioFlagManager.saveGameSaveData` e `QuestManager.saveGameSaveData`. Marcas gravadas antes disso vão para o
save.

### Dificuldade e vida: onde ficam e quem as grava (lido no código)

- **A dificuldade** é `CampaignManager.CurrentDifficulty` (10 assistido, 20 normal, 30 difícil, 40 profissional), lida direto em 89 lugares:
  nascimento dos inimigos, dano, preços, peças e nível do jogo. Só `setDifficulty` e `loadGameSaveData` a escrevem, e as duas também **ligam a
  marca da história** daquela dificuldade, sem apagar a anterior: não chame `setDifficulty` por conta da sala. `GameRankSystem.recalcRank` refaz
  o nível depois da troca.
- **Quem a leva para o save ou para um recorde**: `CampaignManager.saveGameSaveData`; o cartão do save (`SaveFlowController`, dentro de
  `SaveDataManagerBehavior.lateUpdate`); os números do capítulo (`GameStateInGameChapterChange.setup`) e do fim (`GameStateEndingSetup.enter` em
  diante). Em volta dessas, vale a da pessoa.
- **A vida** é `HitPoint` (`DefaultHitPoint` = cheia, `CurrentHitPoint` = agora). A cheia de cada inimigo é sorteada numa faixa
  (`genHitPointMax`): os dois jogos podem ter números diferentes para o mesmo inimigo.
- **O save guarda a vida**: `CharacterManager.saveGameSaveData` monta cópias (`CharacterBackup`, com `MaxHP` e `HP`), e o inimigo de uma área que
  volta renasce com elas. O ModBridge corrige só as cópias.
- **Não se sabe** quem usa as marcas da história de cada dificuldade. Se algo só olhar para elas, no convidado vale a dele.

## 6. O que sobrou de rede dentro do jogo

O jogo tem mensagens de rede prontas que a campanha não usa (**lido**). Mostram quem os autores escolheram para decidir:

| Assunto | Como vai | Quem decide |
| --- | --- | --- |
| Peça do cenário | número da peça e valor da marca (`PayloadGmFlag`, `PayloadGmParam`) | quem mexeu |
| Uso de um lugar | dono, número e "feito" (`PayloadTriggerDone`) | quem mexeu |
| Escada | pedido, resposta, ocupar, soltar, posição (`GmLadderBase.Payload…`) | **um dono por escada**, que aceita ou recusa |
| História | pedido e resposta (`PayloadFlagOnRequest`, `PayloadFlagOnResult`) | **o host** |
| Cenas | carregou, pode tocar, toca, pula (`ClapperboardMediator`) | **todos prontos**, e então toca |
| Início de campanha | campanha, capítulo, área e papel de cada um (`CampaignJumper…`) | o host |

## 7. Pontos a sincronizar

"Situação" é a do nosso código em 02/01/2027 (caminhos dentro de `conectores/residentevil4remake/rust/dll/src/`). Outras frentes mexem nele: confira a linha.

| O quê | Função ou marca do jogo | Quem decide | Peça comum | Situação |
| --- | --- | --- | --- | --- |
| Lugar e movimento do amigo | camadas de movimento do corpo | cada um, o seu | `body`, `loan` | pronto: `coop/body.rs:275`, `coop/moves.rs:163` |
| Mãos e cabeça em VR | ossos do corpo | cada um | `mb-vr-hands`, `mb-coop-pose` | pronto: `coop/limbs.rs:185` |
| Arma na mão, tiro, som e clarão | `equipWeapon`, `onEquipChange` | quem segura | `body` | pronto: `coop/weapon.rs:364` e `:407` |
| Arma na mão do inimigo, acesa ou não | `isIgnitedWeapon`, `weaponIgnite`, `weaponExtinguishing` (verdadeiro = a mão principal) | quem move o inimigo | `held` | pronto: `coop/arms.rs`; só a família `Ch1c0` acende arma na mão |
| Tiro na dinamite na mão | `notifyWeaponDamage` (o tiro a chama); a casca pode acabar sem `onShellStart` | quem atirou | `thrown` (`burst`) | pronto: `coop/arms.rs` e `coop/shells.rs` |
| O que os inimigos arremessam | `ShellBase` e o gerador dela; o campo `OwnerShellGenerator` só é preenchido em `onShellStart` | quem move o inimigo | `thrown` | pronto: `coop/shells.rs`. A granada de uma pessoa não: a cópia derruba o jogo, porque `OwnerArms` fica vazio |
| Arremessos dos chefes | os geradores de `MAKERS`: Krauser (`1b7z0`: as duas granadas e a flecha explosiva), Krauser mutado (`1f7z0`), Saddler (`1f8z0`, `4fez0`), Pesanta (`4fa`), o brutamontes (`1c8z0`, três por pedido) e o ácido do parasita (`1e3z0`, com a poça) | quem move o inimigo | `thrown` | Krauser: cópias vistas voando no jogo em 02/01/2027, sem a luta. Os outros ficam desligados (`SEEN`) até serem vistos: o Brutamontes nasceu sem a arma, e o Krauser mutado derruba o jogo ao nascer fora da sala dele |
| O que voa e não vai: faca, agulha e as outras flechas do Krauser (`Ch1b7z0BulletShellGenerator` também), agulha do Saddler, `EmShellCh4fez0` | família `BulletShell`, a mesma dos tiros | quem move o inimigo | `thrown` | **falta**: nenhuma função nossa entra nessa família |
| Pedras do Gigante (`1f0z0`, `4f9z0`) | a pedra sai do cenário (`registerRockGimmick`), e o pedido solta até 21 | quem move o inimigo | `thrown` | **falta**: a cópia apareceria em dobro |
| Aldeão que o Gigante joga (`EmShellCh1f0z0ThrowGannard`) | é um inimigo de verdade voando | quem move o inimigo | `foe` | fica fora: ele já vai como inimigo, e a cópia o faria em dobro |
| `EmShellCh1d4z0`, do Regenerador | parece ser a casca do agarrão dele (suposto) | quem é agarrado | `Grab` | fica fora: é golpe, e não arremesso |
| Méndez (`1f5z1`), Salazar (`1f6z0`) e a outra Pesanta (`4fb`) | Méndez: preso à mão dele por quadro da animação. Salazar: larga item e peças. `4fb`: lê os parâmetros do chefe sem conferir | quem move o inimigo | `thrown` | **falta**: a cópia leria um campo vazio, ou largaria coisa a mais |
| Recarregar | ação `Reload` | quem recarrega | `body` | parcial: vai como movimento, sem conferir a munição na imagem |
| Inimigos: lugar, golpe, vida | `forceApplyAction`, vida | quem comanda o inimigo | `foe`, `Led`, `tempo`, `blend` | parcial: `coop/foes.rs:191`; a mistura dos movimentos está em outra frente |
| Alvo do inimigo | alvo atual | quem comanda | `chase` | pronto: `coop.rs:462` |
| Morte de inimigo | `Dead`, `onDead` | quem comanda | `foe` | pronto: `coop.rs:748` |
| O que cai do inimigo | `dropItem` (204 e 205) | cada um, o seu | nenhuma: é de propósito | pronto assim; avisar que os itens são diferentes |
| Susto do amigo | dano | quem leva | `body` | pronto: `coop/hurt.rs:61` |
| **Agarrão de inimigo** | `requestGrapple`; `GrappleTarget` e `TargetJacked` | quem é agarrado | `Grab` + `Engine::perform` | feito: `coop/grips.rs` |
| **Soltar-se do agarrão** | `requestReleaseGrapple` | quem é agarrado | `Grab` com fim | feito: `coop/grips.rs` |
| **Ajudar o amigo agarrado** | `onHitDamageFromGrappleSave` (179) | quem bate | nenhuma: o jogo solta quem apanha de outro | feito: `coop/rescue.rs`; o tiro foi visto pela pessoa, e a faca e o chute, com a amiga simulada |
| **Chute** | `FatalKick`, ainda sem a função que o liga | quem chuta | `Grab` | **falta** |
| Facada fatal e pelas costas | `forceApplyAction(KnifeKill_…)`, `StealthKill_A` | quem ataca | `Grab` | feito: `coop/grips.rs` |
| Aparar | `onHitActionSign` (106), `onParry` (192) | quem apara | `Deeds` | feito: `coop/foes.rs` |
| Porta comum | `requestOpenBase` (50), `OpenValue` | quem empurra | `Someone` (texto da porta) | pronto: `coop/things.rs:474` e `:495`; a mão do amigo na porta, falta |
| Porta aberta por inimigo | `OpenDoor`, `setKickOpen` | quem comanda o inimigo | `Progress` | feito: `coop/things.rs` |
| Portão, alavanca, enigma | marca da peça | quem fez | `Progress` | feito, menos as "ainda sem regra" da parte 4: `coop/things.rs` |
| Caixa, baú, armário | marca da peça | quem quebrou | `Progress` | pronto: `coop/things.rs:88` |
| **Escada** | `tryUse` (57), `onUseEnd` (54) | um dono por escada | `Engine::perform` + falta peça: "lugar ocupado" | feito: `coop/ladders.rs` |
| **Salto, degrau, janela** | `GmTerrainActBase.tryUse` (44) | quem salta | `Engine::perform` | **falta**: hoje só o movimento |
| Empurrar algo em dupla | `GmCoopMoveUp`, `GmDoubleInteract` | os dois prontos | falta peça: "esperar os dois" | **falta**, e ninguém trata |
| Veículo | `GmBoat`, `GmJetSki`, `GmRailCar` | quem conduz | `mb_coop::ride` | barco **feito** (`coop/boats.rs`), visto com a amiga simulada; os outros **faltam** |
| Elevador e tampa da fornalha | `requestFloor`, `setGmFlag` | o último que mexe | `Engine::switch` | feito: `coop/lifts.rs`; o elevador foi visto no jogo |
| Canhão, metralhadora fixa, catapulta | `GmCannon`, `GmGunTurret`, `GmCatapult` | quem usa | falta peça: "lugar ocupado" | feito: `coop/seats.rs`, um de cada vez; a catapulta conta quando é usada, pela marca |
| Armadilha de urso, laser, sensor | marca da peça | quem pisou | `Progress`, sem save | **falta**, e ninguém trata |
| Item-chave | marca do item, `isKeyItem` | quem pegou | `loot` | parcial: `coop/things.rs:542`; cuidado com o mesmo item em dois lugares |
| Tesouro, munição, erva | item no chão | cada um, o seu | nenhuma | pronto assim |
| Chefe vencido | tempo final do chefe | quem comanda | `Progress` | feito: `coop/story.rs`; só três têm o nome no aviso, e os outros saem como "um chefe" |
| Marcas da história | grupos do `ScenarioFlagManager` | o host | `Progress`, `Chapter` | em teste: `coop/story.rs:110` e `:566` |
| Voltar de capítulo | `requestToChangeGameState` | o host | `Chapter` | em teste: `coop/story.rs:607` |
| **Cenas da história** | `ClapperboardMediator` | todos prontos | falta peça: "todos carregaram" | feito: `coop/scenes.rs` e `coop/pull.rs`, que leva também quem está longe |
| Pausa, mapa e maleta abertos | `InventoryPause`, `MapPause` | cada um | falta peça: "está ocupado" | **falta** conferir que o jogo do outro não para |
| **Pedidos do mercador** | `QuestManager.updateQuest` | quem fez | `campaign` (marca) | feito: `coop/quests.rs` |
| Loja: o que abriu para vender | grupo `ShopItemUnlock` | feito vence | `Progress` | pronto: `coop/story.rs:110` |
| Dinheiro e melhorias | loja | cada um, o seu | nenhuma | pronto assim |
| Desafios e conquistas | `GameRecordManager` | cada um, o seu | nenhuma | pronto assim: não transmitir |
| Ashley: ordens e vida | ordens do companheiro | o host, com um dono por vez | `Ally` | parcial: `coop/ally.rs:75` e `:133` |
| **Ashley levada ou carregada** | `Kidnapped`, `KidnapStartMove`, `GrabAshley` | quem comanda o inimigo | `Ally` + `Grab` | feito: `coop/ally.rs`; só lido no código do jogo |
| Companheiro da história (Luis) | `IntelligentActionHash` | o host | `Ally` | feito pela mesma regra da Ashley (`coop/ally.rs`); não visto no jogo |
| Queda e volta | vida, último save | quem caiu | `fallen` | pronto: `coop/fallen.rs:185` |
| **Inimigos em volta de um amigo longe** | área ligada (`StageID`) | cada área, quem está nela | `Rules::around` | feito: `coop/area.rs` mantém a área do amigo |
| Salvar | `saveGameSaveData` | cada um, o seu | `campaign` | parcial: gravar as marcas da sala antes |

## O que foi provado

| Prova | Resultado |
| --- | --- |
| Pedir um agarrão pela função do jogo | Prendeu os dois corpos, com dano. Dois tipos |
| Pedir a facada fatal pela ação do inimigo | O jogador entrou junto no movimento, e o aldeão morreu |
| Pedir a escada | O jogador subiu, em três escadas |
| Quebrar uma caixa com o botão | `BoxBreak`, e depois a marca ligou |
| Matar um aldeão | Ordem das chamadas e itens que caem |
| Aldeão abrir uma porta | `OpenDoor`, `requestOpenBase`, `setKickOpen` |
| Andar por três áreas da vila | Os inimigos nascem e somem com a área |
| Salvar | História e pedidos são gravados no mesmo quadro |

### O que ainda não foi provado

- **Agarrão com o corpo do amigo** em dois jogos de verdade: só foi visto com a amiga simulada.
- **Agarrão que começa sozinho:** em 28 s perto de um aldeão, com o jogador invencível, ele só bateu. `onHitGrapple` e o juiz (`onAcceptGrapple`) não foram vistos. O pedido direto não passou
  por eles.
- **Chute:** não apareceu com o botão nem com o pedido.
- **Porta pelo jogador, salto, janela e troca de arma pelo botão:** não consegui no roteiro.
- **Item até o fim:** a tela abriu; não li a marca depois de fechá-la.
- **Os nomes dos chefes** marcados como "suposto".
- **Escada que um inimigo deixou presa** (`coop/ladders.rs`): só foi visto que a marca a fecha e a abre; falta um inimigo de verdade preso nela.
- **Inimigo que escolhe quem atacar por pontos:** visto só com a amiga simulada. O cerco, em que todos são conhecidos, só em teste automático.
- **Botões com uma alavanca ou fresta prendendo o corpo, em VR**: só lidos e testados fora do jogo.
- **Arpão em VR:** a vista fica parada com ele erguido (visto no jogo); falta acertar o Del Lago de verdade, e ver a moto aquática.
- **Lanterna da Ashley em VR** (fechar a mão a ergue, LT; o gatilho direito chega ao jogo): só lido. A personagem jogável é a `ch0_a1z0`, no meio do capítulo 9, e `requestSwitchPlayer` não leva a ela.
- Quase tudo foi visto **em monitor**. Em VR, só o barco, o enigma da igreja e o vagonete (vista sentada nos dois olhos, 60 s equilibrado pelo analógico do headset, gatilho esquerdo ergue e o direito atira).
