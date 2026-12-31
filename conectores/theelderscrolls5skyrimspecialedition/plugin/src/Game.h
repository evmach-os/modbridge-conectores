// Game.h — leitura do jogo (lista fechada, PLANO-SKYRIM §13): ids, formas, atributos, células, atores carregados,
// notificação/legenda no HUD e comando de console. Tudo só na thread principal.
#pragma once

#include "Common.h"

namespace mb::game {

// Valores de ator (índices do ActorValue no SE).
enum AV : UInt32 {
	kAV_OneHanded = 6, kAV_TwoHanded, kAV_Archery, kAV_Block, kAV_Smithing, kAV_HeavyArmor, kAV_LightArmor,
	kAV_Pickpocket, kAV_Lockpicking, kAV_Sneak, kAV_Alchemy, kAV_Speech, kAV_Alteration, kAV_Conjuration,
	kAV_Destruction, kAV_Illusion, kAV_Restoration, kAV_Enchanting,
	kAV_Health = 24, kAV_Magicka = 25, kAV_Stamina = 26,
	kAV_CarryWeight = 32,
};

// Nomes das habilidades (para entity.parameters / extra), na ordem 6..23.
extern const char* const kSkillNames[18];

PlayerCharacter* Player();
bool InWorld();                     // jogador existe e está numa célula
bool IsMenuOpen(const char* name);  // "Main Menu", "Loading Menu", "Dialogue Menu", "Console"...

// ---- ids ----
std::string RefId(UInt32 formId);            // "0x00012345"
std::string RefId(TESObjectREFR* ref);
std::optional<UInt32> ParseHex(const std::string& text);   // "0x1234", "1234" (hex), "#1234"
TESObjectREFR* RefById(const std::string& id);              // vazio = jogador
Actor* ActorById(const std::string& id);                    // vazio = jogador
std::string FormKey(TESForm* form);
// Forma base "de verdade" de uma referência: NPC nivelado gerado em jogo (0xFF......) → o modelo (TESNPC::nextTemplate).
TESForm* BaseOf(TESObjectREFR* ref);
// formID de um ponteiro de referência de origem incerta (leitura protegida; 0 se não for ator/referência).
UInt32 RefFormIdChecked(void* p);                         // "Skyrim.esm|0x012345" (ESL: 0xLLL); forma criada: "0xFF000801"
TESForm* FormByKey(const std::string& key);                 // "Plugin|0xID", "0xFULLID", "objeto:<nome>" ou EditorID
std::vector<std::string> UserObjects();                    // objetos do usuário no ModBridge.esp (os nomes de "objeto:<nome>")

// ---- nomes ----
std::string FormName(TESForm* form);          // TESFullName
std::string RefName(TESObjectREFR* ref);      // nome exibido da referência
std::string RaceName(Actor* actor);

// ---- posição (metros, eixo do jogo, z para cima) e ângulos (graus; yaw 0 = norte/+y, horário) ----
struct Pos {
	double x = 0, y = 0, z = 0;
};
Pos PosM(TESObjectREFR* ref);
double YawDeg(TESObjectREFR* ref);
double PitchDeg(TESObjectREFR* ref);
double DistanceM(TESObjectREFR* a, TESObjectREFR* b);
double DistanceM(const Pos& a, const Pos& b);

// ---- mundo ----
TESWorldSpace* Worldspace(TESObjectREFR* ref);
std::string WorldName(TESObjectREFR* ref);   // EditorID do espaço de mundo ("Tamriel") ou nome da célula interior
std::string CellName(TESObjectCELL* cell);
bool IsInterior(TESObjectCELL* cell);

// ---- atores ----
float AvCurrent(Actor* a, UInt32 av);
float AvMax(Actor* a, UInt32 av);
bool IsDead(Actor* a);
bool IsSneaking(Actor* a);
bool IsWeaponDrawn(Actor* a);
bool IsTeammate(Actor* a);
bool IsHostileToPlayer(Actor* a);
bool InCombat(Actor* a);
UInt16 Level(Actor* a);
TESForm* CurrentPackage(Actor* a);   // pacote de IA atual (ou nullptr)

// Atores carregados (alto processo). Usa o ProcessLists (assinatura) ou, sem ele, as referências das células
// carregadas que o plugin acompanha por eventos (attach/detach). Nunca inclui o jogador.
std::vector<Actor*> LoadedActors();
// Células exteriores carregadas (o grid do TES: uGridsToLoad² células em volta do jogador). Achado pelo RTTI (TES e
// GridCellArray: vtable pelo CompleteObjectLocator, o TES pelo ponteiro global no .data) e conferido célula a célula;
// vazio se algo não confere (aí vale o modo antigo, com aviso no log uma vez). ok = false nesse caso.
std::vector<TESObjectCELL*> LoadedExteriorCells(bool* ok = nullptr);
void NoteAttached(UInt32 formId, bool attached);   // alimentado pelos eventos de célula
void ClearAttached();

// ---- globais ----
float GlobalValue(UInt32 formId, float fallback = 0.0f);
bool SetGlobalValue(UInt32 formId, float value);
inline constexpr UInt32 kGlobal_GameHour = 0x38;
inline constexpr UInt32 kGlobal_GameDaysPassed = 0x39;
inline constexpr UInt32 kGlobal_TimeScale = 0x3A;

// ---- HUD ----
void Notify(const std::string& text);              // notificação do canto (Debug.Notification)
void ShowSubtitle(const std::string& text);        // legenda do HUD vanilla

// Legenda em exibição de um falante (SubtitleManager, assinatura). Vazio se não houver.
std::string SubtitleFor(UInt32 speakerFormId);
std::string HudSubtitle();                          // legenda em exibição no HUD (sem falante); vazio se não houver

// ---- console ----
bool ConsoleAvailable();
// Executa um comando de console (sem a barra). ref = referência selecionada (nullptr = nenhuma).
bool ExecuteConsole(const std::string& command, TESObjectREFR* ref = nullptr);

// ---- clima ----
TESForm* CurrentWeather();
bool ForceWeather(TESForm* weather);

// ---- animação ----
bool SendAnimationEvent(TESObjectREFR* ref, const char* eventName);
std::optional<float> GraphFloat(TESObjectREFR* ref, const char* name);
std::optional<int> GraphInt(TESObjectREFR* ref, const char* name);
std::optional<bool> GraphBool(TESObjectREFR* ref, const char* name);
bool SetGraphFloat(TESObjectREFR* ref, const char* name, float v);
bool SetGraphInt(TESObjectREFR* ref, const char* name, int v);
bool SetGraphBool(TESObjectREFR* ref, const char* name, bool v);

}  // namespace mb::game
