#include "CoopCombat.h"

#include "Game.h"
#include "Log.h"
#include "Runtime.h"
#include "Signatures.h"

#include "skse64_common/SafeWrite.h"

#include <algorithm>
#include <shared_mutex>

namespace mb::coop::combat {

namespace {

// Tabela virtual do Actor (1.7.104): 0x104 aplica as consequências do dano na vida (mata se chegou a 0; recebe quem bateu)
// e 0x127 confere o valor antes de ele entrar (o retorno é o que entra). Os endereços são conferidos antes da troca.
constexpr size_t kSlotHealthDamage = 0x104;
constexpr size_t kSlotClampDamage = 0x127;
constexpr size_t kSlotRemoveItem = 0x56;
constexpr UInt32 kModDamage = 2;            // ACTOR_VALUE_MODIFIER: dano
constexpr UInt32 kAV_DamageResist = 39;
constexpr float kNudge = 0.0001f;           // o que entra num golpe segurado: o bastante para o jogo dizer quem bateu
constexpr UInt32 kPlayerRef = 0x14;

using ClampFn = float (*)(Actor*, UInt32, float);
using HealthFn = void (*)(Actor*, Actor*, float);

struct Slot {
	uintptr_t at = 0;
	uintptr_t original = 0;
};
std::vector<Slot> g_slots;
bool g_installed = false;
std::atomic<bool> g_on{false};

std::shared_mutex g_idsMutex;
std::unordered_set<UInt32> g_guarded;
std::unordered_map<UInt32, bool> g_puppets;   // → corpo de jogador (a armadura dele aqui não conta)

std::atomic<bool> g_downed{false};
std::atomic<bool> g_downRequest{false};

struct Damage {
	UInt32 victim, attacker;
	float amount;
	int64_t at;
};
struct Strike {
	UInt32 victim, attacker, source, projectile, flags;
	int64_t at;
};
std::mutex g_hitsMutex;
std::deque<Damage> g_damage;
std::deque<Strike> g_strikes;

thread_local int t_own = 0;            // vida mexida por nós: passa direto
thread_local UInt32 t_heldBy = 0;      // golpe segurado à espera do 0x104 (mesma thread, logo em seguida)
thread_local float t_held = 0.0f;
thread_local bool t_wouldFall = false;

struct Own {
	Own() { ++t_own; }
	~Own() { --t_own; }
};

bool Held(UInt32 id)
{
	std::shared_lock lock(g_idsMutex);
	return g_guarded.count(id) != 0 || g_puppets.count(id) != 0;
}

bool IsPuppetId(UInt32 id)
{
	std::shared_lock lock(g_idsMutex);
	return g_puppets.count(id) != 0;
}

float Clamp(Actor* self, UInt32 av, float delta, ClampFn original)
{
	if (av != game::kAV_Health || delta >= 0.0f || t_own || !self || !g_on.load(std::memory_order_relaxed))
		return original(self, av, delta);
	if (self->formID == kPlayerRef) {
		if (g_downed) return 0.0f;
		float d = original(self, av, delta);
		float hp = self->actorValueOwner.GetCurrent(game::kAV_Health);
		if (hp + d > 0.5f) return d;
		t_wouldFall = true;
		return std::min(-kNudge, 1.0f - hp);
	}
	if (!Held(self->formID)) return original(self, av, delta);
	t_heldBy = self->formID;
	t_held = -delta;
	return -kNudge;
}

float HookClampPlayer(Actor* self, UInt32 av, float delta)
{
	return Clamp(self, av, delta, sig::As<ClampFn>(sig::Id::PlayerClampDamage));
}

float HookClampCharacter(Actor* self, UInt32 av, float delta)
{
	return Clamp(self, av, delta, sig::As<ClampFn>(sig::Id::ActorClampDamage));
}

void HookHealthDamage(Actor* self, Actor* attacker, float amount)
{
	auto original = sig::As<HealthFn>(sig::Id::ActorHealthDamage);
	if (t_own || !self || !g_on.load(std::memory_order_relaxed)) return original(self, attacker, amount);
	const UInt32 id = self->formID;
	const bool byPuppet = attacker && IsPuppetId(attacker->formID);
	const bool wouldFall = std::exchange(t_wouldFall, false);
	if (std::exchange(t_heldBy, 0u) == id) {
		// Boneco batendo em algo daqui: não vale nem como golpe (quem conta é o computador dele).
		if (byPuppet) return;
		std::lock_guard lock(g_hitsMutex);
		if (g_damage.size() < 512) g_damage.push_back({id, attacker ? attacker->formID : 0, t_held, NowMs()});
		return;
	}
	if (byPuppet) {
		Own own;
		self->actorValueOwner.ModCurrent(kModDamage, game::kAV_Health, std::fabs(amount));
		return;
	}
	if (id == kPlayerRef && wouldFall) {
		g_downed = true;   // já não leva mais nada; o resto (tombo, evento) é no quadro
		g_downRequest = true;
		return;
	}
	original(self, attacker, amount);
}

bool HookTable(uintptr_t table, sig::Id clampId, uintptr_t clampHook)
{
	auto slot = [table](size_t i) { return table + i * sizeof(uintptr_t); };
	auto read = [](uintptr_t at) { return *reinterpret_cast<uintptr_t*>(at); };
	if (read(slot(kSlotClampDamage)) == clampHook) return true;
	if (read(slot(kSlotClampDamage)) != sig::Get(clampId) ||
		read(slot(kSlotHealthDamage)) != sig::Get(sig::Id::ActorHealthDamage)) {
		log::Warn("co-op: as funções de dano não estão onde se esperava (outro mod desviou?); sem guard nem queda");
		return false;
	}
	g_slots.push_back({slot(kSlotClampDamage), read(slot(kSlotClampDamage))});
	g_slots.push_back({slot(kSlotHealthDamage), read(slot(kSlotHealthDamage))});
	SafeWrite64(slot(kSlotClampDamage), clampHook);
	SafeWrite64(slot(kSlotHealthDamage), reinterpret_cast<uintptr_t>(&HookHealthDamage));
	return true;
}

// Redução física do jogo: 0,12% por ponto de resistência a dano + 3% por peça, no máximo 80%.
float ArmorCut(Actor* a)
{
	int pieces = 0;
	for (TESForm* f : WornArmor(a)) {
		if (static_cast<TESObjectARMO*>(f)->armorValTimes100 > 0) ++pieces;
	}
	return std::clamp(a->actorValueOwner.GetCurrent(kAV_DamageResist) * 0.0012f + 0.03f * float(pieces), 0.0f, 0.8f);
}

BSExtraData* ExtraOf(BaseExtraList* list, UInt8 type)
{
	using GetTypeFn = uint8_t (*)(BSExtraData*);
	__try {
		int guard = 0;
		for (BSExtraData* it = list ? list->m_data : nullptr; it && guard < 256; it = it->next, ++guard) {
			if ((*reinterpret_cast<GetTypeFn**>(it))[1](it) == type) return it;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return nullptr;
}

// Item de missão neste save: preso a um alias marcado "Quest Object" (bit 2 das flags do alias).
bool IsQuestExtra(BaseExtraList* list)
{
	auto x = static_cast<ExtraAliasInstanceArray*>(ExtraOf(list, kExtraData_AliasInstanceArray));
	if (!x) return false;
	__try {
		for (UInt32 i = 0; i < x->aliases.count && i < 64; ++i) {
			auto* info = x->aliases.entries[i];
			if (info && info->alias && (info->alias->flags & 4)) return true;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return false;
}

bool CallRemoveItem(TESObjectREFR* from, TESForm* form, int count, BaseExtraList* extra, TESObjectREFR* to)
{
	using Fn = UInt32* (*)(TESObjectREFR*, UInt32*, TESForm*, SInt32, UInt32, BaseExtraList*, TESObjectREFR*, const NiPoint3*,
		const NiPoint3*);
	UInt32 dropped = 0;
	__try {
		(*reinterpret_cast<Fn**>(from))[kSlotRemoveItem](from, &dropped, form, count, 0, extra, to, nullptr, nullptr);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

InventoryEntryData* EntryOf(TESObjectREFR* ref, TESForm* form)
{
	auto changes = ref ? static_cast<ExtraContainerChanges*>(ref->extraData.GetByType(kExtraData_ContainerChanges)) : nullptr;
	if (!changes || !changes->data || !changes->data->objList) return nullptr;
	for (auto it = changes->data->objList->Begin(); !it.End(); ++it) {
		InventoryEntryData* e = it.Get();
		if (e && e->type == form) return e;
	}
	return nullptr;
}

}  // namespace

bool Supported()
{
	return sig::Has(sig::Id::PlayerClampDamage) && sig::Has(sig::Id::ActorClampDamage) && sig::Has(sig::Id::ActorHealthDamage);
}

bool Install(Actor* sample)
{
	if (!Supported()) return false;
	PlayerCharacter* p = game::Player();
	if (!p) return false;
	if (!g_installed) {
		if (!HookTable(*reinterpret_cast<uintptr_t*>(p), sig::Id::PlayerClampDamage, reinterpret_cast<uintptr_t>(&HookClampPlayer)))
			return false;
		g_installed = true;
	}
	if (sample && sample != p &&
		!HookTable(*reinterpret_cast<uintptr_t*>(sample), sig::Id::ActorClampDamage, reinterpret_cast<uintptr_t>(&HookClampCharacter)))
		return false;
	g_on = true;
	return true;
}

void Remove()
{
	g_on = false;
	for (auto& s : g_slots) SafeWrite64(s.at, s.original);
	g_slots.clear();
	g_installed = false;
}

void SetGuard(UInt32 id, bool on)
{
	std::unique_lock lock(g_idsMutex);
	if (on) g_guarded.insert(id);
	else g_guarded.erase(id);
}

void SetPuppet(UInt32 id, bool on, bool playerBody)
{
	std::unique_lock lock(g_idsMutex);
	if (on) g_puppets[id] = playerBody;
	else g_puppets.erase(id);
}

void Clear()
{
	{
		std::unique_lock lock(g_idsMutex);
		g_guarded.clear();
		g_puppets.clear();
	}
	std::lock_guard lock(g_hitsMutex);
	g_damage.clear();
	g_strikes.clear();
	g_downed = false;
	g_downRequest = false;
}

void NoteStrike(UInt32 target, UInt32 attacker, UInt32 source, UInt32 projectile, UInt32 flags)
{
	std::lock_guard lock(g_hitsMutex);
	if (g_strikes.size() >= 256) g_strikes.pop_front();
	g_strikes.push_back({target, attacker, source, projectile, flags, NowMs()});
}

std::vector<Hit> TakeHits(int64_t now)
{
	struct Ready {
		Damage d;
		std::optional<Strike> s;
	};
	std::vector<Ready> ready;
	{
		std::lock_guard lock(g_hitsMutex);
		for (auto it = g_damage.begin(); it != g_damage.end();) {
			// O TESHitEvent do mesmo golpe diz o tipo; magia contínua não tem um.
			auto s = std::find_if(g_strikes.begin(), g_strikes.end(), [&](const Strike& k) {
				return k.victim == it->victim && k.attacker == it->attacker && std::llabs(k.at - it->at) < 300;
			});
			if (s == g_strikes.end() && now - it->at < 60) {
				++it;
				continue;
			}
			Ready r{*it, std::nullopt};
			if (s != g_strikes.end()) {
				r.s = *s;
				g_strikes.erase(s);
			}
			ready.push_back(r);
			it = g_damage.erase(it);
		}
		while (!g_strikes.empty() && now - g_strikes.front().at > 1000) g_strikes.pop_front();
	}
	std::vector<Hit> out;
	for (auto& r : ready) {
		Hit h;
		h.victim = r.d.victim;
		h.attacker = r.d.attacker;
		h.amount = r.d.amount;
		TESForm* src = r.s && r.s->source ? LookupFormByID(r.s->source) : nullptr;
		if (!r.s || (src && (src->formType == kFormType_Spell || src->formType == kFormType_Enchantment ||
								src->formType == kFormType_ScrollItem || src->formType == kFormType_Shout))) {
			h.cause = "magic";
		} else if (r.s->flags & TESHitEvent::kFlag_Bash) {
			h.cause = "bash";
		} else if (r.s->projectile) {
			h.cause = "projectile";
		}
		if (r.s) {
			h.power = (r.s->flags & TESHitEvent::kFlag_PowerAttack) != 0;
			h.sneak = (r.s->flags & TESHitEvent::kFlag_SneakAttack) != 0;
			h.blocked = (r.s->flags & TESHitEvent::kFlag_Blocked) != 0;
		}
		bool playerBody = false;
		{
			std::shared_lock lock(g_idsMutex);
			auto it = g_puppets.find(h.victim);
			playerBody = it != g_puppets.end() && it->second;
		}
		// O corpo de outro jogador: o valor vai sem o desconto da armadura que o boneco veste aqui (a dele conta lá).
		if (playerBody && h.cause != "magic") {
			if (Actor* a = game::ActorById(game::RefId(h.victim))) h.amount /= 1.0 - ArmorCut(a);
		}
		out.push_back(std::move(h));
	}
	return out;
}

bool TakeDownRequest() { return g_downRequest.exchange(false); }
void SetPlayerDowned(bool downed) { g_downed = downed; }
bool PlayerDowned() { return g_downed; }

void SetHealth(Actor* a, float health)
{
	if (!a || !std::isfinite(health)) return;
	health = std::max(health, 1.0f);   // morte é outro campo (dead)
	Own own;
	float cur = a->actorValueOwner.GetCurrent(game::kAV_Health);
	if (std::fabs(cur - health) > 0.01f) a->actorValueOwner.ModCurrent(kModDamage, game::kAV_Health, health - cur);
}

void TakeHealth(Actor* a, float amount)
{
	if (!a || !(amount > 0.0f)) return;
	Own own;
	a->actorValueOwner.ModCurrent(kModDamage, game::kAV_Health, -amount);
}

void DamagePlayer(float amount, const std::string& kind)
{
	PlayerCharacter* p = game::Player();
	if (!p || !(amount > 0.0f) || g_downed || game::IsDead(p)) return;
	if (kind != "magic") amount *= 1.0f - ArmorCut(p);
	float hp = game::AvCurrent(p, game::kAV_Health);
	if (hp - amount > 0.5f) return TakeHealth(p, amount);
	SetHealth(p, 1.0f);
	g_downed = true;
	g_downRequest = true;
}

void Kill(Actor* a)
{
	if (!a || game::IsDead(a)) return;
	Own own;
	game::ExecuteConsole("kill", a);
}

std::vector<Item> Contents(TESObjectREFR* ref)
{
	std::vector<Item> out;
	if (!ref || !ref->baseForm) return out;
	const bool holds = ref->formType == kFormType_Character || ref->baseForm->formType == kFormType_Container;
	if (!holds) {   // item no chão
		Item it{ref->baseForm, 1, IsQuestExtra(&ref->extraData), nullptr};
		if (auto x = static_cast<ExtraCount*>(ExtraOf(&ref->extraData, kExtraData_Count))) it.count = std::max<int>(1, int(x->count & 0xFFFF));
		out.push_back(it);
		return out;
	}
	for (auto& [form, count] : player::Items(ref)) {
		if (!form || count <= 0) continue;
		Item it{form, count, false, nullptr};
		if (InventoryEntryData* e = EntryOf(ref, form); e && e->extendDataList) {
			for (auto xl = e->extendDataList->Begin(); !xl.End(); ++xl) {
				if (BaseExtraList* x = xl.Get(); x && IsQuestExtra(x)) {
					it.quest = true;
					it.questExtra = x;
				}
			}
		}
		out.push_back(it);
	}
	return out;
}

bool MoveItem(TESObjectREFR* from, TESObjectREFR* to, const Item& item, int count)
{
	return from && item.form && count > 0 && CallRemoveItem(from, item.form, count, item.questExtra, to);
}

bool HasExtraType(BaseExtraList* list, UInt8 type) { return ExtraOf(list, type) != nullptr; }

std::vector<TESForm*> WornArmor(TESObjectREFR* ref)
{
	std::vector<TESForm*> out;
	auto changes = ref ? static_cast<ExtraContainerChanges*>(ref->extraData.GetByType(kExtraData_ContainerChanges)) : nullptr;
	if (!changes || !changes->data || !changes->data->objList) return out;
	for (auto it = changes->data->objList->Begin(); !it.End(); ++it) {
		InventoryEntryData* e = it.Get();
		if (!e || !e->type || e->type->formType != kFormType_Armor || !e->extendDataList) continue;
		for (auto xl = e->extendDataList->Begin(); !xl.End(); ++xl) {
			BaseExtraList* x = xl.Get();
			if (x && (HasExtraType(x, kExtraData_Worn) || HasExtraType(x, kExtraData_WornLeft))) {
				out.push_back(e->type);
				break;
			}
		}
	}
	return out;
}

}  // namespace mb::coop::combat
