// Signatures.h — endereços do jogo que os cabeçalhos do SKSE não trazem, achados por assinatura (padrão de bytes).
//
// Escolha (PLANO-SKYRIM §4, item 2): o scanner é C++, dentro do plugin, no mesmo formato do pattern scan do
// mb-loader ("48 8B 05 ?? ?? ?? ??"; "??" ou "?" = qualquer byte). No carregamento (kMessage_PostLoad):
//   1. lê o cache Data\SKSE\Plugins\ModBridge\offsets\<versão>.toml (gerado a partir de conectores/theelderscrolls5skyrimspecialedition/offsets/);
//   2. para cada assinatura, confere os bytes no RVA do cache (rápido); se não bater, varre o .text inteiro;
//   3. assinatura não achada (ou ambígua) → a função que depende dela é desligada, com aviso no log, e a capacidade
//      correspondente sai do Hello. Nada quebra.
// O plugin regrava o cache quando precisou varrer (ModBridge\offsets\<versão>.generated.toml), para copiar de volta
// ao repositório (ver plugin/README.md). Uma ferramenta Rust separada (mb-sigcheck) não foi criada: o scanner já roda
// contra o próprio executável carregado, e a saída é o mesmo toml.
#pragma once

#include <cstdint>
#include <string>

namespace mb::sig {

enum class Id {
	ScriptCompileAndRun,   // Script::CompileAndRun_Impl(Script*, ScriptCompiler*, int compilerName, TESObjectREFR*)
	ProcessListsPtr,       // ProcessLists* (global)
	SkyPtr,                // Sky* (global)
	SkyForceWeather,       // Sky::ForceWeather(Sky*, TESWeather*, bool override)
	DebugNotification,     // DebugNotification(const char*, const char* sound, bool cancelIfQueued)
	ScriptSetText,         // Script::SetText(Script*, const char*)
	SubtitleManagerPtr,    // SubtitleManager* (global): legendas em exibição (dialogue.line)
	CellGetHavokWorld,     // TESObjectCELL::GetbhkWorld(TESObjectCELL*): raios da oclusão da voz (Voice.cpp)
	QuestReplaceTags,      // resolve <Alias=…>/<Global=…> de um texto de missão: (BSString*, TESQuest*, UInt32 instância)
	ActorSetPosition,      // Actor::SetPosition(Actor*, const NiPoint3*, bool controlador) (Coop.cpp)
	RefrSetAngle,          // TESObjectREFR::SetAngle(TESObjectREFR*, const NiPoint3*)
	ActorEnableAI,         // Actor::EnableAI(Actor*, bool)
	ActorIsPowerAttacking, // Actor::IsPowerAttacking(Actor*)
	ActorClampDamage,      // Character, posição 0x127: confere o dano antes de entrar (CoopCombat.cpp)
	PlayerClampDamage,     // a mesma, do PlayerCharacter
	ActorHealthDamage,     // posição 0x104: consequências do dano na vida, com quem bateu
	ExtraListSetFlags,     // ExtraDataList::SetExtraFlags(lista, bits, ligar): bit 0 = ativação bloqueada
	Count
};

const char* Name(Id id);

// Resolve todas (chamar uma vez, na thread principal, depois do PostLoad).
void ResolveAll(const std::wstring& cacheDir, const std::string& gameVersion);

// Endereço absoluto, ou 0 se não resolvida.
uintptr_t Get(Id id);
inline bool Has(Id id) { return Get(id) != 0; }

template <class T> T As(Id id) { return reinterpret_cast<T>(Get(id)); }

// Ajudante genérico (usado também em testes): procura o padrão no .text do executável. Devolve 0 se nenhum ou mais
// de um (ambíguo); count recebe o número de ocorrências.
uintptr_t ScanText(const std::string& pattern, int* count = nullptr);

}  // namespace mb::sig
