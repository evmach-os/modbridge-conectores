#include "Coop.h"

#include "CoopCombat.h"
#include "Entities.h"
#include "Game.h"
#include "Log.h"
#include "Objects.h"
#include "Runtime.h"
#include "Signatures.h"
#include "Text.h"

#include "skse64/NiNodes.h"
#include "skse64/NiObjects.h"
#include "skse64/PapyrusWornObject.h"

#include <algorithm>
#include <cmath>

namespace mb::coop {

namespace {

using pj::Code;

// Já conferidas em jogo com dois jogadores? Até lá só entram no Hello com [dev] declare_unverified = true.
struct CapInfo {
	const char* name;
	bool verified;
};
constexpr CapInfo kCaps[] = {
	{"coop.pose", false},
	{"coop.puppet", false},
	{"coop.combat", false},
};

// CoopPoseFlag (coop.proto)
enum PoseFlag : UInt32 {
	kRunning = 1, kSprinting = 2, kSneaking = 4, kSwimming = 8, kAirborne = 16, kWeaponDrawn = 32, kBlocking = 64,
	kDowned = 128, kTeleported = 256,
};

constexpr UInt32 kPlayerRef = 0x14;
constexpr UInt32 kGold = 0x0F;               // Skyrim.esm: Gold001
constexpr UInt32 kRefDisabled = 0x800;
constexpr UInt32 kRefTemporary = 0x4000;     // o registro de mudanças do save ignora a referência (conferido no executável)
constexpr UInt32 kExtraBlockActivation = 1;  // ExtraFlags: o BlockActivation do Papyrus
constexpr UInt8 kShieldSlotBit = 9;          // slot 39
constexpr size_t kPauseCounter = 0x160;      // MenuManager::numPauseGame
constexpr double kRunMps = 2.6;
constexpr double kTeleportMps = 60.0;
constexpr int64_t kStaleMs = 1000;           // sem pose nova: parado
constexpr int64_t kPredictMs = 150;          // previsão pela velocidade, no máximo
constexpr int64_t kSettleMs = 400;           // 3D novo: espera antes de suspender a IA (o equipamento entra antes)
constexpr double kCellUnits = 4096.0;

// ---- estado ----

std::atomic<bool> g_active{false};
bool g_resolved = false;
bool g_stream = false;
int64_t g_periodMs = 30, g_interpolationMs = 75;
int64_t g_nextSend = 0;
UInt32 g_seq = 0;
bool g_suspended = false;        // um save está sendo gravado: o que prendia entidades do jogo está solto
int64_t g_resumeAt = 0;
bool g_releasePending = false;   // soltar assim que a tela de carregamento passar

struct Share {
	UInt32 key = 0, ref = 0, every = 1;
	bool has = false;
	NiPoint3 last{};
	int64_t lastAt = 0;
	std::string world;
	int teleported = 0;          // quadros que ainda levam o aviso
	double vx = 0, vy = 0, vz = 0;
	bool bashing = false, staggering = false, airborne = false;
	bool equipDirty = false;
	int64_t equipAt = 0;
	std::string equipSent;
};
std::map<UInt32, Share> g_shares;   // por chave

struct Pose {
	int64_t t = 0;                 // relógio de quem manda, já contínuo
	double x = 0, y = 0, z = 0, yaw = 0, pitch = 0, vx = 0, vy = 0, vz = 0;
	UInt32 flags = 0;
	bool jump = false;             // não deslizar até aqui
};

struct Puppet {
	UInt32 key = 0;
	UInt32 ref = 0;                // referência atual
	UInt32 publicId = 0;           // a que o host conhece (o jogo apaga boneco de célula descarregada; ele renasce com outra)
	bool created = false, actor = true;
	std::string name, base, appearance;
	NiPoint3 spawnPos{}, spawnRot{};
	json equip;                    // último puppet_equip
	bool equipDirty = false;
	std::string world;             // lugar da última pose
	UInt32 peer = 0;
	std::deque<Pose> poses;
	int64_t lastPoseAt = 0;
	int64_t nodeSince = 0;
	bool aiOff = false, hidden = false;
	UInt32 applied = 0;            // flags já passadas à animação
	bool moving = false;
	float speed = -1.0f;
	int cellX = INT_MIN, cellY = INT_MIN;
	bool dead = false;
	int64_t respawnAt = 0;
};
std::map<UInt32, Puppet> g_puppets;                  // por chave
std::unordered_map<UInt32, UInt32> g_puppetByRef;    // referência atual ou antiga → chave

struct Peer {
	bool has = false;
	UInt32 seq = 0, time = 0;
	int64_t t = 0;                 // time contínuo (o uint32 dá a volta)
	double offset = 0;             // relógio daqui - relógio dele, no menor atraso visto
	int64_t at = 0;
};
std::unordered_map<UInt32, Peer> g_peers;

std::unordered_set<UInt32> g_locks;                  // loot_lock
std::unordered_set<UInt32> g_guards;
std::unordered_map<UInt32, int64_t> g_quietDoors;    // porta aberta pelo co-op: o evento dela não volta

// Menus sem pausa: os que não param nada do próprio menu ao soltar o mundo.
const char* const kMenus[] = {"InventoryMenu", "MagicMenu", "ContainerMenu", "BarterMenu", "GiftMenu", "FavoritesMenu",
	"TweenMenu", "Journal Menu", "Console", "MessageBoxMenu"};
bool g_unpaused = false;
std::set<std::string> g_freed;     // menus abertos com a pausa tirada

std::string g_playerWorld;
bool g_gotoHeld = false;
std::vector<UInt32> g_leftover;    // bonecos que um save antigo diz ter

// Insumos vindos de outra thread.
struct Note {
	enum Kind { Activate, Equip, Door, Container, Action } kind;
	UInt32 a = 0, b = 0, c = 0, d = 0, e = 0;
	int64_t at = 0;
};
std::mutex g_notesMutex;
std::vector<Note> g_notes;
std::vector<Note> g_dropped;       // item largado à espera da referência

void Push(Note n)
{
	n.at = NowMs();
	std::lock_guard lock(g_notesMutex);
	if (g_notes.size() < 1024) g_notes.push_back(n);
}

// ---- ajudantes ----

TESObjectREFR* RefOf(UInt32 id)
{
	TESForm* f = id ? LookupFormByID(id) : nullptr;
	return f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
}
Actor* ActorOf(UInt32 id)
{
	TESForm* f = id ? LookupFormByID(id) : nullptr;
	return f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
}

Puppet* PuppetOfRef(UInt32 id)
{
	auto it = g_puppetByRef.find(id);
	if (it == g_puppetByRef.end()) return nullptr;
	auto p = g_puppets.find(it->second);
	return p == g_puppets.end() ? nullptr : &p->second;
}

// O id que o host conhece para uma referência daqui.
std::string PublicId(UInt32 id)
{
	if (!id) return {};
	Puppet* p = PuppetOfRef(id);
	return game::RefId(p ? p->publicId : id);
}

// A referência de um entity_id do host (vazio = nenhuma).
TESObjectREFR* Entity(const std::string& id)
{
	if (id.empty()) return nullptr;
	if (auto hex = game::ParseHex(id)) {
		if (Puppet* p = PuppetOfRef(*hex)) return RefOf(p->ref);
	}
	return game::RefById(id);
}

void EnableAI(Actor* a, bool on)
{
	if (a && sig::Has(sig::Id::ActorEnableAI)) sig::As<void (*)(Actor*, bool)>(sig::Id::ActorEnableAI)(a, on);
}

void SetPosition(Actor* a, const NiPoint3& pos)
{
	sig::As<void (*)(Actor*, const NiPoint3*, bool)>(sig::Id::ActorSetPosition)(a, &pos, true);
}

void SetAngle(TESObjectREFR* r, const NiPoint3& rot)
{
	sig::As<void (*)(TESObjectREFR*, const NiPoint3*)>(sig::Id::RefrSetAngle)(r, &rot);
}

void BlockActivation(TESObjectREFR* r, bool on)
{
	if (r && sig::Has(sig::Id::ExtraListSetFlags))
		sig::As<void (*)(BaseExtraList*, UInt32, bool)>(sig::Id::ExtraListSetFlags)(&r->extraData, kExtraBlockActivation, on);
}

// Tira do save: bit de temporária e o que já estava anotado como mudança (vtable 0x0B, RemoveChange).
bool ForgetChanges(TESObjectREFR* r)
{
	__try {
		r->flags |= kRefTemporary;
		using Fn = void (*)(TESForm*, UInt32);
		(*reinterpret_cast<Fn**>(r))[0x0B](r, 0xFFFFFFFF);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

void DeleteRef(TESObjectREFR* r)
{
	if (!r) return;
	game::ExecuteConsole("disable", r);
	game::ExecuteConsole("markfordelete", r);
}

void MoveTo(TESObjectREFR* r, const NiPoint3& pos, const NiPoint3& rot)
{
	PlayerCharacter* p = game::Player();
	NiPoint3 at = pos, turn = rot;
	UInt32 nullHandle = *g_invalidRefHandle;
	MoveRefrToPosition(r, &nullHandle, game::IsInterior(p->parentCell) ? p->parentCell : nullptr, game::Worldspace(p), &at, &turn);
}

bool Anim(TESObjectREFR* r, const char* name) { return game::SendAnimationEvent(r, name); }

double Wrap180(double d)
{
	d = std::fmod(d + 180.0, 360.0);
	return d < 0 ? d + 180.0 : d - 180.0;
}

bool IsRight(const std::string& hand) { return hand != "off" && hand != "left"; }

// A primeira ação abre a "sala": só então o dano é desviado.
void Open()
{
	if (g_active) return;
	g_active = true;
	if (combat::Supported()) combat::Install(nullptr);
	log::Info("co-op: ligado");
}

// ---- menus sem pausa ----

UInt32* PauseCounter()
{
	MenuManager* mm = MenuManager::GetSingleton();
	return mm ? reinterpret_cast<UInt32*>(reinterpret_cast<uint8_t*>(mm) + kPauseCounter) : nullptr;
}

IMenu* OpenMenu(const std::string& name)
{
	MenuManager* mm = MenuManager::GetSingleton();
	if (!mm) return nullptr;
	static std::map<std::string, BSFixedString> names;   // o texto fica no pool do jogo: um só por menu
	auto it = names.find(name);
	if (it == names.end()) it = names.emplace(name, BSFixedString(name.c_str())).first;
	return mm->IsMenuOpen(&it->second) ? mm->GetMenu(&it->second) : nullptr;
}

void UpdateMenus()
{
	UInt32* paused = PauseCounter();
	if (!paused) return;
	for (auto it = g_freed.begin(); it != g_freed.end();) it = OpenMenu(*it) ? std::next(it) : g_freed.erase(it);
	if (!g_unpaused || *paused == 0 || *paused > 32) return;
	for (const char* name : kMenus) {
		IMenu* m = OpenMenu(name);
		if (!m || !(m->flags & IMenu::kFlag_PausesGame) || *paused == 0) continue;
		m->flags &= ~UInt32(IMenu::kFlag_PausesGame);   // ao fechar, o jogo desconta só quem tem a marca
		--*paused;
		g_freed.insert(name);
	}
}

void RestoreMenus()
{
	g_unpaused = false;
	if (UInt32* paused = PauseCounter()) {
		for (auto& name : g_freed) {
			IMenu* m = OpenMenu(name);
			if (!m || (m->flags & IMenu::kFlag_PausesGame)) continue;
			m->flags |= IMenu::kFlag_PausesGame;
			++*paused;
		}
	}
	g_freed.clear();
}

// ---- jogador caído ----

void LockControls(bool lock)
{
	// andar e lutar presos; câmera, menus e diário livres.
	game::ExecuteConsole(lock ? "disableplayercontrols 1 1 0 0 1 0 1 0 0" : "enableplayercontrols");
}

void FallDown()
{
	PlayerCharacter* p = game::Player();
	combat::SetPlayerDowned(true);
	Anim(p, "bleedOutStart");
	LockControls(true);
	Runtime::Get().Emit("coop.downed", game::RefId(p), "", json::object());
}

void GetUp()
{
	combat::SetPlayerDowned(false);
	Anim(game::Player(), "bleedOutStop");
	LockControls(false);
}

void DieForReal()
{
	combat::SetPlayerDowned(false);
	LockControls(false);
	combat::Kill(game::Player());
}

// ---- bonecos ----

void ApplyEquip(Puppet& p, Actor* a)
{
	p.equipDirty = false;
	if (!p.created || !p.actor) return;   // entidade ligada: o inventário é do save dela
	if (!p.equip.is_object() && p.appearance.empty()) return;   // ainda não se sabe: fica com a roupa da base
	game::ExecuteConsole("removeallitems", a);
	EquipManager* em = EquipManager::GetSingleton();
	auto wear = [&](TESForm* f, BGSEquipSlot* slot) {
		if (!f || !em) return;
		char cmd[64];
		std::snprintf(cmd, sizeof(cmd), "additem %08X %d", f->formID, f->formType == kFormType_Ammo ? 20 : 1);
		game::ExecuteConsole(cmd, a);
		CALL_MEMBER_FN(em, EquipItem)(a, f, nullptr, 1, slot, false, true, false, nullptr);
	};
	// "0xFF..." é forma criada na partida de outro computador: aqui seria outra coisa.
	auto formOf = [](const std::string& key) -> TESForm* { return key.find('|') == std::string::npos ? nullptr : game::FormByKey(key); };
	TESObjectARMO* avatar = nullptr;
	if (!p.appearance.empty()) companion::AvatarByName(p.appearance, &avatar, nullptr);
	if (avatar) wear(avatar, nullptr);
	if (p.equip.is_object()) {
		if (p.equip.contains("worn") && p.equip["worn"].is_array()) {
			for (auto& w : p.equip["worn"]) {
				TESForm* f = w.is_string() ? formOf(w.get<std::string>()) : nullptr;
				if (!f || (f->formType != kFormType_Armor && f->formType != kFormType_Ammo)) continue;
				// Com avatar, só o escudo aparece: outra peça tiraria o avatar do corpo.
				if (avatar && f->formType == kFormType_Armor &&
					!(static_cast<TESObjectARMO*>(f)->bipedObject.data.parts & (1u << kShieldSlotBit))) continue;
				wear(f, nullptr);
			}
		}
		for (bool right : {true, false}) {
			TESForm* f = formOf(pj::S(p.equip, right ? "mainHand" : "offHand"));
			if (!f) continue;
			if (f->formType == kFormType_Spell) {
				char cmd[64];
				std::snprintf(cmd, sizeof(cmd), "equipspell %08X %s", f->formID, right ? "right" : "left");
				game::ExecuteConsole(cmd, a);
			} else if (f->formType == kFormType_Weapon) {
				wear(f, right ? GetRightHandSlot() : GetLeftHandSlot());
			} else if (f->formType == kFormType_Armor || f->formType == kFormType_Light) {
				wear(f, nullptr);
			}
		}
	}
}

// Inimigos o tratam como do lado do jogador; caído, sai da facção e a briga com ele acaba.
void SetTarget(Actor* a, bool on)
{
	if (on) game::ExecuteConsole("addfac 00000DB1 0", a);
	else {
		game::ExecuteConsole("removefac 00000DB1", a);
		game::ExecuteConsole("stopcombatalarmonactor", a);
	}
}

// Cria a referência do boneco (também quando ele renasce). Nulo = o jogo não criou.
TESObjectREFR* CreateRef(Puppet& p)
{
	TESForm* base = nullptr;
	bool male = true;
	if (!p.base.empty()) base = game::FormByKey(p.base);
	else {
		if (!p.appearance.empty()) companion::AvatarByName(p.appearance, nullptr, &male);
		base = companion::BodyBase(male);
	}
	PlayerCharacter* player = game::Player();
	if (!base || !player) return nullptr;
	TESObjectREFR* r = PlaceAtMe_Native((*g_skyrimVM)->GetClassRegistry(), 0, player, base, 1, false, false);
	if (!r) return nullptr;
	ForgetChanges(r);
	p.ref = r->formID;
	if (!p.publicId) p.publicId = r->formID;
	g_puppetByRef[r->formID] = p.key;
	auto a = DYNAMIC_CAST(r, TESObjectREFR, Actor);
	p.actor = a != nullptr;
	p.nodeSince = 0;
	p.aiOff = p.hidden = p.moving = false;
	p.applied = 0;
	p.speed = -1.0f;
	p.cellX = p.cellY = INT_MIN;
	p.equipDirty = true;
	MoveTo(r, p.spawnPos, p.spawnRot);
	if (!p.name.empty()) referenceUtils::SetDisplayName(&r->extraData, BSFixedString(p.name.c_str()), true);
	BlockActivation(r, true);   // conversar ou pegar aqui não vale; travado, vira coop.loot_requested
	if (a) {
		combat::SetPuppet(r->formID, true, (p.key & 0xFFFFFF) == 1);
		combat::Install(a);
		SetTarget(a, true);
	}
	return r;
}

void ReleasePuppet(Puppet& p, bool worldGone)
{
	combat::SetPuppet(p.ref, false, false);
	if (worldGone) return;
	if (p.created) {
		DeleteRef(RefOf(p.ref));
	} else if (Actor* a = ActorOf(p.ref)) {
		EnableAI(a, true);
		if (p.applied & kSneaking) Anim(a, "SneakStop");
		if (p.moving) Anim(a, "moveStop");
		game::ExecuteConsole("evaluatepackage", a);
	}
}

void ErasePuppet(UInt32 key, bool worldGone)
{
	auto it = g_puppets.find(key);
	if (it == g_puppets.end()) return;
	ReleasePuppet(it->second, worldGone);
	for (auto r = g_puppetByRef.begin(); r != g_puppetByRef.end();) r = r->second == key ? g_puppetByRef.erase(r) : std::next(r);
	g_puppets.erase(it);
}

// Liga e desliga os estados da animação que mudaram.
void ApplyFlags(Puppet& p, Actor* a, UInt32 want)
{
	const UInt32 changed = want ^ p.applied;
	if (!changed) return;
	auto edge = [&](UInt32 bit, const char* on, const char* off) {
		if (changed & bit) Anim(a, (want & bit) ? on : off);
	};
	edge(kDowned, "bleedOutStart", "bleedOutStop");
	edge(kSneaking, "SneakStart", "SneakStop");
	edge(kSwimming, "SwimStart", "swimStop");
	if (changed & kWeaponDrawn) a->DrawSheatheWeapon((want & kWeaponDrawn) != 0);
	edge(kBlocking, "blockStart", "blockStop");
	edge(kSprinting, "SprintStart", "SprintStop");
	if ((changed & kDowned) && p.created) SetTarget(a, !(want & kDowned));
	p.applied = want;
}

void ApplySpeed(Puppet& p, Actor* a, double vx, double vy, double yaw)
{
	const double mps = std::hypot(vx, vy);
	const bool moving = p.moving ? mps > 0.08 : mps > 0.15;
	const float speed = moving ? float(mps * kUnitsPerMeter) : 0.0f;
	if (moving) {
		// Direction do grafo: 0 frente, 0,25 direita, 0,5 trás, 0,75 esquerda.
		double dir = std::fmod(RadToDeg(std::atan2(vx, vy)) - yaw + 720.0, 360.0) / 360.0;
		game::SetGraphFloat(a, "Direction", float(dir));
	}
	if (std::fabs(speed - p.speed) > 1.0f) {
		game::SetGraphFloat(a, "Speed", speed);
		p.speed = speed;
	}
	if (moving != p.moving) {
		Anim(a, moving ? "moveStart" : "moveStop");
		p.moving = moving;
	}
}

// Onde o boneco está agora: desliza entre as duas poses em volta de (agora - atraso) e adianta um pouco se faltou uma.
bool Sample(const Puppet& p, int64_t now, Pose& out)
{
	if (p.poses.empty()) return false;
	auto peer = g_peers.find(p.peer);
	const double at = double(now) - (peer == g_peers.end() ? 0.0 : peer->second.offset) - double(g_interpolationMs);
	const Pose* a = nullptr;
	const Pose* b = nullptr;
	for (auto& s : p.poses) {
		if (double(s.t) <= at) a = &s;
		else {
			b = &s;
			break;
		}
	}
	if (!a) {
		out = p.poses.front();
		return true;
	}
	out = *a;
	if (b && !b->jump) {
		const double k = std::clamp((at - double(a->t)) / double(std::max<int64_t>(1, b->t - a->t)), 0.0, 1.0);
		auto mix = [k](double u, double v) { return u + (v - u) * k; };
		out.x = mix(a->x, b->x);
		out.y = mix(a->y, b->y);
		out.z = mix(a->z, b->z);
		out.yaw = a->yaw + Wrap180(b->yaw - a->yaw) * k;
		out.pitch = mix(a->pitch, b->pitch);
		out.vx = mix(a->vx, b->vx);
		out.vy = mix(a->vy, b->vy);
	} else if (!b) {
		const double ahead = std::clamp(at - double(a->t), 0.0, double(kPredictMs)) / 1000.0;
		out.x += a->vx * ahead;
		out.y += a->vy * ahead;
		if (a->flags & kAirborne) out.z += a->vz * ahead;
	}
	return true;
}

void UpdatePuppet(Puppet& p, int64_t now)
{
	const bool elsewhere = !p.world.empty() && p.world != g_playerWorld;
	TESObjectREFR* r = RefOf(p.ref);
	if (!r || (r->flags & TESForm::kFlagIsDeleted)) {
		// O jogo apaga referência temporária de célula descarregada: renasce quando os dois voltam ao mesmo lugar.
		if (!p.created || elsewhere || now < p.respawnAt) return;
		p.respawnAt = now + 1000;
		combat::SetPuppet(p.ref, false, false);
		if (!p.poses.empty()) {
			auto& s = p.poses.back();
			p.spawnPos = {float(s.x * kUnitsPerMeter), float(s.y * kUnitsPerMeter), float(s.z * kUnitsPerMeter)};
		}
		r = CreateRef(p);
		if (r) {
			if (g_locks.count(p.publicId)) g_locks.insert(p.ref);
			if (g_guards.count(p.publicId)) combat::SetGuard(p.ref, true);
			log::Info("co-op: boneco {} renasceu como {}", game::RefId(p.publicId), game::RefId(p.ref));
		}
		return;
	}
	if (p.created && elsewhere != p.hidden) {
		p.hidden = elsewhere;
		game::ExecuteConsole(elsewhere ? "disable" : "enable", r);
		p.cellX = p.cellY = INT_MIN;
		p.nodeSince = 0;
	}
	if (!p.actor || p.hidden) return;
	auto a = static_cast<Actor*>(r);
	if (!a->GetNiNode()) {
		p.nodeSince = 0;
	} else if (!p.nodeSince) {
		p.nodeSince = now;
		p.applied = 0;            // grafo novo: começa em pé e parado
		p.moving = false;
		p.speed = -1.0f;
	}
	if (p.nodeSince && p.equipDirty) ApplyEquip(p, a);
	const bool ready = p.nodeSince && now - p.nodeSince >= kSettleMs;
	if (!p.aiOff && (ready || !p.created)) {
		EnableAI(a, false);
		p.aiOff = true;
	}
	if (elsewhere || p.dead) return;
	Pose s;
	if (!Sample(p, now, s)) return;
	const NiPoint3 pos(float(s.x * kUnitsPerMeter), float(s.y * kUnitsPerMeter), float(s.z * kUnitsPerMeter));
	const NiPoint3 rot(float(DegToRad(s.pitch)), 0.0f, float(DegToRad(s.yaw)));
	const int cx = int(std::floor(pos.x / kCellUnits)), cy = int(std::floor(pos.y / kCellUnits));
	const double gap = std::hypot(double(a->pos.x - pos.x), double(a->pos.y - pos.y)) / kUnitsPerMeter;
	const bool interior = game::IsInterior(a->parentCell);
	const bool wrongPlace = !a->parentCell || game::WorldName(a) != g_playerWorld;
	// Outra célula: o jogo precisa trocar a dona da referência, não só a posição.
	if (wrongPlace || gap > 20.0 || (!interior && p.cellX != INT_MIN && (cx != p.cellX || cy != p.cellY))) {
		MoveTo(a, pos, rot);
	} else if (p.nodeSince) {
		SetPosition(a, pos);
		SetAngle(a, rot);
		if (NiNode* node = a->GetNiNode()) {
			const float c = std::cos(rot.z), n = std::sin(rot.z);
			auto& m = node->m_localTransform.rot.data;
			m[0][0] = c, m[0][1] = n, m[0][2] = 0;
			m[1][0] = -n, m[1][1] = c, m[1][2] = 0;
			m[2][0] = 0, m[2][1] = 0, m[2][2] = 1;
		}
	}
	p.cellX = cx;
	p.cellY = cy;
	if (!ready) return;
	const bool stale = now - p.lastPoseAt > kStaleMs;
	ApplyFlags(p, a, s.flags & (kSneaking | kSprinting | kSwimming | kWeaponDrawn | kBlocking | kDowned));
	ApplySpeed(p, a, stale ? 0.0 : s.vx, stale ? 0.0 : s.vy, s.yaw);
}

void OnFrame(const json& f, int64_t now)
{
	const UInt32 peerId = UInt32(pj::I64(f, "peer")), seq = UInt32(pj::I64(f, "seq")), time = UInt32(pj::I64(f, "timeMs"));
	Peer& peer = g_peers[peerId];
	if (peer.has && now - peer.at < 3000 && SInt32(seq - peer.seq) <= 0) return;   // repetido ou atrasado
	const bool fresh = !peer.has || now - peer.at >= 3000;
	peer.t = fresh ? int64_t(time) : peer.t + SInt32(time - peer.time);
	// Menor atraso visto = os relógios; sobe devagar para acompanhar a diferença entre os dois.
	const double offset = double(now - peer.t);
	peer.offset = fresh || offset < peer.offset ? offset : peer.offset + std::min(offset - peer.offset, 0.05);
	peer.has = true;
	peer.seq = seq;
	peer.time = time;
	peer.at = now;
	if (!f.contains("poses") || !f["poses"].is_array()) return;
	const std::string world = pj::S(f, "world");
	for (auto& j : f["poses"]) {
		auto it = g_puppets.find(UInt32(pj::I64(j, "key")));
		if (it == g_puppets.end()) continue;
		Puppet& p = it->second;
		Pose s;
		s.t = peer.t;
		s.x = pj::F64(j, "x"), s.y = pj::F64(j, "y"), s.z = pj::F64(j, "z");
		s.yaw = pj::F64(j, "yaw"), s.pitch = pj::F64(j, "pitch");
		s.vx = pj::F64(j, "vx"), s.vy = pj::F64(j, "vy"), s.vz = pj::F64(j, "vz");
		s.flags = UInt32(pj::I64(j, "flags"));
		// Veio da rede: o que não é número ou está fora de qualquer mapa não move nada.
		if (!std::isfinite(s.x + s.y + s.z + s.yaw + s.pitch + s.vx + s.vy + s.vz) || std::fabs(s.x) > 1e5 ||
			std::fabs(s.y) > 1e5 || std::fabs(s.z) > 1e5) continue;
		if (fresh || p.peer != peerId || p.world != world) p.poses.clear();
		s.jump = p.poses.empty() || (s.flags & kTeleported) != 0;
		p.peer = peerId;
		p.world = world;
		p.lastPoseAt = now;
		p.poses.push_back(s);
		while (p.poses.size() > 32) p.poses.pop_front();
	}
}

// ---- envio ----

UInt32 FlagsOf(Actor* a, const Share& s)
{
	UInt32 f = 0;
	const UInt32 st = a->actorState.flags04;
	const double mps = std::hypot(s.vx, s.vy);
	if (mps > kRunMps) f |= kRunning;
	if (st & ActorState::kState_Sprinting) f |= kSprinting;
	if (st & ActorState::kState_Sneaking) f |= kSneaking;
	if (st & ActorState::kState_Swimming) f |= kSwimming;
	if (s.airborne) f |= kAirborne;
	if (game::IsWeaponDrawn(a)) f |= kWeaponDrawn;
	if (game::GraphBool(a, "IsBlocking").value_or(false)) f |= kBlocking;
	const UInt32 life = (st >> 21) & 0xF;   // 7 essencial caído, 8 sangrando
	if (life == 7 || life == 8 || (a->formID == kPlayerRef && PlayerDowned())) f |= kDowned;
	return f;
}

void EmitAction(UInt32 ref, const char* action, const char* hand)
{
	Runtime::Get().Emit("coop.action", game::RefId(ref), "", {{"action", pj::Str(action)}, {"hand", pj::Str(hand)}});
}

// Gestos que não têm evento do jogo: olha a mudança de estado.
void WatchGestures(Share& s, Actor* a)
{
	auto rising = [](bool& was, bool is) {
		const bool up = is && !was;
		was = is;
		return up;
	};
	if (rising(s.bashing, (a->actorState.flags04 >> 28) == 6)) EmitAction(s.ref, "bash", "off");
	if (rising(s.staggering, game::GraphBool(a, "IsStaggering").value_or(false))) EmitAction(s.ref, "stagger", "");
	if (rising(s.airborne, game::GraphBool(a, "bInJumpState").value_or(false))) EmitAction(s.ref, "jump", "");
}

double Round3(double v) { return std::round(v * 1000.0) / 1000.0; }

void SendPoses(int64_t now)
{
	if (!g_stream || now < g_nextSend) return;
	// Média do período: não acumula o atraso do quadro, nem dispara vários de uma vez depois de uma parada.
	g_nextSend = std::max(g_nextSend + g_periodMs, now - g_periodMs);
	const UInt32 seq = ++g_seq;
	json poses = json::array();
	for (auto& [key, s] : g_shares) {
		Actor* a = ActorOf(s.ref);
		if (!a || !a->parentCell || (a->flags & kRefDisabled) || (game::IsDead(a) && s.ref != kPlayerRef)) continue;
		if (s.every > 1 && seq % s.every != 0) continue;
		const std::string world = game::WorldName(a);
		if (world != g_playerWorld) {
			s.has = false;
			continue;
		}
		const NiPoint3 pos = a->pos;
		if (s.has && now > s.lastAt) {
			const double dt = double(now - s.lastAt) / 1000.0;
			s.vx = (pos.x - s.last.x) / kUnitsPerMeter / dt;
			s.vy = (pos.y - s.last.y) / kUnitsPerMeter / dt;
			s.vz = (pos.z - s.last.z) / kUnitsPerMeter / dt;
			if (std::sqrt(s.vx * s.vx + s.vy * s.vy + s.vz * s.vz) > kTeleportMps) s.teleported = 5;
		}
		if (!s.has || s.world != world) s.teleported = 5;
		if (s.teleported) s.vx = s.vy = s.vz = 0;
		s.has = true;
		s.last = pos;
		s.lastAt = now;
		s.world = world;
		WatchGestures(s, a);
		UInt32 flags = FlagsOf(a, s);
		if (s.teleported) {
			flags |= kTeleported;
			--s.teleported;
		}
		poses.push_back({{"key", key}, {"x", Round3(pos.x / kUnitsPerMeter)}, {"y", Round3(pos.y / kUnitsPerMeter)},
			{"z", Round3(pos.z / kUnitsPerMeter)}, {"yaw", Round3(game::YawDeg(a))}, {"pitch", Round3(game::PitchDeg(a))},
			{"vx", Round3(s.vx)}, {"vy", Round3(s.vy)}, {"vz", Round3(s.vz)}, {"flags", flags}});
	}
	if (poses.empty()) return;
	Runtime::Get().shim.SendCoopPoses({{"seq", seq}, {"timeMs", UInt32(now)}, {"world", g_playerWorld}, {"poses", poses}});
}

void SendEquipment(Share& s, int64_t now)
{
	if (!s.equipDirty || now < s.equipAt) return;
	Actor* a = ActorOf(s.ref);
	if (!a || !a->GetNiNode()) return;
	s.equipDirty = false;
	std::vector<std::string> worn;
	for (TESForm* f : combat::WornArmor(a)) {
		auto armo = static_cast<TESObjectARMO*>(f);
		if (!(armo->flags & 4)) worn.push_back(game::FormKey(f));   // 4 = não jogável (o avatar)
	}
	std::sort(worn.begin(), worn.end());
	TESForm* right = a->GetEquippedObject(false);
	TESForm* left = a->GetEquippedObject(true);
	json data = {{"worn", pj::StrList(worn)}, {"main_hand", pj::Str(right ? game::FormKey(right) : "")},
		{"off_hand", pj::Str(left ? game::FormKey(left) : "")}};
	std::string text = data.dump(-1, ' ', false, json::error_handler_t::replace);
	if (text == s.equipSent) return;
	s.equipSent = text;
	Runtime::Get().Emit("coop.equipment", game::RefId(s.ref), "", data);
}

// ---- eventos do jogo → coop.* ----

Share* ShareOfRef(UInt32 ref)
{
	for (auto& [key, s] : g_shares) {
		if (s.ref == ref) return &s;
	}
	return nullptr;
}

void LockRef(UInt32 id, bool on)
{
	TESObjectREFR* r = RefOf(id);
	if (on) g_locks.insert(id);
	else g_locks.erase(id);
	Puppet* p = PuppetOfRef(id);
	if (p && !on) g_locks.erase(p->publicId);
	if (!r || g_suspended) return;
	BlockActivation(r, on || (p && p->created));
}

bool TryDropped(const Note& n)
{
	NiPointer<TESObjectREFR> ref;
	UInt32 handle = n.e;
	if (!handle || !LookupREFRByHandle(handle, ref) || !ref || !ref->parentCell || !ref->baseForm || ref->baseForm->formID != n.c)
		return false;
	LockRef(ref->formID, true);
	const game::Pos pos = game::PosM(ref);
	TESForm* base = ref->baseForm;
	Runtime::Get().Emit("coop.item_dropped", game::RefId(kPlayerRef), game::RefId(ref),
		{{"id", pj::Str(game::FormKey(base))}, {"name", pj::Str(game::RefName(ref))}, {"count", pj::Int(std::max<UInt32>(1, n.d))},
			{"money", pj::Bool(base->formID == kGold)}, {"position", pj::VecValue(pos.x, pos.y, pos.z)}});
	return true;
}

void DrainNotes(int64_t now)
{
	std::vector<Note> notes;
	{
		std::lock_guard lock(g_notesMutex);
		notes.swap(g_notes);
	}
	Runtime& rt = Runtime::Get();
	for (auto& n : notes) {
		switch (n.kind) {
			case Note::Activate: {
				if (n.b == kPlayerRef && ShareOfRef(kPlayerRef)) EmitAction(kPlayerRef, "activate", "main");
				TESObjectREFR* r = RefOf(n.a);
				if (!r || !g_locks.count(n.a) || objects::Describe(r).locked) break;
				rt.Emit("coop.loot_requested", PublicId(n.b), PublicId(n.a), json::object());
				break;
			}
			case Note::Equip:
				if (Share* s = ShareOfRef(n.a); s && !s->equipDirty) {
					s->equipDirty = true;
					s->equipAt = now + 150;   // troca de conjunto = vários eventos seguidos
				}
				break;
			case Note::Door: {
				if (auto q = g_quietDoors.find(n.a); q != g_quietDoors.end() && now < q->second) break;
				TESObjectREFR* r = RefOf(n.a);
				if (!r || !r->baseForm || r->baseForm->formType != kFormType_Door || objects::IsLoadDoor(r)) break;
				rt.Emit("coop.door", game::RefId(n.a), PublicId(n.b), {{"open", pj::Bool(n.c != 0)}});
				break;
			}
			case Note::Container: g_dropped.push_back(n); break;
			case Note::Action: {
				if (!ShareOfRef(n.a)) break;
				static const char* kNames[] = {"attack", "power_attack", "bow", "cast"};
				EmitAction(n.a, kNames[n.b & 3], n.c ? "off" : "main");
				break;
			}
		}
	}
	for (auto it = g_dropped.begin(); it != g_dropped.end();) {
		const bool done = TryDropped(*it);
		if (!done && now - it->at > 1500) log::Debug("co-op: item {:08X} saiu do jogador e não apareceu no chão", it->c);
		it = done || now - it->at > 1500 ? g_dropped.erase(it) : std::next(it);
	}
	for (auto& h : combat::TakeHits(now)) {
		// Só o que tem guard interessa ao host; boneco sem guard apenas não perde vida.
		if (!g_guards.count(h.victim)) {
			Puppet* p = PuppetOfRef(h.victim);
			if (!p || !g_guards.count(p->publicId)) continue;
		}
		rt.Emit("coop.hit", PublicId(h.victim), PublicId(h.attacker),
			{{"amount", pj::Dbl(h.amount)}, {"cause", pj::Str(h.cause)}, {"power_attack", pj::Bool(h.power)},
				{"sneak_attack", pj::Bool(h.sneak)}, {"blocked", pj::Bool(h.blocked)}});
	}
	if (combat::TakeDownRequest()) FallDown();
}

// Gestos com evento do SKSE (golpe, magia, arco), de qualquer ator carregado.
class ActionSink : public BSTEventSink<SKSEActionEvent> {
public:
	EventResult ReceiveEvent(SKSEActionEvent* e, EventDispatcher<SKSEActionEvent>*) override
	{
		if (!g_active || !e || !e->actor) return kEvent_Continue;
		const UInt32 off = e->slot == SKSEActionEvent::kSlot_Left ? 1 : 0;
		if (e->type == SKSEActionEvent::kType_WeaponSwing) {
			const bool power = sig::Has(sig::Id::ActorIsPowerAttacking) &&
				sig::As<bool (*)(Actor*)>(sig::Id::ActorIsPowerAttacking)(e->actor);
			Push({Note::Action, e->actor->formID, power ? 1u : 0u, off});
		} else if (e->type == SKSEActionEvent::kType_BowRelease) {
			Push({Note::Action, e->actor->formID, 2u, 0u});
		} else if (e->type == SKSEActionEvent::kType_SpellFire || e->type == SKSEActionEvent::kType_VoiceFire) {
			Push({Note::Action, e->actor->formID, 3u, off});
		}
		return kEvent_Continue;
	}
};
ActionSink g_actionSink;

// ---- atalho ----

int KeyCode(std::string k)
{
	for (char& c : k) c = char(std::toupper(static_cast<unsigned char>(c)));
	if (k.size() == 1 && std::isalnum(static_cast<unsigned char>(k[0]))) return k[0];
	if (k.size() >= 2 && k[0] == 'F') {
		int n = std::atoi(k.c_str() + 1);
		if (n >= 1 && n <= 24) return VK_F1 + n - 1;
	}
	return 0;
}

void WatchHotkey()
{
	static const int key = KeyCode(Runtime::Get().config.coopGotoKey);
	if (!key) return;
	DWORD pid = 0;
	GetWindowThreadProcessId(GetForegroundWindow(), &pid);
	const bool down = pid == GetCurrentProcessId() && (GetAsyncKeyState(key) & 0x8000) != 0;
	if (down && !g_gotoHeld && !game::IsMenuOpen("Console"))
		Runtime::Get().Emit("coop.goto_requested", game::RefId(kPlayerRef), "", json::object());
	g_gotoHeld = down;
}

// ---- comandos ----

struct Missing {
	const char* what;
};

void NeedPuppets()
{
	if (!sig::Has(sig::Id::ActorSetPosition) || !sig::Has(sig::Id::RefrSetAngle) || !sig::Has(sig::Id::ActorEnableAI) ||
		!game::ConsoleAvailable())
		throw Missing{"bonecos indisponíveis nesta versão do jogo (assinaturas)"};
}

json PuppetReply(const Puppet& p) { return {{"entity_id", pj::Str(game::RefId(p.publicId))}, {"key", pj::Int(p.key)}}; }

void OnPuppetSpawn(uint64_t id, const json& o)
{
	Runtime& rt = Runtime::Get();
	NeedPuppets();
	const UInt32 key = UInt32(pj::I64(o, "key"));
	if (!key) return rt.Fail(id, Code::InvalidArgument, "key deve ser > 0");
	Puppet p;
	p.key = key;
	p.created = true;
	p.name = pj::S(o, "name");
	p.base = pj::S(o, "base");
	p.appearance = pj::S(o, "appearance");
	if (_stricmp(p.appearance.c_str(), "default") == 0) p.appearance.clear();
	if (!p.appearance.empty() && !companion::AvatarByName(p.appearance, nullptr, nullptr)) {
		log::Warn("co-op: avatar \"{}\" não está no ModBridge.esp daqui; o boneco fica com o corpo padrão", p.appearance);
		p.appearance.clear();
	}
	// "0xFF..." é forma criada na partida do outro computador.
	if (!p.base.empty() && (p.base.find('|') == std::string::npos || !game::FormByKey(p.base)))
		return rt.Fail(id, Code::NotFound, "forma não encontrada: " + p.base);
	if (pj::Has(o, "position")) {
		auto v = pj::Vec3Of(o, "position");
		p.spawnPos = {float(v.x * kUnitsPerMeter), float(v.y * kUnitsPerMeter), float(v.z * kUnitsPerMeter)};
	} else {
		p.spawnPos = game::Player()->pos;
	}
	if (pj::Has(o, "rotation")) p.spawnRot.z = float(DegToRad(pj::F64(o["rotation"], "yaw")));
	ErasePuppet(key, false);
	Puppet& slot = g_puppets[key] = std::move(p);
	TESObjectREFR* r = CreateRef(slot);
	if (!r) {
		g_puppets.erase(key);
		return rt.Fail(id, Code::Error, "o jogo não criou o boneco (ModBridge.esp ativo?)");
	}
	json data = PuppetReply(slot);
	if (slot.actor) {
		json entity = entities::State(static_cast<Actor*>(r));
		return rt.Reply(id, Code::Ok, "", data, &entity);
	}
	rt.Reply(id, Code::Ok, "", data);
}

void OnPuppetBind(uint64_t id, const json& o)
{
	Runtime& rt = Runtime::Get();
	NeedPuppets();
	const UInt32 key = UInt32(pj::I64(o, "key"));
	TESObjectREFR* r = Entity(pj::S(o, "entityId"));
	auto a = r ? DYNAMIC_CAST(r, TESObjectREFR, Actor) : nullptr;
	if (!key || !a || a == game::Player()) return rt.Fail(id, Code::NotFound, "entidade não encontrada (ou é o jogador)");
	if (Puppet* old = PuppetOfRef(a->formID)) {
		if (old->created) return rt.Fail(id, Code::InvalidArgument, "já é um boneco");
		ErasePuppet(old->key, false);
	}
	ErasePuppet(key, false);
	Puppet& p = g_puppets[key];
	p.key = key;
	p.ref = p.publicId = a->formID;
	g_puppetByRef[p.ref] = key;
	combat::SetPuppet(p.ref, true, false);
	combat::Install(a);
	EnableAI(a, false);
	p.aiOff = true;
	rt.Reply(id, Code::Ok, "", PuppetReply(p));
}

void OnPuppetAction(uint64_t id, const json& o)
{
	Runtime& rt = Runtime::Get();
	auto it = g_puppets.find(UInt32(pj::I64(o, "key")));
	if (it == g_puppets.end()) return rt.Fail(id, Code::NotFound, "boneco não encontrado");
	Actor* a = it->second.actor ? ActorOf(it->second.ref) : nullptr;
	const std::string action = pj::S(o, "action");
	const bool right = IsRight(pj::S(o, "hand"));
	// "jump" fica só no movimento da pose: o evento de pulo mandado direto ao grafo já travou o jogo (Npcs.cpp).
	const char* ev = action == "attack" ? (right ? "attackStart" : "attackStartLeftHand")
		: action == "power_attack" ? (right ? "attackPowerStartInPlace" : "attackPowerStartInPlaceLeftHand")
		: action == "bash" ? "bashStart"
		: action == "bow" ? "bowAttackStart"
		: action == "cast" ? (right ? "MRh_SpellAimedStart" : "MLh_SpellAimedStart")
		: action == "stagger" ? "staggerStart"
		: action == "activate" ? "IdleActivateDoor"
		: nullptr;
	const bool ready = a && a->GetNiNode() && it->second.aiOff && !it->second.hidden && !it->second.dead;
	bool played = false;
	if (ev && ready) {
		played = Anim(a, ev);
		if (action == "bow") Anim(a, "attackRelease");
		if (action == "bash") Anim(a, "bashRelease");
	}
	rt.Reply(id, Code::Ok, "", {{"played", pj::Bool(played)}});
}

void OnLife(uint64_t id, const json& o)
{
	Runtime& rt = Runtime::Get();
	const UInt32 key = UInt32(pj::I64(o, "key"));
	const std::string entity = pj::S(o, "entityId");
	const float damage = float(pj::F64(o, "damage")), health = float(pj::F64(o, "health")), maxHealth = float(pj::F64(o, "maxHealth"));
	const bool dead = pj::B(o, "dead");
	if (!std::isfinite(damage) || !std::isfinite(health) || !std::isfinite(maxHealth)) return rt.Fail(id, Code::InvalidArgument, "valor inválido");
	Puppet* p = nullptr;
	Actor* a = nullptr;
	if (key) {
		if (auto it = g_puppets.find(key); it != g_puppets.end()) p = &it->second, a = ActorOf(p->ref);
		else if (auto s = g_shares.find(key); s != g_shares.end()) a = ActorOf(s->second.ref);
	} else if (!entity.empty()) {
		TESObjectREFR* r = Entity(entity);
		a = r ? DYNAMIC_CAST(r, TESObjectREFR, Actor) : nullptr;
		if (a) p = PuppetOfRef(a->formID);
	} else {
		a = game::Player();
	}
	if (!a) return rt.Fail(id, Code::NotFound, "entidade não encontrada");
	if (a == game::Player()) {
		if (damage > 0) combat::DamagePlayer(damage, pj::S(o, "damageKind"));
		else if (dead) DieForReal();
		else if (health > 0) {
			combat::SetHealth(a, health);
			if (PlayerDowned()) GetUp();
		}
	} else if (damage > 0) {
		if (game::AvCurrent(a, game::kAV_Health) - damage > 0.5f) combat::TakeHealth(a, damage);
		else combat::Kill(a);
	} else if (dead) {
		if (p && p->created) {
			// A base é essencial: o boneco fica no chão, no tombo.
			p->dead = true;
			ApplyFlags(*p, a, kDowned);
		} else {
			if (p) {
				EnableAI(a, true);   // para cair como qualquer corpo
				p->dead = true;
			}
			combat::Kill(a);
		}
	} else {
		if (p && p->created) {
			p->dead = false;
			if (maxHealth > 0 && std::fabs(game::AvMax(a, game::kAV_Health) - maxHealth) > 0.5f)
				a->actorValueOwner.SetBase(game::kAV_Health, maxHealth);
			combat::SetHealth(a, health);
		} else {
			// Entidade do save: a vida máxima dela não muda (ficaria gravada); vale a mesma proporção.
			const float own = game::AvMax(a, game::kAV_Health);
			combat::SetHealth(a, p && maxHealth > 0 ? health / maxHealth * own : health);
		}
	}
	rt.Reply(id, Code::Ok, "", {{"health", pj::Dbl(game::AvCurrent(a, game::kAV_Health))}, {"alive", pj::Bool(!game::IsDead(a))}});
}

json ItemJson(const combat::Item& i)
{
	return pj::Map({{"id", pj::Str(game::FormKey(i.form))}, {"name", pj::Str(game::FormName(i.form))}, {"count", pj::Int(i.count)},
		{"quest", pj::Bool(i.quest)}, {"money", pj::Bool(i.form->formID == kGold)}});
}

bool AddRemove(const char* verb, TESObjectREFR* who, TESForm* form, int count)
{
	char cmd[64];
	std::snprintf(cmd, sizeof(cmd), "%s %08X %d", verb, form->formID, count);
	return game::ExecuteConsole(cmd, who);
}

void OnLootTake(uint64_t id, const json& o)
{
	Runtime& rt = Runtime::Get();
	const std::string entity = pj::S(o, "entityId");
	TESObjectREFR* from = Entity(entity);
	if (!entity.empty() && !from) return rt.Fail(id, Code::NotFound, "corpo ou baú não encontrado: " + entity);
	if (!game::ConsoleAvailable()) return rt.Fail(id, Code::Unavailable, "console indisponível nesta versão do jogo");
	PlayerCharacter* player = game::Player();
	const std::string effect = pj::S(o, "effect", "COOP_LOOT_EFFECT_KEEP");
	std::vector<combat::Item> inside = combat::Contents(from);
	const bool container = from && (from->formType == kFormType_Character || (from->baseForm && from->baseForm->formType == kFormType_Container));
	std::vector<std::string> given, failed;
	std::unordered_set<UInt32> asked;
	bool pickedUp = false;
	const json items = o.contains("items") && o["items"].is_array() ? o["items"] : json::array();
	for (auto& it : items) {
		const std::string key = pj::S(it, "id");
		// "0xFF..." só vale para o que está aqui dentro (item criado neste save).
		TESForm* form = nullptr;
		for (auto& i : inside) {
			if (game::FormKey(i.form) == key) form = i.form;
		}
		if (!form && key.find('|') != std::string::npos) form = game::FormByKey(key);
		const int count = int(std::clamp<int64_t>(pj::I64(it, "count", 1), 1, 1000000));
		if (!form) {
			failed.push_back(key);
			continue;
		}
		asked.insert(form->formID);
		auto real = std::find_if(inside.begin(), inside.end(), [&](const combat::Item& i) { return i.form == form && i.quest; });
		bool ok = false;
		if (pj::B(it, "quest")) {
			// Item de missão: o verdadeiro, com o vínculo da missão. Nunca uma cópia.
			if (real == inside.end()) ok = false;
			else if (container) {
				ok = combat::MoveItem(from, player, *real, std::min(count, real->count));
				real->count = 0;
			} else {
				BlockActivation(from, false);
				ok = game::ExecuteConsole("activate 00000014", from);
				pickedUp = true;
			}
		} else {
			ok = AddRemove("additem", player, form, count);
			if (ok && container && effect == "COOP_LOOT_EFFECT_REMOVE") {
				int left = count;
				for (auto& i : inside) {
					if (i.form != form || i.quest || left <= 0) continue;
					const int n = std::min(left, i.count);
					if (n > 0) AddRemove("removeitem", from, form, n);
					i.count -= n;
					left -= n;
				}
			}
		}
		(ok ? given : failed).push_back(key);
	}
	if (container && effect == "COOP_LOOT_EFFECT_EMPTY") {
		for (auto& i : inside) {
			if (i.count > 0 && !i.quest) AddRemove("removeitem", from, i.form, i.count);
		}
	} else if (from && !container && !pickedUp && effect != "COOP_LOOT_EFFECT_KEEP" && !given.empty()) {
		// Item no chão: é ele mesmo que some.
		LockRef(from->formID, false);
		DeleteRef(from);
	}
	json data = {{"given", pj::StrList(given)}, {"failed", pj::StrList(failed)}};
	if (!failed.empty() && given.empty()) return rt.Fail(id, Code::Error, "nenhum item pôde ser entregue", data);
	rt.Reply(id, Code::Ok, "", data);
}

void OnCoop(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	if (pj::Has(b, "reset")) {
		Release("fim da sala");
		return rt.Reply(id, Code::Ok, "");
	}
	if (!rt.config.coopEnabled) return rt.Fail(id, Code::Unavailable, "co-op desligado em ModBridge.toml ([coop] enabled)");
	if (!game::InWorld()) return rt.Fail(id, Code::Unavailable, "sem jogo carregado (menu principal ou carregando)");
	if (g_releasePending) Release("pendente");   // o reset chegou carregando; esta ação já é da sala nova
	Open();
	try {
		if (pj::Has(b, "stream")) {
			const json& o = b["stream"];
			g_stream = pj::B(o, "enabled");
			g_periodMs = std::clamp<int64_t>(pj::I64(o, "periodMs") ? pj::I64(o, "periodMs") : 30, 10, 1000);
			g_interpolationMs = std::clamp<int64_t>(pj::I64(o, "interpolationMs") ? pj::I64(o, "interpolationMs") : 75, 0, 500);
			g_nextSend = 0;
			if (g_stream && pj::B(o, "unpausedMenus")) g_unpaused = true;
			else RestoreMenus();
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "share")) {
			const json& o = b["share"];
			const UInt32 key = UInt32(pj::I64(o, "key"));
			const std::string entity = pj::S(o, "entityId");
			TESObjectREFR* r = entity.empty() ? game::Player() : Entity(entity);
			if (!key || !r || !DYNAMIC_CAST(r, TESObjectREFR, Actor)) return rt.Fail(id, Code::NotFound, "entidade não encontrada: " + entity);
			Share& s = g_shares[key];
			if (s.ref != r->formID) {
				s = Share{};
				s.key = key;
				s.ref = r->formID;
				// Equipamento visível só de quem vira boneco criado do outro lado (jogador e companheira).
				s.equipDirty = r == game::Player() || companion::IsCompanion(r);
			}
			s.every = UInt32(std::clamp<int64_t>(pj::I64(o, "every"), 1, 100));
			rt.Reply(id, Code::Ok, "", {{"entity_id", pj::Str(game::RefId(r))}});
		} else if (pj::Has(b, "unshare")) {
			g_shares.erase(UInt32(pj::I64(b["unshare"], "key")));
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "puppetSpawn")) {
			OnPuppetSpawn(id, b["puppetSpawn"]);
		} else if (pj::Has(b, "puppetBind")) {
			OnPuppetBind(id, b["puppetBind"]);
		} else if (pj::Has(b, "puppetRemove")) {
			ErasePuppet(UInt32(pj::I64(b["puppetRemove"], "key")), false);
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "puppetEquip")) {
			auto it = g_puppets.find(UInt32(pj::I64(b["puppetEquip"], "key")));
			if (it == g_puppets.end()) return rt.Fail(id, Code::NotFound, "boneco não encontrado");
			it->second.equip = b["puppetEquip"];
			it->second.equipDirty = true;
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "puppetAction")) {
			OnPuppetAction(id, b["puppetAction"]);
		} else if (pj::Has(b, "life")) {
			OnLife(id, b["life"]);
		} else if (pj::Has(b, "guard")) {
			const json& o = b["guard"];
			const bool on = pj::B(o, "enabled");
			TESObjectREFR* r = Entity(pj::S(o, "entityId"));
			auto a = r ? DYNAMIC_CAST(r, TESObjectREFR, Actor) : nullptr;
			if (!a || a == game::Player()) {
				// Soltar algo que já sumiu não é erro.
				if (!on) return rt.Reply(id, Code::Ok, "");
				return rt.Fail(id, Code::NotFound, "entidade não encontrada");
			}
			if (on && !combat::Install(a)) return rt.Fail(id, Code::Unavailable, "guard indisponível nesta versão do jogo");
			if (on) g_guards.insert(a->formID);
			else {
				g_guards.erase(a->formID);
				if (Puppet* p = PuppetOfRef(a->formID)) g_guards.erase(p->publicId);
			}
			combat::SetGuard(a->formID, on);
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "lootRead")) {
			TESObjectREFR* r = Entity(pj::S(b["lootRead"], "entityId"));
			if (!r) return rt.Fail(id, Code::NotFound, "corpo ou baú não encontrado");
			json items = json::array();
			for (auto& i : combat::Contents(r)) items.push_back(ItemJson(i));
			rt.Reply(id, Code::Ok, "", {{"items", pj::List(items)}});
		} else if (pj::Has(b, "lootTake")) {
			OnLootTake(id, b["lootTake"]);
		} else if (pj::Has(b, "lootLock")) {
			const json& o = b["lootLock"];
			const bool on = pj::B(o, "enabled");
			TESObjectREFR* r = Entity(pj::S(o, "entityId"));
			if (!r) {
				if (!on) return rt.Reply(id, Code::Ok, "");
				return rt.Fail(id, Code::NotFound, "corpo ou baú não encontrado");
			}
			if (on && !sig::Has(sig::Id::ExtraListSetFlags)) return rt.Fail(id, Code::Unavailable, "loot_lock indisponível nesta versão do jogo");
			LockRef(r->formID, on);
			rt.Reply(id, Code::Ok, "");
		} else if (pj::Has(b, "door")) {
			const json& o = b["door"];
			TESObjectREFR* r = Entity(pj::S(o, "entityId"));
			if (!r || !r->baseForm || r->baseForm->formType != kFormType_Door) return rt.Fail(id, Code::NotFound, "porta não encontrada");
			if (objects::IsLoadDoor(r)) return rt.Fail(id, Code::InvalidArgument, "porta de carregamento");
			g_quietDoors[r->formID] = NowMs() + 3000;
			game::ExecuteConsole(pj::B(o, "open") ? "setopenstate 1" : "setopenstate 0", r);
			rt.Reply(id, Code::Ok, "");
		} else {
			rt.Fail(id, Code::Unsupported, "ação de co-op desconhecida");
		}
	} catch (const Missing& m) {
		rt.Fail(id, Code::Unavailable, m.what);
	}
}

// Prende de novo o que BeforeSave soltou.
void Resume()
{
	g_suspended = false;
	for (auto& [key, p] : g_puppets) {
		if (!p.created && !p.dead) p.aiOff = false;   // UpdatePuppet desliga a IA outra vez
	}
	for (UInt32 id : g_locks) BlockActivation(RefOf(id), true);
}

void DeleteLeftovers()
{
	for (size_t i = 1; i + 1 < g_leftover.size(); i += 2) {
		TESObjectREFR* r = RefOf(g_leftover[i]);
		if (!r || (r->formID >> 24) != 0xFF || !r->baseForm || r->baseForm->formID != g_leftover[i + 1]) continue;
		log::Warn("co-op: o save tinha um boneco ({}); apagado", game::RefId(r));
		DeleteRef(r);
	}
	if (!g_leftover.empty() && g_leftover[0]) LockControls(false);
	g_leftover.clear();
}

}  // namespace

bool Active() { return g_active; }
bool PlayerDowned() { return combat::PlayerDowned(); }

void Register(Runtime& rt)
{
	rt.RegisterHandler("coop", OnCoop);
	if (rt.messaging) {
		if (auto d = static_cast<EventDispatcher<SKSEActionEvent>*>(
				rt.messaging->GetEventDispatcher(SKSEMessagingInterface::kDispatcher_ActionEvent)))
			d->AddEventSink(&g_actionSink);
	}
}

bool Resolve()
{
	Runtime& rt = Runtime::Get();
	g_resolved = rt.config.coopEnabled && game::ConsoleAvailable();
	return g_resolved && !Capabilities(rt.config.devDeclareUnverified).empty();
}

json Capabilities(bool includeUnverified)
{
	json caps = json::array();
	if (!g_resolved) return caps;
	const bool puppets = Runtime::Get().companionReady && sig::Has(sig::Id::ActorSetPosition) && sig::Has(sig::Id::RefrSetAngle) &&
		sig::Has(sig::Id::ActorEnableAI) && companion::BodyBase(true);
	const bool fight = combat::Supported() && sig::Has(sig::Id::ExtraListSetFlags);
	for (const CapInfo& c : kCaps) {
		if (!c.verified && !includeUnverified) continue;
		const std::string n = c.name;
		if ((n == "coop.puppet" && !puppets) || (n == "coop.combat" && !fight)) continue;
		caps.push_back({{"name", c.name}, {"version", 1}});
	}
	return caps;
}

bool IsPuppet(const TESObjectREFR* ref)
{
	if (!ref || g_puppets.empty()) return false;
	Puppet* p = PuppetOfRef(ref->formID);
	return p && p->created;
}

bool IsFollowing(const TESObjectREFR* ref) { return ref && !g_puppets.empty() && PuppetOfRef(ref->formID); }
bool IsLootLocked(const TESObjectREFR* ref) { return ref && g_locks.count(ref->formID) != 0; }

Actor* PuppetById(const std::string& entityId)
{
	auto hex = g_puppets.empty() ? std::nullopt : game::ParseHex(entityId);
	Puppet* p = hex ? PuppetOfRef(*hex) : nullptr;
	return p && p->created && p->actor ? ActorOf(p->ref) : nullptr;
}

void Release(const char* why, bool worldGone)
{
	if (!g_active) return;
	// Numa tela de carregamento as referências ainda existem, mas não se mexe nelas: solta logo depois.
	if (!worldGone && !game::InWorld()) {
		g_releasePending = true;
		g_stream = false;
		RestoreMenus();
		return;
	}
	g_releasePending = false;
	log::Info("co-op: desligado ({}); {} boneco(s), {} trava(s)", why, g_puppets.size(), g_locks.size());
	const bool downed = PlayerDowned();
	g_active = false;
	g_stream = false;
	RestoreMenus();
	for (UInt32 id : g_locks) {
		if (!worldGone && !g_suspended) BlockActivation(RefOf(id), false);
	}
	g_locks.clear();
	while (!g_puppets.empty()) ErasePuppet(g_puppets.begin()->first, worldGone);
	g_puppetByRef.clear();
	g_peers.clear();
	g_shares.clear();
	g_guards.clear();
	g_quietDoors.clear();
	g_dropped.clear();
	g_suspended = false;
	combat::Clear();
	combat::Remove();
	{
		std::lock_guard lock(g_notesMutex);
		g_notes.clear();
	}
	if (downed && !worldGone) DieForReal();   // sem sala, a queda segue a morte normal do jogo
}

void Update(int64_t now)
{
	if (!g_active) return;
	Runtime& rt = Runtime::Get();
	const bool inWorld = game::InWorld();
	// O canal é lido mesmo carregando: pose velha não se guarda.
	while (auto f = rt.shim.PollCoopPoses()) {
		if (inWorld && f->is_object()) OnFrame(*f, now);
	}
	if (g_unpaused) UpdateMenus();
	if (!inWorld) return;
	if (g_releasePending) return Release("depois de carregar");
	g_playerWorld = game::WorldName(game::Player());
	if (g_suspended) {
		if (now < g_resumeAt) return;
		Resume();
	}
	DrainNotes(now);
	for (auto& [key, p] : g_puppets) UpdatePuppet(p, now);
	for (auto& [key, s] : g_shares) SendEquipment(s, now);
	SendPoses(now);
	WatchHotkey();
}

void OnWorldOpened()
{
	Release("outro save", true);
	DeleteLeftovers();
}

void BeforeSave()
{
	if (!g_active) return;
	g_suspended = true;
	g_resumeAt = NowMs() + 1500;
	for (auto& [key, p] : g_puppets) {
		if (p.created) {
			if (TESObjectREFR* r = RefOf(p.ref)) ForgetChanges(r);
		} else if (Actor* a = ActorOf(p.ref)) {
			EnableAI(a, true);
		}
	}
	for (UInt32 id : g_locks) BlockActivation(RefOf(id), false);
}

void BeforeLoad()
{
	if (!g_active) return;
	BeforeSave();
	if (PlayerDowned()) LockControls(false);   // sem morrer: este mundo está saindo
	Release("carregando outro save", true);
}

std::vector<UInt32> SaveRecord()
{
	std::vector<UInt32> v;
	if (!g_active) return v;
	v.push_back(PlayerDowned() ? 1 : 0);
	for (auto& [key, p] : g_puppets) {
		TESObjectREFR* r = p.created ? RefOf(p.ref) : nullptr;
		if (!r || !r->baseForm) continue;
		v.push_back(r->formID);
		v.push_back(r->baseForm->formID);
	}
	return v;
}

void LoadRecord(std::vector<UInt32> record) { g_leftover = std::move(record); }

std::vector<std::string> PluginNames()
{
	std::vector<std::string> out;
	DataHandler* dh = DataHandler::GetSingleton();
	if (!dh) return out;
	for (auto it = dh->modList.modInfoList.Begin(); !it.End(); ++it) {
		ModInfo* m = it.Get();
		if (m && m->IsActive()) out.push_back(text::Utf8(m->name));
	}
	return out;
}

void NoteStrike(UInt32 target, UInt32 attacker, UInt32 source, UInt32 projectile, UInt32 flags)
{
	if (g_active) combat::NoteStrike(target, attacker, source, projectile, flags);
}
void NoteActivate(UInt32 object, UInt32 who)
{
	if (g_active) Push({Note::Activate, object, who});
}
void NoteEquip(UInt32 actor)
{
	if (g_active) Push({Note::Equip, actor});
}
void NoteDoor(UInt32 ref, UInt32 who, bool opened)
{
	if (g_active) Push({Note::Door, ref, who, opened ? 1u : 0u});
}
void NoteContainer(UInt32 from, UInt32 to, UInt32 item, UInt32 count, UInt32 handle)
{
	if (g_active && from == kPlayerRef && to == 0) Push({Note::Container, from, to, item, count, handle});
}

}  // namespace mb::coop
