// Objects.cpp — objetos do mundo e ações de ferramenta (protocolo 1.9, complemento; CONTRACTS §22.9).
//
// Leitura (sem assinatura nova):
// - referências da célula pelo refData do SKSE (o mesmo do Cell.GetNthRef; o objectList não vale no SE). Interior: a
//   célula do jogador. Exterior: as células do grid carregado (TES::gridCells, achado pelo RTTI do TES e do
//   GridCellArray: game::LoadedExteriorCells), mais as dos atores carregados; se o grid não conferir, só as dos atores
//   (aviso no log uma vez);
// - aberto/fechado de porta e contêiner: Papyrus (ObjectReference.GetOpenState, verbo open_state), pedido pelo
//   get_objects para os objetos da resposta (até 1,5 s; sem resposta, state fica "");
// - fechadura pelo ExtraLock (REFR_LOCK: nível em +0x00, chave em +0x08, flags em +0x10; leitura protegida);
// - estação pelo keyword do móvel (texto do BGSKeyword), veio pelo modelo ("Dungeons\Mines\Ore\MineOre<Minério>"),
//   alavanca/botão pelo modelo; luz acesa = referência habilitada.
// Escrita: comandos de console na referência (additem, removeitem, removeallitems, unlock, enable, activate) — os
// mesmos efeitos das funções Papyrus equivalentes, sem script novo.
//
// TODO(fase-8, skyrim): ligado/desligado de alavanca (o GetOpenState não serve para alavancas sem animação de abrir).
#include "Objects.h"

#include "Coop.h"
#include "Game.h"
#include "Log.h"
#include "Papyrus.h"
#include "Runtime.h"

namespace mb::objects {

namespace {

using pj::Code;

constexpr double kStationRangeM = 32.0;   // estação "por perto" para fabricar (como o mock; ela não anda até lá)
constexpr double kActivateRangeM = 4.0;   // o jogador ativa como com o E (alcance ~2,6 m do jogo, com folga)
constexpr UInt32 kLockpick = 0x00000A;    // Skyrim.esm: Lockpick
constexpr UInt32 kTorch = 0x01D4EC;       // Skyrim.esm: Torch01
constexpr UInt32 kPickaxeList = 0x10ACC4; // Skyrim.esm: mineOreToolsList (a lista que o MineOreScript usa)
constexpr int kVeinCharges = 3;           // o MineOreScript vanilla dá 3 coletas por veio

// Veios vanilla (Skyrim.esm): token do modelo "MineOre<Token>NN.nif" → o minério (propriedade Ore do MineOreScript,
// lida dos ACTI do Skyrim.esm com o mb-esp dump).
struct Vein {
	const char* token;
	UInt32 ore;
};
constexpr Vein kVeins[] = {
	{"Iron", 0x071CF3}, {"Corundum", 0x05ACDB}, {"Ebony", 0x05ACDC}, {"Orichalcum", 0x05ACDD}, {"Gold", 0x05ACDE},
	{"Silver", 0x05ACDF}, {"Moonstone", 0x05ACE0}, {"Obsidian", 0x05ACE1}, {"Quicksilver", 0x05ACE2},
	{"Blackreach", 0x05ACDB},
};

std::unordered_map<UInt32, int> g_veinUses;   // veio → coletas feitas nesta sessão de jogo

std::string Lower(std::string s)
{
	std::transform(s.begin(), s.end(), s.begin(), [](unsigned char c) { return char(std::tolower(c)); });
	return s;
}

TESForm* Vanilla(UInt32 local) { return LookupFormByID(local); }   // Skyrim.esm é sempre o índice 00

std::string ModelOf(TESForm* base)
{
	auto model = base ? DYNAMIC_CAST(base, TESForm, TESModel) : nullptr;
	const char* name = model ? model->GetModelName() : nullptr;
	return name ? name : "";
}

std::vector<std::string> KeywordsOf(TESForm* base)
{
	std::vector<std::string> out;
	auto kw = base ? DYNAMIC_CAST(base, TESForm, BGSKeywordForm) : nullptr;
	for (UInt32 i = 0; kw && i < kw->numKeywords; ++i) {
		if (kw->keywords[i] && kw->keywords[i]->keyword.data) out.push_back(kw->keywords[i]->keyword.data);
	}
	return out;
}

std::string StationOfKeyword(const std::string& keyword)
{
	std::string k = Lower(keyword);
	if (k.find("smelter") != std::string::npos) return "smelter";
	if (k.find("forge") != std::string::npos) return "forge";
	if (k.find("armortable") != std::string::npos) return "workbench";
	if (k.find("sharpeningwheel") != std::string::npos) return "grindstone";
	if (k.find("alchemy") != std::string::npos) return "alchemy";
	if (k.find("enchanting") != std::string::npos) return "enchanting";
	if (k.find("cookpot") != std::string::npos || k.find("cooking") != std::string::npos) return "cooking";
	if (k.find("tanning") != std::string::npos) return "tanning";
	return "";
}

// ---- fechadura (ExtraLock → REFR_LOCK), leitura protegida ----

struct LockRaw {
	bool has = false;
	int level = 0;     // 1, 25, 50, 75, 100; 255 = só com chave
	bool key = false;
	bool locked = false;
};

using GetTypeFn = uint8_t (*)(BSExtraData*);

// Item da lista de extras pelo tipo (BSExtraData::GetType, virtual índice 1), sob SEH.
BSExtraData* FindExtra(TESObjectREFR* ref, uint8_t type)
{
	__try {
		int guard = 0;
		for (BSExtraData* it = ref->extraData.m_data; it && guard < 256; it = it->next, ++guard) {
			if ((*reinterpret_cast<GetTypeFn**>(it))[1](it) == type) return it;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return nullptr;
}

LockRaw ReadLockOf(TESObjectREFR* ref)
{
	LockRaw r;
	BSExtraData* x = FindExtra(ref, kExtraData_Lock);
	if (!x) return r;
	__try {
		uint8_t* lock = *reinterpret_cast<uint8_t**>(reinterpret_cast<uint8_t*>(x) + 0x10);
		if (!lock) return r;
		r.has = true;
		r.level = *reinterpret_cast<uint8_t*>(lock);
		r.key = *reinterpret_cast<void**>(lock + 0x08) != nullptr;
		r.locked = (*reinterpret_cast<uint8_t*>(lock + 0x10) & 1) != 0;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		r = LockRaw{};
	}
	return r;
}

// Porta de carregamento: ExtraTeleport (+0x10 → DoorTeleportData, porta ligada = handle em +0x00).
UInt32 LinkedDoorHandle(TESObjectREFR* ref)
{
	BSExtraData* x = FindExtra(ref, kExtraData_Teleport);
	if (!x) return 0;
	__try {
		uint8_t* data = *reinterpret_cast<uint8_t**>(reinterpret_cast<uint8_t*>(x) + 0x10);
		return data ? *reinterpret_cast<UInt32*>(data) : 0;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return 0;
	}
}

// Fechadura do ref; numa porta de carregamento sem fechadura própria, a da porta ligada (conferido em jogo: a porta
// externa de uma casa em Riverwood não tinha ExtraLock e o IsLocked do Papyrus dizia trancada).
LockRaw ReadLockRaw(TESObjectREFR* ref)
{
	LockRaw r = ReadLockOf(ref);
	if (r.has) return r;
	UInt32 handle = LinkedDoorHandle(ref);
	if (!handle || handle == *g_invalidRefHandle) return r;
	NiPointer<TESObjectREFR> linked;
	if (LookupREFRByHandle(handle, linked) && linked) r = ReadLockOf(linked);
	return r;
}

std::string LockLevelName(int level)
{
	if (level >= 255) return "key";
	if (level >= 100) return "master";
	if (level >= 75) return "expert";
	if (level >= 50) return "adept";
	if (level >= 25) return "apprentice";
	return "novice";
}

int LockLevelValue(const std::string& name)
{
	if (name == "apprentice") return 25;
	if (name == "adept") return 50;
	if (name == "expert") return 75;
	if (name == "master") return 100;
	if (name == "key") return 255;
	return 0;
}

// ---- referências das células (refData do SKSE), leitura protegida ----

constexpr size_t kMaxRefs = 16384;
TESObjectREFR* g_refBuf[kMaxRefs];

size_t CollectCellRefs(TESObjectCELL* cell, size_t at)
{
	__try {
		auto& rd = cell->refData;
		for (UInt32 i = 0; i < rd.maxSize && at < kMaxRefs; ++i) {
			if (rd.refArray[i].unk08 && rd.refArray[i].ref) g_refBuf[at++] = rd.refArray[i].ref;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return at;
}

std::vector<TESObjectREFR*> NearbyRefs()
{
	std::vector<TESObjectCELL*> cells;
	auto addCell = [&](TESObjectCELL* c) {
		if (c && std::find(cells.begin(), cells.end(), c) == cells.end()) cells.push_back(c);
	};
	PlayerCharacter* p = game::Player();
	if (p) addCell(p->parentCell);
	if (p && !game::IsInterior(p->parentCell)) {
		// Grid de células carregadas (game::LoadedExteriorCells, pelo RTTI); se não conferir, as células dos atores.
		bool gridOk = false;
		for (TESObjectCELL* c : game::LoadedExteriorCells(&gridOk)) addCell(c);
		for (Actor* a : game::LoadedActors()) {
			if (a && game::Worldspace(a) == game::Worldspace(p)) addCell(a->parentCell);
		}
	}
	size_t n = 0;
	for (TESObjectCELL* c : cells) n = CollectCellRefs(c, n);
	return std::vector<TESObjectREFR*>(g_refBuf, g_refBuf + n);
}

bool IsItemType(UInt8 t)
{
	switch (t) {
		case kFormType_Weapon: case kFormType_Armor: case kFormType_Misc: case kFormType_Potion:
		case kFormType_Ingredient: case kFormType_Book: case kFormType_Ammo: case kFormType_Key:
		case kFormType_SoulGem: case kFormType_ScrollItem:
			return true;
		default:
			return false;
	}
}

int RefCount(TESObjectREFR* ref)
{
	auto x = static_cast<ExtraCount*>(FindExtra(ref, kExtraData_Count));   // HasType não confiável (Player.cpp)
	int n = x ? static_cast<int>(x->count & 0xFFFF) : 1;
	return n > 0 ? n : 1;
}

TESForm* OreOfModel(const std::string& model)
{
	std::string m = Lower(model);
	auto at = m.find("mineore");
	if (at == std::string::npos || m.find("depleted") != std::string::npos) return nullptr;
	std::string rest = m.substr(at + 7);
	for (const Vein& v : kVeins) {
		if (rest.rfind(Lower(v.token), 0) == 0) return Vanilla(v.ore);
	}
	return nullptr;
}

int CountOf(Actor* who, TESForm* form)
{
	for (auto& [f, n] : player::Items(who)) {
		if (f == form) return n;
	}
	return 0;
}

double InventoryWeight(Actor* who)
{
	double w = 0;
	for (auto& [f, n] : player::Items(who)) {
		if (auto wf = DYNAMIC_CAST(f, TESForm, TESWeightForm)) w += double(wf->weight) * n;
	}
	return w;
}

double WeightOf(TESForm* f)
{
	auto wf = f ? DYNAMIC_CAST(f, TESForm, TESWeightForm) : nullptr;
	return wf ? wf->weight : 0.0;
}

bool HasPickaxe(Actor* who)
{
	auto list = DYNAMIC_CAST(Vanilla(kPickaxeList), TESForm, BGSListForm);
	for (auto& [f, n] : player::Items(who)) {
		if (n <= 0 || f->formType != kFormType_Weapon) continue;
		if (list) {
			for (UInt32 i = 0; i < list->forms.count; ++i) {
				TESForm* t = nullptr;
				list->forms.GetNthItem(i, t);
				if (t == f) return true;
			}
		}
		std::string name = Lower(game::FormName(f));
		if (name.find("pickaxe") != std::string::npos || name.find("picareta") != std::string::npos) return true;
	}
	return false;
}

std::string Hex(UInt32 id)
{
	char buf[16];
	std::snprintf(buf, sizeof(buf), "%08X", id);
	return buf;
}

bool AddItem(Actor* who, TESForm* form, int n)
{
	return game::ExecuteConsole("additem " + Hex(form->formID) + " " + std::to_string(n), who);
}

bool RemoveItem(Actor* who, TESForm* form, int n)
{
	return game::ExecuteConsole("removeitem " + Hex(form->formID) + " " + std::to_string(n), who);
}

// Feitiço de abrir fechadura (arquétipo Open) que ela conhece; devolve a maior magnitude (ou -1).
float OpenSpellMagnitude(Actor* who)
{
	float best = -1;
	auto consider = [&](SpellItem* s) {
		if (!s) return;
		for (UInt32 i = 0; i < s->effectItemList.count; ++i) {
			MagicItem::EffectItem* e = nullptr;
			s->effectItemList.GetNthItem(i, e);
			if (e && e->mgef && e->mgef->properties.archetype == EffectSetting::Properties::kArchetype_Open)
				best = std::max(best, e->magnitude);
		}
	};
	for (UInt32 i = 0; i < who->addedSpells.Length(); ++i) consider(who->addedSpells.Get(i));
	if (auto npc = DYNAMIC_CAST(who->baseForm, TESForm, TESNPC)) {
		for (UInt32 i = 0; i < npc->spellList.GetSpellCount(); ++i) consider(npc->spellList.GetNthSpell(i));
	}
	return best;
}

std::vector<std::pair<TESObjectREFR*, Info>> StationsNear(Actor* who, double rangeM)
{
	std::vector<std::pair<TESObjectREFR*, Info>> out;
	for (TESObjectREFR* r : NearbyRefs()) {
		if (!r->baseForm || r->baseForm->formType != kFormType_Furniture) continue;
		if (game::DistanceM(who, r) > rangeM) continue;
		Info i = Describe(r);
		if (i.kind == "station") out.emplace_back(r, i);
	}
	std::sort(out.begin(), out.end(), [who](auto& a, auto& b) { return game::DistanceM(who, a.first) < game::DistanceM(who, b.first); });
	return out;
}

}  // namespace

const std::vector<std::string>& StationTypes()
{
	static const std::vector<std::string> kTypes = {"forge", "smelter", "workbench", "grindstone", "alchemy",
		"enchanting", "cooking", "tanning"};
	return kTypes;
}

std::vector<std::string> ItemList(const std::vector<std::pair<TESForm*, int>>& items)
{
	std::vector<std::string> out;
	for (auto& [f, n] : items) {
		if (f && n > 0) out.push_back(game::FormKey(f) + " x" + std::to_string(n));
	}
	return out;
}

Info Describe(TESObjectREFR* ref)
{
	Info info;
	if (!ref || !ref->baseForm || (ref->flags & TESForm::kFlagIsDeleted)) return info;
	TESForm* base = ref->baseForm;
	bool disabled = (ref->flags & 0x800) != 0;
	LockRaw lock = ReadLockRaw(ref);
	if (lock.has) {
		info.locked = lock.locked;
		info.lockLevel = (lock.level >= 255 || (lock.key && lock.level >= 255)) ? "key" : LockLevelName(lock.level);
	}
	if (auto actor = DYNAMIC_CAST(ref, TESObjectREFR, Actor)) {
		if (actor != game::Player() && game::IsDead(actor)) {
			info.kind = "corpse";
			info.empty = player::Items(actor).empty();
		}
		return info;
	}
	if (disabled && base->formType != kFormType_Light) return info;
	std::string model = Lower(ModelOf(base));
	switch (base->formType) {
		case kFormType_Door:
			info.kind = "door";
			break;
		case kFormType_Container:
			info.kind = "container";
			info.empty = player::Items(ref).empty();
			break;
		case kFormType_Furniture: {
			for (auto& k : KeywordsOf(base)) {
				std::string st = StationOfKeyword(k);
				if (!st.empty()) {
					info.kind = "station";
					info.station = st;
					break;
				}
				if (Lower(k).find("bed") != std::string::npos) info.kind = "bed";
			}
			if (info.kind.empty() && model.find("bed") != std::string::npos) info.kind = "bed";
			if (info.kind.empty() && !game::FormName(base).empty()) info.kind = "other";
			break;
		}
		case kFormType_Activator:
		case kFormType_TalkingActivator:
		case kFormType_Flora: {
			if (TESForm* ore = OreOfModel(model)) {
				info.kind = "ore_vein";
				info.ore = ore;
				auto used = g_veinUses.find(ref->formID);
				info.empty = used != g_veinUses.end() && used->second >= kVeinCharges;
			} else if (model.find("lever") != std::string::npos) {
				info.kind = "lever";
			} else if (model.find("pullchain") != std::string::npos || model.find("button") != std::string::npos) {
				info.kind = "button";
			} else if (!game::FormName(base).empty()) {
				info.kind = "other";
			}
			break;
		}
		case kFormType_Light:
			if (model.empty()) return info;   // fonte de luz sem modelo (a maioria): não é objeto
			info.kind = "light";
			info.state = disabled ? "unlit" : "lit";
			break;
		default:
			if (IsItemType(base->formType)) {
				info.kind = "item";
				info.item = game::FormKey(base) + " x" + std::to_string(RefCount(ref));
			}
			break;
	}
	return info;
}

// Mexer nisto seria crime para o jogador? É a conta do próprio jogo (TESObjectREFR::IsOffLimits, a do cursor vermelho):
// dono da referência; sem ele, o da zona ou da célula (menos em porta e cama, que só valem pelo dono delas); facção do
// jogador com posto bastante não conta; porta trancada de casa alheia conta. Falso se a conta não pôde ser feita.
static bool ReadOffLimits(TESObjectREFR* ref, bool* out)
{
	__try {
		*out = CALL_MEMBER_FN(ref, IsOffLimits)();
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

bool IsLoadDoor(TESObjectREFR* ref) { return ref && FindExtra(ref, kExtraData_Teleport) != nullptr; }

// Baú de guardar coisas: não repõe o conteúdo (TESObjectCONT +0xB9, bit 1 = "Respawns") ou é do jogador. Falso em *ok = não sei.
static bool IsStorage(TESObjectREFR* ref, bool* ok)
{
	*ok = false;
	if (!ref->baseForm || ref->baseForm->formType != kFormType_Container) return false;
	const UInt8 flags = static_cast<TESObjectCONT*>(ref->baseForm)->unkB9;
	if (flags & ~7) return false;   // só há três bits: outra coisa aí = o deslocamento mudou
	*ok = true;
	if (!(flags & 2)) return true;
	auto own = static_cast<ExtraOwnership*>(FindExtra(ref, kExtraData_Ownership));
	return own && own->owner && own->owner->formID == 0x7;   // a forma base do jogador
}

json ObjectJson(TESObjectREFR* ref, const Info& info, double distanceM)
{
	game::Pos p = game::PosM(ref);
	json extra = json::object();
	if (!info.station.empty()) extra["station"] = pj::Str(info.station);
	if (info.ore) {
		extra["ore"] = pj::Str(game::FormKey(info.ore));
		extra["ore_name"] = pj::Str(game::FormName(info.ore));
	}
	if (!info.item.empty()) extra["item"] = pj::Str(info.item);
	if (info.kind == "container" || info.kind == "corpse" || info.kind == "ore_vein") extra["empty"] = pj::Bool(info.empty);
	if (info.kind == "container" || info.kind == "item" || info.kind == "bed" || info.kind == "door") {
		// Sem certeza, sem a chave: o host trata como "pode ter dono".
		bool owned = false;
		if (game::Player() && ref->parentCell && ReadOffLimits(ref, &owned)) extra["owned"] = pj::Bool(owned);
	}
	if (info.kind == "container") {
		bool sure = false;
		const bool storage = IsStorage(ref, &sure);
		if (sure) extra["storage"] = pj::Bool(storage);
	}
	extra["dynamic"] = pj::Bool((ref->formID >> 24) == 0xFF);
	json o = {{"id", game::RefId(ref)}, {"kind", info.kind}, {"name", game::RefName(ref)}, {"position", pj::Vec(p.x, p.y, p.z)},
		{"state", info.state}, {"locked", info.locked}, {"lockLevel", info.lockLevel}, {"base", game::FormKey(game::BaseOf(ref))},
		{"distanceM", std::isfinite(distanceM) ? distanceM : 0.0}};
	if (!extra.empty()) o["extra"] = extra;
	return o;
}

TESObjectREFR* Nearest(double x, double y, double z, double maxM, TESObjectREFR* exclude)
{
	TESObjectREFR* best = nullptr;
	double bestD = maxM;
	for (TESObjectREFR* r : NearbyRefs()) {
		if (r == exclude || r == game::Player()) continue;
		double d = game::DistanceM(game::Pos{x, y, z}, game::PosM(r));
		if (d <= bestD && !Describe(r).kind.empty()) {
			bestD = d;
			best = r;
		}
	}
	return best;
}

// ---- ações ----

Result Loot(TESObjectREFR* from, Actor* to)
{
	Result r;
	// Travado pela sala: quem entrega é o host.
	if (coop::IsLootLocked(from)) {
		r.reason = "locked";
		r.data["items"] = pj::StrList({});
		return r;
	}
	auto before = player::Items(from);
	if (!before.empty() && !game::ExecuteConsole("removeallitems " + Hex(to->formID), from)) {
		r.reason = "console_unavailable";
		return r;
	}
	r.ok = true;
	r.data["items"] = pj::StrList(ItemList(before));
	return r;
}

Result Mine(Actor* who, TESObjectREFR* vein, bool check)
{
	Result r;
	Info info = Describe(vein);
	r.data["kind"] = pj::Str("ore_vein");
	r.data["items"] = pj::StrList({});
	if (info.locked) {
		r.reason = "locked";
		r.data["lock_level"] = pj::Str(info.lockLevel);
		return r;
	}
	if (!HasPickaxe(who)) {
		r.reason = "missing_tool";
		r.data["needed"] = pj::Str("pickaxe");
		return r;
	}
	if (info.empty) {
		r.reason = "depleted";
		return r;
	}
	double carry = game::AvCurrent(who, game::kAV_CarryWeight);
	if (carry > 0 && InventoryWeight(who) + WeightOf(info.ore) > carry) {
		r.reason = "inventory_full";
		return r;
	}
	if (check) {
		r.ok = true;
		return r;
	}
	if (!info.ore || !AddItem(who, info.ore, 1)) {
		r.reason = "console_unavailable";
		return r;
	}
	g_veinUses[vein->formID]++;
	r.ok = true;
	r.data["items"] = pj::StrList({game::FormKey(info.ore) + " x1"});
	r.data["ore"] = pj::Str(game::FormKey(info.ore));
	return r;
}

Result Activate(Actor* who, TESObjectREFR* target)
{
	Result r;
	Info info = Describe(target);
	std::string kind = info.kind.empty() ? "other" : info.kind;
	if (coop::IsLootLocked(target) && who != game::Player()) {
		r.reason = "locked";
	} else if (kind == "ore_vein") {
		r = Mine(who, target);
	} else if (info.locked) {
		r.reason = "locked";
		r.data["lock_level"] = pj::Str(info.lockLevel);
	} else if (kind == "container" || kind == "corpse") {
		r = Loot(target, who);
	} else {
		bool ok = game::ExecuteConsole("activate " + Hex(who->formID), target);
		r.ok = ok;
		if (!ok) r.reason = "console_unavailable";
		r.data["items"] = pj::StrList({});
	}
	r.data["target"] = pj::Str(game::RefId(target));
	r.data["kind"] = pj::Str(kind);
	std::string state = Describe(target).state;
	if (!state.empty()) r.data["state"] = pj::Str(state);
	if (!r.data.contains("items")) r.data["items"] = pj::StrList({});
	return r;
}

Result Craft(Actor* who, const std::string& itemKey, int count, const std::string& station, bool check,
	TESObjectREFR** stationRef, double range)
{
	if (stationRef) *stationRef = nullptr;
	Result r;
	if (count <= 0) count = 1;
	r.data["crafted"] = pj::Str("");
	TESForm* item = game::FormByKey(itemKey);
	DataHandler* dh = DataHandler::GetSingleton();
	std::vector<BGSConstructibleObject*> recipes;
	for (UInt32 i = 0; item && dh && i < dh->arrCOBJ.count; ++i) {
		TESForm* f = nullptr;
		dh->arrCOBJ.GetNthItem(i, f);
		auto cobj = f ? DYNAMIC_CAST(f, TESForm, BGSConstructibleObject) : nullptr;
		if (cobj && cobj->createdObject == item && cobj->quantity > 0) recipes.push_back(cobj);
	}
	if (recipes.empty()) {
		r.reason = "unknown_recipe";
		return r;
	}
	// Estação pedida: RefID de um objeto, tipo, ou vazio.
	TESObjectREFR* wantedRef = nullptr;
	std::string wantedType = Lower(station);
	if (!station.empty() && game::ParseHex(station) && std::find(StationTypes().begin(), StationTypes().end(), wantedType) == StationTypes().end()) {
		wantedRef = game::RefById(station);
		Info si = wantedRef ? Describe(wantedRef) : Info{};
		if (!wantedRef || si.kind != "station") {
			r.reason = "no_station";
			r.data["station"] = pj::Str(station);
			return r;
		}
		wantedType = si.station;
	}
	auto nearby = StationsNear(who, range > 0.0 ? range : kStationRangeM);
	BGSConstructibleObject* recipe = nullptr;
	TESObjectREFR* used = nullptr;
	std::string usedType, needType;
	for (auto* cobj : recipes) {
		std::string type = cobj->wbKeyword && cobj->wbKeyword->keyword.data ? StationOfKeyword(cobj->wbKeyword->keyword.data) : "";
		// Afiar/reforçar (amolador e bancada) também são COBJ com a arma/armadura como resultado, mas só melhoram uma que
		// já existe: não fabricam (conferido em jogo: estação vazia escolhia o amolador para a adaga de ferro).
		if (type == "grindstone" || type == "workbench") continue;
		if (!wantedType.empty() && type != wantedType) {
			if (needType.empty()) needType = type;
			continue;
		}
		if (type.empty()) {   // receita sem estação conhecida (ex.: keyword de mod): aceita sem estação
			recipe = cobj;
			break;
		}
		needType = type;
		for (auto& [ref, info] : nearby) {
			if (info.station == type && (!wantedRef || ref == wantedRef)) {
				recipe = cobj;
				used = ref;
				usedType = type;
				break;
			}
		}
		if (recipe) break;
	}
	if (!recipe) {
		r.reason = "no_station";
		r.data["station"] = pj::Str(!station.empty() ? station : needType);
		return r;
	}
	// Materiais.
	std::vector<std::pair<TESForm*, int>> need;
	for (UInt32 i = 0; i < recipe->container.numEntries; ++i) {
		auto e = recipe->container.entries[i];
		if (e && e->form) need.emplace_back(e->form, int(e->count) * count);
	}
	std::vector<std::pair<TESForm*, int>> missing;
	for (auto& [f, n] : need) {
		int have = CountOf(who, f);
		if (have < n) missing.emplace_back(f, n - have);
	}
	if (!missing.empty()) {
		r.reason = "missing_materials";
		r.data["missing"] = pj::StrList(ItemList(missing));
		if (!usedType.empty()) r.data["station"] = pj::Str(usedType);
		return r;
	}
	if (stationRef) *stationRef = used;
	if (check) {
		r.ok = true;
		if (!usedType.empty()) r.data["station"] = pj::Str(usedType);
		if (used) r.data["station_id"] = pj::Str(game::RefId(used));
		return r;
	}
	for (auto& [f, n] : need) RemoveItem(who, f, n);
	int made = int(recipe->quantity) * count;
	if (!AddItem(who, item, made)) {
		r.reason = "console_unavailable";
		return r;
	}
	r.ok = true;
	r.data["crafted"] = pj::Str(game::FormKey(item) + " x" + std::to_string(made));
	r.data["count"] = pj::Int(made);
	if (!usedType.empty()) r.data["station"] = pj::Str(usedType);
	if (used) r.data["station_id"] = pj::Str(game::RefId(used));
	return r;
}

Result Unlock(Actor* who, TESObjectREFR* target, bool check)
{
	Result r;
	r.data["ability"] = pj::Str("unlock");
	if (!target) {
		r.reason = "no_target";
		return r;
	}
	r.data["target"] = pj::Str(game::RefId(target));
	Info info = Describe(target);
	if (!info.locked) {
		r.reason = "not_locked";
		return r;
	}
	r.data["lock_level"] = pj::Str(info.lockLevel);
	if (game::DistanceM(who, target) > (check ? 64.0 : kActivateRangeM)) {
		r.reason = "too_far";
		return r;
	}
	if (info.lockLevel == "key") {
		r.reason = "too_hard";
		return r;
	}
	int need = LockLevelValue(info.lockLevel);
	bool pick = CountOf(who, Vanilla(kLockpick)) > 0;
	float spell = OpenSpellMagnitude(who);
	// Regra simples para a companheira (o minijogo é do jogador): com gazua, abre até o nível da perícia Lockpicking
	// (novato sempre); com feitiço de abrir, até a magnitude dele (em níveis do jogo: 0..100).
	bool bySkill = pick && (need == 0 || game::AvCurrent(who, game::kAV_Lockpicking) >= need);
	bool bySpell = spell >= 0 && spell >= need;
	if (!pick && spell < 0) {
		r.reason = "no_lockpick";
		return r;
	}
	if (!bySkill && !bySpell) {
		r.reason = "too_hard";
		return r;
	}
	if (check) {
		r.ok = true;
		return r;
	}
	if (!game::ExecuteConsole("unlock", target)) {
		r.reason = "console_unavailable";
		return r;
	}
	r.ok = true;
	r.data["locked"] = pj::Bool(false);
	r.data["state"] = pj::Str(Describe(target).state);
	r.data["method"] = pj::Str(bySkill ? "lockpick" : "spell");
	return r;
}

Result LightTorch(Actor* who, TESObjectREFR* target)
{
	Result r;
	r.data["ability"] = pj::Str("light_torch");
	if (!target) {
		TESForm* torch = Vanilla(kTorch);
		if (!torch || CountOf(who, torch) <= 0) {
			r.reason = "no_torch";
			return r;
		}
		EquipManager* em = EquipManager::GetSingleton();
		if (!em) {
			r.reason = "no_torch";
			return r;
		}
		CALL_MEMBER_FN(em, EquipItem)(who, torch, nullptr, 1, GetLeftHandSlot(), true, false, false, nullptr);
		r.ok = true;
		r.data["state"] = pj::Str("lit");
		r.data["target"] = pj::Str("");
		return r;
	}
	r.data["target"] = pj::Str(game::RefId(target));
	if (Describe(target).kind != "light") {
		r.reason = "no_target";
		return r;
	}
	if ((target->flags & 0x800) && !game::ExecuteConsole("enable", target)) {
		r.reason = "console_unavailable";
		return r;
	}
	r.ok = true;
	r.data["state"] = pj::Str("lit");
	return r;
}

// ---- comandos ----

namespace {

void OnGetObjects(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	std::string world = pj::S(b, "world");
	if (!world.empty() && _stricmp(world.c_str(), game::WorldName(p).c_str()) != 0) {
		rt.Fail(id, Code::NotFound, "mundo fora do alcance do jogo (só o do jogador está carregado): " + world);
		return;
	}
	game::Pos center = pj::Has(b, "center") ? [&] { auto v = pj::Vec3Of(b, "center"); return game::Pos{v.x, v.y, v.z}; }()
	                                         : game::PosM(p);
	double radius = pj::F64(b, "radiusM", 0);
	if (!(radius > 0)) radius = 16;
	radius = std::min(radius, 64.0);
	std::vector<std::string> kinds;
	if (b.contains("kinds") && b["kinds"].is_array()) {
		for (auto& k : b["kinds"]) {
			if (k.is_string()) kinds.push_back(k.get<std::string>());
		}
	}
	int64_t limit = pj::I64(b, "limit", 0);
	if (limit <= 0) limit = 64;
	limit = std::min<int64_t>(limit, 256);

	std::vector<std::pair<double, json>> found;
	for (TESObjectREFR* r : NearbyRefs()) {
		if (r == p) continue;
		double d = game::DistanceM(center, game::PosM(r));
		if (d > radius) continue;
		Info info = Describe(r);
		if (info.kind.empty()) continue;
		if (!kinds.empty() && std::find(kinds.begin(), kinds.end(), info.kind) == kinds.end()) continue;
		found.emplace_back(d, ObjectJson(r, info, d));
	}
	std::sort(found.begin(), found.end(), [](auto& a, auto& b) { return a.first < b.first; });
	bool truncated = found.size() > size_t(limit);
	if (truncated) found.resize(size_t(limit));
	json list = json::array();
	for (auto& [d, o] : found) list.push_back(std::move(o));
	json payload = {{"world", game::WorldName(p)}, {"objects", list}, {"truncated", truncated}};
	// Aberto/fechado de porta e contêiner: GetOpenState pelo Papyrus (verbo open_state), em lote; a resposta espera até
	// 1,5 s. Sem Papyrus (ou sem resposta) os estados ficam "".
	std::vector<papyrus::Arg> args = {papyrus::Arg::Float(0.0f)};
	std::vector<size_t> at;
	for (size_t i = 0; i < payload["objects"].size(); ++i) {
		const json& o = payload["objects"][i];
		std::string kind = o.value("kind", "");
		if (kind != "door" && kind != "container") continue;
		TESObjectREFR* r = game::RefById(o.value("id", ""));
		if (!r) continue;
		args.push_back(papyrus::Arg::Form(r));
		at.push_back(i);
	}
	if (at.empty()) return rt.ReplyPayload(id, "objects", payload);
	args[0] = papyrus::Arg::Float(float(at.size()));
	papyrus::SendOrder("open_state", std::move(args), [id, payload, at](const papyrus::Done& d) mutable {
		if (d.ok) {
			size_t k = 0, start = 0;
			const std::string& s = d.state;
			while (k < at.size() && start <= s.size()) {
				size_t comma = s.find(',', start);
				std::string v = s.substr(start, comma == std::string::npos ? std::string::npos : comma - start);
				const char* st = (v == "1" || v == "2") ? "open" : (v == "3" || v == "4") ? "closed" : "";
				payload["objects"][at[k]]["state"] = st;
				++k;
				if (comma == std::string::npos) break;
				start = comma + 1;
			}
		} else {
			log::Debug("get_objects: open_state sem resposta ({})", d.reason);
		}
		Runtime::Get().ReplyPayload(id, "objects", payload);
	}, 1500);
}

void OnPlayerTask(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	if (pj::Has(b, "activate")) {
		const json& o = b["activate"];
		std::string eid = pj::S(o, "entityId");
		TESObjectREFR* t = nullptr;
		if (!eid.empty()) {
			t = game::RefById(eid);
		} else if (pj::Has(o, "position")) {
			auto v = pj::Vec3Of(o, "position");
			t = Nearest(v.x, v.y, v.z, 2.0, p);
		} else if (UInt32 c = player::CrosshairRef()) {
			t = game::RefById(game::RefId(c));
		}
		rt.Reply(id, Code::Ok, "", {{"accepted", pj::Bool(true)}, {"action", pj::Str("activate")}});
		Result res;
		if (!t) res.reason = "not_found";
		else if (game::DistanceM(p, t) > kActivateRangeM) res.reason = "too_far";
		else res = Activate(p, t);
		json data = res.data;
		data["action"] = pj::Str("activate");
		data["success"] = pj::Bool(res.ok);
		if (!res.ok) data["reason"] = pj::Str(res.reason);
		if (!data.contains("items")) data["items"] = pj::StrList({});
		if (t && !data.contains("target")) data["target"] = pj::Str(game::RefId(t));
		rt.Emit("player.task_finished", game::RefId(p), t ? game::RefId(t) : "", data);
	} else if (pj::Has(b, "craft")) {
		const json& o = b["craft"];
		Result res = Craft(p, pj::S(o, "item"), int(pj::I64(o, "count", 1)), pj::S(o, "station"));
		json data = res.data;
		data["action"] = pj::Str("craft");
		data["success"] = pj::Bool(res.ok);
		if (!res.ok) data["reason"] = pj::Str(res.reason);
		if (!data.contains("count")) data["count"] = pj::Int(0);
		if (!data.contains("missing")) data["missing"] = pj::StrList({});
		rt.Reply(id, Code::Ok, "", data);
	} else if (pj::Has(b, "stop")) {
		// As ações do Skyrim terminam na hora (activate, craft): não há tarefa longa para largar.
		rt.Reply(id, Code::Ok, "", {{"action", pj::Str("stop")}, {"stopped", pj::Bool(true)}});
	} else {
		rt.Fail(id, Code::Unsupported, "ação do jogador não suportada no Skyrim (só activate, craft e stop)");
	}
}

// Capacidades deste módulo e se já passaram no jogo (comprovacao/VERIFICACAO.md). Só as verificadas entram no Hello;
// [dev] declare_unverified = true declara todas.
struct CapInfo {
	const char* name;
	bool verified;
};
constexpr CapInfo kCaps[] = {
	{"world.objects", true},      // verificado v0.4
	{"player.autopilot", true},    // só activate e stop (verificado v0.4: baú)
	{"player.tasks", true},        // só craft e stop (verificado v0.4: forja)
};

}  // namespace

json Capabilities(bool includeUnverified)
{
	json caps = json::array();
	for (const CapInfo& c : kCaps) {
		if (!c.verified && !includeUnverified) continue;
		json cap = {{"name", c.name}, {"version", 1}};
		std::string n = c.name;
		if (n == "world.objects") {
			cap["params"] = {{"max_radius_m", pj::Dbl(64)}, {"default_radius_m", pj::Dbl(16)}, {"max_limit", pj::Int(256)},
				{"kinds", pj::StrList({"door", "container", "corpse", "ore_vein", "station", "light", "lever", "button", "bed", "item", "other"})},
				{"stations", pj::StrList(StationTypes())}};
		} else if (n == "player.autopilot") {
			cap["params"] = {{"actions", pj::StrList({"activate", "stop"})},
				{"description", pj::Str("Skyrim: só activate (como o E, até 4 m; contêiner/corpo = saque, veio = minerar) e stop")}};
		} else if (n == "player.tasks") {
			cap["params"] = {{"actions", pj::StrList({"craft", "stop"})}, {"stations", pj::StrList(StationTypes())}};
		}
		caps.push_back(cap);
	}
	return caps;
}

void Register(Runtime& rt)
{
	rt.RegisterHandler("getObjects", OnGetObjects);
	rt.RegisterHandler("playerTask", OnPlayerTask);
}

}  // namespace mb::objects
