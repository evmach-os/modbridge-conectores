// Events.h — eventos do jogo (BSTEventSink nas fontes de eventos de script do jogo + abrir/fechar menus) traduzidos
// para os eventos do contrato: entity.died, entity.damaged, entity.target_changed, entity.goal_changed,
// dialogue.line, quest.updated, location.changed (§5, §22.4) e os insumos da companheira.
//
// As fontes ficam na "lista de despachantes" do jogo (GetEventDispatcherList, endereço do SKSE). A ordem dos membros
// (0x58 bytes cada) é a do ScriptEventSourceHolder do jogo e bate com a declaração do SKSE (GameEvents.h).
// Os sinks só copiam ids (podem vir de outra thread); a tradução roda no pump, na thread principal.
#pragma once

#include "Common.h"

namespace mb::events {

void Register();             // kMessage_DataLoaded
void Drain(int64_t nowMs);   // pump
void Reset();                // troca de mundo

}  // namespace mb::events

namespace mb::companion {
// Insumos da regra de controle e dos eventos da companheira (Companion.cpp).
void OnBleedout(UInt32 actor);
void OnActivate(UInt32 object, UInt32 actor);
void OnMenu(const std::string& menu, bool opening);
void OnDeath(UInt32 actor);
}  // namespace mb::companion
