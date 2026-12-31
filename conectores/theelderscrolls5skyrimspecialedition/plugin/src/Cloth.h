// Cloth.h — física de tecido da companheira (saia e abas do avatar), feita aqui no plugin.
//
// Lê Data\Meshes\modbridge\avatar\<nome>\<nome>.physics.json (formato v1, ao lado do .nif): cadeias de ossos de saia
// (filhas de um osso raiz), elos entre cadeias vizinhas e cápsulas de colisão presas a ossos do corpo. Sem arquivo =
// sem física. Simula por frame, em passos fixos de 1/60 s (Verlet com gravidade, inércia, amortecimento, rigidez de
// volta à pose, limite de ângulo e colisão), e escreve só a rotação local dos ossos das cadeias da companheira.
// [avatar] cloth_physics = false no ModBridge.toml desliga.
#pragma once

#include "Common.h"

#include <string>

class Actor;

namespace mb::cloth {

// Avatar vestido mudou (nome do avatar; vazio = padrão): devolve os ossos ao repouso e carrega o .physics.json dele.
void SetAvatar(const std::string& avatar);

// Uma vez por frame (bomba), com a companheira (ou nulo).
void Update(Actor* companion, int64_t nowMs);

// Carregou um save / trocou de mundo: recomeça as cadeias do repouso.
void Reset();

}  // namespace mb::cloth
