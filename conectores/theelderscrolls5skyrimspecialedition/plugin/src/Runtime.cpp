#include "Runtime.h"

#include "Coop.h"
#include "Entities.h"
#include "Events.h"
#include "Papyrus.h"
#include "Game.h"
#include "Input.h"
#include "Log.h"
#include "Objects.h"
#include "Serialization.h"
#include "Signatures.h"
#include "Voice.h"

#include "skse64/GameMenus.h"
#include "skse64/ScaleformMovie.h"
#include "skse64/ScaleformValue.h"
#include "Snapshot.h"

#include <objbase.h>

#include <thread>

namespace mb {

namespace {

// ---- pump ----------------------------------------------------------------------------------------------------------

std::atomic<bool> g_taskPending{false};
std::atomic<bool> g_pumpRunning{false};

class FrameTask : public TaskDelegate {
public:
	void Run() override
	{
		g_taskPending = false;
		Runtime::Get().Frame();
	}
	void Dispose() override { delete this; }
};

void PumpThread()
{
	SetThreadDescription(GetCurrentThread(), L"ModBridge pump");
	while (g_pumpRunning) {
		if (!g_taskPending.exchange(true)) {
			if (SKSETaskInterface* t = Runtime::Get().tasks) t->AddTask(new FrameTask());
		}
		Sleep(1);
	}
}

std::string NewInstanceId()
{
	GUID g;
	CoCreateGuid(&g);
	char buf[40];
	std::snprintf(buf, sizeof(buf), "%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x", g.Data1, g.Data2, g.Data3,
		g.Data4[0], g.Data4[1], g.Data4[2], g.Data4[3], g.Data4[4], g.Data4[5], g.Data4[6], g.Data4[7]);
	return buf;
}

std::string Narrow(const std::wstring& w)
{
	if (w.empty()) return {};
	int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), -1, nullptr, 0, nullptr, nullptr);
	std::string s(n > 0 ? n - 1 : 0, '\0');
	if (n > 1) WideCharToMultiByte(CP_UTF8, 0, w.c_str(), -1, s.data(), n, nullptr, nullptr);
	return s;
}

std::wstring PluginDir()
{
	// Data\SKSE\Plugins (pasta desta DLL).
	HMODULE self = nullptr;
	GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
		reinterpret_cast<LPCWSTR>(&PluginDir), &self);
	wchar_t path[MAX_PATH] = {};
	GetModuleFileNameW(self, path, MAX_PATH);
	std::wstring p(path);
	return p.substr(0, p.find_last_of(L"\\/"));
}

json Cap(const char* name, json params = json::object())
{
	json c = {{"name", name}, {"version", 1}};
	if (!params.empty()) c["params"] = params;
	return c;
}

bool m_forceFull = true;

}  // namespace

Runtime& Runtime::Get()
{
	static Runtime rt;
	return rt;
}

// ---- capacidades ---------------------------------------------------------------------------------------------------

json Runtime::Capabilities() const
{
	// Só o que está implementado (README do Skyrim: "o plugin declara só o que estiver implementado").
	json caps = json::array();
	caps.push_back(Cap("player.query"));
	caps.push_back(Cap("player.movement", {{"strafe", pj::Str("positivo = direita")},
		{"method", pj::Str("entrada injetada nos controles do jogador (analógico)")}}));
	caps.push_back(Cap("player.look", {{"convention", pj::Str("skyrim")},
		{"description", pj::Str("skyrim: yaw em graus, 0 = norte (+y), 90 = leste (+x), cresce no sentido horário visto "
								"de cima; pitch em graus, negativo = para cima, positivo = para baixo")},
		{"smooth", pj::Bool(true)}}));
	caps.push_back(Cap("player.jump"));
	caps.push_back(Cap("player.teleport"));
	caps.push_back(Cap("player.use_item", {{"hands", pj::Str("main = mão direita, off = mão esquerda/bloquear")}}));
	caps.push_back(Cap("player.attack", {{"power_attack_hold_ms", pj::Int(600)}}));
	caps.push_back(Cap("player.chat", {{"console", pj::Bool(game::ConsoleAvailable())},
		{"description", pj::Str("o Skyrim não tem chat: a mensagem vira notificação no HUD; \"/...\" executa um comando "
								"do console")}}));
	caps.push_back(Cap("player.inventory", {{"hotbar_size", pj::Int(8)}, {"max_food", pj::Int(0)},
		{"hotbar", pj::Str("favoritos com atalho 1 a 8")}}));
	caps.push_back(Cap("player.equip", {{"hotbar_size", pj::Int(8)}}));
	caps.push_back(Cap("world.query", {{"up_axis", pj::Str("z")}, {"units_per_m", pj::Int(70)},
		{"day_length_ms", pj::Int(86400000)}, {"day_start_hour", pj::Int(0)}}));
	caps.push_back(Cap("world.time"));
	if (sig::Has(sig::Id::SkyForceWeather) || game::ConsoleAvailable()) {
		caps.push_back(Cap("world.weather", {{"weathers", pj::StrList({"clear", "cloudy", "rain", "thunder", "snow"})}}));
	}
	caps.push_back(Cap("world.spawn", {{"type", pj::Str("forma base: \"Plugin.esm|0xLLLLLL\", \"0xFORMID\", \"objeto:<nome>\" ou EditorID")},
		{"objects", pj::StrList(game::UserObjects())}}));
	if (game::ConsoleAvailable()) caps.push_back(Cap("world.despawn"));
	caps.push_back(Cap("npc.query"));
	caps.push_back(Cap("npc.goals"));
	caps.push_back(Cap("npc.animation", {{"description", pj::Str("evento do grafo de animação, só Idle* seguros (ex.: IdleWave, IdleStop); locomoção e estados (Jump*, move*, bleedout, stagger, paired...) são recusados; sem loop/duração")}}));
	caps.push_back(Cap("perception.vision", {{"detection", pj::Str("npc.query: extra.detects_player (em combate com o jogador)")}}));
	caps.push_back(Cap("entity.parameters", {{"writable", pj::StrList({"graph:<variável>"})},
		{"description", pj::Str("parameters: magicka, stamina, skill.* (leitura); graph:<nome> = variável do grafo de "
								"animação (float/int/bool, leitura e escrita)")}}));
	caps.push_back(Cap("events.entity"));
	caps.push_back(Cap("events.dialogue"));
	caps.push_back(Cap("events.quest"));
	caps.push_back(Cap("events.location"));
	for (auto& c : objects::Capabilities(config.devDeclareUnverified)) caps.push_back(c);
	for (auto& c : coop::Capabilities(config.devDeclareUnverified)) caps.push_back(c);
	if (companionReady) {
		for (auto& c : companion::Capabilities(config.devDeclareUnverified)) caps.push_back(c);
	}
	return caps;
}

void Runtime::RefreshCapabilities(const std::string& reason)
{
	shim.SetCapabilities(Capabilities(), reason);
}

// ---- ciclo de vida -------------------------------------------------------------------------------------------------

void Runtime::OnPostLoad()
{
	std::wstring dir = PluginDir();
	config = Config::Load(dir + L"\\ModBridge.toml");
	log::SetLevel(log::ParseLevel(config.logLevel, log::Level::Info));
	log::Info("config: {}", config.path.empty() ? "ModBridge.toml ausente (padrões)" : Narrow(config.path));

	sig::ResolveAll(dir + L"\\ModBridge\\offsets", MB_GAME_VERSION_STR);

	player::Register(*this);
	world::Register(*this);
	npcs::Register(*this);
	perception::Register(*this);
	companion::Register(*this);
	voice::Start();
	objects::Register(*this);
	coop::Register(*this);

	instanceId = NewInstanceId();
	json cfg = {
		{"game", kGameId},
		{"gameVersion", MB_GAME_VERSION_STR},
		{"shimVersion", MB_PLUGIN_VERSION_STR},
		{"instanceId", instanceId},
		{"side", "SIDE_BOTH"},
		{"logPath", Narrow(log::SkseLogDir() + L"\\ModBridge.shim.log")},
		{"capabilities", Capabilities()},
		{"helloExtra", {{"skse", pj::Str("2.3.1")}, {"plugin", pj::Str(MB_PLUGIN_VERSION_STR)},
			{"runtime", pj::Str(MB_GAME_VERSION_STR)}}},
	};
	if (!config.path.empty()) cfg["configPath"] = Narrow(config.path);
	if (!config.linkAddress.empty()) cfg["address"] = config.linkAddress;
	if (!config.linkEnabled) log::Info("link desligado em ModBridge.toml ([link] enabled = false)");
	if (!shim.Create(cfg)) {
		log::Error("mb_shim_create falhou (config inválida?)");
		return;
	}
	log::AttachShim(shim.Raw());
	log::Info("mb-shim {} criado (instância {})", mb_shim_version(), instanceId);

	g_pumpRunning = true;
	std::thread(PumpThread).detach();
}

void Runtime::OnDataLoaded()
{
	dataLoaded = true;
	events::Register();
	input::Register();
	const bool esp = companion::Resolve();
	const bool coopReady = coop::Resolve();
	shim.SetHelloExtra(HelloExtra());   // a lista de plugins só existe agora
	if (esp || coopReady) RefreshCapabilities(esp ? "ModBridge.esp carregado" : "co-op pronto");
}

json Runtime::HelloExtra() const
{
	json extra = {{"skse", pj::Str("2.3.1")}, {"plugin", pj::Str(MB_PLUGIN_VERSION_STR)}, {"runtime", pj::Str(MB_GAME_VERSION_STR)}};
	if (dataLoaded) extra["plugins"] = pj::StrList(coop::PluginNames());
	if (!saveId.empty()) {
		extra["save_id"] = pj::Str(saveId);
		extra["save_name"] = pj::Str(saveName);
	}
	return extra;
}

void Runtime::OnWorldOpened(const char* why)
{
	coop::OnWorldOpened();
	saveId = serial::CharacterGuid();
	PlayerCharacter* p = game::Player();
	saveName = p ? game::RefName(p) : std::string();
	worldOpenedAt = NowMs();
	snapshot::Reset();
	events::Reset();
	papyrus::Reset();
	entities::ClearCombatTargets();
	input::ReleaseAll();
	player::OnWorldChanged();
	voice::Cut();
	companion::OnWorldOpened();
	m_forceFull = true;
	shim.SetHelloExtra(HelloExtra());
	log::Info("mundo aberto ({}): personagem {} \"{}\"", why, saveId, saveName);
}

// ---- frame ----------------------------------------------------------------------------------------------------------

void Runtime::Frame()
{
	if (!shim.Valid()) return;
	const int64_t now = NowMs();

	int state = shim.State();
	if (state != m_lastState) {
		static const char* kNames[] = {"desconectado", "conectando", "conectado", "recusado"};
		log::Info("link: {}", state >= 0 && state <= 3 ? kNames[state] : "?");
		m_lastState = state;
		if (state != MB_STATE_CONNECTED) {
			input::ReleaseAll();
			coop::Release("bridge caiu");
		}
	}

	events::Drain(now);
	while (auto cmd = shim.PollCommand()) Dispatch(*cmd);

	input::Update(now);
	player::Update(now);
	companion::Update(now);
	coop::Update(now);
	DevAutostart(now);

	if (now - m_lastSnapshot >= config.snapshotPeriodMs) {
		m_lastSnapshot = now;
		if (shim.TakeResync()) m_forceFull = true;
		if (game::InWorld()) {
			// "coc" no menu principal (dev autostart) entra no mundo sem NewGame/PostLoadGame do SKSE.
			if (!worldOpenedAt) OnWorldOpened("mundo detectado sem mensagem do SKSE");
			snapshot::Tick(m_forceFull);
			m_forceFull = false;
		}
	}
}

// [dev] Caixas de mensagem do jogo (aviso de Creations, modo sobrevivência) fecham pelo próprio jogo (UIManager), sem
// teclado nem mouse reais: os roteiros rodam com o jogo sem foco, atrás das outras janelas.
static void DevCloseMessageBox(const char* why)
{
	// Primeiro "aperta" o último botão (o "Não" do modo sobrevivência) pela própria caixa (Flash do messagebox.swf:
	// ClickCallback(índice) → GameDelegate "buttonPress"), para o script que perguntou receber a resposta.
	if (MenuManager* mm = MenuManager::GetSingleton()) {
		BSFixedString name("MessageBoxMenu");
		if (GFxMovieView* view = mm->GetMovieView(&name)) {
			// O índice 1 respondeu "Sim" na primeira tentativa (o modo sobrevivência ligou): a contagem do Flash começa
			// em 1 ou a ordem é outra. Lê os rótulos para escolher o "No"/"Não" pelo texto.
			int pick = -1;
			std::string labels;
			for (int i = 0; i < 6; ++i) {
				GFxValue t;
				std::string path = "_root.MessageMenu.ButtonContainer.Button" + std::to_string(i) + ".ButtonText.text";
				if (!view->GetVariable(&t, path.c_str()) || t.GetType() != GFxValue::kType_String) continue;
				std::string txt = t.GetString();
				labels += std::to_string(i) + "=" + txt + " ";
				if (txt == "No" || txt == "Não" || txt == "Nao") pick = i;
			}
			// Nota: com ClickCallback no "No" (e também no "Yes") o modo sobrevivência ligou do mesmo jeito; o ambiente de
			// teste desliga pelas globais ([dev] autostart_world). Aqui fica só fechar a caixa sem teclado.
			log::Info("[dev] caixa de mensagem: botões [{}] → {}", labels, pick);
			if (pick < 0) pick = 0;   // sem rótulos: o primeiro (em caixas de um botão, o "Ok")
			GFxValue arg;
			arg.SetNumber(pick);
			static const char* kPaths[] = {"_root.MessageMenu.ClickCallback", "_root.MessageMenu.onButtonPress", "_root.MessageMenu.ButtonPress"};
			for (const char* path : kPaths) {
				if (view->Invoke(path, nullptr, &arg, 1)) {
					log::Info("[dev] caixa de mensagem: {}({}) ({})", path, arg.GetNumber(), why);
					return;
				}
			}
			log::Info("[dev] caixa de mensagem: nenhum botão do Flash respondeu; fechando pelo UIManager");
		}
	}
	UIManager* ui = UIManager::GetSingleton();
	if (!ui) return;
	BSFixedString menu("MessageBoxMenu");
	CALL_MEMBER_FN(ui, AddMessage)(&menu, UIMessage::kMessage_Close, nullptr);
	log::Info("[dev] caixa de mensagem fechada ({})", why);
}

void Runtime::DevAutostart(int64_t now)
{
	if (config.devAutostart.empty()) return;
	// Depois do autostart, por 60 s no mundo: fecha a pergunta do modo sobrevivência (personagem novo).
	if (m_autostartDone) {
		if (!m_autostartWorldDone && game::InWorld() && !game::IsMenuOpen("Loading Menu")) {
			m_autostartWorldDone = true;
			std::string all = config.devAutostartWorld;
			size_t pos = 0;
			while (pos <= all.size() && !all.empty()) {
				size_t end = all.find(';', pos);
				std::string cmd = all.substr(pos, end == std::string::npos ? std::string::npos : end - pos);
				cmd.erase(0, cmd.find_first_not_of(' '));
				if (!cmd.empty()) {
					log::Info("[dev] autostart_world: {}", cmd);
					game::ExecuteConsole(cmd);
				}
				if (end == std::string::npos) break;
				pos = end + 1;
			}
		}
		if (m_autostartAt && now - m_autostartAt < 60000 && game::InWorld() && game::IsMenuOpen("MessageBoxMenu") &&
			now - m_lastBoxClose > 2000) {
			m_lastBoxClose = now;
			DevCloseMessageBox("mundo");
		}
		return;
	}
	if (!game::IsMenuOpen("Main Menu") || game::IsMenuOpen("Loading Menu")) {
		m_mainMenuSince = 0;
		return;
	}
	if (!m_mainMenuSince) m_mainMenuSince = now;
	if (game::IsMenuOpen("MessageBoxMenu")) {
		if (now - m_lastBoxClose > 2000) {
			m_lastBoxClose = now;
			DevCloseMessageBox("menu principal");
		}
		m_mainMenuSince = now;   // espera o prazo de novo, com o menu livre
		return;
	}
	if (now - m_mainMenuSince < config.devAutostartDelayMs) return;
	m_autostartAt = now;
	m_autostartDone = true;
	if (!game::ConsoleAvailable()) {
		log::Warn("[dev] autostart: console indisponível (assinatura)");
		return;
	}
	log::Info("[dev] autostart: {}", config.devAutostart);
	game::ExecuteConsole(config.devAutostart);
}

// ---- comandos -------------------------------------------------------------------------------------------------------

void Runtime::RegisterHandler(const char* op, Handler handler) { m_handlers[op] = std::move(handler); }

void Runtime::Dispatch(const json& command)
{
	uint64_t requestId = static_cast<uint64_t>(pj::I64(command, "requestId"));
	std::string op;
	for (auto it = command.begin(); it != command.end(); ++it) {
		if (it.key() != "requestId" && it.key() != "timeoutMs") {
			op = it.key();
			break;
		}
	}
	auto h = m_handlers.find(op);
	if (op.empty() || h == m_handlers.end()) {
		Fail(requestId, pj::Code::Unsupported, "operação não suportada pelo Skyrim: " + (op.empty() ? "(vazia)" : op));
		return;
	}
	// O co-op confere sozinho: o reset vale também carregando.
	if (!game::InWorld() && op != "coop") {
		Fail(requestId, pj::Code::Unavailable, "sem jogo carregado (menu principal ou carregando)");
		return;
	}
	try {
		h->second(requestId, command[op], command);
	} catch (const std::exception& e) {
		log::Error("comando {} falhou: {}", op, e.what());
		Fail(requestId, pj::Code::Error, std::string("erro interno: ") + e.what());
	}
}

void Runtime::Reply(uint64_t requestId, pj::Code code, const std::string& message, const json& data, const json* entity)
{
	json reply = {{"code", pj::CodeName(code)}, {"message", message}, {"data", data}};
	if (entity) reply["entity"] = *entity;
	shim.SendResult({{"requestId", std::to_string(requestId)}, {"code", pj::CodeName(code)}, {"message", message},
		{"reply", reply}});
}

void Runtime::ReplyPayload(uint64_t requestId, const char* key, const json& payload)
{
	shim.SendResult({{"requestId", std::to_string(requestId)}, {"code", pj::CodeName(pj::Code::Ok)}, {key, payload}});
}

void Runtime::Fail(uint64_t requestId, pj::Code code, const std::string& message, const json& data)
{
	Reply(requestId, code, message, data);
}

json Runtime::Ref(const std::string& id) const { return {{"game", kGameId}, {"session", shim.SessionId()}, {"id", id}}; }

void Runtime::Emit(const std::string& type, const std::string& sourceId, const std::string& targetId, const json& data,
	const char* payloadKey, const json* payload)
{
	json ev = {{"type", type}, {"session", shim.SessionId()}, {"timestampMs", std::to_string(EpochMs())}, {"data", data}};
	if (!sourceId.empty()) ev["source"] = Ref(sourceId);
	if (!targetId.empty()) ev["target"] = Ref(targetId);
	if (payloadKey && payload) ev[payloadKey] = *payload;
	shim.EmitEvent(ev);
}

}  // namespace mb
