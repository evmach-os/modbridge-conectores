// Log.h — log do plugin: arquivo próprio (Documents\My Games\Skyrim Special Edition\SKSE\ModBridge.log) e, quando o
// mb-shim existe, também o log dele. Prefixo "[ModBridge]" como nos outros shims (CONTRACTS §11).
#pragma once

#include <string>
#include <format>

struct MbShim;

namespace mb::log {

enum class Level : int { Error = 1, Warn = 2, Info = 3, Debug = 4, Trace = 5 };

void Open();                       // cria/trunca o arquivo
void SetLevel(Level level);
Level ParseLevel(const std::string& text, Level fallback);
void AttachShim(MbShim* shim);     // nullptr = desliga o encaminhamento
void Write(Level level, const std::string& message);
std::wstring SkseLogDir();         // Documents\My Games\Skyrim Special Edition\SKSE

template <class... A> void Error(std::format_string<A...> f, A&&... a) { Write(Level::Error, std::format(f, std::forward<A>(a)...)); }
template <class... A> void Warn(std::format_string<A...> f, A&&... a) { Write(Level::Warn, std::format(f, std::forward<A>(a)...)); }
template <class... A> void Info(std::format_string<A...> f, A&&... a) { Write(Level::Info, std::format(f, std::forward<A>(a)...)); }
template <class... A> void Debug(std::format_string<A...> f, A&&... a) { Write(Level::Debug, std::format(f, std::forward<A>(a)...)); }

}  // namespace mb::log
