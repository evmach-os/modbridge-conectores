// Text.h — texto vindo do jogo em UTF-8.
//
// As traduções da comunidade e parte dos .esp gravam os textos na página de código do Windows (1252 em português);
// os oficiais recentes, em UTF-8. Todo texto do jogo que sai para o host (nomes, legendas, objetivos) passa por aqui.
#pragma once

#include <string>

namespace mb::text {

// Texto válido em UTF-8 fica como está; senão é convertido da página [game] text_codepage (padrão 1252). Uma sequência
// cortada no fim (texto truncado) é só retirada.
std::string Utf8(std::string raw);
inline std::string Utf8(const char* raw) { return raw ? Utf8(std::string(raw)) : std::string(); }

}  // namespace mb::text
