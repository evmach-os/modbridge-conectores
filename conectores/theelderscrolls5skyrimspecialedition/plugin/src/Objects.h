// Objects.h — objetos do mundo (protocolo 1.9, complemento; CONTRACTS §22.9): o get_objects (world.objects), a leitura
// de um objeto (kind, estado, fechadura, estação, veio, item), e as ações de ferramenta usadas pela companheira e pelo
// jogador: saquear, minerar, fabricar numa estação, destrancar e acender. Tudo na thread principal.
// O plugin só lista e executa; quem decide o que usar é o host (§21).
#pragma once

#include "Common.h"

namespace mb {
class Runtime;
}

namespace mb::objects {

// Leitura de um objeto no vocabulário do contrato (WorldObject). kind vazio = não é objeto que interessa.
struct Info {
	std::string kind;       // door, container, corpse, ore_vein, station, light, lever, button, bed, item, other
	std::string state;      // open/closed, on/off, lit/unlit, "" (quando não sei)
	bool locked = false;
	std::string lockLevel;  // novice..master, key, "" (sem fechadura)
	std::string station;    // forge, smelter, workbench, grindstone, alchemy, enchanting, cooking, tanning
	TESForm* ore = nullptr; // minério do veio
	std::string item;       // "id xN" (item no chão)
	bool empty = false;     // contêiner/corpo sem nada (quando dá para saber)
};
Info Describe(TESObjectREFR* ref);
bool IsLoadDoor(TESObjectREFR* ref);   // porta que leva a outra área
json ObjectJson(TESObjectREFR* ref, const Info& info, double distanceM);

// Fim de uma ação de ferramenta: ok, reason (na falha) e os dados do evento de fim (items, station, lock_level...).
struct Result {
	bool ok = false;
	std::string reason;
	json data = json::object();
};

// Itens do inventário de uma referência, "id xN".
std::vector<std::string> ItemList(const std::vector<std::pair<TESForm*, int>>& items);

// Saque: passa tudo do contêiner/corpo para quem saqueou. items = o que passou.
Result Loot(TESObjectREFR* from, Actor* to);
// Minerar um veio: confere picareta (missing_tool, needed = "pickaxe"), mochila (inventory_full) e fechadura (locked);
// check = só confere, sem minerar (para recusar antes de andar até o veio).
Result Mine(Actor* who, TESObjectREFR* vein, bool check = false);
// Fabricar count vezes (0 = 1) a receita de item numa estação: tipo ("forge"), RefID de um objeto ou vazio (a mais
// perto que serve). Falhas: unknown_recipe, no_station (com station), missing_materials (com missing).
// check = só confere (receita, estação e materiais) e devolve em stationRef a estação que seria usada (a companheira
// anda até ela antes de fabricar). range = alcance da busca de estação (0 = o padrão, 32 m).
Result Craft(Actor* who, const std::string& item, int count, const std::string& station, bool check = false,
	TESObjectREFR** stationRef = nullptr, double range = 0.0);
// Destrancar (habilidade unlock): gazua ou feitiço de abrir; falhas no_target, not_locked, too_far, too_hard,
// no_lockpick. check = só confere.
Result Unlock(Actor* who, TESObjectREFR* target, bool check = false);
// Acender (habilidade light_torch): sem alvo, a tocha na mão; com alvo, uma luz do mundo. Falhas no_torch, no_target.
Result LightTorch(Actor* who, TESObjectREFR* target);

// Interação completa de quem age (jogador ou companheira) já perto do alvo: minera, saqueia ou ativa, e devolve o
// fim no formato do contrato (target, kind, state, items, lock_level).
Result Activate(Actor* who, TESObjectREFR* target);

// Objeto (kind não vazio) mais perto de pos, até maxM metros; nullptr se nenhum. exclude = quem procura.
TESObjectREFR* Nearest(double x, double y, double z, double maxM, TESObjectREFR* exclude = nullptr);

// Tipos de estação que o Skyrim informa.
const std::vector<std::string>& StationTypes();

void Register(Runtime& rt);                  // getObjects e playerTask (activate, craft, stop)
json Capabilities(bool includeUnverified);   // world.objects, player.autopilot (activate), player.tasks (craft)

}  // namespace mb::objects
