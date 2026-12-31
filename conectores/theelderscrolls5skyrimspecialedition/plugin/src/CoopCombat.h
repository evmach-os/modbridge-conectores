// CoopCombat.h — parte de combate e loot do co-op (coop.combat): desvio do dano, vida imposta, conteúdo de corpos e baús.
#pragma once

#include "Common.h"

namespace mb::coop::combat {

// As funções de dano desta versão conferem com as assinaturas?
bool Supported();

// Desvia o dano (duas posições das tabelas virtuais do jogador e dos personagens). Remove devolve as originais.
bool Install(Actor* sample);
void Remove();

// Quem não perde vida aqui (guard) e quem não causa dano nem perde vida (bonecos). Lidos de qualquer thread.
void SetGuard(UInt32 id, bool on);
void SetPuppet(UInt32 id, bool on, bool playerBody);
void Clear();

struct Hit {
	UInt32 victim = 0, attacker = 0;
	double amount = 0.0;
	std::string cause = "attack";
	bool power = false, sneak = false, blocked = false;
};
void NoteStrike(UInt32 target, UInt32 attacker, UInt32 source, UInt32 projectile, UInt32 flags);
std::vector<Hit> TakeHits(int64_t nowMs);

// Jogador caído: a vida não chega a 0 com a sala aberta.
bool TakeDownRequest();
void SetPlayerDowned(bool downed);
bool PlayerDowned();

// Vida imposta (sem passar pelo desvio).
void SetHealth(Actor* a, float health);
void TakeHealth(Actor* a, float amount);
// Dano no jogador local, com a armadura dele se for golpe físico.
void DamagePlayer(float amount, const std::string& kind);
void Kill(Actor* a);

// Conteúdo de um corpo, baú ou item no chão.
struct Item {
	TESForm* form = nullptr;
	int count = 0;
	bool quest = false;
	BaseExtraList* questExtra = nullptr;
};
std::vector<Item> Contents(TESObjectREFR* ref);
bool MoveItem(TESObjectREFR* from, TESObjectREFR* to, const Item& item, int count);

// Peças de armadura e armas nas mãos.
std::vector<TESForm*> WornArmor(TESObjectREFR* ref);
bool HasExtraType(BaseExtraList* list, UInt8 type);

}  // namespace mb::coop::combat
