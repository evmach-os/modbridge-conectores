// Serialization.h — co-save do SKSE (tipo 'MBRG'): GUID do personagem (WorldState.save_id), nome e avatar da companheira,
// locais já visitados (location.changed.discovered) e missões já vistas (quest.updated state "started").
// O save do jogo não guarda nada do ModBridge; sem o plugin, o .skse é ignorado.
#pragma once

#include "Common.h"

namespace mb::serial {

void Register(SKSESerializationInterface* intf, PluginHandle handle);

// GUID do personagem; cria um se o save não tinha (novo jogo ou save anterior ao mod).
const std::string& CharacterGuid();
void NewCharacter();  // kMessage_NewGame

std::string CompanionName();
void SetCompanionName(const std::string& name);

std::string CompanionAvatar();   // nome do avatar (companion.appearance); vazio = o padrão
void SetCompanionAvatar(const std::string& avatar);

bool NoteLocationVisited(UInt32 formId);  // true se é a primeira vez
bool NoteQuestSeen(UInt32 formId);        // true se já tinha sido vista

}  // namespace mb::serial
