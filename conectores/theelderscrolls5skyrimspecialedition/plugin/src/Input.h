// Input.h — entrada injetada nos controles do jogador (player.movement, jump, attack, use_item).
//
// Como: a cada frame (dentro do despacho de InputEvent do jogo, por um sink) o plugin monta eventos de entrada sintéticos (ButtonEvent/ThumbstickEvent, mesmo layout dos do
// jogo) e os entrega ao PlayerControls (o "sink" de InputEvent do jogador, vtable[1] = ProcessEvent). Assim passam
// pelos mesmos manipuladores (MovementHandler, JumpHandler, AttackBlockHandler, SprintHandler, SneakHandler...) que o
// teclado/controle real, com as mesmas regras (menus abertos, controles desligados por cena etc.). Não precisa de
// foco na janela nem de gancho.
#pragma once

#include "Common.h"

namespace mb::input {

// Nomes dos eventos de usuário do Skyrim (InputStringHolder).
inline constexpr const char* kJump = "Jump";
inline constexpr const char* kSprint = "Sprint";
inline constexpr const char* kSneak = "Sneak";
inline constexpr const char* kRightHand = "Right Attack/Block";   // botão esquerdo do mouse: mão direita
inline constexpr const char* kLeftHand = "Left Attack/Block";     // botão direito do mouse: mão esquerda / bloquear
inline constexpr const char* kActivate = "Activate";
inline constexpr const char* kReadyWeapon = "Ready Weapon";
inline constexpr const char* kShout = "Shout";

// Movimento analógico (forward/strafe em [-1, 1]); untilMs = 0 → até o próximo comando.
void SetMovement(float forward, float strafe, bool sprint, int64_t untilMs);
void StopMovement();
void SetSneak(bool sneak);  // alterna o agachar se o estado for diferente

// Aperta um botão por holdMs (0 = toque de um frame). Devolve um id para saber quando terminou.
uint64_t Press(const char* userEvent, int64_t holdMs);
bool IsPressActive(uint64_t id);

// Registra o sink de InputEvent (DataLoaded): os eventos sintéticos são entregues dentro do despacho de entrada do jogo.
void Register();

// Chamado pelo pump; só entrega se o despacho de entrada do jogo não estiver rodando.
void Update(int64_t nowMs);

// Solta tudo (troca de mundo, desconexão).
void ReleaseAll();

}  // namespace mb::input
