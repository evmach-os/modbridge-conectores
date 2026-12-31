Scriptname MB_SlotAlias extends ReferenceAlias
{Vagas de controle da MB_ControlQuest (alias 1 Companion e 2-9 Npc1-Npc8). Avisa o plugin quando o jogo toma o
controle do ator: cena (pacote de cena começou) e sangramento. O diálogo é visto pelo MB_ControlQuest (menu).
Sem laço de OnUpdate: o único OnUpdate é a espera do fim do sangramento, que para assim que o ator levanta.}

bool inScene = false
bool downed = false

Event OnPackageStart(Package akNewPackage)
	CheckScene()
EndEvent

Event OnPackageChange(Package akOldPackage)
	CheckScene()
EndEvent

Event OnPackageEnd(Package akOldPackage)
	CheckScene()
EndEvent

Function CheckScene()
	Actor a = GetActorReference()
	If !a
		return
	EndIf
	bool now = a.GetCurrentScene() != None
	If now != inScene
		inScene = now
		MB_Native.ControlChanged(a, now, "scene")
	EndIf
EndFunction

Event OnEnterBleedout()
	Actor a = GetActorReference()
	If a && !downed
		downed = true
		MB_Native.ControlChanged(a, true, "downed")
		RegisterForSingleUpdate(1.0)
	EndIf
EndEvent

; Só roda enquanto o ator sangra: confere a cada segundo se ele levantou.
Event OnUpdate()
	Actor a = GetActorReference()
	If !downed
		return
	EndIf
	If a && a.IsBleedingOut() && !a.IsDead()
		RegisterForSingleUpdate(1.0)
		return
	EndIf
	downed = false
	If a && !a.IsDead()
		MB_Native.ControlChanged(a, false, "downed")
	EndIf
EndEvent
