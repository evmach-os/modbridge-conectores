#include "Text.h"

#include "Runtime.h"

#include <windows.h>

namespace mb::text {

namespace {

// Bytes válidos do começo do texto; cut = o que sobrou é só um caractere incompleto no fim.
size_t ValidPrefix(const std::string& s, bool& cut)
{
	cut = false;
	size_t i = 0;
	while (i < s.size()) {
		unsigned char c = s[i];
		size_t n = c < 0x80 ? 1 : (c >= 0xC2 && c <= 0xDF) ? 2 : (c >= 0xE0 && c <= 0xEF) ? 3 : (c >= 0xF0 && c <= 0xF4) ? 4 : 0;
		if (!n) return i;
		for (size_t k = 1; k < n; ++k) {
			if (i + k >= s.size()) {
				cut = true;
				return i;
			}
			unsigned char d = s[i + k];
			if ((d & 0xC0) != 0x80) return i;
			if (k == 1 && ((c == 0xE0 && d < 0xA0) || (c == 0xED && d > 0x9F) || (c == 0xF0 && d < 0x90) || (c == 0xF4 && d > 0x8F))) return i;
		}
		i += n;
	}
	return i;
}

}  // namespace

std::string Utf8(std::string raw)
{
	bool cut = false;
	const size_t good = ValidPrefix(raw, cut);
	if (good == raw.size()) return raw;
	// Só o fim incompleto: truncado, se já havia outro caractere de mais de um byte ou o texto é longo (uma palavra curta
	// em 1252 que acaba em letra acentuada, como "Irmã", também tem essa cara).
	if (cut) {
		bool multi = raw.size() >= 500;
		for (size_t i = 0; i < good && !multi; ++i) multi = static_cast<unsigned char>(raw[i]) >= 0x80;
		if (multi) return raw.substr(0, good);
	}
	UINT cp = static_cast<UINT>(Runtime::Get().config.textCodepage);
	int n = MultiByteToWideChar(cp, 0, raw.data(), static_cast<int>(raw.size()), nullptr, 0);
	if (n <= 0) n = MultiByteToWideChar(cp = 1252, 0, raw.data(), static_cast<int>(raw.size()), nullptr, 0);
	if (n <= 0) return raw.substr(0, good);
	std::wstring w(n, L'\0');
	MultiByteToWideChar(cp, 0, raw.data(), static_cast<int>(raw.size()), w.data(), n);
	int m = WideCharToMultiByte(CP_UTF8, 0, w.data(), n, nullptr, 0, nullptr, nullptr);
	std::string out(m > 0 ? m : 0, '\0');
	if (m > 0) WideCharToMultiByte(CP_UTF8, 0, w.data(), n, out.data(), m, nullptr, nullptr);
	return out;
}

}  // namespace mb::text
