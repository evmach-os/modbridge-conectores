#include "Game.h"

#include "Log.h"
#include "Signatures.h"
#include "Text.h"

#include <cstring>
#include <functional>

namespace mb::game {

const char* const kSkillNames[18] = {"one_handed", "two_handed", "archery", "block", "smithing", "heavy_armor",
	"light_armor", "pickpocket", "lockpicking", "sneak", "alchemy", "speech", "alteration", "conjuration",
	"destruction", "illusion", "restoration", "enchanting"};

namespace {

// Leitura protegida (SEH) de um ponteiro/valor num deslocamento que vem de engenharia reversa: se o deslocamento
// estiver errado numa versão nova, devolve falso em vez de derrubar o jogo.
bool SafeReadPtr(const void* base, size_t offset, void** out)
{
	__try {
		*out = *reinterpret_cast<void* const*>(reinterpret_cast<const uint8_t*>(base) + offset);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

bool SafeReadU8(const void* base, size_t offset, uint8_t* out)
{
	__try {
		*out = *(reinterpret_cast<const uint8_t*>(base) + offset);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

// Forma válida do tipo pedido num ponteiro de origem incerta.
TESForm* CheckedForm(void* p, uint8_t formType)
{
	if (!p || reinterpret_cast<uintptr_t>(p) < 0x10000) return nullptr;
	uint8_t type = 0;
	if (!SafeReadU8(p, offsetof(TESForm, formType), &type) || type != formType) return nullptr;
	return static_cast<TESForm*>(p);
}

std::mutex g_attachedMutex;
std::unordered_set<UInt32> g_attached;

}  // namespace

PlayerCharacter* Player() { return *g_thePlayer; }

UInt32 RefFormIdChecked(void* p)
{
	TESForm* f = CheckedForm(p, kFormType_Character);
	if (!f) f = CheckedForm(p, kFormType_Reference);
	return f ? f->formID : 0;
}

bool IsMenuOpen(const char* name)
{
	MenuManager* mm = MenuManager::GetSingleton();
	if (!mm) return false;
	BSFixedString s(name);
	bool open = mm->IsMenuOpen(&s);
	s.Release();
	return open;
}

bool InWorld()
{
	PlayerCharacter* p = Player();
	return p && p->parentCell && !IsMenuOpen("Main Menu") && !IsMenuOpen("Loading Menu");
}

// ---- ids ----------------------------------------------------------------------------------------------------------

std::string RefId(UInt32 formId)
{
	char buf[16];
	std::snprintf(buf, sizeof(buf), "0x%08X", formId);
	return buf;
}

std::string RefId(TESObjectREFR* ref) { return ref ? RefId(ref->formID) : std::string(); }

std::optional<UInt32> ParseHex(const std::string& text)
{
	std::string t = text;
	if (t.empty()) return std::nullopt;
	if (t[0] == '#') t = t.substr(1);
	if (t.size() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X')) t = t.substr(2);
	if (t.empty() || t.size() > 8) return std::nullopt;
	for (char c : t) {
		if (!std::isxdigit(static_cast<unsigned char>(c))) return std::nullopt;
	}
	return static_cast<UInt32>(std::strtoul(t.c_str(), nullptr, 16));
}

TESObjectREFR* RefById(const std::string& id)
{
	if (id.empty()) return Player();
	auto fid = ParseHex(id);
	if (!fid) return nullptr;
	TESForm* form = LookupFormByID(*fid);
	if (!form) return nullptr;
	return DYNAMIC_CAST(form, TESForm, TESObjectREFR);
}

Actor* ActorById(const std::string& id)
{
	TESObjectREFR* ref = RefById(id);
	return ref ? DYNAMIC_CAST(ref, TESObjectREFR, Actor) : nullptr;
}

std::string FormKey(TESForm* form)
{
	if (!form) return {};
	UInt32 id = form->formID;
	UInt32 hi = id >> 24;
	char buf[300];
	DataHandler* dh = DataHandler::GetSingleton();
	if (hi == 0xFF || !dh) {
		std::snprintf(buf, sizeof(buf), "0x%08X", id);
		return buf;
	}
	if (hi == 0xFE) {
		UInt32 light = (id >> 12) & 0xFFF;
		auto& mods = dh->modList.loadedCCMods;
		for (UInt32 i = 0; i < mods.count; ++i) {
			ModInfo* m = mods.entries[i];
			if (m && m->lightIndex == light) {
				std::snprintf(buf, sizeof(buf), "%s|0x%03X", m->name, id & 0xFFF);
				return text::Utf8(buf);
			}
		}
	} else {
		auto& mods = dh->modList.loadedMods;
		for (UInt32 i = 0; i < mods.count; ++i) {
			ModInfo* m = mods.entries[i];
			if (m && m->modIndex == hi) {
				std::snprintf(buf, sizeof(buf), "%s|0x%06X", m->name, id & 0xFFFFFF);
				return text::Utf8(buf);
			}
		}
	}
	std::snprintf(buf, sizeof(buf), "0x%08X", id);
	return buf;
}

// Objetos do usuário: MISC do ModBridge.esp com o modelo em modbridge\\objeto\\<nome>\\ (tools/mb-avatar). O título que o
// jogador vê é livre; o nome dos scripts é o da pasta.
static void EachUserObject(const std::function<bool(const std::string&, TESForm*)>& visit)
{
	DataHandler* dh = DataHandler::GetSingleton();
	const ModInfo* mod = dh ? dh->LookupModByName("ModBridge.esp") : nullptr;
	if (!mod) return;
	constexpr std::string_view kFolder = "modbridge\\objeto\\";
	for (UInt32 i = 0; i < dh->miscObjects.count; ++i) {
		TESObjectMISC* misc = nullptr;
		dh->miscObjects.GetNthItem(i, misc);
		if (!misc || !mod->IsFormInMod(misc->formID)) continue;
		const char* raw = misc->texSwap.GetModelName();
		std::string model = raw ? raw : "";
		for (char& c : model) c = c == '/' ? '\\' : char(std::tolower(static_cast<unsigned char>(c)));
		size_t at = model.find(kFolder);
		if (at == std::string::npos) continue;
		std::string name = model.substr(at + kFolder.size());
		name = name.substr(0, name.find('\\'));
		if (!name.empty() && !visit(name, misc)) return;
	}
}

std::vector<std::string> UserObjects()
{
	std::vector<std::string> names;
	EachUserObject([&](const std::string& name, TESForm*) { names.push_back(name); return true; });
	return names;
}

TESForm* FormByKey(const std::string& key)
{
	if (key.empty()) return nullptr;
	if (key.rfind("objeto:", 0) == 0) {
		TESForm* found = nullptr;
		EachUserObject([&](const std::string& name, TESForm* form) {
			if (name == std::string_view(key).substr(7)) found = form;
			return !found;
		});
		return found;
	}
	size_t bar = key.find('|');
	if (bar != std::string::npos) {
		std::string modName = key.substr(0, bar);
		auto local = ParseHex(key.substr(bar + 1));
		DataHandler* dh = DataHandler::GetSingleton();
		if (!local || !dh) return nullptr;
		const ModInfo* mod = dh->LookupModByName(modName.c_str());
		// Nome de arquivo fora do UTF-8: a chave saiu convertida (FormKey), então compara convertido.
		for (UInt32 i = 0; !mod && i < dh->modList.loadedMods.count; ++i) {
			ModInfo* m = dh->modList.loadedMods.entries[i];
			if (m && text::Utf8(m->name) == modName) mod = m;
		}
		if (!mod || !mod->IsActive()) {
			// ESL: LookupModByName também acha os leves (loadedCCMods) na lista geral de arquivos.
			if (!mod) return nullptr;
		}
		return LookupFormByID(mod->GetFormID(*local));
	}
	if (auto fid = ParseHex(key)) {
		if (TESForm* f = LookupFormByID(*fid)) return f;
	}
	return LookupFormByEditorID(key.c_str());
}

// ---- nomes ----------------------------------------------------------------------------------------------------------

std::string FormName(TESForm* form)
{
	if (!form) return {};
	TESFullName* full = DYNAMIC_CAST(form, TESForm, TESFullName);
	if (full && full->name.data) return text::Utf8(full->name.data);
	return {};
}

std::string RefName(TESObjectREFR* ref)
{
	if (!ref) return {};
	const char* n = CALL_MEMBER_FN(ref, GetReferenceName)();
	if (n && *n) return text::Utf8(n);
	return FormName(ref->baseForm);
}

std::string RaceName(Actor* actor)
{
	if (!actor || !actor->race) return {};
	return FormName(actor->race);
}

// ---- posição ------------------------------------------------------------------------------------------------------

Pos PosM(TESObjectREFR* ref)
{
	if (!ref) return {};
	return {ref->pos.x / kUnitsPerMeter, ref->pos.y / kUnitsPerMeter, ref->pos.z / kUnitsPerMeter};
}

double YawDeg(TESObjectREFR* ref)
{
	double d = RadToDeg(ref->rot.z);
	d = std::fmod(d, 360.0);
	if (d < 0) d += 360.0;
	return d;
}

double PitchDeg(TESObjectREFR* ref) { return RadToDeg(ref->rot.x); }

double DistanceM(const Pos& a, const Pos& b)
{
	double dx = a.x - b.x, dy = a.y - b.y, dz = a.z - b.z;
	return std::sqrt(dx * dx + dy * dy + dz * dz);
}

double DistanceM(TESObjectREFR* a, TESObjectREFR* b) { return DistanceM(PosM(a), PosM(b)); }

// ---- mundo --------------------------------------------------------------------------------------------------------

TESWorldSpace* Worldspace(TESObjectREFR* ref)
{
	if (!ref || !ref->parentCell) return nullptr;
	return CALL_MEMBER_FN(ref, GetWorldspace)();
}

bool IsInterior(TESObjectCELL* cell) { return cell && (cell->unk040 & 1) != 0; }

std::string CellName(TESObjectCELL* cell)
{
	if (!cell) return {};
	if (cell->fullName.name.data && *cell->fullName.name.data) return text::Utf8(cell->fullName.name.data);
	return FormKey(cell);
}

std::string WorldName(TESObjectREFR* ref)
{
	if (!ref || !ref->parentCell) return {};
	if (!IsInterior(ref->parentCell)) {
		if (TESWorldSpace* ws = Worldspace(ref)) {
			const char* edid = ws->editorId.Get();
			if (edid && *edid) return text::Utf8(edid);
			std::string n = FormName(ws);
			return n.empty() ? FormKey(ws) : n;
		}
	}
	return CellName(ref->parentCell);
}

// ---- atores -------------------------------------------------------------------------------------------------------

float AvCurrent(Actor* a, UInt32 av) { return a ? a->actorValueOwner.GetCurrent(av) : 0.0f; }
float AvMax(Actor* a, UInt32 av) { return a ? a->actorValueOwner.GetMaximum(av) : 0.0f; }
bool IsDead(Actor* a) { return !a || a->IsDead(1); }
bool IsSneaking(Actor* a) { return a && (a->actorState.flags04 & ActorState::kState_Sneaking) != 0; }
bool IsWeaponDrawn(Actor* a) { return a && a->actorState.IsWeaponDrawn(); }
bool IsTeammate(Actor* a) { return a && (a->flags1 & Actor::kFlags_IsPlayerTeammate) != 0; }
bool IsHostileToPlayer(Actor* a)
{
	PlayerCharacter* p = Player();
	return a && p && a != p && CALL_MEMBER_FN(a, IsHostileToActor)(p);
}
bool InCombat(Actor* a) { return a && a->IsInCombat(); }
UInt16 Level(Actor* a) { return a ? CALL_MEMBER_FN(a, GetLevel)() : 0; }

TESForm* BaseOf(TESObjectREFR* ref)
{
	if (!ref || !ref->baseForm) return nullptr;
	TESForm* base = ref->baseForm;
	for (int i = 0; i < 8 && base && (base->formID >> 24) == 0xFF && base->formType == kFormType_NPC; ++i) {
		TESNPC* next = static_cast<TESNPC*>(base)->nextTemplate;
		if (!next) break;
		base = next;
	}
	return base;
}

TESForm* CurrentPackage(Actor* a)
{
	// ActorProcessManager::unk18 (MiddleProcess::Data58 do SKSE) → TESPackage* em +0x08 → +0x20.
	// Conferido pelo tipo da forma (kFormType_Package) antes de usar.
	if (!a || !a->processManager) return nullptr;
	void* p = nullptr;
	if (!SafeReadPtr(a->processManager, offsetof(ActorProcessManager, unk18) + offsetof(MiddleProcess::Data58, package), &p))
		return nullptr;
	return CheckedForm(p, kFormType_Package);
}

void NoteAttached(UInt32 formId, bool attached)
{
	std::lock_guard lock(g_attachedMutex);
	if (attached) g_attached.insert(formId);
	else g_attached.erase(formId);
}

void ClearAttached()
{
	std::lock_guard lock(g_attachedMutex);
	g_attached.clear();
}

namespace {
void AddIfActor(TESObjectREFR* ref, std::vector<Actor*>& out, std::unordered_set<UInt32>& seen, PlayerCharacter* player)
{
	if (!ref || ref == player || !ref->parentCell) return;
	if (ref->formType != kFormType_Character) return;
	if (!seen.insert(ref->formID).second) return;
	Actor* a = DYNAMIC_CAST(ref, TESObjectREFR, Actor);
	if (a) out.push_back(a);
}

// ProcessLists (assinatura): highActorHandles em +0x30 (BSTArray<ActorHandle>).
bool FromProcessLists(std::vector<Actor*>& out, std::unordered_set<UInt32>& seen, PlayerCharacter* player)
{
	if (!sig::Has(sig::Id::ProcessListsPtr)) return false;
	auto pl = *reinterpret_cast<uint8_t**>(sig::Get(sig::Id::ProcessListsPtr));
	if (!pl) return false;
	auto arr = reinterpret_cast<tArray<UInt32>*>(pl + 0x30);
	for (UInt32 i = 0; i < arr->count && i < 4096; ++i) {
		UInt32 handle = arr->entries[i];
		NiPointer<TESObjectREFR> ref;
		if (LookupREFRByHandle(handle, ref) && ref) AddIfActor(ref, out, seen, player);
	}
	return true;
}

void FromCell(TESObjectCELL* cell, std::vector<Actor*>& out, std::unordered_set<UInt32>& seen, PlayerCharacter* player)
{
	if (!cell) return;
	auto& rd = cell->refData;
	if (!rd.refArray || rd.maxSize > 0x100000) return;
	for (UInt32 i = 0; i < rd.maxSize; ++i) {
		auto& e = rd.refArray[i];
		if (e.unk08 && e.ref) AddIfActor(e.ref, out, seen, player);
	}
}
}  // namespace

std::vector<Actor*> LoadedActors()
{
	std::vector<Actor*> out;
	std::unordered_set<UInt32> seen;
	PlayerCharacter* player = Player();
	if (!player) return out;
	if (FromProcessLists(out, seen, player)) return out;
	// Sem ProcessLists: célula do jogador + referências que entraram nas células carregadas (eventos).
	FromCell(player->parentCell, out, seen, player);
	std::vector<UInt32> ids;
	{
		std::lock_guard lock(g_attachedMutex);
		ids.assign(g_attached.begin(), g_attached.end());
	}
	for (UInt32 id : ids) {
		TESForm* f = LookupFormByID(id);
		TESObjectREFR* ref = f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
		AddIfActor(ref, out, seen, player);
	}
	return out;
}

// ---- globais ------------------------------------------------------------------------------------------------------

float GlobalValue(UInt32 formId, float fallback)
{
	TESForm* f = LookupFormByID(formId);
	if (!f || f->formType != kFormType_Global) return fallback;
	float v;
	std::memcpy(&v, &static_cast<TESGlobal*>(f)->unk34, sizeof(v));
	return v;
}

bool SetGlobalValue(UInt32 formId, float value)
{
	TESForm* f = LookupFormByID(formId);
	if (!f || f->formType != kFormType_Global) return false;
	std::memcpy(&static_cast<TESGlobal*>(f)->unk34, &value, sizeof(value));
	return true;
}

// ---- HUD ------------------------------------------------------------------------------------------------------------

namespace {
void HudMessage(UInt32 type, const std::string& text)
{
	UIStringHolder* h = UIStringHolder::GetSingleton();
	UIManager* ui = UIManager::GetSingleton();
	if (!h || !ui) return;
	auto data = static_cast<HUDData*>(CreateUIMessageData(&h->hudData));
	if (!data) return;
	data->type = type;
	CALL_MEMBER_FN(&data->text, Set)(text.c_str(), 0);
	CALL_MEMBER_FN(ui, AddMessage)(&h->hudMenu, UIMessage::kMessage_Refresh, data);
}
}  // namespace

void Notify(const std::string& text)
{
	if (sig::Has(sig::Id::DebugNotification)) {
		using Fn = void (*)(const char*, const char*, bool);
		sig::As<Fn>(sig::Id::DebugNotification)(text.c_str(), nullptr, true);
		return;
	}
	HudMessage(HUDData::kType_ShowMessage, text);
}

void ShowSubtitle(const std::string& text) { HudMessage(HUDData::kType_ShowSubtitle, text); }

namespace {
// SubtitleManager: BSTArray<SubtitleInfo> em +0x08 (dados +0x08, tamanho +0x18). SubtitleInfo (0x20): falante
// (ObjectRefHandle) +0x00, texto (BSString, char* primeiro) +0x08.
struct RawSub {
	UInt32 handle;
	char text[512];
};

// Copia até 16 legendas (sem objetos C++ dentro do __try).
void CopyRaw(const void* src, void* dst, size_t n)
{
	__try {
		std::memcpy(dst, src, n);
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
}

int ReadSubtitles(uint8_t* mgr, RawSub* out, int max)
{
	__try {
		auto data = *reinterpret_cast<uint8_t**>(mgr + 0x08);
		UInt32 size = *reinterpret_cast<UInt32*>(mgr + 0x18);
		if (!data || size > 64) return 0;
		int n = 0;
		for (UInt32 i = 0; i < size && n < max; ++i, ++n) {
			uint8_t* info = data + i * 0x20;
			const char* text = *reinterpret_cast<const char**>(info + 0x08);
			out[n].handle = *reinterpret_cast<UInt32*>(info);
			out[n].text[0] = 0;
			if (text) strncpy_s(out[n].text, text, _TRUNCATE);
		}
		return n;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return 0;
	}
}
}  // namespace

// Legenda em exibição no HUD (campo de texto do hudmenu.swf). Não diz quem fala: Events.cpp só usa quando o
// SubtitleManager não acha a legenda do falante e o texto mudou desde a última fala emitida.
std::string HudSubtitle()
{
	MenuManager* mm = MenuManager::GetSingleton();
	if (!mm) return {};
	BSFixedString hud("HUD Menu");
	GFxMovieView* view = mm->GetMovieView(&hud);
	if (!view) return {};
	static const char* kPaths[] = {"_root.HUDMovieBaseInstance.SubtitleText.text",
		"_root.HUDMovieBaseInstance.SubtitleTextHolder.textField.text"};
	for (const char* path : kPaths) {
		GFxValue v;
		if (view->GetVariable(&v, path) && v.GetType() == GFxValue::kType_String && v.GetString()) {
			std::string text = v.GetString();
			if (!text.empty()) return mb::text::Utf8(text);
		}
	}
	return {};
}

std::string SubtitleFor(UInt32 speakerFormId)
{
	if (!sig::Has(sig::Id::SubtitleManagerPtr)) return {};
	auto mgr = *reinterpret_cast<uint8_t**>(sig::Get(sig::Id::SubtitleManagerPtr));
	if (!mgr) return {};
	static RawSub subs[16];
	int n = ReadSubtitles(mgr, subs, 16);
	static int64_t lastDump = 0;
	if (NowMs() - lastDump > 2000 && mgr) {
		// Diagnóstico (debug): cabeçalho do SubtitleManager, para conferir o layout em jogo.
		lastDump = NowMs();
		uint64_t q[6] = {};
		CopyRaw(mgr, q, sizeof(q));
		log::Debug("legendas: mgr {} n={} [{:X} {:X} {:X} {:X} {:X} {:X}]", static_cast<void*>(mgr), n, q[0], q[1], q[2], q[3], q[4], q[5]);
	}
	static int64_t lastLog = 0;
	if (n > 0 && NowMs() - lastLog > 1000) {
		lastLog = NowMs();
		log::Debug("legendas: {} (1ª: handle {:08X} \"{}\")", n, subs[0].handle, subs[0].text);
	}
	for (int i = 0; i < n; ++i) {
		UInt32 h = subs[i].handle;
		NiPointer<TESObjectREFR> ref;
		if (LookupREFRByHandle(h, ref) && ref && ref->formID == speakerFormId) return text::Utf8(subs[i].text);
	}
	return {};
}

// ---- console --------------------------------------------------------------------------------------------------------

namespace {
// Script (forma SCPT): o texto do comando fica em Script::text (char*, alocado no heap do jogo).
// Deslocamento levantado por engenharia reversa (ver Signatures.cpp / plugin/README.md).
constexpr size_t kScriptTextOffset = 0x38;

struct ScriptCompilerStub {
	uint8_t pad[0x10]{};  // ScriptCompiler é vazio no jogo; folga de sobra
};

bool CallCompileAndRun(void* fn, Script* script, TESObjectREFR* ref)
{
	using Fn = void (*)(Script*, void*, int, TESObjectREFR*);
	ScriptCompilerStub compiler;
	__try {
		reinterpret_cast<Fn>(fn)(script, &compiler, 1 /* kSystemWindowCompiler */, ref);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}
}  // namespace

bool ConsoleAvailable() { return sig::Has(sig::Id::ScriptCompileAndRun); }

bool ExecuteConsole(const std::string& command, TESObjectREFR* ref)
{
	if (!ConsoleAvailable()) return false;
	IFormFactory* factory = IFormFactory::GetFactoryForType(kFormType_Script);
	if (!factory) return false;
	auto script = static_cast<Script*>(factory->Create());
	if (!script) return false;
	// Texto em Script+0x38 (char* no heap do jogo; o destrutor o libera). Script::SetText copia para o heap do jogo.
	if (sig::Has(sig::Id::ScriptSetText)) {
		using SetText = void (*)(Script*, const char*);
		sig::As<SetText>(sig::Id::ScriptSetText)(script, command.c_str());
	} else {
		char* text = static_cast<char*>(Heap_Allocate(command.size() + 1));
		std::memcpy(text, command.c_str(), command.size() + 1);
		*reinterpret_cast<char**>(reinterpret_cast<uint8_t*>(script) + kScriptTextOffset) = text;
	}
	bool ok = CallCompileAndRun(reinterpret_cast<void*>(sig::Get(sig::Id::ScriptCompileAndRun)), script, ref);
	// Destrutor virtual com liberação (scalar deleting destructor, índice 0).
	using Dtor = void (*)(Script*, unsigned);
	(*reinterpret_cast<Dtor**>(script))[0](script, 1);
	if (!ok) log::Error("console: exceção ao executar '{}'", command);
	return ok;
}

// ---- clima ----------------------------------------------------------------------------------------------------------

namespace {
// Sky (assinatura): currentWeather em +0x48 (o Weather.GetCurrentWeather do Papyrus lê daí). Conferido pelo tipo.
constexpr size_t kSkyCurrentWeather = 0x48;

uint8_t* SkyPtr()
{
	if (!sig::Has(sig::Id::SkyPtr)) return nullptr;
	return *reinterpret_cast<uint8_t**>(sig::Get(sig::Id::SkyPtr));
}
}  // namespace

TESForm* CurrentWeather()
{
	uint8_t* sky = SkyPtr();
	if (!sky) return nullptr;
	void* p = nullptr;
	if (!SafeReadPtr(sky, kSkyCurrentWeather, &p)) return nullptr;
	return CheckedForm(p, kFormType_Weather);
}

bool ForceWeather(TESForm* weather)
{
	if (!weather || weather->formType != kFormType_Weather) return false;
	uint8_t* sky = SkyPtr();
	if (sky && sig::Has(sig::Id::SkyForceWeather)) {
		using Fn = void (*)(void*, TESForm*, bool);
		sig::As<Fn>(sig::Id::SkyForceWeather)(sky, weather, true);
		return true;
	}
	if (ConsoleAvailable()) {
		char cmd[32];
		std::snprintf(cmd, sizeof(cmd), "fw %08X", weather->formID);
		return ExecuteConsole(cmd);
	}
	return false;
}

// ---- grafo de animação ------------------------------------------------------------------------------------------------
// IAnimationGraphManagerHolder (TESObjectREFR + 0x38). Índices da vtable (SE/AE): 1 NotifyAnimationGraph,
// 14/15/16 SetGraphVariableBool/Int/Float, 17/18/19 GetGraphVariableFloat/Int/Bool.

namespace {
void** HolderVtbl(TESObjectREFR* ref) { return *reinterpret_cast<void***>(&ref->animGraphHolder); }
}  // namespace

bool SendAnimationEvent(TESObjectREFR* ref, const char* eventName)
{
	if (!ref) return false;
	using Fn = bool (*)(IAnimationGraphManagerHolder*, const BSFixedString&);
	BSFixedString name(eventName);
	bool ok = reinterpret_cast<Fn>(HolderVtbl(ref)[1])(&ref->animGraphHolder, name);
	name.Release();
	return ok;
}

template <class T, int Index>
static std::optional<T> GetGraph(TESObjectREFR* ref, const char* var)
{
	if (!ref) return std::nullopt;
	using Fn = bool (*)(IAnimationGraphManagerHolder*, const BSFixedString&, T&);
	BSFixedString name(var);
	T value{};
	bool ok = reinterpret_cast<Fn>(HolderVtbl(ref)[Index])(&ref->animGraphHolder, name, value);
	name.Release();
	if (!ok) return std::nullopt;
	return value;
}

template <class T, int Index>
static bool SetGraph(TESObjectREFR* ref, const char* var, T value)
{
	if (!ref) return false;
	using Fn = bool (*)(IAnimationGraphManagerHolder*, const BSFixedString&, T);
	BSFixedString name(var);
	bool ok = reinterpret_cast<Fn>(HolderVtbl(ref)[Index])(&ref->animGraphHolder, name, value);
	name.Release();
	return ok;
}

std::optional<float> GraphFloat(TESObjectREFR* ref, const char* name) { return GetGraph<float, 17>(ref, name); }
std::optional<int> GraphInt(TESObjectREFR* ref, const char* name) { return GetGraph<int, 18>(ref, name); }
std::optional<bool> GraphBool(TESObjectREFR* ref, const char* name) { return GetGraph<bool, 19>(ref, name); }
bool SetGraphFloat(TESObjectREFR* ref, const char* name, float v) { return SetGraph<float, 16>(ref, name, v); }
bool SetGraphInt(TESObjectREFR* ref, const char* name, int v) { return SetGraph<int, 15>(ref, name, v); }
bool SetGraphBool(TESObjectREFR* ref, const char* name, bool v) { return SetGraph<bool, 14>(ref, name, v); }

// ---- grid de células exteriores (TES::gridCells pelo RTTI) -------------------------------------------------------

namespace {
// RVAs dos TypeDescriptor (os mesmos do GameRTTI.inl do SKSE 2.3.1, que o DYNAMIC_CAST já usa).
constexpr uint32_t kRttiTES = 0x020DF368;
constexpr uint32_t kRttiGridCellArray = 0x020E15A8;

struct Sect {
	uintptr_t start = 0, end = 0;
};

void Sections(Sect& rdata, Sect& data)
{
	auto base = reinterpret_cast<uint8_t*>(GetModuleHandleW(nullptr));
	auto dos = reinterpret_cast<IMAGE_DOS_HEADER*>(base);
	auto nt = reinterpret_cast<IMAGE_NT_HEADERS64*>(base + dos->e_lfanew);
	auto sec = IMAGE_FIRST_SECTION(nt);
	for (unsigned i = 0; i < nt->FileHeader.NumberOfSections; ++i, ++sec) {
		Sect s{reinterpret_cast<uintptr_t>(base) + sec->VirtualAddress,
			reinterpret_cast<uintptr_t>(base) + sec->VirtualAddress + sec->Misc.VirtualSize};
		if (std::memcmp(sec->Name, ".rdata", 6) == 0) rdata = s;
		else if (std::memcmp(sec->Name, ".data", 5) == 0 && sec->Name[5] == 0) data = s;
	}
}

// vtable primária de uma classe: o CompleteObjectLocator (assinatura 1, offset 0) que aponta para o TypeDescriptor e
// para si mesmo; a vtable fica logo depois do ponteiro para ele no .rdata.
uintptr_t VtableOf(uint32_t tdRva, const Sect& rdata)
{
	const uintptr_t base = reinterpret_cast<uintptr_t>(GetModuleHandleW(nullptr));
	uintptr_t col = 0;
	for (uintptr_t a = rdata.start; a + 24 <= rdata.end; a += 4) {
		auto u = reinterpret_cast<const uint32_t*>(a);
		if (u[0] == 1 && u[1] == 0 && u[3] == tdRva && u[5] == uint32_t(a - base)) {
			col = a;
			break;
		}
	}
	if (!col) return 0;
	for (uintptr_t a = rdata.start; a + 16 <= rdata.end; a += 8) {
		if (*reinterpret_cast<const uintptr_t*>(a) == col) return a + 8;
	}
	return 0;
}

// Leitura de 8 bytes só em memória comprometida e legível (sem PAGE_GUARD: um __try pegaria a guarda e a pilha de
// outra thread perderia a dela).
bool Readable(uintptr_t p)
{
	static uintptr_t lo = 0, hi = 0;
	static bool okRegion = false;
	if (p >= lo && p + 8 <= hi) return okRegion;
	MEMORY_BASIC_INFORMATION mbi{};
	if (!VirtualQuery(reinterpret_cast<void*>(p), &mbi, sizeof(mbi))) return false;
	lo = reinterpret_cast<uintptr_t>(mbi.BaseAddress);
	hi = lo + mbi.RegionSize;
	const DWORD readable = PAGE_READONLY | PAGE_READWRITE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_WRITECOPY;
	okRegion = mbi.State == MEM_COMMIT && (mbi.Protect & readable) && !(mbi.Protect & (PAGE_GUARD | PAGE_NOACCESS));
	return okRegion && p + 8 <= hi;
}

uintptr_t ReadQ(uintptr_t p) { return Readable(p) ? *reinterpret_cast<const uintptr_t*>(p) : 0; }

struct Grid {
	bool tried = false;
	uintptr_t* tesGlobal = nullptr;   // TES** no .data
	uintptr_t gridVtbl = 0;
	size_t gridOffset = 0;            // GridCellArray* dentro do TES (CommonLib: 0x78; achado pela vtable)
};
Grid g_grid;

void FindGrid()
{
	g_grid.tried = true;
	const int64_t t0 = NowMs();
	struct Took {
		int64_t t0;
		~Took() { log::Debug("grid de células: busca em {} ms", NowMs() - t0); }
	} took{t0};
	Sect rdata, data;
	Sections(rdata, data);
	if (!rdata.start || !data.start) return;
	uintptr_t tesVtbl = VtableOf(kRttiTES, rdata);
	g_grid.gridVtbl = VtableOf(kRttiGridCellArray, rdata);
	if (!tesVtbl || !g_grid.gridVtbl) {
		log::Warn("grid de células: vtable não achada (TES {:X}, GridCellArray {:X})", tesVtbl, g_grid.gridVtbl);
		return;
	}
	const uintptr_t modLo = reinterpret_cast<uintptr_t>(GetModuleHandleW(nullptr));
	const uintptr_t modHi = data.end;
	for (uintptr_t a = data.start; a + 8 <= data.end; a += 8) {
		uintptr_t v = *reinterpret_cast<const uintptr_t*>(a);
		if (v < 0x10000 || (v & 7) || (v >= modLo && v < modHi) || v > 0x00007FFFFFFFFFFFull) continue;
		if (ReadQ(v) != tesVtbl) continue;
		for (size_t off = 8; off < 0x200; off += 8) {
			uintptr_t g = ReadQ(v + off);
			if (g && !(g & 7) && ReadQ(g) == g_grid.gridVtbl) {
				g_grid.tesGlobal = reinterpret_cast<uintptr_t*>(a);
				g_grid.gridOffset = off;
				log::Info("grid de células: TES em {:X} (global {:X}), gridCells em +0x{:X}", v, a - modLo, off);
				return;
			}
		}
	}
	log::Warn("grid de células: TES não achado no .data");
}
}  // namespace

std::vector<TESObjectCELL*> LoadedExteriorCells(bool* ok)
{
	std::vector<TESObjectCELL*> out;
	if (ok) *ok = false;
	if (!g_grid.tried) FindGrid();
	static bool warned = false;
	auto fail = [&](const char* why) {
		if (!warned) log::Warn("grid de células indisponível ({}): get_objects no exterior usa só as células dos atores", why);
		warned = true;
		out.clear();
		return out;
	};
	if (!g_grid.tesGlobal) return fail("não achado");
	uintptr_t tes = ReadQ(reinterpret_cast<uintptr_t>(g_grid.tesGlobal));
	uintptr_t grid = tes ? ReadQ(tes + g_grid.gridOffset) : 0;
	if (!grid || ReadQ(grid) != g_grid.gridVtbl) return fail("ponteiro mudou");
	// GridArray: vtable 00, centro x/y 08/0C, lado 10 (uGridsToLoad); GridCellArray: células 18 (lado² ponteiros).
	uint32_t side = static_cast<uint32_t>(ReadQ(grid + 0x10) & 0xFFFFFFFF);
	uintptr_t cells = ReadQ(grid + 0x18);
	if (side == 0 || side > 15 || !cells) return fail("lado ou lista inválidos");
	for (uint32_t i = 0; i < side * side; ++i) {
		if (!Readable(cells + i * 8)) return fail("lista ilegível");
		auto c = reinterpret_cast<TESObjectCELL*>(*reinterpret_cast<const uintptr_t*>(cells + i * 8));
		if (!c) continue;
		if (!Readable(reinterpret_cast<uintptr_t>(c)) || !Readable(reinterpret_cast<uintptr_t>(c) + 0x18) || c->formType != kFormType_Cell || LookupFormByID(c->formID) != c || IsInterior(c)) {
			return fail("célula não confere");
		}
		out.push_back(c);
	}
	if (ok) *ok = true;
	return out;
}

}  // namespace mb::game
