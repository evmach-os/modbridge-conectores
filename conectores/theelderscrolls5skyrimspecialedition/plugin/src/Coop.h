// Coop.h — primitivas do co-op entre computadores (Command.coop e poses; CONTRACTS §26). O jogo não conhece sala, dono nem
// regra: manda poses, move bonecos, impõe vida, segura loot e avisa. Quem decide é o host (ModBridge.Coop).
//
// "Sala aberta" aqui = chegou alguma ação de coop desde o último reset. Fora dela nada roda por quadro, os eventos não saem
// e as funções do jogo não estão desviadas. Tudo na thread principal, salvo os Note* e BeforeSave.
#pragma once

#include "Common.h"

namespace mb {
class Runtime;
}

namespace mb::coop {

void Register(Runtime& rt);
bool Resolve();                              // DataLoaded: confere o que esta versão do jogo oferece
json Capabilities(bool includeUnverified);   // coop.pose, coop.puppet, coop.combat
void Update(int64_t nowMs);                  // uma vez por frame, com mundo ou não

bool Active();                               // sala aberta
// Reset, queda do bridge, outro save. worldGone = as referências deste mundo já não valem.
void Release(const char* why, bool worldGone = false);
void OnWorldOpened();                        // apaga sobra de boneco num save antigo

// Save com a sala aberta: solta o que prendia entidades do jogo; Update prende de novo depois.
void BeforeSave();
void BeforeLoad();                           // vai trocar de save: devolve o que é do jogo e esquece o resto
std::vector<UInt32> SaveRecord();            // co-save: [jogador caído, ref, base, ref, base...]; vazio = nada a gravar
void LoadRecord(std::vector<UInt32> record);

bool IsPuppet(const TESObjectREFR* ref);     // boneco criado (nunca a companheira de verdade)
bool IsFollowing(const TESObjectREFR* ref);  // boneco criado ou entidade ligada a uma chave
bool IsLootLocked(const TESObjectREFR* ref);
bool PlayerDowned();
Actor* PuppetById(const std::string& entityId);   // o id que o spawn respondeu continua valendo se o boneco renasceu

// Lista de plugins ativos, na ordem de carga (Hello.extra["plugins"]).
std::vector<std::string> PluginNames();

// Insumos dos eventos do jogo (podem vir de outra thread; sem sala, voltam na hora).
void NoteStrike(UInt32 target, UInt32 attacker, UInt32 source, UInt32 projectile, UInt32 flags);
void NoteActivate(UInt32 object, UInt32 who);
void NoteEquip(UInt32 actor);
void NoteDoor(UInt32 ref, UInt32 who, bool opened);
void NoteContainer(UInt32 from, UInt32 to, UInt32 item, UInt32 count, UInt32 handle);

}  // namespace mb::coop
