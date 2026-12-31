// Papyrus.h — interface plugin ↔ Papyrus (conectores/theelderscrolls5skyrimspecialedition/README.md, "Interface plugin ↔ Papyrus").
//
// Nativo → Papyrus: ModEvent do SKSE "MB_Order" (strArg = verbo, numArg = id da ordem); os argumentos ficam guardados
// aqui e o MB_ControlQuest os lê com MB_Native.Arg*. Papyrus → nativo: MB_Native.OrderDone/ControlChanged/PowerMenu.
#pragma once

#include "Common.h"

namespace mb::papyrus {

// Argumento de uma ordem.
struct Arg {
	enum class Type { Form, Float, Bool, String } type = Type::Form;
	UInt32 formId = 0;
	float f = 0;
	bool b = false;
	std::string s;

	static Arg Form(TESForm* form) { Arg a; a.type = Type::Form; a.formId = form ? form->formID : 0; return a; }
	static Arg Float(float v) { Arg a; a.type = Type::Float; a.f = v; return a; }
	static Arg Bool(bool v) { Arg a; a.type = Type::Bool; a.b = v; return a; }
	static Arg String(std::string v) { Arg a; a.type = Type::String; a.s = std::move(v); return a; }
};

struct Done {
	bool ok = false;
	std::string reason, kind, state;
};
using DoneFn = std::function<void(const Done&)>;

// Registra as funções nativas MB_Native.* (SKSEPapyrusInterface::Register).
bool RegisterFunctions(VMClassRegistry* registry);
bool Registered();

// Dispara uma ordem para o Papyrus. Devolve o id; onDone roda (thread principal) quando o Papyrus chamar OrderDone.
int32_t SendOrder(const std::string& verb, std::vector<Arg> args, DoneFn onDone, int64_t timeoutMs = 60000);

void Update(int64_t nowMs);   // prazos das ordens
void Reset();                 // troca de mundo: ordens pendentes caem

bool Enabled();

}  // namespace mb::papyrus

namespace mb::companion {
void OnControlChanged(UInt32 actor, bool released, const std::string& cause);  // do Papyrus
void OnPowerMenu(int choice);
}  // namespace mb::companion
