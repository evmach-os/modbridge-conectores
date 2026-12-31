// main.cpp — pontos de entrada do plugin SKSE64 (SKSEPlugin_Version, SKSEPlugin_Load) e mensagens do SKSE.
#include "Common.h"
#include "Config.h"
#include "Coop.h"
#include "skse64_common/SafeWrite.h"
#include "Log.h"
#include "Papyrus.h"
#include "Runtime.h"
#include "Serialization.h"

extern "C" {

// O SKSE só carrega o plugin no runtime declarado (1.7.104). Em outra versão do jogo o SKSE recusa com aviso e o
// ModBridge simplesmente não aparece (R10).
__declspec(dllexport) SKSEPluginVersionData SKSEPlugin_Version = {
	SKSEPluginVersionData::kVersion,
	(MB_PLUGIN_VERSION_MAJOR << 24) | (MB_PLUGIN_VERSION_MINOR << 16) | (MB_PLUGIN_VERSION_PATCH << 4),
	"ModBridge",
	"EvMach",
	"",
	0,
	0,
	{RUNTIME_VERSION_1_7_104, 0},
	0,
};

}

namespace {

// [game] allow_remote_desktop: o SKSE carrega os plugins antes do WinMain do jogo, onde fica a checagem de sessão remota.
using GetSystemMetricsFn = int(WINAPI*)(int);
GetSystemMetricsFn g_getSystemMetrics = nullptr;

int WINAPI GetSystemMetricsDev(int index)
{
	if (index == SM_REMOTESESSION) return 0;
	return g_getSystemMetrics(index);
}

void AllowRemoteDesktop()
{
	auto* iat = static_cast<uintptr_t*>(GetIATAddr(GetModuleHandleW(nullptr), "user32.dll", "GetSystemMetrics"));
	if (!iat) {
		mb::log::Warn("allow_remote_desktop: GetSystemMetrics não está na tabela de importação");
		return;
	}
	g_getSystemMetrics = reinterpret_cast<GetSystemMetricsFn>(*iat);
	SafeWrite64(reinterpret_cast<uintptr_t>(iat), reinterpret_cast<UInt64>(&GetSystemMetricsDev));
	mb::log::Info("allow_remote_desktop: o jogo abre também numa sessão de Área de Trabalho Remota");
}

std::wstring OwnDir()
{
	HMODULE self = nullptr;
	GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
		reinterpret_cast<LPCWSTR>(&OwnDir), &self);
	wchar_t path[MAX_PATH] = {};
	GetModuleFileNameW(self, path, MAX_PATH);
	std::wstring p(path);
	return p.substr(0, p.find_last_of(L"\\/"));
}

void OnSkseMessage(SKSEMessagingInterface::Message* msg)
{
	mb::Runtime& rt = mb::Runtime::Get();
	switch (msg->type) {
		case SKSEMessagingInterface::kMessage_PostLoad: rt.OnPostLoad(); break;
		case SKSEMessagingInterface::kMessage_DataLoaded: rt.OnDataLoaded(); break;
		case SKSEMessagingInterface::kMessage_NewGame:
			mb::serial::NewCharacter();
			rt.OnWorldOpened("novo jogo");
			break;
		case SKSEMessagingInterface::kMessage_PostLoadGame:
			if (msg->data) rt.OnWorldOpened("save carregado");
			break;
		// O SKSE avisa logo antes de o jogo gravar ou trocar de save: nada do co-op pode ir junto.
		case SKSEMessagingInterface::kMessage_SaveGame: mb::coop::BeforeSave(); break;
		case SKSEMessagingInterface::kMessage_PreLoadGame: mb::coop::BeforeLoad(); break;
		default: break;
	}
}

}  // namespace

extern "C" __declspec(dllexport) bool SKSEPlugin_Load(const SKSEInterface* skse)
{
	mb::log::Open();
	mb::log::Info("ModBridge {} (Skyrim SE {}, SKSE 0x{:08X}, runtime 0x{:08X})", MB_PLUGIN_VERSION_STR, MB_GAME_VERSION_STR,
		skse->skseVersion, skse->runtimeVersion);
	if (skse->isEditor) return false;

	if (mb::Config::Load(OwnDir() + L"\\ModBridge.toml").allowRemoteDesktop) AllowRemoteDesktop();

	mb::Runtime& rt = mb::Runtime::Get();
	rt.skse = skse;
	rt.handle = skse->GetPluginHandle();
	rt.tasks = static_cast<SKSETaskInterface*>(skse->QueryInterface(kInterface_Task));
	rt.messaging = static_cast<SKSEMessagingInterface*>(skse->QueryInterface(kInterface_Messaging));
	rt.serialization = static_cast<SKSESerializationInterface*>(skse->QueryInterface(kInterface_Serialization));
	rt.papyrus = static_cast<SKSEPapyrusInterface*>(skse->QueryInterface(kInterface_Papyrus));
	if (!rt.tasks || !rt.messaging) {
		mb::log::Error("interfaces do SKSE indisponíveis (tarefas/mensagens): plugin desligado");
		return false;
	}
	rt.messaging->RegisterListener(rt.handle, "SKSE", OnSkseMessage);
	mb::serial::Register(rt.serialization, rt.handle);
	if (rt.papyrus) rt.papyrus->Register(mb::papyrus::RegisterFunctions);
	return true;
}
