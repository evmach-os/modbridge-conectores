// Perception.cpp — perception.vision (M3): campo de visão + linha de visada (HasLOS do jogo, endereço do SKSE).
// perception.hearing não é declarada (avaliado na v0.5): precisa de gancho no tocador de áudio (hook por assinatura
// num caminho quente e multithread) ou ler os eventos de ruído da detecção (HighProcess, layout sem fonte confiável no
// 1.7.104); montar audição com os eventos que já temos seria inventar sons.
// TODO(fase-8, skyrim): perception.hearing (sons tocados, gancho no BSAudioManager por assinatura).
#include "Entities.h"
#include "Game.h"
#include "Runtime.h"
#include "Snapshot.h"

namespace mb::perception {

namespace {

using pj::Code;

struct Params {
	double fov = 120.0, vision = 24.0, hearing = 16.0, threshold = 0.05;
	bool occlusion = true;
};
Params g_default;
std::unordered_map<std::string, Params> g_byObserver;

Params ParamsFor(const std::string& id)
{
	auto it = g_byObserver.find(id);
	return it == g_byObserver.end() ? g_default : it->second;
}

json ParamsJson(const Params& p)
{
	return {{"fovDeg", p.fov}, {"visionRangeM", p.vision}, {"hearingRangeM", p.hearing}, {"occlusion", p.occlusion},
		{"hearingThreshold", p.threshold}};
}

double AngleDelta(double a, double b)
{
	double d = std::fmod(std::fabs(a - b), 360.0);
	return d > 180.0 ? 360.0 - d : d;
}

void OnGetPerception(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string obsId = pj::S(b, "observerId");
	Actor* obs = game::ActorById(obsId);
	if (!obs || !obs->parentCell) {
		rt.Fail(id, Code::NotFound, "observador não encontrado: " + obsId);
		return;
	}
	std::string key = game::RefId(obs);
	Params prm = ParamsFor(key);
	auto opos = game::PosM(obs);
	double oyaw = game::YawDeg(obs);
	double opitch = game::PitchDeg(obs);
	constexpr double kEye = 1.6;

	std::vector<Actor*> candidates = game::LoadedActors();
	PlayerCharacter* player = game::Player();
	if (obs != player) candidates.push_back(player);

	json seen = json::array();
	for (Actor* t : candidates) {
		if (t == obs || !t->parentCell) continue;
		auto tp = game::PosM(t);
		double dist = game::DistanceM(opos, tp);
		if (dist > prm.vision) continue;
		double dx = tp.x - opos.x, dy = tp.y - opos.y, dz = (tp.z + 1.2) - (opos.z + kEye);
		double yawTo = RadToDeg(std::atan2(dx, dy));
		double pitchTo = -RadToDeg(std::atan2(dz, std::sqrt(dx * dx + dy * dy)));
		double horiz = AngleDelta(oyaw, yawTo);
		double angle = std::sqrt(horiz * horiz + std::pow(pitchTo - opitch, 2));
		if (horiz > prm.fov / 2.0) continue;
		bool los = true;
		if (prm.occlusion) {
			UInt8 unk = 0;
			los = HasLOS(obs, t, &unk);
			if (!los) continue;
		}
		// SeenEntity não tem "extra" no proto: a detecção (alvo de combate = jogador) sai no npc.query, em
		// extra.detects_player. TODO(fase-8, skyrim): nível de detecção do jogo (RequestDetectionLevel, assinatura) e
		// um campo extra em SeenEntity (proto) para levá-lo na percepção.
		seen.push_back({
			{"entity", rt.Ref(game::RefId(t))},
			{"distance", dist},
			{"angleDeg", angle},
			{"lineOfSight", los},
			{"position", pj::Vec(tp.x, tp.y, tp.z)},
			{"type", game::FormKey(game::BaseOf(t))},
		});
	}
	json report = {{"observer", rt.Ref(key)}, {"seen", seen}, {"heard", json::array()}, {"params", ParamsJson(prm)},
		{"timestampMs", std::to_string(EpochMs())}};
	rt.ReplyPayload(id, "perception", report);
}

void OnSetParams(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string obsId = pj::S(b, "observerId");
	std::string key = obsId.empty() ? std::string() : game::RefId(game::ParseHex(obsId).value_or(0));
	Params p = key.empty() ? g_default : ParamsFor(key);
	const json& in = pj::Has(b, "params") ? b["params"] : json::object();
	if (pj::F64(in, "fovDeg") > 0) p.fov = std::min(360.0, pj::F64(in, "fovDeg"));
	if (pj::F64(in, "visionRangeM") > 0) p.vision = pj::F64(in, "visionRangeM");
	if (pj::F64(in, "hearingRangeM") > 0) p.hearing = pj::F64(in, "hearingRangeM");
	if (pj::F64(in, "hearingThreshold") > 0) p.threshold = pj::F64(in, "hearingThreshold");
	p.occlusion = pj::B(in, "occlusion");
	if (key.empty()) g_default = p;
	else g_byObserver[key] = p;
	rt.Reply(id, Code::Ok, "", {{"fov_deg", pj::Dbl(p.fov)}, {"vision_range_m", pj::Dbl(p.vision)}});
}

}  // namespace

void Register(Runtime& rt)
{
	rt.RegisterHandler("getPerception", OnGetPerception);
	rt.RegisterHandler("setPerceptionParams", OnSetParams);
}

}  // namespace mb::perception
