Scriptname MB_PlayerAlias extends ReferenceAlias
{Alias 0 (Player) da MB_ControlQuest. A cada save carregado refaz os registros do MB_ControlQuest (o ModEvent
"MB_Order" e o menu de diálogo), que não ficam gravados no save.}

Event OnPlayerLoadGame()
	(GetOwningQuest() as MB_ControlQuest).Register()
EndEvent
