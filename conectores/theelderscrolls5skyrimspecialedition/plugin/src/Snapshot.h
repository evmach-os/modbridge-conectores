// Snapshot.h — TickSnapshot a cada snapshot.period_ms (padrão 50 ms) com deltas: jogador + atores carregados a até
// snapshot.track_radius_m (padrão 64 m). Só manda quando algo mudou (ou full). Deriva entity.spawned, entity.removed e
// entity.goal_changed do rastreamento, como o SnapshotBuilder do Minecraft.
#pragma once

#include "Common.h"

namespace mb::snapshot {

void Tick(bool full);
void Reset();
std::optional<float> LastHealth(UInt32 formId);  // vida no último snapshot (para entity.damaged)
std::vector<Actor*> Tracked();                    // atores rastreados agora (jogador fora)
// Troca da companheira por outra referência (avatar de outro esqueleto): o próximo entity.removed da antiga sai com
// reason = "appearance" e replaced_by = nova; o entity.spawned da nova, com reason = "appearance" e replaces = antiga.
void NoteReplaced(UInt32 oldId, UInt32 newId);

}  // namespace mb::snapshot
