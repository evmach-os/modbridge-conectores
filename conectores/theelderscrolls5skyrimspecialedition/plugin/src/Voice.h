// Voice.h — a voz da companheira saindo do jogo (companion.voice; CONTRACTS §25).
//
// O host manda a fala em pedaços IMA ADPCM; aqui ela é decodificada e tocada por uma saída XAudio2 própria, na posição da
// cabeça dela: direção pela câmera, distância pelo jogador, parede no meio, eco do lugar, volume de voz das opções do jogo
// e pausa junto com ele. Texto, voz, fila e corte são do host. A saída de som abre numa linha à parte; se não abrir (ou
// cair), o comando responde UNAVAILABLE e o Studio toca no PC. [voice] enabled = false tira a capacidade.
#pragma once

#include "Common.h"

class Actor;

namespace mb::voice {

// Começa a abrir a saída de som (fora da linha principal). Uma vez, no carregamento.
void Start();

// Entra no Hello? Ligada na configuração e com a saída aberta (ou ainda abrindo).
bool Available();
json CapabilityParams();

// controlCompanion.voice (não mexe na ação em andamento; vale mesmo com o jogo no controle dela).
void OnChunk(uint64_t requestId, const json& chunk, Actor* companion);

// Uma vez por frame; companion pode ser nulo (3D descarregado: fica a última posição).
void Update(Actor* companion, int64_t nowMs);

// Cala na hora (carregou outro save).
void Cut();

// A boca neste instante, no compasso do som que está saindo.
enum class Shape { Neutral, A, E, I, O, U };
struct Mouth {
	bool speaking = false;   // há fala tocando (ou em pausa)
	bool paused = false;
	float open = 0.0f;       // 0 fechada a 1 toda aberta
	Shape shape = Shape::Neutral;
	std::string emotion;     // "happy", "sad", "angry", "afraid", "surprised", "whisper" ou vazio
};
Mouth CurrentMouth();

}  // namespace mb::voice
