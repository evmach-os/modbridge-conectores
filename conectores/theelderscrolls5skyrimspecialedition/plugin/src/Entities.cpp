#include "Entities.h"

#include "Coop.h"
#include "Game.h"
#include "Proto.h"
#include "Runtime.h"

namespace mb::entities {

namespace {
std::mutex g_targetsMutex;
std::unordered_map<UInt32, UInt32> g_targets;
}  // namespace

void SetCombatTarget(UInt32 actor, UInt32 target)
{
	std::lock_guard lock(g_targetsMutex);
	if (target) g_targets[actor] = target;
	else g_targets.erase(actor);
}

void ClearCombatTargets()
{
	std::lock_guard lock(g_targetsMutex);
	g_targets.clear();
}

std::string CombatTargetId(Actor* actor)
{
	if (!actor) return {};
	UInt32 target = 0;
	{
		std::lock_guard lock(g_targetsMutex);
		auto it = g_targets.find(actor->formID);
		if (it != g_targets.end()) target = it->second;
	}
	if (!target) return {};
	// Combate terminado sem evento (morte, descarregou): só vale enquanto o ator está em combate.
	if (!game::InCombat(actor)) return {};
	return game::RefId(target);
}

std::string GoalName(Actor* actor)
{
	TESForm* pkg = game::CurrentPackage(actor);
	return pkg ? game::FormKey(pkg) : std::string();
}

json Goals(Actor* actor)
{
	json goals = json::array();
	std::string name = GoalName(actor);
	if (!name.empty()) {
		// TODO(fase-8, skyrim): nome legível do procedimento do pacote (seguir, sandbox, viajar...) — hoje é a forma.
		goals.push_back({{"name", name}, {"priority", 0}, {"running", true},
			{"extra", {{"kind", pj::Str("package")}}}});
	}
	if (game::InCombat(actor)) {
		goals.push_back({{"name", "combat"}, {"priority", 1}, {"running", true}, {"extra", json::object()}});
	}
	return goals;
}

json State(Actor* a, const Options& opt)
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* player = game::Player();
	const bool isPlayer = a == player;
	const auto pos = game::PosM(a);
	const bool dead = game::IsDead(a);

	json tags = json::array();
	if (isPlayer) {
		tags.push_back("player");
		tags.push_back("local");
	} else if (coop::IsPuppet(a)) {
		tags.push_back("puppet");   // outro jogador (ou a companheira dele): nem hostil, nem NPC daqui
	} else {
		tags.push_back("npc");
		if (game::IsTeammate(a)) tags.push_back("follower");
		if (game::IsHostileToPlayer(a)) tags.push_back("hostile");
		else tags.push_back("passive");
	}

	std::string pose = "standing";
	if (dead) pose = "dying";
	else if (a->actorState.flags04 & ActorState::kState_Swimming) pose = "swimming";
	else if (game::IsSneaking(a)) pose = "crouching";

	json extra = {
		{"form", pj::Str(game::FormKey(game::BaseOf(a)))},
		{"base_name", pj::Str(game::FormName(a->baseForm))},
		{"race", pj::Str(game::RaceName(a))},
		{"level", pj::Int(game::Level(a))},
		{"cell", pj::Str(game::CellName(a->parentCell))},
		{"interior", pj::Bool(game::IsInterior(a->parentCell))},
		{"in_combat", pj::Bool(game::InCombat(a))},
		{"weapon_drawn", pj::Bool(game::IsWeaponDrawn(a))},
		{"sneaking", pj::Bool(game::IsSneaking(a))},
		{"dynamic", pj::Bool((a->formID >> 24) == 0xFF)},
	};
	if (std::string look = companion::Appearance(a); !look.empty()) extra["appearance"] = pj::Str(look);

	json params = {
		{"magicka", pj::Dbl(game::AvCurrent(a, game::kAV_Magicka))},
		{"magicka_max", pj::Dbl(game::AvMax(a, game::kAV_Magicka))},
		{"stamina", pj::Dbl(game::AvCurrent(a, game::kAV_Stamina))},
		{"stamina_max", pj::Dbl(game::AvMax(a, game::kAV_Stamina))},
	};
	if (opt.detailed) {
		for (int i = 0; i < 18; ++i) {
			params[std::string("skill.") + game::kSkillNames[i]] = pj::Dbl(game::AvCurrent(a, game::kAV_OneHanded + i));
		}
		params["carry_weight"] = pj::Dbl(game::AvCurrent(a, game::kAV_CarryWeight));
		if (TESForm* pkg = game::CurrentPackage(a)) extra["package"] = pj::Str(game::FormKey(pkg));
		if (a != game::Player()) extra["detects_player"] = pj::Bool(CombatTargetId(a) == game::RefId(game::Player()));
	}

	json state = {
		{"ref", rt.Ref(game::RefId(a))},
		{"type", game::FormKey(game::BaseOf(a))},
		{"name", game::RefName(a)},
		{"position", pj::Vec(pos.x, pos.y, pos.z)},
		{"rotation", {{"yaw", game::YawDeg(a)}, {"pitch", game::PitchDeg(a)}, {"roll", 0.0}}},
		{"health", game::AvCurrent(a, game::kAV_Health)},
		{"maxHealth", game::AvMax(a, game::kAV_Health)},
		{"alive", !dead},
		{"tags", tags},
		{"pose", pose},
		{"world", game::WorldName(a)},
		{"extra", extra},
		{"parameters", params},
	};
	std::string target = CombatTargetId(a);
	if (!target.empty()) state["target"] = rt.Ref(target);
	if (opt.includeGoals) state["goals"] = Goals(a);
	return state;
}

}  // namespace mb::entities
