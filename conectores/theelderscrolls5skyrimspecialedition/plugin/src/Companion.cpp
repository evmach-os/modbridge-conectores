// Companion.cpp — parte nativa da companheira (M4): resolve as formas do ModBridge.esp, traduz o ControlCompanion em
// ordens para o Papyrus (MB_Order), aplica a regra de controle (§22.5) e emite os eventos da companheira.
// As capacidades companion.* só entram no Hello quando o ModBridge.esp e o Papyrus estão carregados (companionReady)
// e, entre elas, só as da lista de verificadas em jogo (kCaps; comprovacao/VERIFICACAO.md).
#include "Cloth.h"
#include "Coop.h"
#include "Entities.h"
#include "Events.h"
#include "Game.h"
#include "Log.h"
#include "Mouth.h"
#include "Objects.h"
#include "Papyrus.h"
#include "Runtime.h"
#include "Serialization.h"
#include "Snapshot.h"
#include "Text.h"
#include "Voice.h"

#include "skse64/NiNodes.h"
#include "skse64/NiObjects.h"

#include <cmath>

namespace mb::companion {

namespace {

using pj::Code;

constexpr const char* kEsp = "ModBridge.esp";
constexpr UInt32 kLocalCompanion = 0x800;     // MB_Companion (NPC_)
constexpr UInt32 kLocalCompanionMale = 0x830; // MB_CompanionMale (NPC_): avatar de esqueleto masculino
constexpr UInt32 kLocalControlQuest = 0x801;  // MB_ControlQuest (QUST)
constexpr UInt32 kLocalTravelMarker = 0x810;  // MB_TravelMarker (STAT)
constexpr double kLostDistanceM = 64.0;

// Capacidades da companheira e se já passaram no jogo (roteiros do comprovacao/VERIFICACAO.md). Só as verificadas
// entram no Hello; [dev] declare_unverified = true declara todas (para rodar os roteiros).
struct CapInfo {
	const char* name;
	bool verified;
};
constexpr CapInfo kCaps[] = {
	{"companion.spawn", true},       // spawn/list/despawn (rodada 1)
	{"companion.control", true},     // v0.4: follow/wait/stop/attack; v0.5: move_to (pacote de viagem) verificado — 10/30/60 m, desnível, obstáculos, porta, cancelar, no ar
	{"companion.interact", true},    // v0.5: baú a 50 m, porta (passa para o lado do jogador), veio com/sem picareta (prints)
	{"companion.appearance", true},  // v0.4: 5 avatares etc.; v0.5: persistência e troca Lucy↔Kael com inventário por dados
	{"companion.abilities", true},   // verificado v0.4: unlock e light_torch (feitiço/grito/poção por forma não testados)
	{"companion.craft", true},       // v0.5: anda até a forja e forja (1,0 m; no_station na estação errada; print)
	{"companion.voice", true},       // 0.7.0: sai do jogo; [voice] enabled = false desliga (o Studio toca no PC)
	{"events.companion", true},      // verificado v0.4: control_released/restored, downed/recovered, lost, action_finished
};

TESForm* g_npcBase = nullptr;
TESForm* g_npcBaseMale = nullptr;   // ausente num ModBridge.esp antigo: avatar masculino fica na base feminina
TESForm* g_quest = nullptr;
TESForm* g_markerBase = nullptr;

// Avatares baked: ARMO do ModBridge.esp com nome "Avatar <nome>" (trechos gerados pelo tools/mb-avatar). A lista vem
// do ESP carregado, não do código: um avatar novo no ESP aparece em params.avatars sem mudar o plugin.
struct Avatar {
	std::string name;
	TESObjectARMO* armo;
	bool male = false;   // esqueleto masculino: algum ARMA só com o modelo masculino (sem o feminino)
};
std::vector<Avatar> g_avatars;
int64_t g_wornCheckAt = 0;   // próxima conferência de que o avatar continua vestido
int g_wornMisses = 0;         // conferências seguidas sem o avatar vestido
int64_t g_lastRedress = 0;    // última vez que o vigia vestiu de novo
bool g_reapply = false;                    // reaplicar nome/avatar quando a companheira tiver 3D (save carregado)

struct Control {
	bool released = false;
	std::string cause;
};
std::unordered_map<UInt32, Control> g_control;   // companheira → estado do controle
std::unordered_map<UInt32, UInt32> g_markers;    // companheira → marcador (referência criada)
bool g_downed = false;
bool g_lost = false;
bool g_loading = false;
UInt32 g_voiceRef = 0;    // boneco do co-op que está falando (0 = a companheira)

// Troca de base em andamento (avatar de outro esqueleto): cria a nova, espera o 3D, passa o inventário, passa a vaga
// (Papyrus swap_base) e apaga a antiga. Qualquer falha apaga a nova e deixa a antiga como estava.
using SwapDone = std::function<void(Actor* nova, const std::string& error)>;
struct Swap {
	bool active = false;
	bool moved = false;        // inventário já passou para a nova
	bool papyrus = false;      // swap_base enviado
	UInt32 oldId = 0, newId = 0;
	const struct Avatar* avatar = nullptr;
	int64_t deadline = 0;
	SwapDone done;
};
Swap g_swap;

TESForm* EspForm(UInt32 local)
{
	return game::FormByKey(std::string(kEsp) + "|" + game::RefId(local));
}

bool IsCompanionBase(TESForm* f) { return f && (f == g_npcBase || (g_npcBaseMale && f == g_npcBaseMale)); }
bool IsDisabled(TESObjectREFR* r) { return (r->flags & 0x800) != 0; }

Actor* ActorByFormId(UInt32 id)
{
	TESForm* f = id ? LookupFormByID(id) : nullptr;
	return f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
}

// A companheira carregada (referência do MB_Companion ou do MB_CompanionMale), se houver. Durante uma troca de base,
// a antiga (a nova só vale quando a troca termina); desligadas (despawn, troca terminada) não contam.
Actor* Find()
{
	if (!g_npcBase) return nullptr;
	for (Actor* a : game::LoadedActors()) {
		if (!IsCompanionBase(a->baseForm) || IsDisabled(a) || coop::IsPuppet(a)) continue;
		if (g_swap.active && a->formID == g_swap.newId) continue;
		return a;
	}
	return nullptr;
}

Actor* ById(const std::string& id)
{
	if (id.empty()) return Find();
	Actor* a = game::ActorById(id);
	return (a && IsCompanionBase(a->baseForm) && !coop::IsPuppet(a)) ? a : nullptr;
}

UInt32 LifeState(Actor* a) { return (a->actorState.flags04 >> 21) & 0xF; }   // 7 essencial caído, 8 sangrando

void AvatarExtra(Actor* a, json& extra);   // abaixo (depois da lista de avatares)

json CompanionState(Actor* a)
{
	json s = entities::State(a, {true, true});
	auto it = g_control.find(a->formID);
	bool released = it != g_control.end() && it->second.released;
	s["tags"].push_back("companion");
	s["extra"]["control"] = pj::Str(released ? "game" : "host");
	if (released) s["extra"]["control_cause"] = pj::Str(it->second.cause);
	s["extra"]["owner"] = pj::Str(game::RefId(game::Player()));
	AvatarExtra(a, s["extra"]);
	return s;
}

void SetReleased(UInt32 actor, bool released, const std::string& cause)
{
	Control& c = g_control[actor];
	if (c.released == released && (!released || c.cause == cause)) return;
	std::string evCause = released ? cause : c.cause;
	c.released = released;
	c.cause = released ? cause : "";
	Runtime::Get().Emit(released ? "companion.control_released" : "companion.control_restored", game::RefId(actor), "",
		{{"cause", pj::Str(evCause.empty() ? "game" : evCause)}});
}

// Marcador de destino da companheira (uma instância do MB_TravelMarker por ator). Quem posiciona é o Papyrus
// (MoveTo nela, para ficar no mesmo espaço/célula, e SetPosition no destino): conferido em jogo, mover o marcador por
// aqui (MoveRefrToPosition, gravar pos ou SetPos do console) não leva ele para outro espaço (Whiterun → Riverwood) e o
// PathToReference desistia na hora ou "chegava" parada.
TESObjectREFR* Marker(Actor* who)
{
	if (!g_markerBase) return nullptr;
	auto it = g_markers.find(who->formID);
	if (it != g_markers.end()) {
		TESForm* f = LookupFormByID(it->second);
		if (auto m = f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr) return m;
	}
	TESObjectREFR* marker = PlaceAtMe_Native((*g_skyrimVM)->GetClassRegistry(), 0, who, g_markerBase, 1, false, false);
	if (marker) g_markers[who->formID] = marker->formID;
	return marker;
}

// Argumentos do destino para o Papyrus: true (posicionar o marcador) e x, y, z em unidades do jogo.
void PushPos(std::vector<papyrus::Arg>& args, const pj::V3& v)
{
	args.push_back(papyrus::Arg::Bool(true));
	args.push_back(papyrus::Arg::Float(float(v.x * kUnitsPerMeter)));
	args.push_back(papyrus::Arg::Float(float(v.y * kUnitsPerMeter)));
	args.push_back(papyrus::Arg::Float(float(v.z * kUnitsPerMeter)));
}

// ---- aparência (companion.appearance) ----

void ResolveAvatars(const ModInfo* mod)
{
	g_avatars.clear();
	DataHandler* dh = DataHandler::GetSingleton();
	for (UInt32 i = 0; dh && mod && i < dh->armors.count; ++i) {
		TESObjectARMO* armo = nullptr;
		dh->armors.GetNthItem(i, armo);
		if (!armo || !mod->IsFormInMod(armo->formID)) continue;
		const char* full = armo->fullName.name.data;
		std::string name = text::Utf8(full);
		if (name.rfind("Avatar ", 0) != 0 || name.size() <= 7) continue;
		// "Avatar lucy_traje" → "lucy_traje" (minúsculas; espaço vira "_", para um FULL escrito "Avatar Lucy Traje").
		std::string id = name.substr(7);
		for (char& ch : id) ch = ch == ' ' ? '_' : char(std::tolower(static_cast<unsigned char>(ch)));
		// Esqueleto: ARMA só com o modelo masculino (MOD2, sem MOD3) = avatar masculino; qualquer outro caso (os dois
		// modelos, como os femininos trazem) = feminino.
		bool anyMaleOnly = false, anyFemale = false;
		for (UInt32 k = 0; k < armo->armorAddons.count; ++k) {
			TESObjectARMA* aa = nullptr;
			armo->armorAddons.GetNthItem(k, aa);
			if (!aa) continue;
			const char* m = aa->models[0][0].name.data;
			const char* f = aa->models[0][1].name.data;
			bool hasM = m && *m, hasF = f && *f;
			if (hasF) anyFemale = true;
			else if (hasM) anyMaleOnly = true;
		}
		g_avatars.push_back({id, armo, anyMaleOnly && !anyFemale});
	}
	std::string names;
	for (auto& av : g_avatars) {
		names += (names.empty() ? "" : ", ") + av.name + " (" + game::RefId(av.armo->formID) + (av.male ? ", masculino" : "") + ")";
	}
	log::Info("companheira: {} avatar(es) no {}: {}", g_avatars.size(), kEsp, names.empty() ? "nenhum" : names);
}

// "default" (o que o host manda para voltar ao padrão) vale como vazio.
bool IsDefaultAvatar(const std::string& name) { return name.empty() || _stricmp(name.c_str(), "default") == 0; }

const Avatar* AvatarByName(const std::string& name)
{
	for (auto& av : g_avatars) {
		if (_stricmp(av.name.c_str(), name.c_str()) == 0) return &av;
	}
	return nullptr;
}

// extra.avatar (o gravado no co-save) e extra.avatar_worn (se o ARMO dele está vestido agora): prova por dados da
// persistência do avatar (troca de célula, salvar/carregar, combate).
void AvatarExtra(Actor* a, json& extra)
{
	std::string name = serial::CompanionAvatar();
	extra["avatar"] = pj::Str(name.empty() ? "default" : name);
	if (const Avatar* av = name.empty() ? nullptr : AvatarByName(name)) extra["avatar_worn"] = pj::Bool(player::IsWorn(a, av->armo));
}

// Avatar = o ARMO do avatar vestido (slots 30–33 e 37, não jogável, peso 0, sem armadura). Conferido em jogo: trocar
// a pele (SetSkin/WNAM) não aparece — com template_flags = ["traits"] o motor usa a pele do template e a roupa do
// outfit (ArmorLeatherNoHelmetOutfit) cobre o corpo. Vestido, o avatar tira do lugar a roupa e a cabeça/cabelo
// vanilla. skin nulo = padrão: tira os ARMO de avatar e veste de novo as peças do outfit dela.
// Prova do corpo em uso (roteiro "kael" do E2E): sexo da base, esqueleto da raça para esse sexo (o .nif que o motor
// carrega), se o 3D carregado tem os ossos de seio do esqueleto feminino ("NPC L Breast": o skeleton.nif masculino
// não tem), altura (TESNPC +0x1F8, raça data.height[sexo]) e escala de mundo do nó raiz. Uma linha "corpo:" no log.
bool g_logBody = false;
// Percorre o 3D: conta os nós, acha os que têm o nome pedido (sem diferenciar maiúsculas) e guarda até 4 nomes.
NiAVObject* WalkBones(NiAVObject* o, const char* needle, int& total, int& hits, std::string& names, int depth = 0)
{
	if (!o || depth > 64) return nullptr;
	++total;
	NiAVObject* first = nullptr;
	if (o->m_name) {
		std::string n = o->m_name, low = n;
		for (char& c : low) c = char(std::tolower(static_cast<unsigned char>(c)));
		if (low.find(needle) != std::string::npos) {
			first = o;
			if (++hits <= 4) names += (names.empty() ? "" : ", ") + n;
		}
	}
	if (NiNode* node = o->GetAsNiNode()) {
		for (UInt32 i = 0; i < node->m_children.m_emptyRunStart; ++i) {
			NiAVObject* f = WalkBones(node->m_children.m_data[i], needle, total, hits, names, depth + 1);
			if (!first) first = f;
		}
	}
	return first;
}

void LogBody(Actor* a)
{
	auto npc = a ? DYNAMIC_CAST(a->baseForm, TESForm, TESNPC) : nullptr;
	if (!npc) return;
	int sex = CALL_MEMBER_FN(npc, GetSex)() == 1 ? 1 : 0;
	TESRace* race = npc->race.race;
	const char* skel = race && race->models[sex].name.data ? race->models[sex].name.data : "?";
	float raceH = race ? race->data.height[sex] : 0.0f;
	float npcH = *reinterpret_cast<float*>(reinterpret_cast<uint8_t*>(npc) + 0x1F8);
	NiNode* root = a->GetNiNode();
	// Prova do esqueleto no 3D carregado. Ossos de seio não servem: os esqueletos vanilla do SE não têm nenhum nó
	// "breast" (contado na árvore inteira, em jogo: 0 na Lucy e no Kael). Serve a altura da cabeça: o osso
	// "NPC Head [Head]" acima da raiz, dividido pela escala (o esqueleto feminino é mais baixo que o masculino).
	int total = 0, breasts = 0, heads = 0;
	std::string breastNames, headNames;
	float scale = 0.0f, headZ = 0.0f, shoulders = 0.0f, hips = 0.0f;
	if (root) {
		WalkBones(root, "breast", total, breasts, breastNames);
		int t2 = 0;
		NiAVObject* head = WalkBones(root, "npc head [head]", t2, heads, headNames);
		scale = root->m_worldTransform.scale;
		if (head && scale > 0.0f) headZ = (head->m_worldTransform.pos.z - root->m_worldTransform.pos.z) / scale;
		// Larguras de ombro (L/R UpperArm) e de quadril (L/R Thigh): o esqueleto feminino vanilla é mais estreito.
		auto width = [&](const char* l, const char* r) {
			int t = 0, h = 0;
			std::string n;
			NiAVObject* a1 = WalkBones(root, l, t, h, n);
			NiAVObject* a2 = WalkBones(root, r, t, h, n);
			if (!a1 || !a2 || scale <= 0.0f) return 0.0f;
			float dx = a1->m_worldTransform.pos.x - a2->m_worldTransform.pos.x, dy = a1->m_worldTransform.pos.y - a2->m_worldTransform.pos.y,
				  dz = a1->m_worldTransform.pos.z - a2->m_worldTransform.pos.z;
			return std::sqrt(dx * dx + dy * dy + dz * dz) / scale;
		};
		shoulders = width("npc l upperarm [luar]", "npc r upperarm [ruar]");
		hips = width("npc l thigh [lthg]", "npc r thigh [rthg]");
	}
	log::Info("corpo: {} base {} sexo {} raça {} esqueleto \"{}\" nós 3D {} cabeça a {:.1f} u da raiz, ombros {:.2f} u, quadril {:.2f} u (por escala) seio {} altura npc {:.2f} raça {:.2f} escala 3D {:.3f}",
		game::RefId(a), game::FormKey(npc), sex ? "feminino" : "masculino", race ? game::FormKey(race) : "?", skel,
		total, headZ, shoulders, hips, breasts, npcH, raceH, scale);
}

void ApplySkin(Actor* a, TESObjectARMO* skin)
{
	if (!a || !game::ConsoleAvailable()) return;
	char cmd[64];
	for (auto& av : g_avatars) {
		std::snprintf(cmd, sizeof(cmd), "removeitem %08X 10", av.armo->formID);
		game::ExecuteConsole(cmd, a);
	}
	if (skin) {
		std::snprintf(cmd, sizeof(cmd), "additem %08X 1", skin->formID);
		game::ExecuteConsole(cmd, a);
		std::snprintf(cmd, sizeof(cmd), "equipitem %08X", skin->formID);
		game::ExecuteConsole(cmd, a);
	} else if (auto base = g_npcBase ? DYNAMIC_CAST(g_npcBase, TESForm, TESNPC) : nullptr; base && base->defaultOutfit) {
		auto& arr = base->defaultOutfit->armorOrLeveledItemArray;
		for (UInt32 i = 0; i < arr.count; ++i) {
			TESForm* f = nullptr;
			arr.GetNthItem(i, f);
			if (!f || f->formType != kFormType_Armor) continue;
			std::snprintf(cmd, sizeof(cmd), "equipitem %08X", f->formID);
			game::ExecuteConsole(cmd, a);
		}
	}
	std::string avatarName;
	for (auto& av : g_avatars) {
		if (av.armo == skin) avatarName = av.name;
	}
	cloth::SetAvatar(avatarName);
	mouth::SetAvatar(avatarName);
	log::Debug("aparência: {}", skin ? "avatar " + game::RefId(skin->formID) + " vestido" : std::string("padrão (outfit)"));
	g_wornCheckAt = NowMs() + 6000;   // o equip pelo console leva um instante para marcar Worn
	g_logBody = true;                 // LogBody na próxima conferência (3D pronto)
}

// ---- troca de base (avatar de outro esqueleto) ----

// Base certa para o avatar: masculino → 0x830 (se o ESP tem); padrão e femininos → 0x800.
TESForm* BaseFor(const Avatar* av)
{
	if (av && av->male) {
		if (g_npcBaseMale) return g_npcBaseMale;
		log::Warn("companheira: avatar \"{}\" é masculino, mas o {} não tem a base 0x830; fica na feminina", av->name, kEsp);
	}
	return g_npcBase;
}

// Motivo para recusar a troca agora (vazio = pode).
std::string SwapRefusal(Actor* a)
{
	if (g_swap.active) return "busy";
	if (game::InCombat(a)) return "in_combat";
	UInt32 life = LifeState(a);
	if (life == 7 || life == 8) return "downed";
	if (game::IsMenuOpen("Dialogue Menu")) return "in_dialogue";
	auto it = g_control.find(a->formID);
	if (it != g_control.end() && it->second.released) return it->second.cause == "scene" ? "in_scene" : it->second.cause;
	return "";
}

std::map<UInt32, int> Counts(TESObjectREFR* ref)
{
	std::map<UInt32, int> out;   // ARMO não jogáveis (avatares) ficam fora (player::Items)
	for (auto& [form, n] : player::Items(ref)) out[form->formID] += n;
	return out;
}

void DeleteRef(TESObjectREFR* r)
{
	if (!r) return;
	game::ExecuteConsole("disable", r);
	game::ExecuteConsole("markfordelete", r);
}

void FinishSwap(Actor* nova, const std::string& error)
{
	SwapDone done = std::move(g_swap.done);
	g_swap = Swap{};
	if (done) done(nova, error);
}

void AbortSwap(const std::string& reason)
{
	Actor* old = ActorByFormId(g_swap.oldId);
	Actor* nova = ActorByFormId(g_swap.newId);
	if (g_swap.moved && old && nova) {
		char cmd[64];
		std::snprintf(cmd, sizeof(cmd), "removeallitems %08X", old->formID);
		game::ExecuteConsole(cmd, nova);   // devolve tudo à antiga
	}
	DeleteRef(nova);
	log::Warn("companheira: troca de base desfeita ({}); a antiga ficou como estava", reason);
	FinishSwap(nullptr, reason);
}

// Começa a troca: cria a nova no lugar da antiga, já com o avatar no inventário (aparece com ele ao carregar).
void StartSwap(Actor* old, TESForm* base, const Avatar* av, SwapDone done)
{
	TESObjectREFR* ref = PlaceAtMe_Native((*g_skyrimVM)->GetClassRegistry(), 0, old, base, 1, true, false);
	Actor* nova = ref ? DYNAMIC_CAST(ref, TESObjectREFR, Actor) : nullptr;
	if (!nova) {
		done(nullptr, "create_failed");
		return;
	}
	if (av) {
		char cmd[64];
		std::snprintf(cmd, sizeof(cmd), "additem %08X 1", av->armo->formID);
		game::ExecuteConsole(cmd, nova);
		std::snprintf(cmd, sizeof(cmd), "equipitem %08X", av->armo->formID);
		game::ExecuteConsole(cmd, nova);
	}
	g_swap = Swap{};
	g_swap.active = true;
	g_swap.oldId = old->formID;
	g_swap.newId = nova->formID;
	g_swap.avatar = av;
	g_swap.deadline = NowMs() + 15000;
	g_swap.done = std::move(done);
	log::Info("companheira: troca de base {} → {} ({}) começou", game::RefId(old), game::RefId(nova), game::FormKey(base));
}

void UpdateSwap(int64_t now)
{
	if (!g_swap.active || g_swap.papyrus) return;
	Actor* old = ActorByFormId(g_swap.oldId);
	Actor* nova = ActorByFormId(g_swap.newId);
	if (!old) return AbortSwap("old_gone");
	if (!nova) return AbortSwap("create_failed");
	if (!nova->GetNiNode()) {
		if (now > g_swap.deadline) AbortSwap("not_loaded");
		return;
	}
	// Inventário: tira da nova o que a base trouxe e passa tudo da antiga; confere item a item.
	std::map<UInt32, int> before = Counts(old);
	{
		std::string list;
		for (auto& [form, n] : before) list += (list.empty() ? "" : " ") + game::RefId(form) + "x" + std::to_string(n);
		log::Info("companheira: inventário da antiga ({} tipo(s)): {}", before.size(), list);
	}
	game::ExecuteConsole("removeallitems", nova);
	char cmd[64];
	std::snprintf(cmd, sizeof(cmd), "removeallitems %08X", nova->formID);
	game::ExecuteConsole(cmd, old);
	g_swap.moved = true;
	std::map<UInt32, int> after = Counts(nova), left = Counts(old);
	if (after != before || !left.empty()) {
		log::Warn("companheira: inventário não bateu na troca ({} tipos antes, {} na nova, {} sobraram)", before.size(), after.size(), left.size());
		return AbortSwap("inventory_mismatch");
	}
	std::string list;
	for (auto& [form, n] : after) list += (list.empty() ? "" : " ") + game::RefId(form) + "x" + std::to_string(n);
	log::Info("companheira: inventário passado para a nova, igual ao da antiga ({} tipo(s)): {}", after.size(), list);
	g_swap.papyrus = true;
	int32_t order = papyrus::SendOrder("swap_base", {papyrus::Arg::Form(old), papyrus::Arg::Form(nova)}, [](const papyrus::Done& d) {
		if (!g_swap.active) return;
		if (!d.ok) return AbortSwap("swap_base: " + (d.reason.empty() ? std::string("falhou") : d.reason));
		Actor* o = ActorByFormId(g_swap.oldId);
		Actor* n = ActorByFormId(g_swap.newId);
		if (!o || !n) return AbortSwap("old_gone");
		// Nome: o da base antiga (o rename do host e o co-save mudam o FULL da base).
		auto fo = DYNAMIC_CAST(o->baseForm, TESForm, TESFullName);
		auto fn = DYNAMIC_CAST(n->baseForm, TESForm, TESFullName);
		if (fo && fn) fn->name = fo->name;
		if (auto it = g_control.find(o->formID); it != g_control.end()) {
			g_control[n->formID] = it->second;
			g_control.erase(o->formID);
		}
		g_markers.erase(o->formID);
		snapshot::NoteReplaced(o->formID, n->formID);
		const Avatar* av = g_swap.avatar;
		DeleteRef(o);
		g_swap.active = false;   // daqui em diante Find() acha a nova
		ApplySkin(n, av ? av->armo : nullptr);
		g_downed = false;
		g_lost = false;
		log::Info("companheira: troca de base terminada; {} substitui {}", game::RefId(n), game::RefId(g_swap.oldId));
		FinishSwap(n, "");
	}, 15000);
	if (order <= 0) AbortSwap("papyrus_unavailable");
}

// Ordem curta: responde quando o Papyrus terminar.
void Short(uint64_t req, const std::string& verb, std::vector<papyrus::Arg> args, const std::string& action)
{
	papyrus::SendOrder(verb, std::move(args), [req, action](const papyrus::Done& d) {
		Runtime& rt = Runtime::Get();
		json data = {{"action", pj::Str(action)}};
		// O Papyrus devolve as strings com a grafia do pool de strings da VM ("Sandbox", "Follow"): normaliza.
		std::string state = d.state;
		std::transform(state.begin(), state.end(), state.begin(), [](unsigned char ch) { return char(std::tolower(ch)); });
		if (!state.empty()) data[action == "wait" ? "mode" : "state"] = pj::Str(state);
		if (!d.kind.empty()) data["kind"] = pj::Str(d.kind);
		if (d.ok) rt.Reply(req, Code::Ok, "", data);
		else {
			data["reason"] = pj::Str(d.reason);
			rt.Fail(req, d.reason == "timeout" ? Code::Timeout : Code::Error, "ordem recusada: " + d.reason, data);
		}
	});
}

// Ordem longa: aceita na hora; o fim vira companion.action_finished.
// post: completa o fim (itens do saque, minério, fechadura...) e pode trocar success/reason.
using Post = std::function<void(Actor* who, const papyrus::Done& d, json& data)>;

void Long(uint64_t req, Actor* who, const std::string& verb, std::vector<papyrus::Arg> args, const std::string& action,
	const std::string& target, int64_t timeoutMs = 120000, Post post = nullptr)
{
	UInt32 actor = who->formID;
	papyrus::SendOrder(verb, std::move(args), [actor, action, target, post](const papyrus::Done& d) {
		json data = {{"action", pj::Str(action)}, {"success", pj::Bool(d.ok)}};
		if (!d.ok) data["reason"] = pj::Str(d.reason);
		if (!target.empty()) data["target"] = pj::Str(target);
		if (!d.kind.empty()) data["kind"] = pj::Str(d.kind);
		std::string state = d.state;
		std::transform(state.begin(), state.end(), state.begin(), [](unsigned char ch) { return char(std::tolower(ch)); });
		if (!state.empty()) data["state"] = pj::Str(state);
		if (post) {
			TESForm* f = LookupFormByID(actor);
			if (auto a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr) post(a, d, data);
		}
		Runtime::Get().Emit("companion.action_finished", game::RefId(actor), "", data);
		// Prazo estourado: o PathToReference do Papyrus continua; "stop" encerra a ordem (o Papyrus responde
		// interrupted à antiga, que já foi respondida aqui e é descartada).
		if (d.reason == "timeout") {
			TESForm* f = LookupFormByID(actor);
			if (auto a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr) papyrus::SendOrder("stop", {papyrus::Arg::Form(a)}, nullptr);
		}
	}, timeoutMs);
	Runtime::Get().Reply(req, Code::Ok, "", {{"accepted", pj::Bool(true)}, {"action", pj::Str(action)}});
}

// Prazo do move_to: 3x o tempo andando (~1,5 m/s; correndo ~4 m/s) + 10 s, entre 15 s e 120 s.
int64_t MoveDeadlineMs(double distM, bool run)
{
	double speed = run ? 4.0 : 1.5;
	double ms = (distM / speed) * 3000.0 + 10000.0;
	return static_cast<int64_t>(std::clamp(ms, 15000.0, 120000.0));
}

// Lugar diferente: células diferentes com uma delas interior (o caminho passa por uma porta de carregamento).
bool OtherPlace(TESObjectREFR* a, TESObjectREFR* b)
{
	if (!a || !b) return true;
	if (a->parentCell == b->parentCell) return false;
	return game::IsInterior(a->parentCell) || game::IsInterior(b->parentCell) || game::Worldspace(a) != game::Worldspace(b);
}

// Prazo de ir até t: pela distância; em outro lugar (porta no caminho) o máximo.
int64_t GoToDeadlineMs(Actor* a, TESObjectREFR* t, bool run)
{
	return OtherPlace(a, t) ? 120000 : MoveDeadlineMs(game::DistanceM(a, t), run);
}

// Argumentos do verbo "move_to" do Papyrus (GoTo: pacote de viagem MB_PkgTravel na vaga da companheira): ator,
// destino, correr, chegada (unidades), prazo (s).
std::vector<papyrus::Arg> GoToArgs(Actor* a, TESObjectREFR* dest, bool run, double arriveM, int64_t deadlineMs)
{
	using A = papyrus::Arg;
	return {A::Form(a), A::Form(dest), A::Bool(run), A::Float(float(arriveM * kUnitsPerMeter)), A::Float(float(deadlineMs) / 1000.0f)};
}

// Ir até um objeto e então agir: o mesmo caminho para use_ability e craft (interact e move_to usam o mesmo GoTo pelo
// Papyrus). then recebe os dois de novo (ou nullptr, se sumiram) e o fim da caminhada: d.ok = chegou; senão
// d.reason = interrupted, stuck, timeout ou no_slot.
using AfterGoTo = std::function<void(Actor* who, TESObjectREFR* target, const papyrus::Done& d)>;
void GoToThen(Actor* a, TESObjectREFR* t, bool run, double arriveM, AfterGoTo then)
{
	UInt32 actor = a->formID, target = t->formID;
	int64_t ms = GoToDeadlineMs(a, t, run);
	// O prazo do plugin passa o do Papyrus em 10 s: quem responde timeout normalmente é o GoTo (que já para e espera).
	papyrus::SendOrder("move_to", GoToArgs(a, t, run, arriveM, ms), [actor, target, then](const papyrus::Done& d) {
		TESForm* fa = LookupFormByID(actor);
		TESForm* ft = LookupFormByID(target);
		then(fa ? DYNAMIC_CAST(fa, TESForm, Actor) : nullptr, ft ? DYNAMIC_CAST(ft, TESForm, TESObjectREFR) : nullptr, d);
	}, ms + 10000);
}

// Fim de caminhada que falhou, no vocabulário do interact/use_ability/craft (§22.5): stuck vira unreachable.
std::string WalkFailure(const papyrus::Done& d)
{
	if (d.reason.empty()) return "interrupted";
	if (d.reason == "stuck" || d.reason == "no_slot") return "unreachable";
	return d.reason;
}

// interact recusado de saída (§22.5): resposta OK com accepted = false e o action_finished da falha em seguida.
void RefuseInteract(uint64_t req, Actor* who, const std::string& reason, const std::string& target,
	const json& extra = json::object())
{
	Runtime& rt = Runtime::Get();
	rt.Reply(req, Code::Ok, "", {{"accepted", pj::Bool(false)}, {"action", pj::Str("interact")}, {"reason", pj::Str(reason)}});
	json data = {{"action", pj::Str("interact")}, {"success", pj::Bool(false)}, {"reason", pj::Str(reason)}};
	for (auto& [k, v] : extra.items()) data[k] = v;
	if (!data.contains("items")) data["items"] = pj::StrList({});
	if (!target.empty()) data["target"] = pj::Str(target);
	rt.Emit("companion.action_finished", game::RefId(who), "", data);
}

// ---- comandos ----

void OnSpawn(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	// variant = nome do avatar (companion.appearance params.avatars); vazio não mexe na aparência. O plugin não escolhe
	// avatar pelo nome dela: isso é do host. Nome desconhecido é recusado antes de criar.
	std::string variant = pj::S(b, "variant");
	const Avatar* av = IsDefaultAvatar(variant) ? nullptr : AvatarByName(variant);
	if (!IsDefaultAvatar(variant) && !av) {
		rt.Fail(id, Code::InvalidArgument, "unknown_avatar: \"" + variant + "\" não está no " + kEsp, {{"reason", pj::Str("unknown_avatar")}});
		return;
	}
	Actor* a = Find();
	PlayerCharacter* p = game::Player();
	// Base: a do avatar pedido; sem variant, a da companheira que já existe (ou a feminina).
	TESForm* base = variant.empty() ? (a ? a->baseForm : g_npcBase) : BaseFor(av);
	if (a && a->baseForm != base) {
		// Reaproveitada com outro esqueleto: troca a referência antes (mesmas regras do appearance).
		std::string why = SwapRefusal(a);
		if (!why.empty()) {
			rt.Fail(id, Code::Unavailable, why + ": troca de esqueleto recusada agora", {{"reason", pj::Str(why)}});
			return;
		}
		std::string avName = av ? av->name : "";
		StartSwap(a, base, av, [id, b, avName](Actor* nova, const std::string& err) {
			Runtime& r = Runtime::Get();
			if (!nova) {
				r.Fail(id, Code::Error, err + ": troca de esqueleto falhou; a companheira ficou como estava", {{"reason", pj::Str(err)}});
				return;
			}
			serial::SetCompanionAvatar(avName);
			std::string name = pj::S(b, "name");
			if (!name.empty()) {
				if (auto full = DYNAMIC_CAST(nova->baseForm, TESForm, TESFullName)) full->name = BSFixedString(name.c_str());
				serial::SetCompanionName(name);
			}
			r.ReplyPayload(id, "entity", CompanionState(nova));
		});
		return;
	}
	if (!a) {
		TESObjectREFR* ref = PlaceAtMe_Native((*g_skyrimVM)->GetClassRegistry(), 0, p, base, 1, true, false);
		a = ref ? DYNAMIC_CAST(ref, TESObjectREFR, Actor) : nullptr;
		if (!a) {
			rt.Fail(id, Code::Error, "o jogo não criou a companheira");
			return;
		}
	}
	if (pj::Has(b, "position")) {
		auto v = pj::Vec3Of(b, "position");
		NiPoint3 pos(float(v.x * kUnitsPerMeter), float(v.y * kUnitsPerMeter), float(v.z * kUnitsPerMeter));
		NiPoint3 rot = a->rot;
		UInt32 nullHandle = *g_invalidRefHandle;
		MoveRefrToPosition(a, &nullHandle, game::IsInterior(p->parentCell) ? p->parentCell : nullptr, game::Worldspace(p), &pos, &rot);
	}
	std::string name = pj::S(b, "name");
	if (!name.empty()) {
		if (auto full = DYNAMIC_CAST(a->baseForm, TESForm, TESFullName)) full->name = BSFixedString(name.c_str());
		serial::SetCompanionName(name);
	}
	if (!variant.empty()) {
		ApplySkin(a, av ? av->armo : nullptr);
		serial::SetCompanionAvatar(av ? av->name : "");
		log::Info("companheira: avatar \"{}\" no spawn", av ? av->name : "padrão");
	}
	rt.ReplyPayload(id, "entity", CompanionState(a));
}

void OnList(uint64_t id, const json&, const json&)
{
	json list = json::array();
	if (Actor* a = Find()) list.push_back(CompanionState(a));
	Runtime::Get().ReplyPayload(id, "companions", {{"companions", list}});
}

void OnDespawn(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	Actor* a = ById(pj::S(b, "companionId"));
	if (!a) {
		rt.Fail(id, Code::NotFound, "companheira não encontrada");
		return;
	}
	papyrus::SendOrder("stop", {papyrus::Arg::Form(a)}, nullptr);
	game::ExecuteConsole("disable", a);
	rt.Reply(id, Code::Ok, "", {{"companion_id", pj::Str(game::RefId(a))}});
}

void OnControl(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	// A voz de outro jogador (ou da companheira dele) sai do boneco.
	if (pj::Has(b, "voice")) {
		if (Actor* puppet = coop::PuppetById(pj::S(b, "companionId"))) {
			g_voiceRef = puppet->formID;
			return voice::OnChunk(id, b["voice"], puppet);
		}
	}
	Actor* a = ById(pj::S(b, "companionId"));
	if (!a) {
		rt.Fail(id, Code::NotFound, "companheira não encontrada (ou não carregada)");
		return;
	}
	// Voz: não mexe na ação em andamento; vale também com o jogo no controle dela (§25).
	if (pj::Has(b, "voice")) {
		g_voiceRef = 0;
		return voice::OnChunk(id, b["voice"], a);
	}
	auto ctl = g_control.find(a->formID);
	if (ctl != g_control.end() && ctl->second.released) {
		rt.Fail(id, Code::Unavailable, "o jogo está controlando a companheira (" + ctl->second.cause + ")",
			{{"cause", pj::Str(ctl->second.cause)}});
		return;
	}
	if (!papyrus::Enabled()) {
		rt.Fail(id, Code::Unavailable, "ModBridge desligado pelo poder \"ModBridge\"", {{"cause", pj::Str("disabled")}});
		return;
	}
	using A = papyrus::Arg;
	auto target = [](const json& o, const char* key) -> TESObjectREFR* { return game::RefById(pj::S(o, key)); };

	if (pj::Has(b, "follow")) {
		const json& o = b["follow"];
		TESObjectREFR* t = pj::S(o, "targetId").empty() ? game::Player() : target(o, "targetId");
		if (!t) return rt.Fail(id, Code::NotFound, "alvo não encontrado");
		double minM = pj::F64(o, "minDistanceM", 0), maxM = pj::F64(o, "maxDistanceM", 0);
		Short(id, "follow", {A::Form(a), A::Form(t), A::Float(float(minM * kUnitsPerMeter)), A::Float(float(maxM * kUnitsPerMeter))}, "follow");
	} else if (pj::Has(b, "wait")) {
		const json& o = b["wait"];
		double radius = pj::F64(o, "radiusM", 7.0);
		bool hasPos = pj::Has(o, "position");
		TESObjectREFR* marker = hasPos ? Marker(a) : nullptr;
		if (hasPos && !marker) return rt.Fail(id, Code::Error, "marcador de destino indisponível (ModBridge.esp|0x810)");
		std::vector<papyrus::Arg> args = {A::Form(a), A::Bool(pj::B(o, "sandbox")), A::Float(float(radius * kUnitsPerMeter)), A::Form(marker)};
		if (hasPos) PushPos(args, pj::Vec3Of(o, "position"));
		Short(id, "wait", std::move(args), "wait");
	} else if (pj::Has(b, "moveTo")) {
		const json& o = b["moveTo"];
		TESObjectREFR* marker = Marker(a);
		if (!marker) return rt.Fail(id, Code::Error, "marcador de destino indisponível (ModBridge.esp|0x810)");
		auto v = pj::Vec3Of(o, "position");
		char buf[96];
		std::snprintf(buf, sizeof(buf), "%.2f,%.2f,%.2f", v.x, v.y, v.z);
		bool run = pj::F64(o, "speed") > 1.0;
		// A posição é do mundo do jogador: com ela em outro lugar (interior x exterior), o marcador vai para a célula do
		// jogador e o pacote de viagem passa a porta; senão, para a dela.
		Actor* player = *g_thePlayer;
		TESObjectREFR* anchor = (player && OtherPlace(a, player)) ? static_cast<TESObjectREFR*>(player) : a;
		double dist = OtherPlace(a, anchor) ? 1e9
			: std::hypot(a->pos.x / kUnitsPerMeter - v.x, a->pos.y / kUnitsPerMeter - v.y);
		int64_t ms = dist > 1e8 ? 120000 : MoveDeadlineMs(dist, run);
		// Papyrus GoTo: chegada a 128 unidades (~1,8 m) do marcador, na mesma célula/espaço; stuck = 10 s sem avançar
		// (aos 4 s reavalia o pacote); timeout = prazo; interrupted = outra ordem na vaga.
		std::vector<papyrus::Arg> args = GoToArgs(a, marker, run, 128.0 / kUnitsPerMeter, ms);
		args.push_back(A::Bool(true));
		args.push_back(A::Form(anchor));
		args.push_back(A::Float(float(v.x * kUnitsPerMeter)));
		args.push_back(A::Float(float(v.y * kUnitsPerMeter)));
		args.push_back(A::Float(float(v.z * kUnitsPerMeter)));
		Long(id, a, "move_to", std::move(args), "move_to", buf, ms + 10000,
			[](Actor* w, const papyrus::Done& d, json& data) {
				game::Pos p = game::PosM(w);
				data["position"] = pj::VecValue(p.x, p.y, p.z);
			});
	} else if (pj::Has(b, "attack")) {
		TESObjectREFR* t = target(b["attack"], "targetId");
		if (!t) return rt.Fail(id, Code::NotFound, "alvo não encontrado");
		Short(id, "attack", {A::Form(a), A::Form(t)}, "attack");
	} else if (pj::Has(b, "stop")) {
		Short(id, "stop", {A::Form(a)}, "stop");
	} else if (pj::Has(b, "interact")) {
		const json& o = b["interact"];
		std::string eid = pj::S(o, "entityId");
		// Alvo: entity_id (RefID, inclusive os do get_objects); senão o objeto mais perto de position (até 2 m); senão o
		// que o jogador mira; senão o objeto mais perto à frente dela (até 3 m de um ponto 1,5 m à frente).
		TESObjectREFR* t = nullptr;
		if (!eid.empty()) {
			t = game::RefById(eid);
		} else if (pj::Has(o, "position")) {
			auto v = pj::Vec3Of(o, "position");
			t = objects::Nearest(v.x, v.y, v.z, 2.0, a);
		} else if (UInt32 c = player::CrosshairRef()) {
			t = game::RefById(game::RefId(c));
		} else {
			game::Pos me = game::PosM(a);
			double yaw = game::YawDeg(a) * 3.14159265358979 / 180.0;
			t = objects::Nearest(me.x + std::sin(yaw) * 1.5, me.y + std::cos(yaw) * 1.5, me.z, 3.0, a);
		}
		if (!t) return RefuseInteract(id, a, "not_found", eid);
		if (game::DistanceM(a, t) > 64.0) return RefuseInteract(id, a, "too_far", game::RefId(t));
		if (coop::IsLootLocked(t)) return RefuseInteract(id, a, "locked", game::RefId(t));
		objects::Info info = objects::Describe(t);
		if (info.locked) {
			return RefuseInteract(id, a, "locked", game::RefId(t), {{"kind", pj::Str(info.kind)}, {"lock_level", pj::Str(info.lockLevel)}});
		}
		if (info.kind == "ore_vein") {
			objects::Result pre = objects::Mine(a, t, true);
			if (!pre.ok) {
				json extra = pre.data;
				return RefuseInteract(id, a, pre.reason, game::RefId(t), extra);
			}
		}
		std::string kind = info.kind;
		// O Papyrus anda até o alvo e ativa; o plugin completa: veio → minera; contêiner/corpo → saqueia (o NPC ativar um
		// contêiner não pega nada).
		// Mesmo GoTo do move_to (pacote de viagem até o próprio objeto, chegada a 160 unidades), prazo pela distância.
		int64_t ms = GoToDeadlineMs(a, t, false);
		Long(id, a, "interact", {A::Form(a), A::Form(t), A::Float(float(ms) / 1000.0f)}, "interact", game::RefId(t), ms + 10000,
			[tid = t->formID, kind](Actor* who, const papyrus::Done& d, json& data) {
				data["items"] = pj::StrList({});
				if (!d.ok) {
					if (d.reason == "stuck" || d.reason == "no_slot") data["reason"] = pj::Str("unreachable");
					return;
				}
				TESForm* f = LookupFormByID(tid);
				auto ref = f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
				if (!ref) return;
				objects::Result r;
				if (kind == "ore_vein") r = objects::Mine(who, ref);
				else if (kind == "container" || kind == "corpse") r = objects::Loot(ref, who);
				else return;
				for (auto& [k, v] : r.data.items()) data[k] = v;
				data["kind"] = pj::Str(kind);
				if (!r.ok) {
					data["success"] = pj::Bool(false);
					data["reason"] = pj::Str(r.reason);
				}
			});
	} else if (pj::Has(b, "lookAt")) {
		TESObjectREFR* t = target(b["lookAt"], "entityId");
		if (!t) return rt.Fail(id, Code::NotFound, "alvo não encontrado");
		Short(id, "look_at", {A::Form(a), A::Form(t)}, "look_at");
	} else if (pj::Has(b, "playAnimation")) {
		Short(id, "animation", {A::Form(a), A::String(pj::S(b["playAnimation"], "animation"))}, "play_animation");
	} else if (pj::Has(b, "say")) {
		std::string text = pj::S(b["say"], "text");
		game::ShowSubtitle(game::RefName(a) + ": " + text);
		rt.Reply(id, Code::Ok, "", {{"text", pj::Str(text)}});
	} else if (pj::Has(b, "rename")) {
		std::string name = pj::S(b["rename"], "name");
		if (auto full = DYNAMIC_CAST(a->baseForm, TESForm, TESFullName)) full->name = BSFixedString(name.c_str());
		serial::SetCompanionName(name);
		rt.Reply(id, Code::Ok, "", {{"name", pj::Str(name)}});
	} else if (pj::Has(b, "craft")) {
		// Confere (receita, estação a até 64 m, materiais), anda até a estação (GoToThen) e fabrica com o que ela carrega.
		const json& o = b["craft"];
		std::string item = pj::S(o, "item"), station = pj::S(o, "station");
		int count = int(pj::I64(o, "count", 1));
		rt.Reply(id, Code::Ok, "", {{"accepted", pj::Bool(true)}, {"action", pj::Str("craft")}});
		auto finish = [](Actor* who, objects::Result r) {
			json data = r.data;
			data["action"] = pj::Str("craft");
			data["success"] = pj::Bool(r.ok);
			if (!r.ok) data["reason"] = pj::Str(r.reason);
			Runtime::Get().Emit("companion.action_finished", game::RefId(who), "", data);
		};
		constexpr double kCraftWalkM = 64.0;
		TESObjectREFR* st = nullptr;
		objects::Result pre = objects::Craft(a, item, count, station, true, &st, kCraftWalkM);
		if (!pre.ok || !st || game::DistanceM(a, st) <= 2.5) {
			if (!pre.ok) return finish(a, pre);
			return finish(a, objects::Craft(a, item, count, station, false, nullptr, kCraftWalkM));
		}
		UInt32 actor = a->formID;
		GoToThen(a, st, false, 2.0, [actor, item, count, station, finish](Actor* who, TESObjectREFR* ref, const papyrus::Done& d) {
			if (!who) return;
			if (!d.ok || !ref) {
				objects::Result r;
				r.reason = WalkFailure(d);
				return finish(who, r);
			}
			// Na estação: a mesma (RefID) se pedida por id; senão a mais perto do tipo, agora a 2 m dela.
			finish(who, objects::Craft(who, item, count, station.empty() ? game::RefId(ref) : station, false, nullptr, kCraftWalkM));
		});
	} else if (pj::Has(b, "useAbility")) {
		const json& o = b["useAbility"];
		std::string ability = pj::S(o, "ability");
		std::string tid = pj::S(o, "targetId");
		TESObjectREFR* t = tid.empty() ? nullptr : game::RefById(tid);
		if (!t && pj::Has(o, "position")) {
			auto v = pj::Vec3Of(o, "position");
			t = objects::Nearest(v.x, v.y, v.z, 2.0, a);
		}
		UInt32 actor = a->formID;
		auto finish = [actor, ability](objects::Result r) {
			json data = r.data;
			data["action"] = pj::Str("use_ability");
			data["ability"] = pj::Str(ability);
			data["success"] = pj::Bool(r.ok);
			if (!r.ok) data["reason"] = pj::Str(r.reason);
			Runtime::Get().Emit("companion.action_finished", game::RefId(actor), "", data);
		};
		if (ability == "unlock" || ability == "light_torch") {
			rt.Reply(id, Code::Ok, "", {{"accepted", pj::Bool(true)}, {"action", pj::Str("use_ability")}, {"ability", pj::Str(ability)}});
			// Confere antes de andar (sem alvo, sem gazua, longe demais...).
			if (ability == "unlock") {
				objects::Result pre = objects::Unlock(a, t, true);
				if (!pre.ok) return finish(pre);
			} else if (!tid.empty() && !t) {
				objects::Result nt;
				nt.reason = "no_target";
				return finish(nt);
			}
			auto act = [ability, finish](Actor* who, TESObjectREFR* target) {
				finish(ability == "unlock" ? objects::Unlock(who, target) : objects::LightTorch(who, target));
			};
			// Perto (ou sem alvo): na hora. Longe: anda até o alvo (move_to do Papyrus no próprio objeto) e então age.
			if (!t || game::DistanceM(a, t) <= 2.5) return act(a, t);
			GoToThen(a, t, false, 2.0, [act, finish](Actor* who, TESObjectREFR* ref, const papyrus::Done& d) {
				if (!who || !ref || !d.ok) {
					objects::Result r;
					r.reason = WalkFailure(d);
					return finish(r);
				}
				act(who, ref);
			});
			return;
		}
		// Outras: feitiço, grito ou poção pela forma ("Skyrim.esm|0x012FCD"), pelo Papyrus (custo de magia no script).
		TESForm* form = game::FormByKey(ability);
		bool known = form && (form->formType == kFormType_Spell || form->formType == kFormType_Shout || form->formType == kFormType_Potion);
		if (!known) {
			rt.Reply(id, Code::Ok, "", {{"accepted", pj::Bool(true)}, {"action", pj::Str("use_ability")}, {"ability", pj::Str(ability)}});
			objects::Result r;
			r.reason = "unknown_ability";
			return finish(r);
		}
		Long(id, a, "use_ability", {A::Form(a), A::Form(form), A::Form(t)}, "use_ability", t ? game::RefId(t) : "", 30000,
			[ability](Actor*, const papyrus::Done&, json& data) { data["ability"] = pj::Str(ability); });
	} else if (pj::Has(b, "appearance")) {
		std::string name = pj::S(b["appearance"], "avatar");
		const Avatar* av = IsDefaultAvatar(name) ? nullptr : AvatarByName(name);
		if (!IsDefaultAvatar(name) && !av) {
			return rt.Fail(id, Code::InvalidArgument, "unknown_avatar: \"" + name + "\" não está no " + kEsp,
				{{"reason", pj::Str("unknown_avatar")}});
		}
		TESForm* base = BaseFor(av);
		if (a->baseForm != base) {
			// Outro esqueleto: troca a referência (nova base) e responde quando terminar, com o id novo.
			std::string why = SwapRefusal(a);
			if (!why.empty()) {
				return rt.Fail(id, Code::Unavailable, why + ": troca de esqueleto recusada agora", {{"reason", pj::Str(why)}});
			}
			std::string oldId = game::RefId(a);
			std::string avName = av ? av->name : "";
			StartSwap(a, base, av, [id, oldId, avName](Actor* nova, const std::string& err) {
				Runtime& r = Runtime::Get();
				if (!nova) {
					r.Fail(id, Code::Error, err + ": troca de esqueleto falhou; a companheira ficou como estava", {{"reason", pj::Str(err)}});
					return;
				}
				serial::SetCompanionAvatar(avName);
				r.Reply(id, Code::Ok, "", {{"avatar", pj::Str(avName)}, {"companion_id", pj::Str(game::RefId(nova))},
					{"replaced", pj::Str(oldId)}});
			});
			return;
		}
		ApplySkin(a, av ? av->armo : nullptr);
		serial::SetCompanionAvatar(av ? av->name : "");
		rt.Reply(id, Code::Ok, "", {{"avatar", pj::Str(av ? av->name : "")}, {"companion_id", pj::Str(game::RefId(a))}});
	} else {
		// TODO(fase-8, skyrim): give/equip/pick_up e use_ability (companion.abilities) verificados em jogo.
		rt.Fail(id, Code::Unsupported, "ação da companheira ainda não suportada no Skyrim");
	}
}

}  // namespace

bool Resolve()
{
	DataHandler* dh = DataHandler::GetSingleton();
	const ModInfo* mod = dh ? dh->LookupModByName(kEsp) : nullptr;
	if (!mod || !mod->IsActive()) {
		log::Info("companheira: {} não está ativo (capacidades companion.* fora do Hello)", kEsp);
		return false;
	}
	g_npcBase = EspForm(kLocalCompanion);
	g_npcBaseMale = EspForm(kLocalCompanionMale);
	g_quest = EspForm(kLocalControlQuest);
	g_markerBase = EspForm(kLocalTravelMarker);
	ResolveAvatars(mod);
	Runtime::Get().companionReady = g_npcBase && g_quest && papyrus::Registered();
	log::Info("companheira: NPC {} quest {} marcador {} papyrus {} → {}", g_npcBase ? "ok" : "falta", g_quest ? "ok" : "falta",
		g_markerBase ? "ok" : "falta", papyrus::Registered() ? "ok" : "falta",
		Runtime::Get().companionReady ? "pronta" : "indisponível");
	return Runtime::Get().companionReady;
}

void Register(Runtime& rt)
{
	rt.RegisterHandler("spawnCompanion", OnSpawn);
	rt.RegisterHandler("listCompanions", OnList);
	rt.RegisterHandler("despawnCompanion", OnDespawn);
	rt.RegisterHandler("controlCompanion", OnControl);
}

json Capabilities(bool includeUnverified)
{
	json caps = json::array();
	for (const CapInfo& c : kCaps) {
		if (!c.verified && !includeUnverified) continue;
		json cap = {{"name", c.name}, {"version", 1}};
		std::string n = c.name;
		if (n == "companion.control") cap["params"] = {{"wait_default_radius_m", pj::Dbl(7.0)}};
		if (n == "companion.abilities") {
			cap["params"] = {{"list", pj::StrList({"unlock", "light_torch"})},
				{"description", pj::Str("unlock (gazua ou feitiço de abrir) e light_torch (tocha na mão ou luz do mundo); "
										"também aceita a forma de um feitiço, grito ou poção que ela tenha (\"Skyrim.esm|0x012FCD\")")}};
		}
		if (n == "companion.craft") {
			cap["params"] = {{"stations", pj::StrList(objects::StationTypes())},
				{"description", pj::Str("receitas do jogo (COBJ); estação a até 32 m dela; place não suportado")}};
		}
		if (n == "companion.appearance") {
			std::vector<std::string> names;
			for (auto& av : g_avatars) names.push_back(av.name);
			if (names.empty()) continue;
			cap["params"] = {{"avatars", pj::StrList(names)}};
		}
		if (n == "companion.voice") {
			if (!voice::Available()) continue;
			cap["params"] = voice::CapabilityParams();
		}
		caps.push_back(cap);
	}
	return caps;
}

void OnWorldOpened()
{
	g_reapply = true;
	g_downed = false;
	g_lost = false;
	g_markers.clear();   // ids de referências criadas não valem entre saves
	cloth::Reset();
	mouth::Reset();
	// Carregou um save no meio de uma troca de base: o save manda (as referências de antes não valem mais).
	if (g_swap.active) FinishSwap(nullptr, "load");
}

void Update(int64_t now)
{
	papyrus::Update(now);
	if (!Runtime::Get().companionReady || !game::InWorld()) {
		voice::Update(nullptr, now);   // abre a saída de som e cala na tela de carregamento
		mouth::Update(nullptr, now);
		return;
	}
	UpdateSwap(now);
	Actor* a = Find();
	if (g_voiceRef && !coop::Active()) g_voiceRef = 0;
	Actor* puppet = g_voiceRef ? ActorByFormId(g_voiceRef) : nullptr;
	voice::Update(g_voiceRef ? puppet : a, now);
	mouth::Update(g_voiceRef ? nullptr : a, now);   // a boca dela não mexe com a fala de outro
	cloth::Update(a, now);
	if (!a) return;
	// Save carregado: o nome muda só a forma em memória; reaplica o que o co-save guardou (e veste de novo o avatar).
	if (g_reapply && a->GetNiNode()) {
		g_reapply = false;
		std::string name = serial::CompanionName();
		if (!name.empty()) {
			if (auto full = DYNAMIC_CAST(a->baseForm, TESForm, TESFullName)) full->name = BSFixedString(name.c_str());
		}
		std::string avatar = serial::CompanionAvatar();
		if (const Avatar* av = avatar.empty() ? nullptr : AvatarByName(avatar)) {
			ApplySkin(a, av->armo);
			log::Info("companheira: avatar \"{}\" reaplicado após carregar", av->name);
		}
	}
	// O motor volta a vestir o outfit (troca de célula, carregar) ou alguém troca a roupa dela: o avatar fica por cima.
	// Confere a cada 3 s e veste de novo se saiu.
	// Caída (sangramento) não troca de roupa: espera levantar (conferido em jogo: o equip não pega e repetia a cada 3 s).
	if (now >= g_wornCheckAt && a->GetNiNode() && LifeState(a) != 7 && LifeState(a) != 8) {
		g_wornCheckAt = now + 3000;
		if (g_logBody) {
			g_logBody = false;
			LogBody(a);
		}
		std::string avatar = serial::CompanionAvatar();
		const Avatar* av = avatar.empty() ? nullptr : AvatarByName(avatar);
		// Só veste de novo se faltar em duas conferências seguidas (6 s) e no máximo a cada 15 s: logo depois de uma
		// troca de base a referência nova ainda não marca Worn numa conferência (visto em jogo: uma vez por troca), e
		// reequipar à toa custa e pode piscar a roupa no meio de uma animação.
		bool missing = av && !player::IsWorn(a, av->armo);
		g_wornMisses = missing ? g_wornMisses + 1 : 0;
		if (missing && g_wornMisses >= 2 && now - g_lastRedress >= 15000) {
			log::Info("companheira: avatar \"{}\" não estava vestido (2 conferências); vestindo de novo", av->name);
			g_lastRedress = now;
			g_wornMisses = 0;
			bool logBody = g_logBody;
			ApplySkin(a, av->armo);
			g_logBody = logBody;   // a linha "corpo:" é da aplicação pedida, não do vigia
		} else if (missing) {
			log::Debug("companheira: avatar \"{}\" não marcado como vestido ({}ª conferência)", av->name, g_wornMisses);
		}
	}
	// Sangramento (essencial caído): downed → recovered, com liberação do controle.
	UInt32 life = LifeState(a);
	bool downed = life == 7 || life == 8;
	if (downed != g_downed) {
		g_downed = downed;
		Runtime& rt = Runtime::Get();
		double hp = game::AvCurrent(a, game::kAV_Health);
		if (downed) {
			rt.Emit("companion.downed", game::RefId(a), "", {{"cause", pj::Str("damage")}, {"health", pj::Dbl(hp)}});
			SetReleased(a->formID, true, "downed");
		} else {
			rt.Emit("companion.recovered", game::RefId(a), "", {{"health", pj::Dbl(hp)}});
			SetReleased(a->formID, false, "downed");
		}
	}
	// Perdida: longe demais ou em outra célula/espaço.
	PlayerCharacter* p = game::Player();
	bool otherCell = game::IsInterior(p->parentCell) ? a->parentCell != p->parentCell : game::Worldspace(a) != game::Worldspace(p);
	double dist = game::DistanceM(a, p);
	bool lost = otherCell || dist > kLostDistanceM;
	if (lost && !g_lost) {
		Runtime::Get().Emit("companion.lost", game::RefId(a), "",
			{{"distance_m", pj::Dbl(dist)}, {"reason", pj::Str(otherCell ? "other_cell" : "far")}});
	}
	g_lost = lost;
}

void OnBleedout(UInt32) {}   // tratado no Update pelo estado de vida (pega também o "essencial caído")

void OnActivate(UInt32 object, UInt32 actor)
{
	if (!g_npcBase) return;
	PlayerCharacter* p = game::Player();
	TESForm* f = LookupFormByID(object);
	auto ref = f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
	if (!p || actor != p->formID || !ref || !IsCompanionBase(ref->baseForm) || coop::IsPuppet(ref)) return;
	Runtime::Get().Emit("companion.interact", game::RefId(p), game::RefId(object),
		{{"hand", pj::Str("")}, {"item", pj::Str("")}, {"sneaking", pj::Bool(game::IsSneaking(p))}});
}

void OnMenu(const std::string& menu, bool opening)
{
	if (menu != "Loading Menu") return;
	if (opening == g_loading) return;
	g_loading = opening;
	for (auto& [actor, ctl] : g_control) {
		if (opening && !ctl.released) SetReleased(actor, true, "load");
		else if (!opening && ctl.released && ctl.cause == "load") SetReleased(actor, false, "load");
	}
}

void OnDeath(UInt32) {}

void OnControlChanged(UInt32 actor, bool released, const std::string& cause)
{
	TESForm* f = LookupFormByID(actor);
	auto a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
	if (!a || !IsCompanionBase(a->baseForm)) return;   // as vagas de NPC não têm a regra de controle no contrato
	SetReleased(actor, released, cause.empty() ? "game" : cause);
}

void OnPowerMenu(int choice)
{
	static const char* kChoices[] = {"ligar", "desligar", "dispensar a companheira"};
	log::Info("poder ModBridge: {}", choice >= 0 && choice <= 2 ? kChoices[choice] : "?");
	if (choice == 1 || choice == 0) Runtime::Get().RefreshCapabilities(choice == 1 ? "desligado pelo jogador" : "ligado pelo jogador");
}

bool IsCompanion(TESObjectREFR* ref) { return ref && IsCompanionBase(ref->baseForm) && !coop::IsPuppet(ref); }

std::string Appearance(TESObjectREFR* ref) { return IsCompanion(ref) ? serial::CompanionAvatar() : std::string(); }

TESForm* BodyBase(bool male) { return male && g_npcBaseMale ? g_npcBaseMale : g_npcBase; }

bool AvatarByName(const std::string& name, TESObjectARMO** armo, bool* male)
{
	for (auto& av : g_avatars) {
		if (_stricmp(av.name.c_str(), name.c_str()) != 0) continue;
		if (armo) *armo = av.armo;
		if (male) *male = av.male;
		return true;
	}
	return false;
}

bool SwapInProgress(UInt32 formId) { return g_swap.active && (formId == g_swap.oldId || formId == g_swap.newId); }

}  // namespace mb::companion
