// Npcs.cpp — NPCs (M3): npc.query (ListNpcs, GetNpc), entity.parameters (SetEntityParameters) e npc.animation.
#include "Entities.h"
#include "Game.h"
#include "Runtime.h"
#include "Snapshot.h"

#include <cctype>

namespace mb::npcs {

namespace {

using pj::Code;

void OnListNpcs(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	game::Pos center = game::PosM(p);
	if (pj::Has(b, "near")) {
		auto v = pj::Vec3Of(b, "near");
		center = {v.x, v.y, v.z};
	}
	double radius = pj::F64(b, "radiusM");
	std::string type = pj::S(b, "type");
	uint64_t limit = static_cast<uint64_t>(pj::I64(b, "limit"));
	bool goals = pj::B(b, "includeGoals");

	struct Hit {
		Actor* a;
		double d;
	};
	std::vector<Hit> hits;
	for (Actor* a : game::LoadedActors()) {
		if (!a->parentCell) continue;
		double d = game::DistanceM(center, game::PosM(a));
		if (radius > 0 && d > radius) continue;
		if (!type.empty() && game::FormKey(game::BaseOf(a)) != type && game::RaceName(a) != type) continue;
		hits.push_back({a, d});
	}
	std::sort(hits.begin(), hits.end(), [](const Hit& x, const Hit& y) { return x.d < y.d; });
	json npcs = json::array();
	for (auto& h : hits) {
		if (limit && npcs.size() >= limit) break;
		json s = entities::State(h.a, {false, goals});
		s["extra"]["distance_m"] = pj::Dbl(h.d);
		npcs.push_back(s);
	}
	rt.ReplyPayload(id, "npcs", {{"npcs", npcs}});
}

void OnGetNpc(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string npcId = pj::S(b, "npcId");
	Actor* a = npcId.empty() ? nullptr : game::ActorById(npcId);
	if (!a || !a->parentCell) {
		rt.Fail(id, Code::NotFound, "NPC não encontrado (ou não carregado): " + npcId);
		return;
	}
	rt.ReplyPayload(id, "entity", entities::State(a, {true, true}));
}

// entity.parameters: graph:<nome> = variável do grafo de animação (bool/int/float). Atributos são só leitura.
void OnSetParameters(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string entityId = pj::S(b, "entityId");
	TESObjectREFR* ref = game::RefById(entityId);
	if (!ref || !ref->parentCell) {
		rt.Fail(id, Code::NotFound, "entidade não encontrada: " + entityId);
		return;
	}
	if (!pj::Has(b, "parameters") || !b["parameters"].is_object()) {
		rt.Fail(id, Code::InvalidArgument, "parameters vazio");
		return;
	}
	json changed = json::object();
	for (auto it = b["parameters"].begin(); it != b["parameters"].end(); ++it) {
		const std::string& key = it.key();
		if (key.rfind("graph:", 0) != 0) {
			rt.Fail(id, Code::InvalidArgument, "parâmetro só de leitura ou desconhecido: " + key + " (graváveis: graph:<variável>)");
			return;
		}
		std::string var = key.substr(6);
		const json& v = it.value();
		bool ok = false;
		if (auto bv = pj::AsBool(v)) ok = game::SetGraphBool(ref, var.c_str(), *bv);
		else if (v.contains("intValue")) ok = game::SetGraphInt(ref, var.c_str(), static_cast<int>(*pj::AsNumber(v)));
		else if (auto n = pj::AsNumber(v)) ok = game::SetGraphFloat(ref, var.c_str(), static_cast<float>(*n));
		if (!ok) {
			rt.Fail(id, Code::InvalidArgument, "o grafo de animação recusou " + key + " (variável inexistente ou tipo errado)");
			return;
		}
		changed[key] = v;
	}
	rt.Emit("entity.parameters_changed", game::RefId(ref), "", {{"changed", pj::Map(changed)}});
	rt.Reply(id, Code::Ok, "", {{"changed", pj::Map(changed)}});
}

// npc.animation: só eventos sabidamente seguros. Um evento de locomoção ou da máquina de estados mandado direto ao grafo
// de um NPC pode deixar o grafo num estado que o motor não espera: em jogo, JumpStandingStart logo depois de ela correr
// congelou o jogo (21/12/2026, minidump: threads do motor esperando umas às outras, plugin ocioso). Aceita: Idle*
// (gestos, conversa, sentar/deitar no chão) fora da lista de proibidos, e os nomes do contrato.
std::string UnsafeAnimation(const std::string& anim)
{
	std::string low = anim;
	for (char& c : low) c = char(std::tolower(static_cast<unsigned char>(c)));
	static const char* kDenied[] = {"jump", "movestart", "movestop", "turn", "sprint", "sneak", "bleedout", "stagger",
		"recoil", "paired", "kill", "death", "ragdoll", "knockdown", "getup", "attack", "bash", "block", "bow", "spell",
		"cast", "shout", "weapon", "equip", "unequip", "draw", "sheathe", "horse", "mount", "dragon", "swim", "fall",
		"land", "furniture", "chair", "bed", "werewolf", "vampire"};
	for (const char* d : kDenied) {
		if (low.find(d) != std::string::npos) return std::string("evento de locomoção/estado (") + d + ")";
	}
	if (low.rfind("idle", 0) != 0) return "fora da lista segura (só Idle*: IdleWave, IdleStop, IdleForceDefaultState...)";
	return {};
}

void OnPlayAnimation(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string npcId = pj::S(b, "npcId");
	TESObjectREFR* ref = game::RefById(npcId);
	if (!ref || !ref->parentCell) {
		rt.Fail(id, Code::NotFound, "entidade não encontrada: " + npcId);
		return;
	}
	std::string anim = pj::S(b, "animation");
	if (anim.empty()) {
		rt.Fail(id, Code::InvalidArgument, "animation vazio (evento do grafo, ex.: IdleWave, IdleStop)");
		return;
	}
	if (std::string why = UnsafeAnimation(anim); !why.empty()) {
		rt.Fail(id, Code::InvalidArgument, "animação recusada: " + anim + " — " + why);
		return;
	}
	Actor* actor = DYNAMIC_CAST(ref, TESObjectREFR, Actor);
	if (actor && game::IsDead(actor)) {
		rt.Fail(id, Code::Unavailable, "animação recusada: o ator está morto");
		return;
	}
	if (!ref->GetNiNode()) {
		rt.Fail(id, Code::Unavailable, "animação recusada: o ator não está carregado (sem 3D)");
		return;
	}
	if (companion::SwapInProgress(ref->formID)) {
		rt.Fail(id, Code::Unavailable, "animação recusada: troca de base em curso");
		return;
	}
	bool ok = game::SendAnimationEvent(ref, anim.c_str());
	if (!ok) {
		rt.Fail(id, Code::InvalidArgument, "o grafo de animação não aceitou o evento " + anim);
		return;
	}
	rt.Reply(id, Code::Ok, "", {{"animation", pj::Str(anim)}});
}

}  // namespace

void Register(Runtime& rt)
{
	rt.RegisterHandler("listNpcs", OnListNpcs);
	rt.RegisterHandler("getNpc", OnGetNpc);
	rt.RegisterHandler("setEntityParameters", OnSetParameters);
	rt.RegisterHandler("playAnimation", OnPlayAnimation);
}

}  // namespace mb::npcs
