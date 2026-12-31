// Runtime.h — estado do plugin, ciclo de vida, pump por frame e despacho de comandos.
//
// Pump (decisão do spike, ver plugin/README.md): tarefa do SKSE (SKSETaskInterface::AddTask) postada por uma thread
// auxiliar sempre que a anterior já rodou. Não dá para a tarefa se re-agendar sozinha: o BSTaskPool::ProcessTasks do
// SKSE esvazia a fila num laço "while (!vazia)", então uma tarefa que se re-adiciona roda de novo no mesmo frame, para
// sempre. Com a thread auxiliar, a tarefa roda no máximo uma vez por passada do ProcessTasks (1–2 por frame), sempre na
// thread principal, sem gancho próprio nem assinatura.
#pragma once

#include "Common.h"
#include "Config.h"
#include "Proto.h"
#include "Shim.h"

namespace mb {

using Handler = std::function<void(uint64_t requestId, const json& body, const json& command)>;

class Runtime {
public:
	static Runtime& Get();

	// ---- interfaces do SKSE ----
	const SKSEInterface* skse = nullptr;
	PluginHandle handle = kPluginHandle_Invalid;
	SKSETaskInterface* tasks = nullptr;
	SKSEMessagingInterface* messaging = nullptr;
	SKSESerializationInterface* serialization = nullptr;
	SKSEPapyrusInterface* papyrus = nullptr;

	Config config;
	Shim shim;
	std::string instanceId;

	// ---- mundo ----
	bool dataLoaded = false;
	std::string saveId;    // GUID do personagem (co-save)
	std::string saveName;  // nome do personagem
	int64_t worldOpenedAt = 0;

	// ---- ciclo de vida ----
	void OnPostLoad();
	void OnDataLoaded();
	void OnWorldOpened(const char* why);  // novo jogo / save carregado
	void Frame();                         // thread principal

	// ---- comandos ----
	void RegisterHandler(const char* op, Handler handler);
	void Reply(uint64_t requestId, pj::Code code, const std::string& message, const json& data = json::object(),
		const json* entity = nullptr);
	void ReplyPayload(uint64_t requestId, const char* key, const json& payload);
	void Fail(uint64_t requestId, pj::Code code, const std::string& message, const json& data = json::object());

	// ---- eventos e entidades ----
	json Ref(const std::string& id) const;  // EntityRef
	void Emit(const std::string& type, const std::string& sourceId, const std::string& targetId, const json& data,
		const char* payloadKey = nullptr, const json* payload = nullptr);

	// ---- capacidades ----
	json Capabilities() const;
	void RefreshCapabilities(const std::string& reason);
	bool companionReady = false;  // ModBridge.esp + MB_ControlQuest + Papyrus verificados

private:
	void Dispatch(const json& command);
	json HelloExtra() const;
	void DevAutostart(int64_t now);

	std::unordered_map<std::string, Handler> m_handlers;
	int64_t m_lastSnapshot = 0;
	int64_t m_mainMenuSince = 0;
	bool m_autostartDone = false;
	int64_t m_autostartAt = 0;
	int64_t m_lastBoxClose = 0;
	bool m_autostartWorldDone = false;
	int m_lastState = -1;
};

// Registro dos comandos de cada parte (chamados no PostLoad).
namespace player {
void Register(Runtime& rt);
void Update(int64_t now);
void OnWorldChanged();
UInt32 CrosshairRef();
std::vector<std::pair<TESForm*, int>> Items(TESObjectREFR* ref);
bool IsWorn(TESObjectREFR* ref, TESForm* form);   // inventário de qualquer referência (base + mudanças)
}
namespace world { void Register(Runtime& rt); json State(); }
namespace npcs { void Register(Runtime& rt); }
namespace perception { void Register(Runtime& rt); }
namespace companion {
void Register(Runtime& rt);
void Update(int64_t now);
bool Resolve();
json Capabilities(bool includeUnverified);  // companion.* + events.companion (só as verificadas, salvo o modo dev)
void OnWorldOpened();                       // reaplica nome e avatar gravados no co-save
bool IsCompanion(TESObjectREFR* ref);       // a companheira de verdade (não um boneco do co-op com o mesmo corpo)
std::string Appearance(TESObjectREFR* ref); // avatar dela em uso ("" = padrão ou não é ela)
TESForm* BodyBase(bool male);               // corpo do ModBridge.esp
bool AvatarByName(const std::string& name, TESObjectARMO** armo, bool* male);
bool SwapInProgress(UInt32 formId);         // troca de base em curso envolvendo essa referência (antiga ou nova)
}

}  // namespace mb
