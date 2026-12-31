#include "Snapshot.h"

#include "Entities.h"
#include "Game.h"
#include "Proto.h"
#include "Runtime.h"

namespace mb::snapshot {

namespace {

constexpr double kPosEpsilonM = 0.01;
constexpr double kRotEpsilonDeg = 0.5;
constexpr int64_t kWorldPeriodMs = 1000;

struct Track {
	game::Pos pos;
	double yaw = 0, pitch = 0;
	float health = 0, maxHealth = 0;
	bool alive = true;
	std::string target, goal, world, pose;
	bool combat = false, drawn = false, sneaking = false;
	float magicka = 0, stamina = 0;
	bool seen = false;
};

std::unordered_map<UInt32, Track> g_tracked;
std::vector<UInt32> g_trackedOrder;
std::unordered_map<UInt32, UInt32> g_replaced;   // antiga → nova (NoteReplaced)
std::string g_lastWorldKey;
int64_t g_lastWorldAt = 0;
double g_lastHour = -1;

double AngleDelta(double a, double b)
{
	double d = std::fmod(std::fabs(a - b), 360.0);
	return d > 180.0 ? 360.0 - d : d;
}

Track Capture(Actor* a)
{
	Track t;
	t.pos = game::PosM(a);
	t.yaw = game::YawDeg(a);
	t.pitch = game::PitchDeg(a);
	t.health = game::AvCurrent(a, game::kAV_Health);
	t.maxHealth = game::AvMax(a, game::kAV_Health);
	t.alive = !game::IsDead(a);
	t.target = entities::CombatTargetId(a);
	t.goal = entities::GoalName(a);
	t.world = game::WorldName(a);
	t.combat = game::InCombat(a);
	t.drawn = game::IsWeaponDrawn(a);
	t.sneaking = game::IsSneaking(a);
	t.magicka = game::AvCurrent(a, game::kAV_Magicka);
	t.stamina = game::AvCurrent(a, game::kAV_Stamina);
	return t;
}

bool Changed(const Track& o, const Track& n)
{
	return game::DistanceM(o.pos, n.pos) > kPosEpsilonM || AngleDelta(o.yaw, n.yaw) > kRotEpsilonDeg ||
		AngleDelta(o.pitch, n.pitch) > kRotEpsilonDeg || std::fabs(o.health - n.health) > 0.01f ||
		std::fabs(o.maxHealth - n.maxHealth) > 0.01f || o.alive != n.alive || o.target != n.target ||
		o.world != n.world || o.combat != n.combat || o.drawn != n.drawn || o.sneaking != n.sneaking ||
		std::fabs(o.magicka - n.magicka) > 0.5f || std::fabs(o.stamina - n.stamina) > 0.5f;
}

std::vector<Actor*> Collect(double radiusM)
{
	std::vector<Actor*> out;
	PlayerCharacter* p = game::Player();
	if (!p) return out;
	auto ppos = game::PosM(p);
	TESWorldSpace* pws = game::Worldspace(p);
	for (Actor* a : game::LoadedActors()) {
		if (!a->parentCell) continue;
		// Mesmo espaço (interior: mesma célula; exterior: mesmo espaço de mundo) e dentro do raio.
		if (game::IsInterior(p->parentCell) ? a->parentCell != p->parentCell : game::Worldspace(a) != pws) continue;
		if (game::DistanceM(ppos, game::PosM(a)) > radiusM) continue;
		out.push_back(a);
	}
	return out;
}

}  // namespace

void NoteReplaced(UInt32 oldId, UInt32 newId) { g_replaced[oldId] = newId; }

void Reset()
{
	g_tracked.clear();
	g_trackedOrder.clear();
	g_lastWorldKey.clear();
	g_lastWorldAt = 0;
	g_lastHour = -1;
}

std::optional<float> LastHealth(UInt32 formId)
{
	auto it = g_tracked.find(formId);
	if (it == g_tracked.end()) return std::nullopt;
	return it->second.health;
}

std::vector<Actor*> Tracked()
{
	std::vector<Actor*> out;
	PlayerCharacter* p = game::Player();
	for (UInt32 id : g_trackedOrder) {
		if (p && id == p->formID) continue;
		TESForm* f = LookupFormByID(id);
		Actor* a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
		if (a && a->parentCell) out.push_back(a);
	}
	return out;
}

void Tick(bool full)
{
	Runtime& rt = Runtime::Get();
	if (!game::InWorld()) return;
	const int64_t startedUs = EpochUs();
	if (full) Reset();

	PlayerCharacter* player = game::Player();
	std::vector<Actor*> actors = Collect(rt.config.trackRadiusM);
	actors.insert(actors.begin(), player);

	json entities = json::array();
	json removed = json::array();
	std::unordered_set<UInt32> now;
	std::vector<UInt32> order;
	const int64_t ts = EpochMs();

	for (Actor* a : actors) {
		UInt32 id = a->formID;
		if (!now.insert(id).second) continue;
		order.push_back(id);
		Track cur = Capture(a);
		auto it = g_tracked.find(id);
		if (it == g_tracked.end()) {
			json state = entities::State(a, {false, true});
			entities.push_back(state);
			if (!full && a != player) {
				json data = {{"reason", pj::Str("entered_range")}};
				for (auto& [o, n] : g_replaced) {
					if (n == id) data = {{"reason", pj::Str("appearance")}, {"replaces", pj::Str(game::RefId(o))}};
				}
				json ev = {{"type", "entity.spawned"}, {"session", rt.shim.SessionId()}, {"timestampMs", std::to_string(ts)},
					{"source", rt.Ref(game::RefId(a))}, {"data", data}, {"entity", state}};
				rt.shim.EmitEvent(ev);
			}
			g_tracked[id] = cur;
			continue;
		}
		Track& old = it->second;
		if (old.goal != cur.goal && !cur.goal.empty() && a != player) {
			rt.Emit("entity.goal_changed", game::RefId(a), "",
				{{"goal", pj::Str(cur.goal)}, {"running", pj::Bool(true)}, {"priority", pj::Int(0)},
					{"previous", pj::Str(old.goal)}});
		}
		if (Changed(old, cur) || old.goal != cur.goal) {
			entities.push_back(entities::State(a, {false, old.goal != cur.goal}));
			old = cur;
		}
	}
	for (auto it = g_tracked.begin(); it != g_tracked.end();) {
		if (!now.count(it->first)) {
			removed.push_back(game::RefId(it->first));
			auto rep = g_replaced.find(it->first);
			if (rep != g_replaced.end()) {
				rt.Emit("entity.removed", game::RefId(it->first), "",
					{{"reason", pj::Str("appearance")}, {"replaced_by", pj::Str(game::RefId(rep->second))}});
				g_replaced.erase(rep);
			} else {
				rt.Emit("entity.removed", game::RefId(it->first), "", {{"reason", pj::Str("left_range")}});
			}
			it = g_tracked.erase(it);
		} else {
			++it;
		}
	}
	g_trackedOrder = std::move(order);

	// Mundo: a cada 1 s, ou quando muda de mundo/clima, ou a hora pula (espera, dormir, set_time).
	json worldJson;
	int64_t nowMs = NowMs();
	if (full || nowMs - g_lastWorldAt >= kWorldPeriodMs) {
		json w = world::State();
		double hour = game::GlobalValue(game::kGlobal_GameHour);
		std::string key = pj::S(w, "world") + "|" + pj::S(w, "weather") + "|" + pj::S(w, "saveId");
		bool jumped = g_lastHour >= 0 && std::fabs(hour - g_lastHour) > 0.25 && std::fabs(hour - g_lastHour) < 23.75;
		if (full || key != g_lastWorldKey || jumped || nowMs - g_lastWorldAt >= 10000) {
			worldJson = w;
			g_lastWorldKey = key;
		}
		g_lastWorldAt = nowMs;
		g_lastHour = hour;
	}

	if (!full && entities.empty() && removed.empty() && worldJson.is_null()) {
		rt.shim.StateUnchanged(startedUs);
		return;
	}

	double days = game::GlobalValue(game::kGlobal_GameDaysPassed);
	json snap = {
		{"gameTimeMs", std::to_string(static_cast<int64_t>(days * 86400000.0))},
		{"full", full},
		{"entities", entities},
		{"removed", removed},
		{"side", "SIDE_BOTH"},
	};
	if (!worldJson.is_null()) snap["world"] = worldJson;
	// O envio também roda na thread do jogo, mas só se sabe quanto custou depois: entra o do estado anterior.
	static int64_t s_lastSendUs = 0;
	const int64_t sendUs = EpochUs();
	snap["capturedUs"] = std::to_string(startedUs);
	snap["captureCostUs"] = std::max<int64_t>(0, sendUs - startedUs + s_lastSendUs);
	rt.shim.SendSnapshot(snap);
	s_lastSendUs = EpochUs() - sendUs;
}

}  // namespace mb::snapshot
