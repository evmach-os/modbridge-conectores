// Entities.h — EntityState (common.proto) de atores do Skyrim.
//
// Convenções (CONTRACTS §22.8): id = RefID em hex ("0x00000014" é o jogador); type = forma base
// ("Skyrim.esm|0x000007"); posição em metros (unidades / 70), z para cima; yaw em graus (0 = norte/+y, horário),
// pitch em graus (positivo = olhando para baixo); world = EditorID do espaço de mundo ou nome da célula interior.
#pragma once

#include "Common.h"

namespace mb::entities {

struct Options {
	bool detailed = false;       // atributos completos (habilidades etc.) em parameters/extra
	bool includeGoals = false;   // goals (pacote de IA atual)
};

json State(Actor* actor, const Options& opt = {});
json Goals(Actor* actor);                 // lista de AiGoal (o pacote atual)
std::string GoalName(Actor* actor);       // nome do pacote atual ("" se nenhum)
std::string CombatTargetId(Actor* actor); // alvo de combate conhecido (eventos de combate)

// Mantido pelos eventos de combate (TESCombatEvent): ator → alvo.
void SetCombatTarget(UInt32 actor, UInt32 target);
void ClearCombatTargets();

}  // namespace mb::entities
