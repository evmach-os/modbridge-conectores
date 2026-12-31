Scriptname MB_PowerEffect extends ActiveMagicEffect
{Efeito do poder menor "ModBridge" (MB_PowerEffect, ModBridge.esp|0x803): abre a caixa MB_PowerMenu e avisa o
plugin da escolha. "Desligar" e "Dispensar" também soltam as vagas aqui mesmo, para funcionar sem o plugin (R11).}

Message Property MB_PowerMenu Auto
Quest Property ControlQuest Auto

Event OnEffectStart(Actor akTarget, Actor akCaster)
	; 0 ligar, 1 desligar, 2 dispensar a companheira, 3 cancelar.
	int choice = MB_PowerMenu.Show()
	MB_ControlQuest control = ControlQuest as MB_ControlQuest
	If choice == 1 && control
		control.ReleaseAll()
	ElseIf choice == 2 && control
		control.ReleaseCompanion()
	EndIf
	If choice >= 0 && choice <= 2
		MB_Native.PowerMenu(choice)
	EndIf
EndEvent
