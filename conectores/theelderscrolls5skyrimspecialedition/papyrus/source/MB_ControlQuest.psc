Scriptname MB_ControlQuest extends Quest
{Quest de controle do ModBridge (MB_ControlQuest, ModBridge.esp|0x801). Recebe as ordens do plugin pelo ModEvent
"MB_Order" (strArg = verbo, numArg = id da ordem), lê os argumentos com MB_Native.Arg* e responde com
MB_Native.OrderDone (sempre, uma vez por ordem). Sem laço de OnUpdate. Desenho: games/skyrim/README.md.

Vagas: alias 1 = Companion (a companheira, MB_Companion), aliases 2-9 = Npc1-Npc8. Cada vaga tem os pacotes
MB_PkgFollow / MB_PkgWait / MB_PkgSandbox; o rank do ator em MB_OrderFaction escolhe qual vale. A vaga da companheira
tem também MB_PkgTravel / MB_PkgTravelRun (ranks 4/5), com destino no alias 10 (CompanionDest): ir até um ponto ou
objeto (GoTo) é o pacote de viagem do jogo, que passa por portas e anda longe.}

Spell Property MB_Power Auto
Faction Property MB_OrderFaction Auto
ActorBase Property MB_Companion Auto

; Ranks em MB_OrderFaction (condição dos pacotes no ModBridge.esp).
int Property RankNone = 0 AutoReadOnly
int Property RankFollow = 1 AutoReadOnly
int Property RankWait = 2 AutoReadOnly
int Property RankSandbox = 3 AutoReadOnly
int Property RankTravel = 4 AutoReadOnly
int Property RankTravelRun = 5 AutoReadOnly

int Property CompanionAlias = 1 AutoReadOnly
int Property FirstNpcAlias = 2 AutoReadOnly
int Property LastNpcAlias = 9 AutoReadOnly
int Property CompanionDestAlias = 10 AutoReadOnly   ; destino do MB_PkgTravel/MB_PkgTravelRun (só a vaga 1)

; Última ordem aplicada em cada vaga (índice = id do alias). Uma ordem latente (move_to, interact, wait com marcador)
; só aplica o resultado se ainda for a última da vaga; senão responde "interrupted".
int[] slotOrder

; Atores das vagas que estão em diálogo com o jogador (liberados pelo menu de diálogo).
bool[] inDialogue

; ------------------------------------------------------------------------------------------------------------------
; Registro (OnInit e, a cada save carregado, MB_PlayerAlias.OnPlayerLoadGame)
; ------------------------------------------------------------------------------------------------------------------

Event OnInit()
	Register()
EndEvent

Function Register()
	If !slotOrder
		slotOrder = new int[10]
		inDialogue = new bool[10]
	EndIf
	; Os registros de ModEvent não ficam no save: refeitos a cada carregamento.
	RegisterForModEvent("MB_Order", "OnMBOrder")
	RegisterForMenu("Dialogue Menu")
	Actor player = Game.GetPlayer()
	If !player.HasSpell(MB_Power)
		player.AddSpell(MB_Power, false)
	EndIf
EndFunction

; ------------------------------------------------------------------------------------------------------------------
; Ordens
; ------------------------------------------------------------------------------------------------------------------

Event OnMBOrder(string eventName, string verb, float numArg, Form sender)
	int order = numArg as int
	If !MB_Native.IsEnabled()
		MB_Native.OrderDone(order, false, "disabled", "", "")
		return
	EndIf
	If verb == "release_all"
		ReleaseAll()
		MB_Native.OrderDone(order, true, "", "", "")
		return
	EndIf
	If verb == "open_state"
		DoOpenState(order)
		return
	EndIf

	Actor who = MB_Native.ArgActor(order, 0)
	If !who
		MB_Native.OrderDone(order, false, "not_found", "", "")
		return
	EndIf

	If verb == "follow"
		DoFollow(order, who)
	ElseIf verb == "wait"
		DoWait(order, who)
	ElseIf verb == "move_to"
		DoMoveTo(order, who)
	ElseIf verb == "attack"
		DoAttack(order, who)
	ElseIf verb == "stop"
		DoStop(order, who)
	ElseIf verb == "interact"
		DoInteract(order, who)
	ElseIf verb == "use_ability"
		DoUseAbility(order, who)
	ElseIf verb == "look_at"
		DoLookAt(order, who)
	ElseIf verb == "animation"
		DoAnimation(order, who)
	ElseIf verb == "swap_base"
		DoSwapBase(order, who)
	Else
		MB_Native.OrderDone(order, false, "unknown_verb", "", "")
	EndIf
EndEvent

; follow: ator, alvo (ref), distância mínima, distância máxima (unidades).
; Seguir o jogador usa o pacote MB_PkgFollow (passa por portas com ele); outro ator usa KeepOffsetFromActor.
Function DoFollow(int order, Actor who)
	ObjectReference target = MB_Native.ArgRef(order, 1)
	float minDist = MB_Native.ArgFloat(order, 2)
	float maxDist = MB_Native.ArgFloat(order, 3)
	Actor targetActor = target as Actor
	If !targetActor
		MB_Native.OrderDone(order, false, "no_target", "", "")
		return
	EndIf
	int slot = TakeSlot(who, order)
	If slot < 0
		MB_Native.OrderDone(order, false, "no_slot", "", "")
		return
	EndIf
	who.ClearKeepOffsetFromActor()
	If targetActor == Game.GetPlayer()
		SetRank(who, RankFollow)
	Else
		; TODO(fase-8, skyrim): pacote de seguir com alvo por vaga (alias de alvo) para passar por portas com NPCs.
		SetRank(who, RankNone)
		If minDist <= 0.0
			minDist = 128.0
		EndIf
		If maxDist < minDist
			maxDist = minDist * 2.0
		EndIf
		who.KeepOffsetFromActor(targetActor, 0.0, -minDist, 0.0, afCatchUpRadius = maxDist, afFollowRadius = minDist)
	EndIf
	who.EvaluatePackage()
	MB_Native.OrderDone(order, true, "", "", "follow")
EndFunction

; wait: ator, sandbox (bool), raio (unidades), marcador (ref, opcional: anda até ele antes)[, posicionar (bool), x, y, z].
; Responde logo (o contrato diz resposta imediata); o caminho até o marcador segue depois.
Function DoWait(int order, Actor who)
	bool sandbox = MB_Native.ArgBool(order, 1)
	ObjectReference marker = MB_Native.ArgRef(order, 3)
	int slot = TakeSlot(who, order)
	If slot < 0
		MB_Native.OrderDone(order, false, "no_slot", "", "")
		return
	EndIf
	; TODO(fase-8, skyrim): raio do sandbox vem fixo do MB_PkgSandbox (512 unidades); variar exige pacotes por faixa.
	string mode = "stay"
	int rank = RankWait
	If sandbox
		mode = "sandbox"
		rank = RankSandbox
	EndIf
	who.ClearKeepOffsetFromActor()
	PlaceMarker(order, marker, who, 4)
	MB_Native.OrderDone(order, true, "", "", mode)
	If marker && who.GetDistance(marker) > 96.0
		; Anda até o marcador pelo mesmo GoTo do move_to (pacote de viagem); outra ordem no caminho encerra.
		If GoTo(order, who, marker, false, 96.0, 120.0) == "interrupted"
			return
		EndIf
	EndIf
	SetRank(who, rank)
	who.EvaluatePackage()
EndFunction

; Posiciona o marcador de destino quando a ordem traz a posição (args first = true, first+1..first+3 = x, y, z).
Function PlaceMarker(int order, ObjectReference marker, Actor who, int first)
	If marker && MB_Native.ArgBool(order, first)
		PlaceAt(marker, who, MB_Native.ArgFloat(order, first + 1), MB_Native.ArgFloat(order, first + 2), MB_Native.ArgFloat(order, first + 3))
	EndIf
EndFunction

; Leva o marcador a (x, y, z) no espaço/célula de anchor. MoveTo com deslocamento (não SetPosition): o MoveTo põe a
; referência na célula certa do espaço de mundo. Conferido em jogo: só mudar as coordenadas não tirava o marcador de
; Whiterun, e com SetPosition um destino além da borda da célula (~58 m) ficava na célula antiga: o pacote de viagem
; não achava caminho e ela nem saía do lugar (stuck).
Function PlaceAt(ObjectReference marker, ObjectReference anchor, float x, float y, float z)
	marker.MoveTo(anchor, x - anchor.GetPositionX(), y - anchor.GetPositionY(), z - anchor.GetPositionZ(), false)
EndFunction

; move_to: ator, destino (ref: o marcador da vaga ou um objeto), correr (bool), chegada (unidades), prazo (s)
; [, posicionar (bool), âncora (ref), x, y, z]. Latente; no fim fica parada (rank de espera) onde chegou.
; Com "posicionar", o marcador vai para a célula/espaço da âncora (MoveTo) e depois para x, y, z: a âncora é ela, ou
; o jogador quando ela está em outra célula (o destino em coordenadas é do mundo do jogador; o pacote passa a porta).
Function DoMoveTo(int order, Actor who)
	ObjectReference dest = MB_Native.ArgRef(order, 1)
	If !dest
		MB_Native.OrderDone(order, false, "not_found", "", "")
		return
	EndIf
	If MB_Native.ArgBool(order, 5)
		ObjectReference anchor = MB_Native.ArgRef(order, 6)
		If !anchor
			anchor = who
		EndIf
		PlaceAt(dest, anchor, MB_Native.ArgFloat(order, 7), MB_Native.ArgFloat(order, 8), MB_Native.ArgFloat(order, 9))
		; Destino em outro lugar e ela numa célula que não está carregada (o jogador saiu por uma porta e ela ficou):
		; ali a IA dela não anda (o pacote de viagem nem é escolhido; conferido em jogo: pacote de espera, distância
		; indefinida, stuck). Como os seguidores do jogo, ela passa a porta junto: aparece ao lado do jogador (a âncora,
		; quando o destino é em outro lugar) e anda dali até o destino.
		If anchor != who && !who.Is3DLoaded() && anchor.Is3DLoaded()
			MB_Native.Log("move_to " + order + ": ela fora das celulas carregadas; passa para o lado de " + anchor)
			who.MoveTo(anchor, -64.0 * Math.Sin(anchor.GetAngleZ()), -64.0 * Math.Cos(anchor.GetAngleZ()), 0.0, true)
		EndIf
	EndIf
	string why = GoTo(order, who, dest, MB_Native.ArgBool(order, 2), MB_Native.ArgFloat(order, 3), MB_Native.ArgFloat(order, 4))
	If why == ""
		MB_Native.OrderDone(order, true, "", "", "arrived")
	Else
		MB_Native.OrderDone(order, false, why, "", "")
	EndIf
EndFunction

; Vai até dest pelo pacote de viagem (vaga da companheira) ou pelo PathToReference (vagas de NPC). Devolve "" ao
; chegar (a até "arrive" unidades, na mesma célula ou no mesmo espaço de mundo) ou o motivo: interrupted (outra ordem
; na vaga), stuck (sem progresso: 4 s → reavalia o pacote; 10 s → desiste), timeout (prazo em segundos, sem contar o
; tempo em combate), no_slot.
; No fim (chegou ou não) ela fica parada onde está (rank de espera), se a ordem ainda é a última da vaga.
string Function GoTo(int order, Actor who, ObjectReference dest, bool run, float arrive, float timeout)
	int slot = TakeSlot(who, order)
	If slot < 0
		return "no_slot"
	EndIf
	If arrive < 64.0
		arrive = 128.0
	EndIf
	If timeout <= 0.0
		timeout = 60.0
	EndIf
	who.ClearKeepOffsetFromActor()
	If Arrived(who, dest, arrive)
		SetRank(who, RankWait)
		who.EvaluatePackage()
		return ""
	EndIf
	ReferenceAlias destAlias = None
	If slot == CompanionAlias
		destAlias = GetAlias(CompanionDestAlias) as ReferenceAlias
	EndIf
	int travelRank = RankTravel
	If run
		travelRank = RankTravelRun
	EndIf
	If destAlias
		destAlias.ForceRefTo(dest)
		SetRank(who, travelRank)
		; O rank muda a condição do pacote; EvaluatePackage escolhe o de viagem já (sem esperar a próxima avaliação).
		; Corrida com a ordem anterior: ela confere slotOrder antes de mexer no rank, mas a chamada a outro objeto
		; (SetFactionRank) pode intercalar threads entre a conferência e a escrita. Por isso o laço abaixo reafirma o rank
		; e o alias enquanto a ordem for a última da vaga.
		who.EvaluatePackage()
	Else
		SetRank(who, RankNone)
		who.EvaluatePackage()
	EndIf
	float start = Utility.GetCurrentRealTime()
	float lastProgress = start
	float best = who.GetDistance(dest)
	float px = who.GetPositionX()
	float py = who.GetPositionY()
	float pz = who.GetPositionZ()
	Cell lastCell = who.GetParentCell()
	bool nudged = false
	float nextLog = start
	float prevTick = start
	MB_Native.Log("GoTo " + order + ": rank " + who.GetFactionRank(MB_OrderFaction) + " pacote " + who.GetCurrentPackage() + " destino " + dest + " dist " + best + " alias " + (destAlias != None))
	string why = ""
	While why == "" && !Arrived(who, dest, arrive)
		If destAlias
			Utility.Wait(0.5)
		Else
			; Vaga de NPC (sem pacote de viagem): PathToReference em pedaços.
			who.PathToReference(dest, 0.5 + (run as float) * 0.5)
			Utility.Wait(0.2)
		EndIf
		float now = Utility.GetCurrentRealTime()
		; Em combate o jogo manda nela (a luta tira ela do caminho): o prazo e o "sem progresso" só correm fora da luta.
		If who.IsInCombat()
			start += now - prevTick
			lastProgress = now
		EndIf
		prevTick = now
		If now >= nextLog
			nextLog = now + 2.0
			MB_Native.Log("GoTo " + order + ": " + (now - start) as int + " s dist " + who.GetDistance(dest) as int + " pacote " + who.GetCurrentPackage() + " rank " + who.GetFactionRank(MB_OrderFaction))
		EndIf
		If slotOrder[slot] != order
			why = "interrupted"
		ElseIf now - start > timeout
			why = "timeout"
		Else
			If destAlias && (who.GetFactionRank(MB_OrderFaction) != travelRank || destAlias.GetReference() != dest)
				SetRank(who, travelRank)
				destAlias.ForceRefTo(dest)
				who.EvaluatePackage()
			EndIf
			float d = who.GetDistance(dest)
			Cell c = who.GetParentCell()
			float mx = who.GetPositionX() - px
			float my = who.GetPositionY() - py
			float mz = who.GetPositionZ() - pz
			; Progresso: chegou mais perto, mudou de célula (passou uma porta) ou andou 1 m desde o último progresso
			; (a caminho de uma porta a distância até um destino em outra célula não serve de medida).
			If c != lastCell || d < best - 48.0 || mx * mx + my * my + mz * mz > 4096.0
				lastCell = c
				best = d
				px = who.GetPositionX()
				py = who.GetPositionY()
				pz = who.GetPositionZ()
				lastProgress = now
				nudged = false
			ElseIf now - lastProgress > 10.0
				why = "stuck"
			ElseIf now - lastProgress > 4.0 && !nudged
				nudged = true
				who.EvaluatePackage()
			EndIf
		EndIf
	EndWhile
	If destAlias && slotOrder[slot] == order
		destAlias.Clear()
	EndIf
	If slotOrder[slot] == order
		SetRank(who, RankWait)
		who.EvaluatePackage()
	EndIf
	return why
EndFunction

; Chegou: perto do destino e no mesmo lugar (mesma célula interior, ou os dois no mesmo espaço de mundo).
bool Function Arrived(Actor who, ObjectReference dest, float arrive)
	Cell a = who.GetParentCell()
	Cell b = dest.GetParentCell()
	If a != b && (a.IsInterior() || b.IsInterior())
		return false
	EndIf
	return who.GetDistance(dest) <= arrive
EndFunction

; attack: ator, alvo (ator).
Function DoAttack(int order, Actor who)
	Actor target = MB_Native.ArgActor(order, 1)
	If !target || target.IsDead()
		MB_Native.OrderDone(order, false, "no_target", "", "")
		return
	EndIf
	who.StartCombat(target)
	MB_Native.OrderDone(order, true, "", "", "attacking")
EndFunction

; stop: larga a ação atual. A companheira fica onde está (pacote de espera, mesma semântica do Minecraft);
; um NPC das vagas volta à IA dele (sai da vaga).
Function DoStop(int order, Actor who)
	who.ClearKeepOffsetFromActor()
	who.StopCombat()
	int slot = FindSlot(who)
	If slot == CompanionAlias
		slotOrder[slot] = order
		SetRank(who, RankWait)
	ElseIf slot >= 0
		ReleaseSlot(slot)
	EndIf
	who.EvaluatePackage()
	MB_Native.OrderDone(order, true, "", "", "stopped")
EndFunction

; interact: ator, alvo (ref), prazo (s). Anda até o alvo (GoTo) e ativa. Fim com kind/state (docs/CONTRACTS.md §22.2).
Function DoInteract(int order, Actor who)
	ObjectReference target = MB_Native.ArgRef(order, 1)
	If !target
		MB_Native.OrderDone(order, false, "not_found", "", "")
		return
	EndIf
	string kind = KindOf(target)
	If target.IsLocked()
		MB_Native.OrderDone(order, false, "locked", kind, "")
		return
	EndIf
	int slot = TakeSlot(who, order)
	If slot < 0
		MB_Native.OrderDone(order, false, "no_slot", "", "")
		return
	EndIf
	string why = GoTo(order, who, target, false, 160.0, MB_Native.ArgFloat(order, 2))
	If why != ""
		MB_Native.OrderDone(order, false, why, kind, "")
		return
	EndIf
	target.Activate(who)
	MB_Native.OrderDone(order, true, "", kind, StateOf(target))
EndFunction

; use_ability: ator, forma (Spell, Shout ou Potion), alvo (ref, opcional: vazio = ela mesma ou o alvo de combate).
Function DoUseAbility(int order, Actor who)
	Form ability = MB_Native.ArgForm(order, 1)
	ObjectReference target = MB_Native.ArgRef(order, 2)
	If !target
		target = who.GetCombatTarget()
	EndIf
	Spell sp = ability as Spell
	Shout sh = ability as Shout
	Potion drink = ability as Potion
	If sh
		; Grito: conjura o feitiço da primeira palavra (SKSE Shout.GetNthSpell).
		sp = sh.GetNthSpell(0)
	EndIf
	If sp
		If !target
			target = who
		EndIf
		int cost = sp.GetEffectiveMagickaCost(who)
		If !sh && cost > 0
			If who.GetActorValue("Magicka") < cost
				MB_Native.OrderDone(order, false, "no_magicka", "", "")
				return
			EndIf
			who.DamageActorValue("Magicka", cost)
		EndIf
		sp.Cast(who, target)
		MB_Native.OrderDone(order, true, "", "", "")
	ElseIf drink
		If who.GetItemCount(drink) < 1
			MB_Native.OrderDone(order, false, "unknown_ability", "", "")
			return
		EndIf
		; Equipar uma poção num ator faz ele beber.
		who.EquipItem(drink, false, true)
		MB_Native.OrderDone(order, true, "", "", "")
	Else
		MB_Native.OrderDone(order, false, "unknown_ability", "", "")
	EndIf
EndFunction

; look_at: ator, alvo (ref; vazio = para de olhar).
Function DoLookAt(int order, Actor who)
	ObjectReference target = MB_Native.ArgRef(order, 1)
	If target
		who.SetLookAt(target, false)
	Else
		who.ClearLookAt()
	EndIf
	MB_Native.OrderDone(order, true, "", "", "")
EndFunction

; animation: ator, evento do grafo de animação (string).
Function DoAnimation(int order, Actor who)
	string animEvent = MB_Native.ArgString(order, 1)
	If animEvent == ""
		MB_Native.OrderDone(order, false, "invalid_argument", "", "")
		return
	EndIf
	Debug.SendAnimationEvent(who, animEvent)
	MB_Native.OrderDone(order, true, "", "", "")
EndFunction

; ------------------------------------------------------------------------------------------------------------------
; Desligar (release_all e o poder menor)
; ------------------------------------------------------------------------------------------------------------------

; Solta todas as vagas: tira dos aliases, da facção de ordens, do deslocamento e do olhar. A companheira volta a ser
; a seguidora vanilla (ou fica parada onde está, se não foi recrutada).
Function ReleaseAll()
	int i = CompanionAlias
	While i <= LastNpcAlias
		ReleaseSlot(i)
		i += 1
	EndWhile
EndFunction

; Só a vaga da companheira (o "dispensar" do poder; o plugin faz o resto).
Function ReleaseCompanion()
	ReleaseSlot(CompanionAlias)
EndFunction

; ------------------------------------------------------------------------------------------------------------------
; Controle liberado pelo jogo: diálogo (menu de diálogo do SKSE). Cena e sangramento: MB_SlotAlias.
; ------------------------------------------------------------------------------------------------------------------

Event OnMenuOpen(string menuName)
	If menuName != "Dialogue Menu"
		return
	EndIf
	int i = CompanionAlias
	While i <= LastNpcAlias
		Actor a = SlotActor(i)
		If a && !inDialogue[i] && a.IsInDialogueWithPlayer()
			inDialogue[i] = true
			MB_Native.ControlChanged(a, true, "dialogue")
		EndIf
		i += 1
	EndWhile
EndEvent

Event OnMenuClose(string menuName)
	If menuName != "Dialogue Menu"
		return
	EndIf
	int i = CompanionAlias
	While i <= LastNpcAlias
		If inDialogue[i]
			inDialogue[i] = false
			Actor a = SlotActor(i)
			If a
				MB_Native.ControlChanged(a, false, "dialogue")
			EndIf
		EndIf
		i += 1
	EndWhile
EndEvent

; ------------------------------------------------------------------------------------------------------------------
; Vagas
; ------------------------------------------------------------------------------------------------------------------

Actor Function SlotActor(int slot)
	return (GetAlias(slot) as ReferenceAlias).GetActorReference()
EndFunction

; Vaga onde o ator já está, ou -1.
int Function FindSlot(Actor who)
	int i = CompanionAlias
	While i <= LastNpcAlias
		If SlotActor(i) == who
			return i
		EndIf
		i += 1
	EndWhile
	return -1
EndFunction

; Põe o ator numa vaga (a companheira sempre na 1; NPCs na primeira livre de 2-9) e marca a ordem. -1 = sem vaga.
int Function TakeSlot(Actor who, int order)
	int slot = FindSlot(who)
	If slot < 0
		If IsCompanion(who)
			slot = CompanionAlias
		Else
			int i = FirstNpcAlias
			While i <= LastNpcAlias && slot < 0
				If !SlotActor(i)
					slot = i
				EndIf
				i += 1
			EndWhile
		EndIf
		If slot < 0
			return -1
		EndIf
		(GetAlias(slot) as ReferenceAlias).ForceRefTo(who)
	EndIf
	slotOrder[slot] = order
	return slot
EndFunction

; A companheira: base MB_Companion (0x800) ou a de esqueleto masculino (ModBridge.esp|0x830, avatar masculino).
bool Function IsCompanion(Actor who)
	ActorBase b = who.GetActorBase()
	return b == MB_Companion || b == Game.GetFormFromFile(0x830, "ModBridge.esp")
EndFunction

; swap_base: antiga, nova. Troca de base (avatar de outro esqueleto; o plugin cria a nova, passa o inventário e apaga
; a antiga): a nova herda a vaga com o rank da ordem, o "seguidor do jogador" (teammate e CurrentFollowerFaction) e o
; alias do seguidor vanilla (DialogueFollower), se a antiga estava nele.
Function DoSwapBase(int order, Actor old)
	Actor nova = MB_Native.ArgActor(order, 1)
	If !nova
		MB_Native.OrderDone(order, false, "not_found", "", "")
		return
	EndIf
	int rank = old.GetFactionRank(MB_OrderFaction)
	int slot = FindSlot(old)
	Faction follower = Game.GetFormFromFile(0x05C84E, "Skyrim.esm") as Faction
	int followerRank = old.GetFactionRank(follower)
	bool teammate = old.IsPlayerTeammate()
	Quest dialogueFollower = Game.GetFormFromFile(0x0750BA, "Skyrim.esm") as Quest
	ReferenceAlias vanillaAlias = None
	If dialogueFollower
		vanillaAlias = dialogueFollower.GetAlias(0) as ReferenceAlias
		If vanillaAlias && vanillaAlias.GetActorReference() != old
			vanillaAlias = None
		EndIf
	EndIf
	If slot >= 0
		ReleaseSlot(slot)
		slot = TakeSlot(nova, order)
		If rank > 0
			SetRank(nova, rank)
		EndIf
	EndIf
	If followerRank >= 0
		nova.SetFactionRank(follower, followerRank)
	EndIf
	If teammate
		nova.SetPlayerTeammate(true)
	EndIf
	If vanillaAlias
		vanillaAlias.ForceRefTo(nova)
	EndIf
	nova.EvaluatePackage()
	MB_Native.OrderDone(order, true, "", "", "swapped")
EndFunction

Function ReleaseSlot(int slot)
	ReferenceAlias ra = GetAlias(slot) as ReferenceAlias
	Actor a = ra.GetActorReference()
	slotOrder[slot] = 0
	inDialogue[slot] = false
	If a
		a.ClearKeepOffsetFromActor()
		a.ClearLookAt()
		a.RemoveFromFaction(MB_OrderFaction)
		ra.Clear()
		a.EvaluatePackage()
	EndIf
EndFunction

Function SetRank(Actor who, int rank)
	If rank == RankNone
		who.RemoveFromFaction(MB_OrderFaction)
	Else
		who.SetFactionRank(MB_OrderFaction, rank)
	EndIf
EndFunction

; Volta ao rank de antes de uma ordem curta (interact); GetFactionRank devolve -1/-2 fora da facção.
Function RestoreRank(Actor who, int previous)
	If previous > 0
		SetRank(who, previous)
	Else
		SetRank(who, RankWait)
	EndIf
	who.EvaluatePackage()
EndFunction

; Tipo do alvo de interact (docs/CONTRACTS.md §22.2).
string Function KindOf(ObjectReference target)
	Form base = target.GetBaseObject()
	Actor a = target as Actor
	If a
		If a.IsDead()
			return "corpse"
		EndIf
		return "npc"
	ElseIf base as Door
		return "door"
	ElseIf base as Container
		return "container"
	EndIf
	; TODO(fase-8, skyrim): distinguir alavanca/botão (ativadores) pelas palavras-chave ou pelo modelo.
	return "other"
EndFunction

; open_state: quantidade (float), refs. Responde em targetState os GetOpenState em dígitos separados por vírgula
; (0 sem estado, 1 aberto, 2 abrindo, 3 fechado, 4 fechando; vazio = ref sumiu). Sem ator, sem vaga, não latente.
Function DoOpenState(int order)
	int n = MB_Native.ArgFloat(order, 0) as int
	string out = ""
	int i = 0
	While i < n
		ObjectReference r = MB_Native.ArgRef(order, i + 1)
		If i > 0
			out += ","
		EndIf
		If r
			out += r.GetOpenState()
		EndIf
		i += 1
	EndWhile
	MB_Native.OrderDone(order, true, "", "", out)
EndFunction

string Function StateOf(ObjectReference target)
	int openState = target.GetOpenState()
	If openState == 1 || openState == 2
		return "open"
	ElseIf openState == 3 || openState == 4
		return "closed"
	EndIf
	return ""
EndFunction
