#include "Input.h"

#include "Game.h"
#include "Log.h"

namespace mb::input {

namespace {

// Layout dos eventos de entrada do jogo (SE/AE):
//   InputEvent { vtbl 00; device 08; eventType 0C; next 10 }
//   IDEvent : InputEvent { BSFixedString userEvent 18; idCode 20 }
//   ButtonEvent : IDEvent { float value 28; float heldDownSecs 2C }
//   ThumbstickEvent : IDEvent { float x 28; float y 2C }
// vtable: 0 destrutor, 1 HasIDCode, 2 QUserEvent.
enum : UInt32 { kDeviceKeyboard = 0, kDeviceMouse = 1, kDeviceGamepad = 2 };
enum : UInt32 { kTypeButton = 0, kTypeThumbstick = 3 };

class FakeEvent {
public:
	virtual ~FakeEvent() {}
	virtual bool HasIDCode() const { return true; }
	virtual const BSFixedString& QUserEvent() const { return userEvent; }

	UInt32 device = kDeviceKeyboard;   // 08
	UInt32 eventType = kTypeButton;    // 0C
	FakeEvent* next = nullptr;         // 10
	BSFixedString userEvent;           // 18
	UInt32 idCode = 0;                 // 20
	UInt32 pad24 = 0;                  // 24
	float a = 0.0f;                    // 28 value | x
	float b = 0.0f;                    // 2C heldDownSecs | y
};
static_assert(offsetof(FakeEvent, device) == 0x08);
static_assert(offsetof(FakeEvent, userEvent) == 0x18);
static_assert(offsetof(FakeEvent, a) == 0x28);
static_assert(sizeof(FakeEvent) == 0x30);

struct Hold {
	uint64_t id;
	std::string userEvent;
	int64_t startMs;
	int64_t holdMs;
	bool started = false;
};

struct Movement {
	bool active = false;
	float forward = 0, strafe = 0;
	bool sprint = false;
	int64_t untilMs = 0;
	bool sentZero = true;
};

Movement g_move;
std::vector<Hold> g_holds;
std::unordered_set<uint64_t> g_active;
uint64_t g_nextId = 1;
bool g_sprintHeld = false;
int64_t g_sprintStart = 0;
std::atomic<int64_t> g_lastSinkMs{0};

void Dispatch(FakeEvent* first)
{
	PlayerControls* controls = PlayerControls::GetSingleton();
	if (!controls || !first) return;
	using Fn = UInt32 (*)(PlayerControls*, FakeEvent* const*, void*);
	auto vtbl = *reinterpret_cast<void***>(controls);
	FakeEvent* const list = first;
	reinterpret_cast<Fn>(vtbl[1])(controls, &list, InputEventDispatcher::GetSingleton());
}

FakeEvent* MakeButton(std::vector<std::unique_ptr<FakeEvent>>& pool, const std::string& name, float value, float held)
{
	auto e = std::make_unique<FakeEvent>();
	e->device = kDeviceKeyboard;
	e->eventType = kTypeButton;
	e->userEvent = BSFixedString(name.c_str());
	e->idCode = 0xFF;
	e->a = value;
	e->b = held;
	pool.push_back(std::move(e));
	return pool.back().get();
}

FakeEvent* MakeStick(std::vector<std::unique_ptr<FakeEvent>>& pool, float x, float y)
{
	auto e = std::make_unique<FakeEvent>();
	e->device = kDeviceGamepad;
	e->eventType = kTypeThumbstick;
	e->userEvent = BSFixedString("Move");
	e->idCode = 0x0B;  // analógico esquerdo
	e->a = x;
	e->b = y;
	pool.push_back(std::move(e));
	return pool.back().get();
}

}  // namespace

void SetMovement(float forward, float strafe, bool sprint, int64_t untilMs)
{
	g_move.active = forward != 0.0f || strafe != 0.0f || sprint;
	g_move.forward = std::clamp(forward, -1.0f, 1.0f);
	g_move.strafe = std::clamp(strafe, -1.0f, 1.0f);
	g_move.sprint = sprint;
	g_move.untilMs = untilMs;
	g_move.sentZero = false;
}

void StopMovement()
{
	g_move.active = false;
	g_move.forward = g_move.strafe = 0;
	g_move.sprint = false;
	g_move.sentZero = false;
}

void SetSneak(bool sneak)
{
	Actor* p = game::Player();
	if (!p || game::IsSneaking(p) == sneak) return;
	Press(kSneak, 0);
}

uint64_t Press(const char* userEvent, int64_t holdMs)
{
	uint64_t id = g_nextId++;
	g_holds.push_back({id, userEvent, NowMs(), std::max<int64_t>(0, holdMs)});
	g_active.insert(id);
	return id;
}

bool IsPressActive(uint64_t id) { return g_active.count(id) != 0; }

namespace {

// Monta e entrega os eventos do frame. Chamado de dentro do despacho de entrada do jogo (sink abaixo), que roda no
// começo do frame, antes da atualização do movimento: fora dele (numa tarefa), o vetor de movimento do analógico é
// zerado antes de ser usado e o jogador não anda.
void Pump(int64_t nowMs)
{
	if (!game::InWorld()) return;
	std::vector<std::unique_ptr<FakeEvent>> pool;
	std::vector<FakeEvent*> list;

	// movimento
	if (g_move.active && g_move.untilMs > 0 && nowMs >= g_move.untilMs) StopMovement();
	if (g_move.active) {
		list.push_back(MakeStick(pool, g_move.strafe, g_move.forward));
	} else if (!g_move.sentZero) {
		list.push_back(MakeStick(pool, 0.0f, 0.0f));
		g_move.sentZero = true;
	}
	// correr: botão segurado enquanto o movimento pedir
	bool wantSprint = g_move.active && g_move.sprint;
	if (wantSprint) {
		if (!g_sprintHeld) g_sprintStart = nowMs;
		list.push_back(MakeButton(pool, kSprint, 1.0f, g_sprintHeld ? (nowMs - g_sprintStart) / 1000.0f : 0.0f));
		g_sprintHeld = true;
	} else if (g_sprintHeld) {
		list.push_back(MakeButton(pool, kSprint, 0.0f, (nowMs - g_sprintStart) / 1000.0f));
		g_sprintHeld = false;
	}

	// botões: aperta no 1º frame, mantém (value 1, tempo crescente) e solta depois de holdMs
	for (auto it = g_holds.begin(); it != g_holds.end();) {
		float held = (nowMs - it->startMs) / 1000.0f;
		if (!it->started) {
			list.push_back(MakeButton(pool, it->userEvent, 1.0f, 0.0f));
			it->started = true;
			++it;
		} else if (nowMs - it->startMs >= it->holdMs) {
			list.push_back(MakeButton(pool, it->userEvent, 0.0f, std::max(held, 0.016f)));
			g_active.erase(it->id);
			it = g_holds.erase(it);
		} else {
			list.push_back(MakeButton(pool, it->userEvent, 1.0f, held));
			++it;
		}
	}

	if (list.empty()) return;
	for (size_t i = 0; i + 1 < list.size(); ++i) list[i]->next = list[i + 1];
	Dispatch(list.front());
	for (auto& e : pool) e->userEvent.Release();
}

class InputSink : public BSTEventSink<InputEvent> {
public:
	EventResult ReceiveEvent(InputEvent**, InputEventDispatcher*) override
	{
		int64_t now = NowMs();
		g_lastSinkMs = now;
		Pump(now);
		return kEvent_Continue;
	}
};
InputSink g_sink;

}  // namespace

void Register()
{
	if (auto* d = InputEventDispatcher::GetSingleton()) {
		d->AddEventSink(&g_sink);
		log::Info("entrada: sink de InputEvent registrado");
	}
}

void Update(int64_t nowMs)
{
	// Sem despacho de entrada recente (não deveria acontecer em jogo): entrega daqui mesmo.
	if (nowMs - g_lastSinkMs.load() > 250) Pump(nowMs);
}

void ReleaseAll()
{
	StopMovement();
	g_holds.clear();
	g_active.clear();
	if (g_sprintHeld && game::InWorld()) {
		std::vector<std::unique_ptr<FakeEvent>> pool;
		Dispatch(MakeButton(pool, kSprint, 0.0f, 0.1f));
		for (auto& e : pool) e->userEvent.Release();
	}
	g_sprintHeld = false;
}

}  // namespace mb::input
