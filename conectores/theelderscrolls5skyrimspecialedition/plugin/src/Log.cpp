#include "Log.h"

#include "mb_shim.h"

#include <windows.h>
#include <shlobj.h>

#include <atomic>
#include <chrono>
#include <cstdio>
#include <filesystem>
#include <mutex>

namespace mb::log {

namespace {
std::mutex g_mutex;
FILE* g_file = nullptr;
std::atomic<int> g_level{static_cast<int>(Level::Info)};
std::atomic<MbShim*> g_shim{nullptr};

const char* LevelName(Level l)
{
	switch (l) {
		case Level::Error: return "ERRO";
		case Level::Warn: return "AVISO";
		case Level::Info: return "INFO";
		case Level::Debug: return "DEBUG";
		default: return "TRACE";
	}
}
}  // namespace

std::wstring SkseLogDir()
{
	PWSTR docs = nullptr;
	std::wstring out;
	if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_Documents, 0, nullptr, &docs)) && docs) {
		out = std::wstring(docs) + L"\\My Games\\Skyrim Special Edition\\SKSE";
	}
	if (docs) CoTaskMemFree(docs);
	return out;
}

void Open()
{
	std::lock_guard lock(g_mutex);
	if (g_file) return;
	std::wstring dir = SkseLogDir();
	if (dir.empty()) return;
	std::error_code ec;
	std::filesystem::create_directories(dir, ec);
	std::wstring path = dir + L"\\ModBridge.log";
	g_file = _wfsopen(path.c_str(), L"w", _SH_DENYWR);
}

void SetLevel(Level level) { g_level = static_cast<int>(level); }

Level ParseLevel(const std::string& text, Level fallback)
{
	if (text == "error") return Level::Error;
	if (text == "warn") return Level::Warn;
	if (text == "info") return Level::Info;
	if (text == "debug") return Level::Debug;
	if (text == "trace") return Level::Trace;
	return fallback;
}

void AttachShim(MbShim* shim) { g_shim = shim; }

void Write(Level level, const std::string& message)
{
	if (static_cast<int>(level) > g_level.load()) return;
	{
		std::lock_guard lock(g_mutex);
		if (g_file) {
			SYSTEMTIME t;
			GetLocalTime(&t);
			std::fprintf(g_file, "%02u:%02u:%02u.%03u [%s] %s\n", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds,
				LevelName(level), message.c_str());
			std::fflush(g_file);
		}
	}
	if (MbShim* shim = g_shim.load()) {
		mb_shim_log(shim, static_cast<int>(level), ("[ModBridge] " + message).c_str());
	}
}

}  // namespace mb::log
