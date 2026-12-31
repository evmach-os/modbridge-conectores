// Common.h — inclusões comuns da cola C++ do plugin SKSE do ModBridge.
//
// Os cabeçalhos do SKSE64 (2.3.1, runtime 1.7.104) trazem as classes do jogo e os endereços (RelocAddr) desta versão.
// O que eles não cobrem vem de assinaturas (Signatures.h). Nada de CommonLibSSE nem Address Library.
#pragma once

#include "common/IPrefix.h"

#include "skse64/PluginAPI.h"
#include "skse64_common/skse_version.h"
#include "skse64_common/Relocation.h"
#include "skse64_common/Utilities.h"
#include "skse64/GameAPI.h"
#include "skse64/GameData.h"
#include "skse64/GameEvents.h"
#include "skse64/GameExtraData.h"
#include "skse64/GameFormComponents.h"
#include "skse64/GameForms.h"
#include "skse64/GameInput.h"
#include "skse64/GameMenus.h"
#include "skse64/GameObjects.h"
#include "skse64/GameReferences.h"
#include "skse64/GameRTTI.h"
#include "skse64/GameSettings.h"
#include "skse64/GameThreads.h"
#include "skse64/GameTypes.h"
#include "skse64/PapyrusArgs.h"
#include "skse64/PapyrusEvents.h"
#include "skse64/PapyrusNativeFunctions.h"
#include "skse64/PapyrusVM.h"

#include <nlohmann/json.hpp>

#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <deque>
#include <functional>
#include <map>
#include <mutex>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <vector>

using json = nlohmann::json;

namespace mb {

// Unidades do jogo por metro (§22.3: params["units_per_m"] = 70).
inline constexpr double kUnitsPerMeter = 70.0;
inline constexpr double kPi = 3.14159265358979323846;
inline constexpr const char* kGameId = "skyrim";

inline double RadToDeg(double r) { return r * 180.0 / kPi; }
inline double DegToRad(double d) { return d * kPi / 180.0; }

// Relógio monotônico em ms (para prazos e ritmo do pump).
inline int64_t NowMs()
{
	using namespace std::chrono;
	return duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
}

// Unix epoch em µs (TickSnapshot.captured_us).
inline int64_t EpochUs()
{
	return std::chrono::duration_cast<std::chrono::microseconds>(std::chrono::system_clock::now().time_since_epoch()).count();
}

// Unix epoch em ms (Event.timestamp_ms).
inline int64_t EpochMs()
{
	using namespace std::chrono;
	return duration_cast<milliseconds>(system_clock::now().time_since_epoch()).count();
}

}  // namespace mb
