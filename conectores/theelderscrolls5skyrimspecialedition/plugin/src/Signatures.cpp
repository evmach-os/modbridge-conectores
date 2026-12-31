#include "Signatures.h"

#include "Config.h"
#include "Log.h"

#include <windows.h>

#include <array>
#include <filesystem>
#include <fstream>
#include <optional>
#include <sstream>
#include <vector>

namespace mb::sig {

namespace {

enum class Kind {
	Function,  // endereço = início do casamento + delta
	Rip32,     // endereço = (casamento + next) + disp32 lido em (casamento + dispAt)  → global ou alvo de call/jmp
};

struct Def {
	Id id;
	const char* name;
	const char* pattern;  // vazio = ainda não levantada (a função fica desligada)
	Kind kind;
	int delta;    // Function: deslocamento a somar; Rip32: posição do disp32
	int next;     // Rip32: fim da instrução (o disp é relativo a ele)
};

// Assinaturas para o Skyrim SE 1.7.104 (levantadas por análise estática do SkyrimSE.exe; ver plugin/README.md).
// TODO(fase-8, skyrim): conferir as assinaturas a cada atualização do jogo (o plugin regrava o cache se precisar varrer).
const std::array<Def, static_cast<size_t>(Id::Count)> kDefs = {{
	{Id::ScriptCompileAndRun, "Script_CompileAndRun",
		"40 57 41 56 41 57 48 83 EC 40 48 C7 44 24 38 FE FF FF FF 48 89 5C 24 60 48 89 6C 24 68 48 89 74 24 70 4D 8B F1",
		Kind::Function, 0, 0},
	// Dentro do manipulador do ToggleDetection: mov rcx, [ProcessLists]; cmp byte [rcx+1], 0; sete al.
	{Id::ProcessListsPtr, "ProcessLists_Singleton", "48 8B 0D ?? ?? ?? ?? 80 79 01 00 0F 94 C0", Kind::Rip32, 3, 7},
	// Sky::GetSingleton: mov rax, [Sky]; test rax, rax; jnz.
	{Id::SkyPtr, "Sky_Singleton", "48 8B 05 ?? ?? ?? ?? 48 85 C0 75 76", Kind::Rip32, 3, 7},
	{Id::SkyForceWeather, "Sky_ForceWeather",
		"48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 48 83 EC 20 41 0F B6 D8", Kind::Function, 0, 0},
	{Id::DebugNotification, "DebugNotification",
		"40 57 41 54 41 55 41 56 41 57 48 83 EC 30 48 C7 44 24 28 FE FF FF FF 48 89 5C 24 60 48 89 6C 24 68 48 89 74 24 70",
		Kind::Function, 0, 0},
	{Id::ScriptSetText, "Script_SetText", "48 89 5C 24 18 48 89 6C 24 20 56 48 83 EC 20 48 8B 59 38", Kind::Function, 0, 0},
	{Id::SubtitleManagerPtr, "SubtitleManager_Singleton",
		"48 8B 0D ?? ?? ?? ?? E8 ?? ?? ?? ?? 90 48 8B 4C 24 60 48 85 C9 74 16", Kind::Rip32, 3, 7},
	{Id::CellGetHavokWorld, "TESObjectCELL_GetHavokWorld",
		"F6 41 40 01 74 09 48 83 C1 48 E9 ?? ?? ?? ?? 48 8B 05 ?? ?? ?? ?? 48 8B 00 C3", Kind::Function, 0, 0},
	{Id::QuestReplaceTags, "Quest_ReplaceTags",
		"40 57 48 83 EC 50 48 C7 44 24 20 FE FF FF FF 48 89 5C 24 60 48 89 74 24 70 4C 8B D2 48 8B F1 44 8B 0D",
		Kind::Function, 0, 0},
	// Co-op (Coop.cpp, CoopCombat.cpp): análise estática de 23/12/2026.
	{Id::ActorSetPosition, "Actor_SetPosition",
		"40 57 41 56 41 57 48 83 EC 30 48 C7 44 24 20 FE FF FF FF 48 89 5C 24 50 48 89 6C 24 58 48 89 74 24 68 41 0F",
		Kind::Function, 0, 0},
	{Id::RefrSetAngle, "Refr_SetAngle",
		"48 89 5C 24 08 57 48 83 EC 20 F3 0F 10 02 48 8B FA 0F 2E 41 48 48 8B D9",
		Kind::Function, 0, 0},
	{Id::ActorEnableAI, "Actor_EnableAI",
		"48 83 EC 38 44 8B 81 E8 00 00 00 41 8B C0 83 E0",
		Kind::Function, 0, 0},
	{Id::ActorIsPowerAttacking, "Actor_IsPowerAttacking",
		"48 83 EC 28 81 B9 C8 00 00 00 00 00 00 10 72 33",
		Kind::Function, 0, 0},
	{Id::ActorClampDamage, "Actor_ClampDamage",
		"48 89 5C 24 08 57 48 83 EC 60 0F 29 7C 24 40 48",
		Kind::Function, 0, 0},
	{Id::PlayerClampDamage, "Player_ClampDamage",
		"48 89 5C 24 08 57 48 83 EC 40 80 3D ?? ?? ?? ?? 00 48 8B F9 0F 29 74 24 30 0F 28 F2 0F 29 7C 24 20 0F 57 FF 48 63 DA",
		Kind::Function, 0, 0},
	{Id::ActorHealthDamage, "Actor_HealthDamage",
		"48 89 5C 24 08 57 48 83 EC 50 48 8B 01 48 8B FA 0F 29 7C 24",
		Kind::Function, 0, 0},
	{Id::ExtraListSetFlags, "ExtraList_SetExtraFlags",
		"40 56 57 41 54 41 56 41 57 48 83 EC 30 48 C7 44 24 20 FE FF FF FF 48 89 5C 24 68 48 89 6C 24 70 45 0F B6 F8 8B EA 4C 8B",
		Kind::Function, 0, 0},
}};

std::array<uintptr_t, static_cast<size_t>(Id::Count)> g_addr{};

struct Pattern {
	std::vector<uint8_t> bytes;
	std::vector<bool> mask;  // true = byte fixo
};

std::optional<Pattern> Parse(const std::string& text)
{
	Pattern p;
	std::istringstream in(text);
	std::string tok;
	bool anyFixed = false;
	while (in >> tok) {
		if (tok == "?" || tok == "??") {
			p.bytes.push_back(0);
			p.mask.push_back(false);
		} else {
			if (tok.size() != 2) return std::nullopt;
			char* end = nullptr;
			unsigned long v = std::strtoul(tok.c_str(), &end, 16);
			if (!end || *end) return std::nullopt;
			p.bytes.push_back(static_cast<uint8_t>(v));
			p.mask.push_back(true);
			anyFixed = true;
		}
	}
	if (p.bytes.empty() || !anyFixed) return std::nullopt;
	return p;
}

struct Section {
	uint8_t* begin = nullptr;
	size_t size = 0;
};

Section TextSection()
{
	auto base = reinterpret_cast<uint8_t*>(GetModuleHandleW(nullptr));
	auto dos = reinterpret_cast<IMAGE_DOS_HEADER*>(base);
	auto nt = reinterpret_cast<IMAGE_NT_HEADERS64*>(base + dos->e_lfanew);
	auto sec = IMAGE_FIRST_SECTION(nt);
	for (unsigned i = 0; i < nt->FileHeader.NumberOfSections; ++i, ++sec) {
		if (std::memcmp(sec->Name, ".text", 5) == 0) return {base + sec->VirtualAddress, sec->Misc.VirtualSize};
	}
	return {};
}

bool MatchAt(const uint8_t* at, const Pattern& p)
{
	for (size_t i = 0; i < p.bytes.size(); ++i) {
		if (p.mask[i] && at[i] != p.bytes[i]) return false;
	}
	return true;
}

uintptr_t Scan(const Pattern& p, int* count)
{
	Section text = TextSection();
	int found = 0;
	uintptr_t first = 0;
	if (text.begin && text.size >= p.bytes.size()) {
		// Primeiro byte fixo para acelerar (memchr).
		size_t anchor = 0;
		while (!p.mask[anchor]) ++anchor;
		const uint8_t* end = text.begin + text.size - p.bytes.size();
		const uint8_t* cur = text.begin + anchor;
		while (cur <= end + anchor) {
			cur = static_cast<const uint8_t*>(std::memchr(cur, p.bytes[anchor], (end + anchor) - cur + 1));
			if (!cur) break;
			const uint8_t* start = cur - anchor;
			if (MatchAt(start, p)) {
				if (++found == 1) first = reinterpret_cast<uintptr_t>(start);
				if (found > 1) break;
			}
			++cur;
		}
	}
	if (count) *count = found;
	return found == 1 ? first : 0;
}

uintptr_t Resolve(const Def& d, uintptr_t match)
{
	if (d.kind == Kind::Function) return match + d.delta;
	int32_t disp;
	std::memcpy(&disp, reinterpret_cast<const void*>(match + d.delta), sizeof(disp));
	return match + d.next + disp;
}

std::string Hex(uintptr_t v)
{
	char buf[32];
	std::snprintf(buf, sizeof(buf), "0x%llX", static_cast<unsigned long long>(v));
	return buf;
}

}  // namespace

const char* Name(Id id) { return kDefs[static_cast<size_t>(id)].name; }

uintptr_t Get(Id id) { return g_addr[static_cast<size_t>(id)]; }

uintptr_t ScanText(const std::string& pattern, int* count)
{
	auto p = Parse(pattern);
	if (!p) {
		if (count) *count = 0;
		return 0;
	}
	return Scan(*p, count);
}

void ResolveAll(const std::wstring& cacheDir, const std::string& gameVersion)
{
	const uintptr_t base = reinterpret_cast<uintptr_t>(GetModuleHandleW(nullptr));
	std::wstring wver(gameVersion.begin(), gameVersion.end());
	std::map<std::string, std::string> cache;
	{
		std::ifstream f(cacheDir + L"\\" + wver + L".toml", std::ios::binary);
		if (f) {
			std::stringstream ss;
			ss << f.rdbuf();
			cache = ParseTomlFlat(ss.str());
		}
	}

	bool scanned = false;
	std::ostringstream out;
	out << "# Cache de assinaturas do ModBridge para o Skyrim SE " << gameVersion << " (gerado pelo plugin).\n"
		<< "# rva = endereço - base do SkyrimSE.exe; pattern = assinatura conferida.\n\n";

	for (const Def& d : kDefs) {
		size_t idx = static_cast<size_t>(d.id);
		g_addr[idx] = 0;
		if (!*d.pattern) {
			log::Info("assinatura {}: não levantada para esta versão (função desligada)", d.name);
			continue;
		}
		auto p = Parse(d.pattern);
		if (!p) {
			log::Error("assinatura {}: padrão inválido", d.name);
			continue;
		}
		uintptr_t match = 0;
		// 1) cache: confere os bytes no RVA guardado (o casamento, não o endereço resolvido).
		auto it = cache.find(std::string(d.name) + ".match_rva");
		auto pit = cache.find(std::string(d.name) + ".pattern");
		if (it != cache.end() && pit != cache.end() && pit->second == d.pattern) {
			uintptr_t rva = std::strtoull(it->second.c_str(), nullptr, 16);
			Section text = TextSection();
			auto at = reinterpret_cast<uint8_t*>(base + rva);
			if (text.begin && at >= text.begin && at + p->bytes.size() <= text.begin + text.size && MatchAt(at, *p)) {
				match = base + rva;
			}
		}
		// 2) varredura.
		if (!match) {
			int count = 0;
			match = Scan(*p, &count);
			scanned = true;
			if (!match) {
				log::Warn("assinatura {}: {} (função desligada)", d.name,
					count == 0 ? "não encontrada" : "ambígua (" + std::to_string(count) + " ocorrências)");
				continue;
			}
		}
		g_addr[idx] = Resolve(d, match);
		log::Info("assinatura {}: {} (rva {})", d.name, Hex(g_addr[idx]), Hex(g_addr[idx] - base));
		out << "[" << d.name << "]\n"
			<< "pattern = \"" << d.pattern << "\"\n"
			<< "match_rva = \"" << Hex(match - base) << "\"\n"
			<< "rva = \"" << Hex(g_addr[idx] - base) << "\"\n\n";
	}

	if (scanned) {
		std::error_code ec;
		std::filesystem::create_directories(cacheDir, ec);
		std::ofstream f(cacheDir + L"\\" + wver + L".generated.toml", std::ios::binary | std::ios::trunc);
		if (f) f << out.str();
	}
}

}  // namespace mb::sig
