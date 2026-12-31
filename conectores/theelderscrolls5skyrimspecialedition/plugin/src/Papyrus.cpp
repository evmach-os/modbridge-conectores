#include <algorithm>
#include <cctype>
#include "Papyrus.h"
#include "Text.h"

#include "Game.h"
#include "Log.h"
#include "Runtime.h"

namespace mb::papyrus {

namespace {

struct Order {
	std::string verb;
	std::vector<Arg> args;
	DoneFn onDone;
	int64_t deadline = 0;
};

std::mutex g_mutex;
std::unordered_map<int32_t, Order> g_orders;
std::deque<std::pair<int32_t, Done>> g_done;     // OrderDone recebidos, aplicados no pump
int32_t g_nextOrder = 1;
std::atomic<bool> g_registered{false};
std::atomic<bool> g_enabled{true};

struct ControlMsg {
	UInt32 actor;
	bool released;
	std::string cause;
};
std::deque<ControlMsg> g_control;
std::deque<int> g_power;

const Arg* GetArg(SInt32 order, SInt32 index)
{
	auto it = g_orders.find(order);
	if (it == g_orders.end() || index < 0 || index >= static_cast<SInt32>(it->second.args.size())) return nullptr;
	return &it->second.args[index];
}

TESForm* ArgFormImpl(SInt32 order, SInt32 index)
{
	std::lock_guard lock(g_mutex);
	const Arg* a = GetArg(order, index);
	return (a && a->type == Arg::Type::Form && a->formId) ? LookupFormByID(a->formId) : nullptr;
}

// ---- funções nativas (Scriptname MB_Native Hidden, todas global) ----

Actor* ArgActor(StaticFunctionTag*, SInt32 order, SInt32 index)
{
	TESForm* f = ArgFormImpl(order, index);
	return f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
}

TESObjectREFR* ArgRef(StaticFunctionTag*, SInt32 order, SInt32 index)
{
	TESForm* f = ArgFormImpl(order, index);
	return f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
}

TESForm* ArgForm(StaticFunctionTag*, SInt32 order, SInt32 index) { return ArgFormImpl(order, index); }

float ArgFloat(StaticFunctionTag*, SInt32 order, SInt32 index)
{
	std::lock_guard lock(g_mutex);
	const Arg* a = GetArg(order, index);
	return (a && a->type == Arg::Type::Float) ? a->f : 0.0f;
}

bool ArgBool(StaticFunctionTag*, SInt32 order, SInt32 index)
{
	std::lock_guard lock(g_mutex);
	const Arg* a = GetArg(order, index);
	return a && a->type == Arg::Type::Bool && a->b;
}

BSFixedString ArgString(StaticFunctionTag*, SInt32 order, SInt32 index)
{
	std::lock_guard lock(g_mutex);
	const Arg* a = GetArg(order, index);
	return BSFixedString((a && a->type == Arg::Type::String) ? a->s.c_str() : "");
}

std::string Str(const BSFixedString& s) { return text::Utf8(s.data); }

void OrderDone(StaticFunctionTag*, SInt32 order, bool ok, BSFixedString reason, BSFixedString kind, BSFixedString state)
{
	std::lock_guard lock(g_mutex);
	// Os textos do Papyrus vêm com a caixa do pool de strings da VM ("Locked", "Door", "Sandbox"); o contrato usa
	// minúsculas (conferido em jogo).
	auto lower = [](std::string t) {
		std::transform(t.begin(), t.end(), t.begin(), [](unsigned char ch) { return char(std::tolower(ch)); });
		return t;
	};
	g_done.push_back({order, {ok, lower(Str(reason)), lower(Str(kind)), lower(Str(state))}});
}

void ControlChanged(StaticFunctionTag*, Actor* who, bool released, BSFixedString cause)
{
	if (!who) return;
	std::lock_guard lock(g_mutex);
	g_control.push_back({who->formID, released, Str(cause)});
}

void PowerMenu(StaticFunctionTag*, SInt32 choice)
{
	std::lock_guard lock(g_mutex);
	g_power.push_back(choice);
}

bool IsEnabled(StaticFunctionTag*) { return g_enabled.load(); }

void LogFn(StaticFunctionTag*, BSFixedString text) { log::Info("[Papyrus] {}", Str(text)); }

}  // namespace

bool RegisterFunctions(VMClassRegistry* registry)
{
	const char* cls = "MB_Native";
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, Actor*, SInt32, SInt32>("ArgActor", cls, ArgActor, registry));
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, TESObjectREFR*, SInt32, SInt32>("ArgRef", cls, ArgRef, registry));
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, TESForm*, SInt32, SInt32>("ArgForm", cls, ArgForm, registry));
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, float, SInt32, SInt32>("ArgFloat", cls, ArgFloat, registry));
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, bool, SInt32, SInt32>("ArgBool", cls, ArgBool, registry));
	registry->RegisterFunction(new NativeFunction2<StaticFunctionTag, BSFixedString, SInt32, SInt32>("ArgString", cls, ArgString, registry));
	registry->RegisterFunction(new NativeFunction5<StaticFunctionTag, void, SInt32, bool, BSFixedString, BSFixedString, BSFixedString>(
		"OrderDone", cls, OrderDone, registry));
	registry->RegisterFunction(new NativeFunction3<StaticFunctionTag, void, Actor*, bool, BSFixedString>(
		"ControlChanged", cls, ControlChanged, registry));
	registry->RegisterFunction(new NativeFunction1<StaticFunctionTag, void, SInt32>("PowerMenu", cls, PowerMenu, registry));
	registry->RegisterFunction(new NativeFunction0<StaticFunctionTag, bool>("IsEnabled", cls, IsEnabled, registry));
	registry->RegisterFunction(new NativeFunction1<StaticFunctionTag, void, BSFixedString>("Log", cls, LogFn, registry));
	// As funções de argumento só leem a tabela (com trava): podem rodar na thread do Papyrus sem esperar o frame.
	for (const char* fn : {"ArgActor", "ArgRef", "ArgForm", "ArgFloat", "ArgBool", "ArgString", "IsEnabled", "OrderDone",
			 "ControlChanged", "PowerMenu", "Log"}) {
		registry->SetFunctionFlags(cls, fn, VMClassRegistry::kFunctionFlag_NoWait);
	}
	g_registered = true;
	log::Info("Papyrus: MB_Native registrado (11 funções)");
	return true;
}

bool Registered() { return g_registered.load(); }
bool Enabled() { return g_enabled.load(); }

int32_t SendOrder(const std::string& verb, std::vector<Arg> args, DoneFn onDone, int64_t timeoutMs)
{
	int32_t id;
	{
		std::lock_guard lock(g_mutex);
		id = g_nextOrder++;
		if (g_nextOrder > 1000000) g_nextOrder = 1;   // cabe exato no float do numArg
		g_orders[id] = {verb, std::move(args), std::move(onDone), NowMs() + std::max<int64_t>(timeoutMs, 1000)};
	}
	auto* dispatcher = static_cast<EventDispatcher<SKSEModCallbackEvent>*>(
		Runtime::Get().messaging->GetEventDispatcher(SKSEMessagingInterface::kDispatcher_ModEvent));
	if (!dispatcher) {
		std::lock_guard lock(g_mutex);
		g_orders.erase(id);
		return 0;
	}
	SKSEModCallbackEvent evn(BSFixedString("MB_Order"), BSFixedString(verb.c_str()), static_cast<float>(id), nullptr);
	dispatcher->SendEvent(&evn);
	log::Debug("ordem {} → Papyrus: {}", id, verb);
	return id;
}

void Update(int64_t nowMs)
{
	std::vector<std::pair<DoneFn, Done>> calls;
	std::deque<ControlMsg> control;
	std::deque<int> power;
	{
		std::lock_guard lock(g_mutex);
		for (auto& [id, done] : g_done) {
			auto it = g_orders.find(id);
			if (it == g_orders.end()) continue;
			calls.emplace_back(std::move(it->second.onDone), done);
			g_orders.erase(it);
		}
		g_done.clear();
		// Em combate o jogo manda no ator (a luta tira ele do caminho): o prazo da ordem não corre enquanto ele luta
		// (o GoTo do Papyrus faz o mesmo com o prazo dele).
		static int64_t lastMs = 0;
		const int64_t step = lastMs ? std::clamp<int64_t>(nowMs - lastMs, 0, 1000) : 0;
		lastMs = nowMs;
		for (auto it = g_orders.begin(); it != g_orders.end();) {
			if (step > 0 && !it->second.args.empty() && it->second.args[0].type == Arg::Type::Form) {
				TESForm* f = it->second.args[0].formId ? LookupFormByID(it->second.args[0].formId) : nullptr;
				if (Actor* a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr; a && game::InCombat(a)) it->second.deadline += step;
			}
			if (nowMs > it->second.deadline) {
				calls.emplace_back(std::move(it->second.onDone), Done{false, "timeout", "", ""});
				it = g_orders.erase(it);
			} else {
				++it;
			}
		}
		control.swap(g_control);
		power.swap(g_power);
	}
	for (auto& [fn, done] : calls) {
		log::Debug("ordem concluída: ok={} motivo={} tipo={} estado={}", done.ok, done.reason, done.kind, done.state);
		if (fn) fn(done);
	}
	for (auto& c : control) companion::OnControlChanged(c.actor, c.released, c.cause);
	for (int choice : power) {
		if (choice == 0) g_enabled = true;
		if (choice == 1) g_enabled = false;
		companion::OnPowerMenu(choice);
	}
}

void Reset()
{
	std::vector<DoneFn> fns;
	{
		std::lock_guard lock(g_mutex);
		for (auto& [id, o] : g_orders) fns.push_back(std::move(o.onDone));
		g_orders.clear();
		g_done.clear();
	}
	for (auto& fn : fns) {
		if (fn) fn({false, "interrupted", "", ""});
	}
}

}  // namespace mb::papyrus
