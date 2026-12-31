#include "Config.h"

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <fstream>
#include <sstream>

namespace mb {

namespace {
std::string Trim(const std::string& s)
{
	size_t b = s.find_first_not_of(" \t\r\n");
	if (b == std::string::npos) return {};
	size_t e = s.find_last_not_of(" \t\r\n");
	return s.substr(b, e - b + 1);
}

// Tira o comentário (# fora de aspas).
std::string StripComment(const std::string& line)
{
	bool quoted = false;
	for (size_t i = 0; i < line.size(); ++i) {
		if (line[i] == '"' && (i == 0 || line[i - 1] != '\\')) quoted = !quoted;
		if (line[i] == '#' && !quoted) return line.substr(0, i);
	}
	return line;
}

std::string Unquote(const std::string& v)
{
	if (v.size() >= 2 && ((v.front() == '"' && v.back() == '"') || (v.front() == '\'' && v.back() == '\''))) {
		std::string out;
		for (size_t i = 1; i + 1 < v.size(); ++i) {
			if (v[i] == '\\' && i + 2 < v.size()) {
				char n = v[++i];
				out += (n == 'n') ? '\n' : (n == 't') ? '\t' : n;
			} else {
				out += v[i];
			}
		}
		return out;
	}
	return v;
}
}  // namespace

std::map<std::string, std::string> ParseTomlFlat(const std::string& text)
{
	std::map<std::string, std::string> out;
	// Sem BOM (editores do Windows gravam UTF-8 com BOM).
	std::istringstream in(text.rfind("\xEF\xBB\xBF", 0) == 0 ? text.substr(3) : text);
	std::string line, section;
	while (std::getline(in, line)) {
		line = Trim(StripComment(line));
		if (line.empty()) continue;
		if (line.front() == '[' && line.back() == ']') {
			section = Trim(line.substr(1, line.size() - 2));
			continue;
		}
		size_t eq = line.find('=');
		if (eq == std::string::npos) continue;
		std::string key = Trim(line.substr(0, eq));
		std::string value = Unquote(Trim(line.substr(eq + 1)));
		out[section.empty() ? key : section + "." + key] = value;
	}
	return out;
}

Config Config::Load(const std::wstring& path)
{
	Config c;
	std::ifstream f(path, std::ios::binary);
	if (!f) return c;
	c.path = path;
	std::stringstream ss;
	ss << f.rdbuf();
	auto kv = ParseTomlFlat(ss.str());
	auto get = [&](const char* k) -> const std::string* {
		auto it = kv.find(k);
		return it == kv.end() ? nullptr : &it->second;
	};
	if (auto v = get("link.enabled")) c.linkEnabled = (*v != "false" && *v != "0");
	if (auto v = get("link.address")) c.linkAddress = *v;
	if (auto v = get("log.level")) c.logLevel = *v;
	if (auto v = get("snapshot.period_ms")) c.snapshotPeriodMs = std::max(10, std::atoi(v->c_str()));
	if (auto v = get("snapshot.track_radius_m")) c.trackRadiusM = std::max(1.0, std::atof(v->c_str()));
	if (auto v = get("dev.autostart")) c.devAutostart = *v;
	if (auto v = get("dev.autostart_world")) c.devAutostartWorld = *v;
	if (auto v = get("dev.allow_remote_desktop")) c.allowRemoteDesktop = (*v == "true" || *v == "1");
	if (auto v = get("game.allow_remote_desktop")) c.allowRemoteDesktop = (*v == "true" || *v == "1");   // vale mais
	if (auto v = get("dev.declare_unverified")) c.devDeclareUnverified = (*v == "true" || *v == "1");
	if (auto v = get("dev.cloth_reload")) c.devClothReload = (*v == "true" || *v == "1");
	if (auto v = get("dev.chat_input")) c.devChatInput = (*v == "true" || *v == "1");
	if (auto v = get("avatar.cloth_physics")) c.clothPhysics = (*v != "false" && *v != "0");
	auto flag = [&](const char* k, bool& out) {
		if (auto v = get(k)) out = (*v != "false" && *v != "0");
	};
	if (auto v = get("avatar.mouth")) {
		std::string m = *v;
		for (char& ch : m) ch = char(std::tolower(static_cast<unsigned char>(ch)));
		c.mouthMode = m == "texture" ? "texture" : (m == "off" || m == "false" || m == "0") ? "off" : "bones";
	}
	flag("avatar.npc_face", c.npcFace);
	flag("voice.enabled", c.voiceEnabled);
	if (auto v = get("voice.volume")) c.voiceVolume = std::clamp(std::atof(v->c_str()), 0.0, 4.0);
	flag("voice.game_volume", c.voiceGameVolume);
	flag("voice.spatial", c.voiceSpatial);
	flag("voice.distance_filter", c.voiceDistanceFilter);
	flag("voice.pause", c.voicePause);
	flag("voice.occlusion", c.voiceOcclusion);
	flag("voice.reverb", c.voiceReverb);
	if (auto v = get("game.text_codepage")) c.textCodepage = std::max(1, std::atoi(v->c_str()));
	flag("game.resolve_quest_text", c.resolveQuestText);
	flag("coop.enabled", c.coopEnabled);
	if (auto v = get("coop.goto_key")) c.coopGotoKey = *v;
	flag("dev.quest_log", c.devQuestLog);
	if (auto v = get("dev.autostart_delay_ms")) c.devAutostartDelayMs = std::max(0, std::atoi(v->c_str()));
	return c;
}

}  // namespace mb
