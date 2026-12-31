// Mouth.h — a boca da companheira acompanha a voz (Voice.h diz a abertura e o formato a cada instante).
//
// - Rosto do jogo (sem avatar): fonemas e expressão do FaceGen (BSFaceGenAnimationData), os mesmos que o jogo usa.
// - Lucy e Kael: <nome>.mouth.json ao lado do .nif (tools/mb-avatar, mouth.py) diz quais ossos do esqueleto da malha são
//   da boca. No .nif eles são cópias do osso da cabeça (sem o plugin, o rosto fica rígido, como sempre foi); aqui viram
//   nós próprios, filhos da cabeça, só enquanto ela fala. [avatar] mouth = "texture" usa cinco desenhos de boca no lugar.
// - Outros avatares (sem o arquivo) ficam parados.
#pragma once

#include "Common.h"

class Actor;

namespace mb::mouth {

void SetAvatar(const std::string& avatar);   // vazio = o padrão (rosto do jogo)
void Update(Actor* companion, int64_t nowMs);
void Reset();                                // outro save: solta tudo

}  // namespace mb::mouth
