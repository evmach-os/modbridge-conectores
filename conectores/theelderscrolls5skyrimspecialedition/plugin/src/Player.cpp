// Player.cpp — protagonista (M2): player.query, movement, jump, attack, use_item, look (mira suave 1.3), teleport,
// chat, inventory, equip.
#include "Entities.h"
#include "Game.h"
#include "Input.h"
#include "Log.h"
#include "Runtime.h"

#include "skse64/PapyrusEvents.h"
#include "skse64/GameMenus.h"

#include <set>

namespace mb::player {

namespace {
using ExtraTypeFn = UInt32 (*)(const BSExtraData*);
// Lista de extras tem item Worn/WornLeft? Percorre pelos itens (BSExtraData::GetType, virtual índice 1): o
// HasType/GetByType do SKSE leem o campo de presença, que não bate com esta versão para esses tipos (conferido em
// jogo: Worn dava falso com o avatar vestido).
BSExtraData* ExtraOf(BaseExtraList* x, UInt32 type)
{
	__try {
		int guard = 0;
		for (BSExtraData* it = x->m_data; it && guard < 64; it = it->next, ++guard) {
			if (((*reinterpret_cast<ExtraTypeFn**>(it))[1](it) & 0xFF) == type) return it;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return nullptr;
}
bool HasExtra(BaseExtraList* x, UInt32 type) { return ExtraOf(x, type) != nullptr; }
}  // namespace

namespace {

using pj::Code;

// ---- mira suave (CONTRACTS §16.3) ----
struct Look {
	uint64_t requestId = 0;
	double fromYaw = 0, fromPitch = 0;
	double toYaw = 0, toPitch = 0;
	std::string entityId;  // acompanha o alvo durante o giro
	int64_t startMs = 0, durationMs = 0;
	bool active = false;
};
Look g_look;

constexpr double kEyeHeightM = 1.65;   // olhos do jogador acima da posição (pés)
constexpr double kTargetHeightM = 1.3; // ponto mirado num ator (peito/cabeça)

double NormYaw(double d)
{
	d = std::fmod(d, 360.0);
	return d < 0 ? d + 360.0 : d;
}

double ShortestDelta(double from, double to)
{
	double d = std::fmod(to - from + 540.0, 360.0) - 180.0;
	return d;
}

void ApplyRotation(double yaw, double pitch)
{
	PlayerCharacter* p = game::Player();
	if (!p) return;
	pitch = std::clamp(pitch, -89.0, 89.0);
	p->rot.z = static_cast<float>(DegToRad(NormYaw(yaw)));
	p->rot.x = static_cast<float>(DegToRad(pitch));
}

// yaw/pitch (graus) do olho do jogador até um ponto (metros).
std::pair<double, double> AimAt(double x, double y, double z)
{
	auto p = game::PosM(game::Player());
	double dx = x - p.x, dy = y - p.y, dz = z - (p.z + kEyeHeightM);
	double yaw = RadToDeg(std::atan2(dx, dy));
	double horiz = std::sqrt(dx * dx + dy * dy);
	double pitch = -RadToDeg(std::atan2(dz, horiz));
	return {NormYaw(yaw), pitch};
}

std::optional<std::pair<double, double>> AimAtEntity(const std::string& id)
{
	TESObjectREFR* ref = game::RefById(id);
	if (!ref || ref == game::Player()) return std::nullopt;
	auto pos = game::PosM(ref);
	bool actor = ref->formType == kFormType_Character;
	return AimAt(pos.x, pos.y, pos.z + (actor ? kTargetHeightM : 0.0));
}

void FinishLook(bool replaced)
{
	if (!g_look.active) return;
	PlayerCharacter* p = game::Player();
	json data = {{"yaw", pj::Dbl(p ? game::YawDeg(p) : g_look.toYaw)}, {"pitch", pj::Dbl(p ? game::PitchDeg(p) : g_look.toPitch)},
		{"duration_ms", pj::Int(g_look.durationMs)}};
	if (replaced) data["replaced"] = pj::Bool(true);
	Runtime::Get().Reply(g_look.requestId, Code::Ok, replaced ? "substituído por outro look" : "", data);
	g_look.active = false;
}

void OnLook(uint64_t id, const json& b, const json&)
{
	PlayerCharacter* p = game::Player();
	double curYaw = game::YawDeg(p), curPitch = game::PitchDeg(p);
	double yaw = curYaw, pitch = curPitch;
	std::string entityId;
	if (pj::Has(b, "rotation")) {
		yaw = pj::F64(b["rotation"], "yaw");
		pitch = pj::F64(b["rotation"], "pitch");
	} else if (pj::Has(b, "delta")) {
		yaw = curYaw + pj::F64(b["delta"], "yaw");
		pitch = curPitch + pj::F64(b["delta"], "pitch");
	} else if (pj::Has(b, "position")) {
		auto v = pj::Vec3Of(b, "position");
		std::tie(yaw, pitch) = AimAt(v.x, v.y, v.z);
	} else if (pj::Has(b, "entityId")) {
		entityId = pj::S(b, "entityId");
		auto aim = AimAtEntity(entityId);
		if (!aim) {
			Runtime::Get().Fail(id, Code::NotFound, "entidade não encontrada: " + entityId);
			return;
		}
		std::tie(yaw, pitch) = *aim;
	} else {
		Runtime::Get().Fail(id, Code::InvalidArgument, "look sem alvo (rotation, delta, position ou entity_id)");
		return;
	}
	pitch = std::clamp(pitch, -89.0, 89.0);

	int64_t duration;
	if (pj::Has(b, "durationMs")) {
		duration = std::clamp<int64_t>(pj::I64(b, "durationMs"), 0, 5000);
	} else {
		// Automático como no Minecraft: 100 a 250 ms conforme o ângulo.
		double angle = std::max(std::fabs(ShortestDelta(curYaw, yaw)), std::fabs(pitch - curPitch));
		duration = static_cast<int64_t>(100.0 + 150.0 * std::min(1.0, angle / 180.0));
	}

	FinishLook(true);
	if (duration == 0) {
		ApplyRotation(yaw, pitch);
		Runtime::Get().Reply(id, Code::Ok, "", {{"yaw", pj::Dbl(NormYaw(yaw))}, {"pitch", pj::Dbl(pitch)}, {"duration_ms", pj::Int(0)}});
		return;
	}
	g_look = {id, curYaw, curPitch, NormYaw(yaw), pitch, entityId, NowMs(), duration, true};
}

void UpdateLook(int64_t now)
{
	if (!g_look.active) return;
	if (!game::InWorld()) {
		FinishLook(false);
		return;
	}
	if (!g_look.entityId.empty()) {
		if (auto aim = AimAtEntity(g_look.entityId)) {
			g_look.toYaw = aim->first;
			g_look.toPitch = std::clamp(aim->second, -89.0, 89.0);
		}
	}
	double t = std::clamp(double(now - g_look.startMs) / double(g_look.durationMs), 0.0, 1.0);
	double e = t * t * (3.0 - 2.0 * t);  // acelera e freia (smoothstep)
	double yaw = g_look.fromYaw + ShortestDelta(g_look.fromYaw, g_look.toYaw) * e;
	double pitch = g_look.fromPitch + (g_look.toPitch - g_look.fromPitch) * e;
	ApplyRotation(yaw, pitch);
	if (t >= 1.0) FinishLook(false);
}

// ---- inventário (CONTRACTS §16.4) ----

std::vector<std::string> KindsOf(TESForm* f)
{
	std::vector<std::string> k;
	if (!f) return k;
	switch (f->formType) {
		case kFormType_Weapon: {
			auto w = static_cast<TESObjectWEAP*>(f);
			switch (w->gameData.type) {
				case TESObjectWEAP::GameData::kType_OneHandSword:
				case TESObjectWEAP::GameData::kType_TwoHandSword: k = {"sword", "melee", "weapon"}; break;
				case TESObjectWEAP::GameData::kType_OneHandAxe:
				case TESObjectWEAP::GameData::kType_TwoHandAxe: k = {"axe", "melee", "weapon"}; break;
				case TESObjectWEAP::GameData::kType_Bow: k = {"bow", "ranged", "weapon"}; break;
				case TESObjectWEAP::GameData::kType_CrossBow: k = {"crossbow", "ranged", "weapon"}; break;
				case TESObjectWEAP::GameData::kType_Staff: k = {"ranged", "weapon"}; break;
				default: k = {"melee", "weapon"}; break;
			}
			break;
		}
		case kFormType_Ammo: k = {"ammo", "arrow"}; break;
		case kFormType_Armor: {
			auto a = static_cast<TESObjectARMO*>(f);
			if (a->bipedObject.GetSlotMask() & BGSBipedObjectForm::kPart_Shield) k = {"shield", "armor"};
			else k = {"armor"};
			break;
		}
		case kFormType_Potion: {
			auto p = static_cast<AlchemyItem*>(f);
			if (p->IsFood()) k = {"food"};
			else if (p->IsPoison()) k = {"potion", "poison"};
			else k = {"potion"};
			break;
		}
		case kFormType_Ingredient: k = {"ingredient"}; break;
		case kFormType_ScrollItem: k = {"scroll"}; break;
		case kFormType_Book: k = {"book"}; break;
		case kFormType_SoulGem: k = {"soul_gem"}; break;
		case kFormType_Key: k = {"key"}; break;
		case kFormType_Spell: k = {"spell"}; break;
		default: k = {"misc"}; break;
	}
	return k;
}

struct Item {
	TESForm* form = nullptr;
	int count = 0;
	bool worn = false, wornLeft = false;
	int hotkey = -1;
};

std::vector<Item> Inventory(TESObjectREFR* actor)
{
	std::vector<Item> items;
	std::unordered_map<UInt32, size_t> index;
	auto add = [&](TESForm* f, int n) -> Item& {
		auto it = index.find(f->formID);
		if (it == index.end()) {
			index[f->formID] = items.size();
			items.push_back({f, 0});
			return items.back();
		}
		return items[it->second];
	};
	if (auto base = DYNAMIC_CAST(actor->baseForm, TESForm, TESContainer)) {
		for (UInt32 i = 0; i < base->numEntries; ++i) {
			auto e = base->entries[i];
			if (e && e->form && e->form->formType != kFormType_LeveledItem) add(e->form, 0).count += e->count;
		}
	}
	auto changes = static_cast<ExtraContainerChanges*>(actor->extraData.GetByType(kExtraData_ContainerChanges));
	if (changes && changes->data && changes->data->objList) {
		for (auto it = changes->data->objList->Begin(); !it.End(); ++it) {
			InventoryEntryData* e = it.Get();
			if (!e || !e->type || e->type->formType == kFormType_LeveledItem) continue;
			Item& item = add(e->type, 0);
			item.count += e->countDelta;
			if (e->extendDataList) {
				for (auto xl = e->extendDataList->Begin(); !xl.End(); ++xl) {
					BaseExtraList* x = xl.Get();
					if (!x) continue;
					if (HasExtra(x, kExtraData_Worn)) item.worn = true;
					if (HasExtra(x, kExtraData_WornLeft)) item.wornLeft = true;
					if (auto hk = static_cast<ExtraHotkey*>(ExtraOf(x, kExtraData_Hotkey)); hk && hk->hotkey >= 0) item.hotkey = hk->hotkey;
				}
			}
		}
	}
	std::vector<Item> out;
	for (auto& i : items) {
		// ARMO não jogável (flag 0x4 do registro: peles e o avatar vestido da companheira) não é item: fica fora da
		// lista, do saque e do peso.
		if (i.form->formType == kFormType_Armor && (i.form->flags & 0x4)) continue;
		if (i.count > 0) out.push_back(i);
	}
	return out;
}

json ItemJson(TESForm* f, int count, int slot, const char* hand = nullptr)
{
	if (!f) return {{"slot", slot}, {"id", ""}, {"name", ""}, {"count", 0}, {"maxCount", 0}, {"kinds", json::array()}};
	json extra = {{"form_type", pj::Int(f->formType)}};
	if (hand) extra["hand"] = pj::Str(hand);
	return {{"slot", slot}, {"id", game::FormKey(f)}, {"name", game::FormName(f)}, {"count", count}, {"maxCount", 0},
		{"kinds", KindsOf(f)}, {"extra", extra}};
}

void OnGetInventory(uint64_t id, const json&, const json&)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	auto items = Inventory(p);
	json hotbar = json::array();
	MagicFavorites* fav = MagicFavorites::GetSingleton();
	for (int s = 0; s < 8; ++s) {
		const Item* found = nullptr;
		for (auto& i : items) {
			if (i.hotkey == s) found = &i;
		}
		if (found) {
			hotbar.push_back(ItemJson(found->form, found->count, s));
		} else if (TESForm* spell = fav ? fav->GetSpell(static_cast<SInt8>(s)) : nullptr) {
			hotbar.push_back(ItemJson(spell, 1, s));
		} else {
			hotbar.push_back(ItemJson(nullptr, 0, s));
		}
	}
	TESForm* right = p->GetEquippedObject(false);
	TESForm* left = p->GetEquippedObject(true);
	json armor = json::array();
	json backpack = json::array();
	int slot = 8;
	for (auto& i : items) {
		if (i.worn && i.form->formType == kFormType_Armor) {
			armor.push_back(ItemJson(i.form, i.count, -1));
			if (static_cast<TESObjectARMO*>(i.form)->bipedObject.GetSlotMask() & BGSBipedObjectForm::kPart_Shield) continue;
			continue;
		}
		json it = ItemJson(i.form, i.count, slot++);
		it["extra"]["equipped"] = pj::Bool(i.worn || i.wornLeft);
		if (i.hotkey >= 0) it["extra"]["hotkey"] = pj::Int(i.hotkey);
		backpack.push_back(it);
	}
	// Mão principal = direita (o slot selecionado não existe no Skyrim: -1), mão secundária = esquerda.
	json state = {
		{"player", rt.Ref(game::RefId(p))},
		{"hotbar", hotbar},
		{"selectedSlot", -1},
		{"mainHand", ItemJson(right, right ? 1 : 0, -1, "right")},
		{"offHand", ItemJson(left, left ? 1 : 0, -1, "left")},
		{"armor", armor},
		{"backpack", backpack},
		{"food", 0.0},
		{"maxFood", 0.0},
		{"saturation", 0.0},
		{"extra", {{"gold", pj::Int(0)}, {"carry_weight", pj::Dbl(game::AvCurrent(p, game::kAV_CarryWeight))}}},
	};
	for (auto& i : items) {
		if (i.form->formID == 0xF) state["extra"]["gold"] = pj::Int(i.count);  // Gold001
	}
	rt.ReplyPayload(id, "inventory", state);
}

bool Equip(Actor* actor, TESForm* form, BGSEquipSlot* slot)
{
	EquipManager* em = EquipManager::GetSingleton();
	if (!em || !form) return false;
	CALL_MEMBER_FN(em, EquipItem)(actor, form, nullptr, 1, slot, true, false, false, nullptr);
	return true;
}

void OnSelectSlot(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	// JSON canônico do proto3: slot 0 não vem no payload (conferido em jogo: "SelectSlot 0" era recusado).
	int64_t slot = pj::I64(b, "slot", 0);
	if (slot < 0 || slot > 7) {
		rt.Fail(id, Code::InvalidArgument, "slot fora de 0..7 (favoritos com atalho 1 a 8)");
		return;
	}
	PlayerCharacter* p = game::Player();
	for (auto& i : Inventory(p)) {
		if (i.hotkey == slot) {
			Equip(p, i.form, nullptr);
			rt.Reply(id, Code::Ok, "", {{"slot", pj::Int(slot)}, {"item", pj::Str(game::FormKey(i.form))}});
			return;
		}
	}
	MagicFavorites* fav = MagicFavorites::GetSingleton();
	if (TESForm* spell = fav ? fav->GetSpell(static_cast<SInt8>(slot)) : nullptr) {
		// Magia/grito: o ActorEquipManager::EquipSpell não está no SKSE; usa o EquipSpell/EquipShout do console
		// (mão direita para magias; grito no slot de poder).
		bool shout = spell->formType == kFormType_Shout;
		char cmd[64];
		std::snprintf(cmd, sizeof(cmd), shout ? "equipshout %08X" : "equipspell %08X right", spell->formID);
		if (!game::ConsoleAvailable() || !game::ExecuteConsole(cmd, p)) {
			rt.Fail(id, Code::Error, "o atalho é uma magia/grito e o console do jogo não está disponível para equipar",
				{{"item", pj::Str(game::FormKey(spell))}});
			return;
		}
		rt.Reply(id, Code::Ok, "", {{"slot", pj::Int(slot)}, {"item", pj::Str(game::FormKey(spell))},
			{"kind", pj::Str(shout ? "shout" : "spell")}});
		return;
	}
	rt.Reply(id, Code::Ok, "atalho vazio", {{"slot", pj::Int(slot)}, {"item", pj::Str("")}});
}

void OnSwapHands(uint64_t id, const json&, const json&)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	TESForm* right = p->GetEquippedObject(false);
	TESForm* left = p->GetEquippedObject(true);
	auto oneHanded = [](TESForm* f) {
		if (!f || f->formType != kFormType_Weapon) return false;
		auto t = static_cast<TESObjectWEAP*>(f)->gameData.type;
		return t >= TESObjectWEAP::GameData::kType_HandToHandMelee && t <= TESObjectWEAP::GameData::kType_OneHandMace;
	};
	if ((right && !oneHanded(right)) || (left && !oneHanded(left)) || (!right && !left)) {
		rt.Fail(id, Code::Error, "só troca armas de uma mão (magias, escudo e armas de duas mãos não trocam de mão)");
		return;
	}
	EquipManager* em = EquipManager::GetSingleton();
	if (right) CALL_MEMBER_FN(em, UnequipItem)(p, right, nullptr, 1, GetRightHandSlot(), false, false, true, false, nullptr);
	if (left) CALL_MEMBER_FN(em, UnequipItem)(p, left, nullptr, 1, GetLeftHandSlot(), false, false, true, false, nullptr);
	if (left) Equip(p, left, GetRightHandSlot());
	if (right) Equip(p, right, GetLeftHandSlot());
	rt.Reply(id, Code::Ok, "", {{"main_hand", pj::Str(game::FormKey(left))}, {"off_hand", pj::Str(game::FormKey(right))}});
}

// ---- outros ----

// Referência na mira (evento de mira do SKSE, kDispatcher_CrosshairEvent). Usada em extra.crosshair_target e como
// alvo padrão do companion.interact sem entity_id.
std::atomic<UInt32> g_crosshair{0};

class CrosshairSink : public BSTEventSink<SKSECrosshairRefEvent> {
public:
	EventResult ReceiveEvent(SKSECrosshairRefEvent* ev, EventDispatcher<SKSECrosshairRefEvent>*) override
	{
		g_crosshair = (ev && ev->crosshairRef) ? ev->crosshairRef->formID : 0;
		return kEvent_Continue;
	}
};
CrosshairSink g_crosshairSink;

void OnGetPlayers(uint64_t id, const json&, const json&)
{
	json players = json::array();
	json st = entities::State(game::Player(), {true, true});
	if (UInt32 c = g_crosshair.load()) st["extra"]["crosshair_target"] = pj::Str(game::RefId(c));
	players.push_back(st);
	Runtime::Get().ReplyPayload(id, "players", {{"players", players}});
}

void OnSetMovement(uint64_t id, const json& b, const json&)
{
	float forward = static_cast<float>(pj::F64(b, "forward"));
	float strafe = static_cast<float>(pj::F64(b, "strafe"));
	bool sprint = pj::B(b, "sprint");
	bool sneak = pj::B(b, "sneak");
	int64_t duration = pj::I64(b, "durationMs");
	input::SetMovement(forward, strafe, sprint, duration > 0 ? NowMs() + duration : 0);
	input::SetSneak(sneak);
	Runtime::Get().Reply(id, Code::Ok, "", {{"forward", pj::Dbl(forward)}, {"strafe", pj::Dbl(strafe)}});
}

void OnJump(uint64_t id, const json&, const json&)
{
	input::Press(input::kJump, 50);
	Runtime::Get().Reply(id, Code::Ok, "");
}

void OnAttack(uint64_t id, const json& b, const json&)
{
	std::string target = pj::S(b, "targetId");
	if (!target.empty()) {
		auto aim = AimAtEntity(target);
		if (!aim) {
			Runtime::Get().Fail(id, Code::NotFound, "alvo não encontrado: " + target);
			return;
		}
		FinishLook(true);
		ApplyRotation(aim->first, aim->second);
	}
	// Golpe leve: toque curto no botão da mão direita (segurar ~600 ms vira golpe forte: use_item com hold_ms).
	input::Press(input::kRightHand, 120);
	Runtime::Get().Reply(id, Code::Ok, "", {{"hand", pj::Str("right")}});
}

void OnUseItem(uint64_t id, const json& b, const json&)
{
	std::string hand = pj::S(b, "hand", "main");
	int64_t hold = std::clamp<int64_t>(pj::I64(b, "holdMs"), 0, 30000);
	const char* button = hand == "off" ? input::kLeftHand : input::kRightHand;
	input::Press(button, hold > 0 ? hold : 120);
	Runtime::Get().Reply(id, Code::Ok, "", {{"hand", pj::Str(hand == "off" ? "left" : "right")}, {"hold_ms", pj::Int(hold)}});
}

void OnTeleport(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string entityId = pj::S(b, "entityId");
	TESObjectREFR* ref = game::RefById(entityId);
	if (!ref || !ref->parentCell) {
		rt.Fail(id, Code::NotFound, "entidade não encontrada: " + entityId);
		return;
	}
	auto v = pj::Vec3Of(b, "position");
	NiPoint3 pos(static_cast<float>(v.x * kUnitsPerMeter), static_cast<float>(v.y * kUnitsPerMeter),
		static_cast<float>(v.z * kUnitsPerMeter));
	NiPoint3 rot = ref->rot;
	if (!pj::B(b, "keepRotation") && pj::Has(b, "rotation")) {
		rot.z = static_cast<float>(DegToRad(pj::F64(b["rotation"], "yaw")));
		rot.x = static_cast<float>(DegToRad(pj::F64(b["rotation"], "pitch")));
	}
	TESObjectCELL* cell = ref->parentCell;
	TESWorldSpace* ws = game::Worldspace(ref);
	std::string world = pj::S(b, "world");
	if (!world.empty() && world != game::WorldName(ref)) {
		TESForm* f = LookupFormByEditorID(world.c_str());
		if (!f) f = game::FormByKey(world);
		if (f && f->formType == kFormType_WorldSpace) {
			ws = static_cast<TESWorldSpace*>(f);
			cell = nullptr;
		} else if (f && f->formType == kFormType_Cell) {
			cell = static_cast<TESObjectCELL*>(f);
			ws = nullptr;
		} else {
			rt.Fail(id, Code::NotFound, "mundo não encontrado: " + world + " (EditorID do espaço de mundo ou da célula)");
			return;
		}
	} else if (!game::IsInterior(cell)) {
		cell = nullptr;  // exterior: o jogo acha a célula pela posição no espaço de mundo
	}
	UInt32 nullHandle = *g_invalidRefHandle;
	MoveRefrToPosition(ref, &nullHandle, cell, ws, &pos, &rot);
	if (ref == game::Player()) FinishLook(true);
	rt.Reply(id, Code::Ok, "", {{"position", pj::VecValue(v.x, v.y, v.z)}});
}

void OnChat(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string msg = pj::S(b, "message");
	if (msg.rfind("//", 0) == 0) {
		// [dev] chat_input: entrada por dentro do jogo para os roteiros de teste (o jogo roda sem foco).
		if (!rt.config.devChatInput) {
			rt.Fail(id, Code::Unsupported, "//press e //close só com [dev] chat_input = true");
			return;
		}
		std::string rest = msg.substr(2);
		if (rest.rfind("press ", 0) == 0) {
			std::string ev = rest.substr(6);
			int64_t hold = 120;
			if (auto sp = ev.find_last_of(' '); sp != std::string::npos && sp + 1 < ev.size() &&
			                                     ev.find_first_not_of("0123456789", sp + 1) == std::string::npos) {
				hold = std::stoll(ev.substr(sp + 1));
				ev = ev.substr(0, sp);
			}
			static std::set<std::string> names;   // BSFixedString do Press guarda o ponteiro: mantém o texto vivo
			const char* name = names.insert(ev).first->c_str();
			input::Press(name, hold);
			rt.Reply(id, Code::Ok, "", {{"pressed", pj::Str(ev)}, {"hold_ms", pj::Int(hold)}});
			return;
		}
		if (rest.rfind("close ", 0) == 0) {
			std::string menu = rest.substr(6);
			UIManager* ui = UIManager::GetSingleton();
			if (!ui) {
				rt.Fail(id, Code::Unavailable, "UIManager indisponível");
				return;
			}
			BSFixedString name(menu.c_str());
			CALL_MEMBER_FN(ui, AddMessage)(&name, UIMessage::kMessage_Close, nullptr);
			rt.Reply(id, Code::Ok, "", {{"closed", pj::Str(menu)}});
			return;
		}
		rt.Fail(id, Code::InvalidArgument, "use //press <evento> [ms] ou //close <menu>");
		return;
	}
	if (!msg.empty() && msg[0] == '/') {
		std::string cmd = msg.substr(1);
		if (!game::ConsoleAvailable()) {
			rt.Fail(id, Code::Unsupported, "console indisponível nesta versão do jogo (assinatura não encontrada)");
			return;
		}
		bool ok = game::ExecuteConsole(cmd);
		if (ok) rt.Reply(id, Code::Ok, "", {{"command", pj::Str(cmd)}, {"executed", pj::Bool(true)}});
		else rt.Fail(id, Code::Error, "falha ao executar o comando de console");
		return;
	}
	game::Notify(msg);
	rt.Emit("player.chat", game::RefId(game::Player()), "", {{"message", pj::Str(msg)}, {"shown", pj::Str("notification")}});
	rt.Reply(id, Code::Ok, "", {{"shown", pj::Str("notification")}});
}

}  // namespace

void Register(Runtime& rt)
{
	rt.RegisterHandler("getPlayers", OnGetPlayers);
	rt.RegisterHandler("setMovement", OnSetMovement);
	rt.RegisterHandler("look", OnLook);
	rt.RegisterHandler("jump", OnJump);
	rt.RegisterHandler("attack", OnAttack);
	rt.RegisterHandler("useItem", OnUseItem);
	rt.RegisterHandler("teleport", OnTeleport);
	rt.RegisterHandler("chat", OnChat);
	rt.RegisterHandler("getInventory", OnGetInventory);
	rt.RegisterHandler("selectSlot", OnSelectSlot);
	rt.RegisterHandler("swapHands", OnSwapHands);
	if (rt.messaging) {
		if (auto d = static_cast<EventDispatcher<SKSECrosshairRefEvent>*>(
				rt.messaging->GetEventDispatcher(SKSEMessagingInterface::kDispatcher_CrosshairEvent))) {
			d->AddEventSink(&g_crosshairSink);
		}
	}
}

UInt32 CrosshairRef() { return g_crosshair.load(); }

// O item está vestido (lista crua, inclusive ARMO não jogável)?

bool IsWorn(TESObjectREFR* ref, TESForm* form)
{
	auto changes = ref ? static_cast<ExtraContainerChanges*>(ref->extraData.GetByType(kExtraData_ContainerChanges)) : nullptr;
	if (!changes || !changes->data || !changes->data->objList || !form) return false;
	for (auto it = changes->data->objList->Begin(); !it.End(); ++it) {
		InventoryEntryData* e = it.Get();
		if (!e || e->type != form || !e->extendDataList) continue;
		for (auto xl = e->extendDataList->Begin(); !xl.End(); ++xl) {
			BaseExtraList* x = xl.Get();
			if (x && (HasExtra(x, kExtraData_Worn) || HasExtra(x, kExtraData_WornLeft))) return true;
		}
	}
	return false;
}

std::vector<std::pair<TESForm*, int>> Items(TESObjectREFR* ref)
{
	std::vector<std::pair<TESForm*, int>> out;
	if (!ref) return out;
	for (auto& i : Inventory(ref)) out.emplace_back(i.form, i.count);
	return out;
}

void Update(int64_t now) { UpdateLook(now); }

void OnWorldChanged() { FinishLook(true); }

}  // namespace mb::player
