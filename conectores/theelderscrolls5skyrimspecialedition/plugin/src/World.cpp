// World.cpp — mundo (M2/M3): world.query, world.time, world.weather, world.spawn, world.despawn.
#include "Entities.h"
#include "Game.h"
#include "Log.h"
#include "Runtime.h"

namespace mb::world {

namespace {

using pj::Code;

// TESWeather::general (+0x664): flags em +0x0B (1 agradável, 2 nublado, 4 chuva, 8 neve), frequência de
// trovões/raios em +0x0A (255 = sem trovão; no Skyrim.esm só as tempestades têm menos que 255).
constexpr size_t kWeatherGeneral = 0x664;

uint8_t WeatherFlags(TESForm* w) { return *(reinterpret_cast<uint8_t*>(w) + kWeatherGeneral + 0x0B); }
uint8_t WeatherThunder(TESForm* w) { return *(reinterpret_cast<uint8_t*>(w) + kWeatherGeneral + 0x0A); }

std::string Classify(TESForm* w)
{
	if (!w) return "clear";
	uint8_t f = WeatherFlags(w);
	if (f & 8) return "snow";
	if (f & 4) return (WeatherThunder(w) > 0 && WeatherThunder(w) < 255) ? "thunder" : "rain";
	if (f & 2) return "cloudy";
	return "clear";
}

TESForm* FindWeather(const std::string& name)
{
	if (TESForm* f = game::FormByKey(name); f && f->formType == kFormType_Weather) return f;
	DataHandler* dh = DataHandler::GetSingleton();
	if (!dh) return nullptr;
	static bool logged = false;
	TESForm* exact = nullptr;
	TESForm* rainy = nullptr;
	for (UInt32 i = 0; i < dh->arrWTHR.count; ++i) {
		TESForm* w = dh->arrWTHR.entries[i];
		if (!w || (w->formID >> 24) != 0) continue;  // só Skyrim.esm
		if (!logged) log::Debug("clima {:08X}: flags {:02X} trovão {}", w->formID, WeatherFlags(w), WeatherThunder(w));
		std::string c = Classify(w);
		if (c == name && !exact) exact = w;
		if ((c == "rain" || c == "thunder") && !rainy) rainy = w;
	}
	logged = true;
	// Sem um clima de chuva "sem trovão" na lista, chuva usa qualquer clima com chuva.
	if (!exact && name == "rain") return rainy;
	return exact;
}

void OnGetWorld(uint64_t id, const json&, const json&) { Runtime::Get().ReplyPayload(id, "world", State()); }

void OnSetTime(uint64_t id, const json& b, const json&)
{
	int64_t ms = pj::I64(b, "timeOfDayMs");
	ms = ((ms % 86400000) + 86400000) % 86400000;
	float hour = static_cast<float>(ms / 3600000.0);
	if (!game::SetGlobalValue(game::kGlobal_GameHour, hour)) {
		Runtime::Get().Fail(id, Code::Error, "GameHour indisponível");
		return;
	}
	Runtime::Get().Reply(id, Code::Ok, "", {{"hour", pj::Dbl(hour)}});
}

void OnSetWeather(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string name = pj::S(b, "weather");
	TESForm* w = FindWeather(name);
	if (!w) {
		rt.Fail(id, Code::InvalidArgument, "clima desconhecido: " + name + " (clear, cloudy, rain, thunder, snow ou forma)");
		return;
	}
	if (!game::ForceWeather(w)) {
		rt.Fail(id, Code::Unsupported, "trocar o clima não está disponível nesta versão");
		return;
	}
	rt.Reply(id, Code::Ok, "", {{"weather", pj::Str(Classify(w))}, {"form", pj::Str(game::FormKey(w))}});
}

void OnSpawn(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string type = pj::S(b, "type");
	TESForm* form = game::FormByKey(type);
	if (!form) {
		rt.Fail(id, Code::NotFound, "forma não encontrada: " + type);
		return;
	}
	PlayerCharacter* p = game::Player();
	VMClassRegistry* registry = (*g_skyrimVM)->GetClassRegistry();
	TESObjectREFR* ref = PlaceAtMe_Native(registry, 0, p, form, 1, false, false);
	if (!ref) {
		rt.Fail(id, Code::Error, "o jogo não criou a referência (a forma pode não ser colocável)");
		return;
	}
	if (pj::Has(b, "position")) {
		auto v = pj::Vec3Of(b, "position");
		NiPoint3 pos(float(v.x * kUnitsPerMeter), float(v.y * kUnitsPerMeter), float(v.z * kUnitsPerMeter));
		NiPoint3 rot = ref->rot;
		if (pj::Has(b, "rotation")) rot.z = float(DegToRad(pj::F64(b["rotation"], "yaw")));
		UInt32 nullHandle = *g_invalidRefHandle;
		TESObjectCELL* cell = game::IsInterior(p->parentCell) ? p->parentCell : nullptr;
		MoveRefrToPosition(ref, &nullHandle, cell, game::Worldspace(p), &pos, &rot);
	}
	// TODO(fase-8, skyrim): SpawnEntityRequest.name (nome exibido de uma referência precisa de ExtraTextDisplayData).
	json entity;
	if (Actor* a = DYNAMIC_CAST(ref, TESObjectREFR, Actor)) {
		entity = entities::State(a);
	} else {
		auto pos = game::PosM(ref);
		entity = {{"ref", rt.Ref(game::RefId(ref))}, {"type", game::FormKey(form)}, {"name", game::RefName(ref)},
			{"position", pj::Vec(pos.x, pos.y, pos.z)}, {"alive", true}, {"world", game::WorldName(ref)}};
	}
	rt.ReplyPayload(id, "entity", entity);
}

void OnDespawn(uint64_t id, const json& b, const json&)
{
	Runtime& rt = Runtime::Get();
	std::string entityId = pj::S(b, "entityId");
	TESObjectREFR* ref = entityId.empty() ? nullptr : game::RefById(entityId);
	if (!ref) {
		rt.Fail(id, Code::NotFound, "entidade não encontrada: " + entityId);
		return;
	}
	if (ref == game::Player()) {
		rt.Fail(id, Code::InvalidArgument, "não dá para remover o jogador");
		return;
	}
	// Desabilitar + apagar (como o "disable"/"markfordelete" do console, na referência selecionada).
	bool ok = game::ExecuteConsole("disable", ref) && game::ExecuteConsole("markfordelete", ref);
	if (!ok) {
		rt.Fail(id, Code::Error, "falha ao remover a referência");
		return;
	}
	rt.Reply(id, Code::Ok, "", {{"entity_id", pj::Str(game::RefId(ref))}});
}

}  // namespace

json State()
{
	Runtime& rt = Runtime::Get();
	PlayerCharacter* p = game::Player();
	double hour = game::GlobalValue(game::kGlobal_GameHour);
	double days = game::GlobalValue(game::kGlobal_GameDaysPassed);
	TESForm* weather = game::CurrentWeather();
	std::string world = game::WorldName(p);
	json extra = {
		{"hour", pj::Dbl(hour)},
		{"days_passed", pj::Dbl(days)},
		{"timescale", pj::Dbl(game::GlobalValue(game::kGlobal_TimeScale, 20.0f))},
		{"interior", pj::Bool(p && game::IsInterior(p->parentCell))},
		{"cell", pj::Str(p ? game::CellName(p->parentCell) : "")},
	};
	if (weather) extra["weather_form"] = pj::Str(game::FormKey(weather));
	if (p && p->parentCell) extra["cell_form"] = pj::Str(game::FormKey(p->parentCell));
	return {
		{"world", world},
		{"timeOfDayMs", std::to_string(static_cast<int64_t>(hour * 3600000.0))},
		{"dayLengthMs", "86400000"},
		{"gameTimeMs", std::to_string(static_cast<int64_t>(days * 86400000.0))},
		{"weather", weather ? Classify(weather) : std::string("clear")},
		{"worlds", json::array({world})},
		{"saveId", rt.saveId},
		{"saveName", rt.saveName},
		{"extra", extra},
	};
}

void Register(Runtime& rt)
{
	rt.RegisterHandler("getWorld", OnGetWorld);
	rt.RegisterHandler("setTime", OnSetTime);
	rt.RegisterHandler("setWeather", OnSetWeather);
	rt.RegisterHandler("spawnEntity", OnSpawn);
	rt.RegisterHandler("despawn", OnDespawn);
}

}  // namespace mb::world
