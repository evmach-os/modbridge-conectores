#include "Voice.h"

#include "Game.h"
#include "Log.h"
#include "Proto.h"
#include "Runtime.h"
#include "Signatures.h"

#include "skse64/GameBSExtraData.h"
#include "skse64/GameCamera.h"
#include "skse64/NiNodes.h"
#include "skse64/NiObjects.h"

#include <mmreg.h>
#include <x3daudio.h>
#include <xaudio2.h>
#include <xaudio2fx.h>

#include <algorithm>
#include <memory>
#include <thread>

namespace mb::voice {

namespace {

using pj::Code;

constexpr int kRate = 24000;               // taxa em que tudo toca (as menores são convertidas)
constexpr UINT32 kBusRate = 48000;         // filtros e eco
constexpr size_t kMaxPieceBytes = 12004;
constexpr double kMaxSeconds = 60.0;
constexpr double kMaxLeadS = 3.0;
constexpr double kDefaultRangeM = 24.0;
constexpr double kMaxRangeM = 32.0;
constexpr double kNearM = 2.0;             // volume cheio até aqui
constexpr int kStartSamples = kRate / 5;   // junta 0,2 s antes de tocar (e de novo se faltar som)
constexpr int kMouthStep = kRate / 25;     // um byte de boca a cada 40 ms
constexpr UINT32 kMaxQueued = 16;          // pedaços entregues ao XAudio2 de cada vez
constexpr int64_t kAbandonedMs = 5000;

// ---- saída de som -----------------------------------------------------------------------------------------------------

struct Output {
	IXAudio2* engine = nullptr;
	IXAudio2MasteringVoice* master = nullptr;
	IXAudio2SubmixVoice* reverb = nullptr;
	IXAudio2SubmixVoice* bus = nullptr;
	IXAudio2SourceVoice* source[2] = {};   // duas, trocadas a cada fala: o corte de uma não encosta na outra
	UINT32 channels = 0;
	X3DAUDIO_HANDLE x3d = {};
	bool spatial = false;
	bool hasReverb = false;
};

enum State { kIdle, kOpening, kReady, kFailed };
std::atomic<int> g_state{kIdle};
std::atomic<bool> g_failedOnce{false};   // já falhou: só volta ao Hello depois de abrir de verdade
std::atomic<bool> g_lost{false};   // o XAudio2 avisou erro crítico (dispositivo perdido)
Output* g_opened = nullptr;        // entregue pela linha que abre; publicado por g_state
Output* g_out = nullptr;           // só a linha principal
int64_t g_retryAt = 0;

class EngineCallback : public IXAudio2EngineCallback {
public:
	void STDMETHODCALLTYPE OnProcessingPassStart() override {}
	void STDMETHODCALLTYPE OnProcessingPassEnd() override {}
	void STDMETHODCALLTYPE OnCriticalError(HRESULT) override { g_lost = true; }
} g_callback;

void Close(Output* o)
{
	if (!o) return;
	for (auto*& s : o->source) {
		if (s) s->DestroyVoice();
	}
	if (o->bus) o->bus->DestroyVoice();
	if (o->reverb) o->reverb->DestroyVoice();
	if (o->master) o->master->DestroyVoice();
	if (o->engine) o->engine->Release();
	delete o;
}

HRESULT Open(Output& o)
{
	// A DLL é do Windows 10 em diante; entra só aqui (delay load), para o plugin carregar mesmo sem ela.
	if (!LoadLibraryExW(L"xaudio2_9.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)) return HRESULT_FROM_WIN32(GetLastError());
	HRESULT hr = XAudio2Create(&o.engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
	if (FAILED(hr)) return hr;
	o.engine->RegisterForCallbacks(&g_callback);
	hr = o.engine->CreateMasteringVoice(&o.master, XAUDIO2_DEFAULT_CHANNELS, XAUDIO2_DEFAULT_SAMPLERATE, 0, nullptr, nullptr,
		AudioCategory_GameEffects);
	if (FAILED(hr)) return hr;
	XAUDIO2_VOICE_DETAILS details = {};
	o.master->GetVoiceDetails(&details);
	o.channels = details.InputChannels;
	DWORD mask = 0;
	if (SUCCEEDED(o.master->GetChannelMask(&mask)) && mask) {
		o.spatial = SUCCEEDED(X3DAudioInitialize(mask, X3DAUDIO_SPEED_OF_SOUND, o.x3d));
	}

	// Eco (opcional): mono entra, estéreo sai.
	IUnknown* fx = nullptr;
	if (SUCCEEDED(XAudio2CreateReverb(&fx, 0))) {
		XAUDIO2_EFFECT_DESCRIPTOR d = {fx, TRUE, 2};
		XAUDIO2_EFFECT_CHAIN chain = {1, &d};
		o.hasReverb = SUCCEEDED(o.engine->CreateSubmixVoice(&o.reverb, 1, kBusRate, 0, 1, nullptr, &chain));
		if (!o.hasReverb) o.reverb = nullptr;
		fx->Release();
	}

	// Fala → barramento (filtro da distância) → saída e eco. O filtro da parede fica na própria fala.
	XAUDIO2_SEND_DESCRIPTOR out[2] = {{0, o.master}, {0, o.reverb}};
	XAUDIO2_VOICE_SENDS sends = {o.hasReverb ? 2u : 1u, out};
	hr = o.engine->CreateSubmixVoice(&o.bus, 1, kBusRate, XAUDIO2_VOICE_USEFILTER, 0, &sends, nullptr);
	if (FAILED(hr)) return hr;
	WAVEFORMATEX f = {};
	f.wFormatTag = WAVE_FORMAT_PCM;
	f.nChannels = 1;
	f.nSamplesPerSec = kRate;
	f.wBitsPerSample = 16;
	f.nBlockAlign = 2;
	f.nAvgBytesPerSec = kRate * 2;
	XAUDIO2_SEND_DESCRIPTOR toBus = {0, o.bus};
	XAUDIO2_VOICE_SENDS busSend = {1, &toBus};
	for (auto*& s : o.source) {
		hr = o.engine->CreateSourceVoice(&s, &f, XAUDIO2_VOICE_USEFILTER, 1.0f, nullptr, &busSend, nullptr);
		if (FAILED(hr)) return hr;
	}
	return S_OK;
}

// Abre numa linha à parte (abrir o dispositivo leva dezenas de ms); old = a saída que caiu, fechada antes.
void OpenAsync(Output* old)
{
	g_state = kOpening;
	std::thread([old] {
		SetThreadDescription(GetCurrentThread(), L"ModBridge voz");
		bool com = SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
		Close(old);
		g_lost = false;
		auto* o = new Output();
		HRESULT hr = Open(*o);
		if (SUCCEEDED(hr)) {
			log::Info("voz: saída de som aberta ({} canais, eco {})", o->channels, o->hasReverb ? "sim" : "não");
			g_opened = o;
			g_failedOnce = false;
			g_state = kReady;
		} else {
			log::Warn("voz: a saída de som não abriu (0x{:08X}); a voz sai pelo PC", static_cast<unsigned>(hr));
			Close(o);
			g_failedOnce = true;
			g_state = kFailed;
		}
		if (com) CoUninitialize();
	}).detach();
}

// ---- decodificação ----------------------------------------------------------------------------------------------------

constexpr int kStepTable[89] = {7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88,
	97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
	1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132,
	7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767};
constexpr int kIndexTable[8] = {-1, -1, -1, -1, 2, 4, 6, 8};

std::vector<int16_t> DecodeAdpcm(const std::string& piece)
{
	std::vector<int16_t> out;
	if (piece.size() <= 4) return out;
	auto b = reinterpret_cast<const uint8_t*>(piece.data());
	int value = static_cast<int16_t>(b[0] | (b[1] << 8));
	int index = std::clamp<int>(b[2], 0, 88);
	out.reserve((piece.size() - 4) * 2);
	for (size_t i = 4; i < piece.size(); ++i) {
		for (int shift = 0; shift < 8; shift += 4) {
			int c = (b[i] >> shift) & 15, step = kStepTable[index];
			int delta = (step >> 3) + (c & 4 ? step : 0) + (c & 2 ? step >> 1 : 0) + (c & 1 ? step >> 2 : 0);
			value = std::clamp(c & 8 ? value - delta : value + delta, -32768, 32767);
			index = std::clamp(index + kIndexTable[c & 7], 0, 88);
			out.push_back(static_cast<int16_t>(value));
		}
	}
	return out;
}

std::vector<int16_t> ToOutputRate(std::vector<int16_t> in, int rate)
{
	if (rate == kRate || in.empty()) return in;
	std::vector<int16_t> out(static_cast<size_t>(in.size() * int64_t(kRate) / rate));
	for (size_t i = 0; i < out.size(); ++i) {
		double at = double(i) * rate / kRate;
		size_t k = static_cast<size_t>(at);
		double a = in[std::min(k, in.size() - 1)], b = in[std::min(k + 1, in.size() - 1)];
		out[i] = static_cast<int16_t>(a + (b - a) * (at - double(k)));
	}
	return out;
}

bool Base64(const std::string& text, std::string& out)
{
	uint32_t acc = 0;
	int bits = 0;
	out.clear();
	out.reserve(text.size() * 3 / 4);
	for (char ch : text) {
		int v = ch >= 'A' && ch <= 'Z' ? ch - 'A' : ch >= 'a' && ch <= 'z' ? ch - 'a' + 26 : ch >= '0' && ch <= '9' ? ch - '0' + 52
			: ch == '+' || ch == '-' ? 62 : ch == '/' || ch == '_' ? 63 : -1;
		if (ch == '=') break;
		if (v < 0) return false;
		acc = (acc << 6) | static_cast<uint32_t>(v);
		if ((bits += 6) >= 8) {
			bits -= 8;
			out.push_back(static_cast<char>((acc >> bits) & 0xFF));
		}
	}
	return true;
}

// ---- a fala -----------------------------------------------------------------------------------------------------------

using Piece = std::shared_ptr<std::vector<int16_t>>;

struct Speech {
	uint64_t id = 0;            // 0 = nenhuma
	bool active = false;        // ainda há o que tocar (ou por chegar)
	bool toOwner = true;        // falso: o host toca no PC; o resto dos pedaços é descartado
	int64_t lastSeq = -1;
	std::deque<Piece> waiting;  // ainda não entregues ao XAudio2
	std::deque<Piece> queued;   // com o XAudio2
	int64_t received = 0;       // amostras que chegaram
	int64_t played = 0;         // amostras já tocadas
	uint64_t lastPlayedRaw = 0; // SamplesPlayed da última leitura (o contador zera em alguns casos)
	bool ended = false;
	bool running = false;       // a voz do XAudio2 está andando
	int64_t firstAt = 0, lastPieceAt = 0;
	int64_t pausedMs = 0;       // tempo em pausa desde o primeiro pedaço
	float volume = 1.0f;        // pedido pelo host
	double rangeM = kDefaultRangeM;
	std::string emotion;
	std::vector<uint8_t> mouth; // um por 40 ms
} g_say;

int g_slot = 0;                 // qual das duas fontes toca a fala atual
int64_t g_stopAt[2] = {};       // a outra: calada, para de vez neste instante
bool g_paused = false;
std::vector<std::pair<Piece, int64_t>> g_grave;   // sons soltos: o XAudio2 pode ainda estar lendo por um passo

IXAudio2SourceVoice* Source() { return g_out ? g_out->source[g_slot] : nullptr; }

int64_t WaitingSamples()
{
	int64_t n = 0;
	for (auto& p : g_say.waiting) n += static_cast<int64_t>(p->size());
	return n;
}

void Silence(int64_t now)
{
	if (!g_say.active) return;
	g_say.active = false;
	if (auto* s = Source()) {
		s->SetVolume(0.0f);     // cai em ~10 ms, sem estalo
		g_stopAt[g_slot] = now + 40;
		g_slot ^= 1;
		if (g_stopAt[g_slot]) {     // dois cortes seguidos: a outra ainda não tinha parado
			g_stopAt[g_slot] = 0;
			Source()->Stop();
			Source()->FlushSourceBuffers();
		}
	}
	for (auto& p : g_say.queued) g_grave.emplace_back(p, now + 2000);
	g_say.queued.clear();
	g_say.waiting.clear();
	g_say.running = false;
}

// ---- lugar ------------------------------------------------------------------------------------------------------------

struct Smooth {
	float value = 0.0f;
	void To(float target, float dt, float tau) { value += (target - value) * (1.0f - std::exp(-dt / tau)); }
};

struct Place {
	NiPoint3 mouth{}, listener{};   // unidades do jogo
	NiPoint3 front{}, up{};
	bool hasMouth = false, hasListener = false;
	double distanceM = 0;           // do jogador
	int64_t raysAt = 0, roomAt = 0, categoryAt = 0;
	float blocked = 0.0f;           // último resultado dos raios (0 a 1)
	float gameVolume = 1.0f;
	float reverbSend = 0.0f;
	int room = -1;                  // último eco aplicado (-1 = nenhum)
	float roomDecay = 0.0f;
	Smooth volume, distance, wall, send;
	int64_t lastMs = 0;
	bool fresh = true;              // fala nova: começa no alvo, sem deslizar
} g_place;

NiAVObject* HeadOf(Actor* a)
{
	NiNode* root = a ? a->GetNiNode() : nullptr;
	if (!root) return nullptr;
	BSFixedString name("NPC Head [Head]");
	NiAVObject* head = root->GetObjectByName(&name.data);
	name.Release();
	return head;
}

NiPoint3 HeadPos(Actor* a)
{
	if (NiAVObject* h = HeadOf(a)) return h->m_worldTransform.pos;
	return NiPoint3(a->pos.x, a->pos.y, a->pos.z + 115.0f);
}

float DistM(const NiPoint3& a, const NiPoint3& b)
{
	float x = a.x - b.x, y = a.y - b.y, z = a.z - b.z;
	return static_cast<float>(std::sqrt(x * x + y * y + z * z) / kUnitsPerMeter);
}

void ReadPlace(Actor* a)
{
	PlayerCharacter* p = game::Player();
	if (a && a->parentCell) {
		g_place.mouth = HeadPos(a);
		g_place.hasMouth = true;
	}
	if (p && g_place.hasMouth) g_place.distanceM = DistM(HeadPos(p), g_place.mouth);
	// Interior e exterior (ou dois interiores) têm cada um as suas coordenadas.
	if (a && p && a->parentCell && p->parentCell && a->parentCell != p->parentCell &&
		(game::IsInterior(a->parentCell) || game::IsInterior(p->parentCell) || game::Worldspace(a) != game::Worldspace(p)))
		g_place.distanceM = 1e6;
	PlayerCamera* cam = PlayerCamera::GetSingleton();
	g_place.hasListener = cam && cam->cameraNode;
	if (g_place.hasListener) {
		// Nó da câmera: colunas = direita, frente, cima.
		const NiTransform& t = cam->cameraNode->m_worldTransform;
		g_place.listener = t.pos;
		g_place.front = NiPoint3(t.rot.data[0][1], t.rot.data[1][1], t.rot.data[2][1]);
		g_place.up = NiPoint3(t.rot.data[0][2], t.rot.data[1][2], t.rot.data[2][2]);
	}
}

// Raiva vai mais longe; sussurro, menos.
double Reach()
{
	double r = g_say.rangeM;
	if (g_say.emotion == "whisper") r *= 0.45;
	else if (g_say.emotion == "angry") r *= 1.3;
	return std::clamp(r, kNearM + 0.5, kMaxRangeM);
}

float DistanceGain(double d, double reach)
{
	if (d <= kNearM) return 1.0f;
	if (d >= reach) return 0.0f;
	double edge = std::clamp((reach - d) / (reach * 0.3), 0.0, 1.0);   // some suave no fim do alcance
	return static_cast<float>(std::pow(kNearM / d, 0.75) * edge);
}

// ---- parede no meio (raios do Havok) -----------------------------------------------------------------------------------

// bhkPickData (levantado por análise estática do 1.7.104; ver plugin/README.md).
struct alignas(16) PickData {
	float from[4], to[4];          // 00, 10 (escala do Havok)
	uint8_t shapeFilter;           // 20
	uint8_t pad21[3];
	uint32_t filterInfo;           // 24
	uint64_t pad28;
	float normal[4];               // 30
	float fraction;                // 40
	uint32_t key0, key1, pad4C;    // 44
	uint32_t key2, pad54[11];      // 50
	const uint8_t* body;           // 80 hkpCollidable atingido (nulo = nada)
	uint64_t pad88;
	float ray[4];                  // 90
	void* collectors[4];           // A0
	uint8_t failed, padC1[15];     // C0
};
static_assert(offsetof(PickData, filterInfo) == 0x24 && offsetof(PickData, body) == 0x80 && offsetof(PickData, ray) == 0x90 &&
			  offsetof(PickData, failed) == 0xC0);

constexpr size_t kPickSlot = 0x33;                 // bhkWorld::PickObject na tabela virtual
constexpr uint8_t kPickHead[] = {0x48, 0x8B, 0xC4, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x81, 0xEC};
constexpr float kHavokScale = 0.0142875f;
constexpr uint32_t kLayerLineOfSight = 41;
bool g_raysOff = false;

// -1 = erro; 0 = livre; 1 = tem parede.
int CastRay(void* getWorld, TESObjectCELL* cell, PickData* d)
{
	__try {
		using GetWorld = void* (*)(TESObjectCELL*);
		void* world = reinterpret_cast<GetWorld>(getWorld)(cell);
		if (!world) return 0;
		void* fn = (*reinterpret_cast<void***>(world))[kPickSlot];
		if (std::memcmp(fn, kPickHead, sizeof(kPickHead)) != 0) return -1;
		using Pick = bool (*)(void*, PickData*);
		reinterpret_cast<Pick>(fn)(world, d);
		if (!d->body) return 0;
		// Só cenário tapa: estático, animado (portas), árvore, objeto grande, terreno, chão.
		switch (*reinterpret_cast<const uint32_t*>(d->body + 0x2C) & 0x7F) {
			case 1: case 2: case 9: case 10: case 13: case 17: return 1;
			default: return 0;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return -1;
	}
}

// Três raios do ouvido do jogador até a cabeça dela: reto, por cima e pelo lado. Uma quina tapa um; uma parede, os três.
float Blocked()
{
	PlayerCharacter* p = game::Player();
	if (g_raysOff || !p || !p->parentCell || !g_place.hasMouth || !sig::Has(sig::Id::CellGetHavokWorld)) return 0.0f;
	NiPoint3 ear = HeadPos(p), m = g_place.mouth;
	float dx = m.x - ear.x, dy = m.y - ear.y, len = std::sqrt(dx * dx + dy * dy);
	if (len < 40.0f) return 0.0f;
	float sx = -dy / len * 35.0f, sy = dx / len * 35.0f;
	const NiPoint3 ends[3] = {m, NiPoint3(m.x, m.y, m.z + 40.0f), NiPoint3(m.x + sx, m.y + sy, m.z)};
	int hits = 0;
	for (const NiPoint3& e : ends) {
		PickData d = {};
		const float from[3] = {ear.x, ear.y, ear.z}, to[3] = {e.x, e.y, e.z};
		for (int i = 0; i < 3; ++i) {
			d.from[i] = from[i] * kHavokScale;
			d.to[i] = to[i] * kHavokScale;
			d.ray[i] = d.to[i] - d.from[i];
		}
		d.filterInfo = kLayerLineOfSight;
		d.fraction = 1.0f;
		d.key0 = d.key1 = d.key2 = 0xFFFFFFFF;
		int r = CastRay(sig::As<void*>(sig::Id::CellGetHavokWorld), p->parentCell, &d);
		if (r < 0) {
			g_raysOff = true;
			log::Warn("voz: os raios do Havok não conferem com esta versão do jogo; a parede não abafa a voz");
			return 0.0f;
		}
		hits += r;
	}
	return hits / 3.0f;
}

// ---- volume de voz do jogo ----------------------------------------------------------------------------------------------

constexpr UInt32 kVoiceCategory = 0x000876BD;   // AudioCategoryVOCGeneral (Skyrim.esm)

// BSISoundCategory::GetVolume (tabela virtual, 2): já traz os volumes dos pais e o das opções do jogo.
bool ReadCategoryVolume(TESForm* form, float* out)
{
	__try {
		auto sub = reinterpret_cast<uint8_t*>(form) + offsetof(BGSSoundCategory, soundCategory);
		using Get = float (*)(void*);
		*out = reinterpret_cast<Get>((*reinterpret_cast<void***>(sub))[2])(sub);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

float GameVoiceVolume()
{
	static bool s_off = false;
	TESForm* f = s_off ? nullptr : LookupFormByID(kVoiceCategory);
	if (!f || f->formType != kFormType_SoundCategory) return 1.0f;
	float v = 1.0f;
	if (!ReadCategoryVolume(f, &v) || !std::isfinite(v) || v < 0.0f || v > 4.0f) {
		s_off = true;
		log::Warn("voz: o volume de voz do jogo não pôde ser lido; vale só o do Studio");
		return 1.0f;
	}
	// O ajuste fixo dessa categoria é ~0,9: com o volume do jogo no máximo, a voz sai inteira.
	return std::min(1.0f, v / 0.9f);
}

// ---- eco do lugar -------------------------------------------------------------------------------------------------------

// Forma de um tipo nos dados extras da célula (espaço acústico, local).
TESForm* CellForm(TESObjectCELL* cell, UInt8 wanted)
{
	__try {
		BSExtraData* x = cell->unk048.m_data;
		for (int i = 0; x && i < 64; ++i, x = x->next) {
			auto form = *reinterpret_cast<TESForm**>(reinterpret_cast<uint8_t*>(x) + 0x10);
			if (reinterpret_cast<uintptr_t>(form) < 0x10000 || (reinterpret_cast<uintptr_t>(form) & 7)) continue;
			UInt8 type = 0;
			__try {
				type = form->formType;
			} __except (EXCEPTION_EXECUTE_HANDLER) {
				continue;
			}
			if (type != wanted || LookupFormByID(form->formID) != form) continue;
			return form;
		}
	} __except (EXCEPTION_EXECUTE_HANDLER) {
	}
	return nullptr;
}

// Tempo de queda do eco (s) do espaço acústico (ASPC → REVB), ou -1.
float CellDecay(TESObjectCELL* cell)
{
	TESForm* space = CellForm(cell, kFormType_AcousticSpace);
	TESForm* verb = space ? static_cast<BGSAcousticSpace*>(space)->reverbType : nullptr;
	if (!verb || verb->formType != kFormType_ReverbParam) return -1.0f;
	return static_cast<BGSReverbParameters*>(verb)->unk28 / 1000.0f;
}

enum Room { kOpenAir, kHouse, kHall, kCave };

Room RoomOf(TESObjectCELL* cell)
{
	if (!game::IsInterior(cell)) return kOpenAir;
	TESForm* loc = CellForm(cell, kFormType_Location);
	auto kw = loc ? DYNAMIC_CAST(loc, TESForm, BGSKeywordForm) : nullptr;
	Room room = kHouse;
	for (UInt32 i = 0; kw && kw->keywords && i < kw->numKeywords; ++i) {
		const char* k = kw->keywords[i] ? kw->keywords[i]->keyword.data : nullptr;
		if (!k) continue;
		if (!_stricmp(k, "LocTypeDungeon") || !_stricmp(k, "LocTypeCave") || !_stricmp(k, "LocTypeMine") ||
			!_stricmp(k, "LocTypeDraugrCrypt") || !_stricmp(k, "LocTypeDwarvenAutomatons"))
			return kCave;
		if (!_stricmp(k, "LocTypeCastle") || !_stricmp(k, "LocTypeTemple")) room = kHall;
	}
	return room;
}

void UpdateRoom(Actor* a)
{
	if (!g_out || !g_out->hasReverb) return;
	Actor* who = a && a->parentCell ? a : static_cast<Actor*>(game::Player());
	if (!who || !who->parentCell || !Runtime::Get().config.voiceReverb) {
		g_place.reverbSend = 0.0f;
		return;
	}
	TESObjectCELL* cell = who->parentCell;
	Room room = RoomOf(cell);
	float decay = room == kOpenAir ? 0.0f : CellDecay(cell);
	if (decay < 0.0f || decay > 8.0f) decay = room == kCave ? 2.2f : room == kHall ? 1.6f : 0.4f;
	if (room == kHouse && decay > 1.2f) room = kHall;       // sala grande de pedra sem palavra-chave
	g_place.reverbSend = room == kOpenAir || decay < 0.1f ? 0.0f : room == kCave ? 0.30f : room == kHall ? 0.24f : 0.12f;
	if (g_place.reverbSend <= 0.0f || (room == g_place.room && std::abs(decay - g_place.roomDecay) < 0.05f)) return;
	static const XAUDIO2FX_REVERB_I3DL2_PARAMETERS kPresets[] = {XAUDIO2FX_I3DL2_PRESET_PLAIN, XAUDIO2FX_I3DL2_PRESET_LIVINGROOM,
		XAUDIO2FX_I3DL2_PRESET_STONEROOM, XAUDIO2FX_I3DL2_PRESET_CAVE};
	XAUDIO2FX_REVERB_PARAMETERS native = {};
	ReverbConvertI3DL2ToNative(&kPresets[room], &native);
	native.WetDryMix = 100.0f;                              // o seco sai direto; aqui, só o eco
	native.DecayTime = std::max(0.1f, decay);
	if (FAILED(g_out->reverb->SetEffectParameters(0, &native, sizeof(native)))) g_place.reverbSend = 0.0f;
	g_place.room = room;
	g_place.roomDecay = decay;
	log::Debug("voz: eco {} (queda {:.2f} s)", int(room), decay);
}

// ---- mistura (uma vez por frame) -----------------------------------------------------------------------------------------

// Passa-baixas de um polo: 1 = aberto.
float OnePole(float hz, float rate)
{
	if (hz >= rate * 0.5f) return 1.0f;
	float k = 1.0f - 2.0f * hz / rate;
	return 1.0f - k * k;
}

void Pan()
{
	float m[XAUDIO2_MAX_AUDIO_CHANNELS] = {};
	const UINT32 n = std::min<UINT32>(g_out->channels, XAUDIO2_MAX_AUDIO_CHANNELS);
	if (g_out->spatial && g_place.hasListener && g_place.hasMouth && Runtime::Get().config.voiceSpatial) {
		// X3DAudio usa a mão esquerda (y para cima): (x, y, z) do jogo → (x, z, y). Só a direção sai daqui.
		auto conv = [](const NiPoint3& p, float s) { return X3DAUDIO_VECTOR{p.x * s, p.z * s, p.y * s}; };
		const float toM = static_cast<float>(1.0 / kUnitsPerMeter);
		NiPoint3 rel(g_place.mouth.x - g_place.listener.x, g_place.mouth.y - g_place.listener.y, g_place.mouth.z - g_place.listener.z);
		X3DAUDIO_LISTENER l = {};
		l.OrientFront = conv(g_place.front, 1.0f);
		l.OrientTop = conv(g_place.up, 1.0f);
		X3DAUDIO_DISTANCE_CURVE_POINT flat[2] = {{0.0f, 1.0f}, {1.0f, 1.0f}};
		X3DAUDIO_DISTANCE_CURVE curve = {flat, 2};
		X3DAUDIO_EMITTER e = {};
		e.OrientFront = {0, 0, 1};
		e.OrientTop = {0, 1, 0};
		e.Position = conv(rel, toM);
		e.ChannelCount = 1;
		e.CurveDistanceScaler = 1.0f;
		e.InnerRadius = 1.0f;                 // encostada, a voz abre para os dois lados
		e.InnerRadiusAngle = X3DAUDIO_PI / 4.0f;
		e.pVolumeCurve = &curve;
		X3DAUDIO_DSP_SETTINGS dsp = {};
		dsp.SrcChannelCount = 1;
		dsp.DstChannelCount = n;
		dsp.pMatrixCoefficients = m;
		X3DAudioCalculate(g_out->x3d, &l, &e, X3DAUDIO_CALCULATE_MATRIX, &dsp);
		for (float& v : m) v = std::isfinite(v) ? std::clamp(v, 0.0f, 1.0f) : 0.0f;
	} else if (n == 1) {
		m[0] = 1.0f;
	} else {
		m[0] = m[1] = 0.707f;
	}
	g_out->bus->SetOutputMatrix(g_out->master, 1, n, m);
}

void Mix(Actor* a, int64_t now)
{
	const Config& cfg = Runtime::Get().config;
	auto& pl = g_place;
	float dt = pl.lastMs ? std::clamp(float(now - pl.lastMs) / 1000.0f, 0.0f, 0.25f) : 0.0f;
	pl.lastMs = now;
	ReadPlace(a);
	if (now >= pl.categoryAt) {
		pl.categoryAt = now + 250;
		pl.gameVolume = cfg.voiceGameVolume ? GameVoiceVolume() : 1.0f;
	}
	if (now >= pl.raysAt) {
		pl.raysAt = now + 100;
		pl.blocked = cfg.voiceOcclusion ? Blocked() : 0.0f;
	}
	if (now >= pl.roomAt) {
		pl.roomAt = now + 1000;
		UpdateRoom(a);
	}
	const double reach = Reach();
	const float gain = DistanceGain(pl.distanceM, reach);
	const float hostVolume = g_say.volume * static_cast<float>(cfg.voiceVolume) * pl.gameVolume;
	if (pl.fresh) {
		pl.volume.value = hostVolume;
		pl.distance.value = gain;
		pl.wall.value = pl.blocked;
		pl.send.value = pl.reverbSend;
		pl.fresh = false;
	} else {
		pl.volume.To(hostVolume, dt, 0.02f);     // ~50 ms até o volume novo
		pl.distance.To(gain, dt, 0.05f);
		pl.wall.To(pl.blocked, dt, 0.15f);
		pl.send.To(pl.reverbSend, dt, 0.3f);
	}
	const float wall = std::clamp(pl.wall.value, 0.0f, 1.0f);
	g_out->bus->SetVolume(std::clamp(pl.volume.value * pl.distance.value * (1.0f - 0.5f * wall), 0.0f, 4.0f));
	Pan();
	if (g_out->hasReverb) g_out->bus->SetOutputMatrix(g_out->reverb, 1, 1, &pl.send.value);

	// Longe perde agudos (até ~3,5 kHz no fim do alcance); parede corta em ~900 Hz.
	float far01 = cfg.voiceDistanceFilter ? std::clamp(float((pl.distanceM - kNearM) / (reach - kNearM)), 0.0f, 1.0f) : 0.0f;
	XAUDIO2_FILTER_PARAMETERS f = {LowPassOnePoleFilter, 1.0f, 1.0f};
	f.Frequency = far01 <= 0.0f ? 1.0f : OnePole(24000.0f * std::pow(3500.0f / 24000.0f, far01), float(kBusRate));
	g_out->bus->SetFilterParameters(&f);
	f.Frequency = wall <= 0.01f ? 1.0f : OnePole(12000.0f * std::pow(900.0f / 12000.0f, wall), float(kRate));
	if (auto* s = Source()) s->SetFilterParameters(&f);
}

// ---- fila de som ----------------------------------------------------------------------------------------------------------

bool Feed(int64_t now)
{
	IXAudio2SourceVoice* s = Source();
	XAUDIO2_VOICE_STATE st = {};
	s->GetState(&st);
	if (g_say.running) {
		g_say.played += static_cast<int64_t>(st.SamplesPlayed >= g_say.lastPlayedRaw ? st.SamplesPlayed - g_say.lastPlayedRaw : st.SamplesPlayed);
		g_say.played = std::min(g_say.played, g_say.received);
	}
	g_say.lastPlayedRaw = st.SamplesPlayed;
	while (g_say.queued.size() > st.BuffersQueued) {
		g_grave.emplace_back(g_say.queued.front(), now + 500);
		g_say.queued.pop_front();
	}
	if (g_paused) {
		if (g_say.running) {
			s->Stop();
			g_say.running = false;
		}
		return true;
	}
	if (g_say.queued.empty() && g_say.waiting.empty()) {
		if (g_say.ended || now - g_say.lastPieceAt > kAbandonedMs) return false;   // acabou (ou o host sumiu)
		if (g_say.running) {
			s->Stop();
			g_say.running = false;    // faltou som: junta de novo antes de seguir
		}
		return true;
	}
	int64_t ready = WaitingSamples();
	for (auto& p : g_say.queued) ready += static_cast<int64_t>(p->size());
	while (!g_say.waiting.empty() && g_say.queued.size() < kMaxQueued) {
		Piece p = g_say.waiting.front();
		XAUDIO2_BUFFER b = {};
		b.AudioBytes = static_cast<UINT32>(p->size() * 2);
		b.pAudioData = reinterpret_cast<const BYTE*>(p->data());
		if (FAILED(s->SubmitSourceBuffer(&b))) return false;
		g_say.waiting.pop_front();
		g_say.queued.push_back(std::move(p));
	}
	// Parado: por pouco som ainda, ou voltando da pausa. Quem já parou de receber há 0,3 s toca o que tem.
	if (!g_say.running && (ready >= kStartSamples || g_say.ended || now - g_say.lastPieceAt > 300)) {
		s->SetVolume(1.0f);
		if (FAILED(s->Start())) return false;
		g_say.running = true;
	}
	return true;
}

bool GamePaused()
{
	if (!game::InWorld()) return true;
	if (!Runtime::Get().config.voicePause) return false;
	MenuManager* mm = MenuManager::GetSingleton();
	// MenuManager::numPauseGame (+0x160), como em Cloth.cpp.
	return mm && *reinterpret_cast<const UInt32*>(reinterpret_cast<const uint8_t*>(mm) + 0x160) > 0;
}

void Reply(uint64_t id, bool owner)
{
	Runtime::Get().Reply(id, Code::Ok, "", {{"owner", pj::Bool(owner)}, {"listeners", pj::Int(owner ? 1 : 0)}});
}

}  // namespace

void Start()
{
	if (!Runtime::Get().config.voiceEnabled) {
		log::Info("voz: desligada em ModBridge.toml ([voice] enabled = false); o Studio toca no PC");
		return;
	}
	if (g_state == kIdle) OpenAsync(nullptr);
}

bool Available()
{
	int s = g_state;
	return Runtime::Get().config.voiceEnabled && (s == kReady || (s == kOpening && !g_failedOnce));
}

json CapabilityParams()
{
	return {{"codec", pj::Str("ima_adpcm")}, {"sample_rate", pj::Int(kRate)}, {"max_piece_bytes", pj::Int(int64_t(kMaxPieceBytes))},
		{"max_seconds", pj::Int(int64_t(kMaxSeconds))}, {"default_range_m", pj::Dbl(kDefaultRangeM)}, {"max_range_m", pj::Dbl(kMaxRangeM)}};
}

void OnChunk(uint64_t id, const json& c, Actor* a)
{
	Runtime& rt = Runtime::Get();
	const int64_t now = NowMs();
	const uint64_t utterance = static_cast<uint64_t>(pj::I64(c, "utterance"));
	if (!utterance) return rt.Fail(id, Code::InvalidArgument, "utterance deve ser > 0");
	if (!rt.config.voiceEnabled) return rt.Fail(id, Code::Unavailable, "voz pelo jogo desligada em ModBridge.toml ([voice] enabled)");
	if (!g_out || g_state != kReady) return rt.Fail(id, Code::Unavailable, "a saída de som do jogo não está aberta");

	const bool current = g_say.id == utterance;
	const float volume = static_cast<float>(std::clamp(pj::F64(c, "volume"), 0.0, 1.0));   // proto3: ausente = 0
	if (pj::B(c, "setVolume")) {
		if (current) g_say.volume = volume;
		return Reply(id, current && g_say.toOwner);
	}
	if (pj::B(c, "cancel")) {
		if (current) Silence(now);
		return Reply(id, current && g_say.toOwner);
	}

	const int64_t seq = pj::I64(c, "seq");
	const int rate = static_cast<int>(pj::I64(c, "sampleRate"));
	std::string data, mouth;
	if (!Base64(pj::S(c, "data"), data) || !Base64(pj::S(c, "mouth"), mouth) || data.size() > kMaxPieceBytes)
		return rt.Fail(id, Code::InvalidArgument, "pedaço de voz inválido (até 12004 bytes)");
	const bool hasSound = data.size() > 4;
	if (hasSound && (rate < 8000 || rate > kRate)) return rt.Fail(id, Code::InvalidArgument, "sample_rate fora de 8000 a 24000");

	if (!current) {
		if (seq != 0) return rt.Fail(id, Code::Unavailable, "voice_unknown: a fala não começou ou já foi cortada");
		Silence(now);
		g_say = Speech{};
		g_say.id = utterance;
		g_say.firstAt = g_say.lastPieceAt = now;
		g_say.emotion = pj::S(c, "emotion");
		double range = pj::F64(c, "rangeM");
		g_say.rangeM = range > 0.0 && std::isfinite(range) ? std::min(range, kMaxRangeM) : kDefaultRangeM;
		g_place.hasMouth = false;
		ReadPlace(a);
		// Longe demais (ou sem 3D): o dono não ouviria; o host toca no PC.
		g_say.toOwner = !pj::B(c, "skipOwner") && g_place.hasMouth && g_place.distanceM < Reach();
		g_say.active = g_say.toOwner;
		g_place.fresh = true;
		g_place.raysAt = g_place.roomAt = g_place.categoryAt = 0;
	}
	if (!g_say.toOwner) return Reply(id, false);
	if (seq <= g_say.lastSeq) return Reply(id, true);   // repetido ou atrasado
	if (!g_say.active) return rt.Fail(id, Code::Unavailable, "voice_unknown: a fala não começou ou já foi cortada");

	auto pcm = std::make_shared<std::vector<int16_t>>(ToOutputRate(DecodeAdpcm(data), rate));
	const double total = double(g_say.received + int64_t(pcm->size())) / kRate;
	const double elapsed = double(now - g_say.firstAt - g_say.pausedMs) / 1000.0;
	if (total > kMaxSeconds) {
		return rt.Fail(id, Code::Unavailable, "voice_too_long: a fala passa de 60 s");
	}
	if (!g_paused && total - elapsed > kMaxLeadS) return rt.Fail(id, Code::Unavailable, "voice_rate: o som chegou rápido demais");
	g_say.lastSeq = seq;
	g_say.lastPieceAt = now;
	g_say.volume = volume;
	if (!mouth.empty()) {
		g_say.mouth.resize(static_cast<size_t>(g_say.received / kMouthStep), 0);
		g_say.mouth.insert(g_say.mouth.end(), mouth.begin(), mouth.begin() + std::min<size_t>(mouth.size(), pcm->size() / kMouthStep + 1));
	}
	g_say.received += static_cast<int64_t>(pcm->size());
	if (!pcm->empty()) g_say.waiting.push_back(std::move(pcm));
	if (pj::B(c, "end")) g_say.ended = true;
	Reply(id, true);
}

void Update(Actor* a, int64_t now)
{
	static bool s_declared = Available();
	int state = g_state;
	if (state == kReady && g_opened) {
		g_out = g_opened;
		g_opened = nullptr;
		g_place.room = -1;
	}
	if (state == kReady && g_lost && g_out) {
		log::Warn("voz: a saída de som caiu; abrindo de novo");
		Output* old = g_out;
		g_say.active = false;
		for (auto& p : g_say.queued) g_grave.emplace_back(p, now + 10000);
		g_say.queued.clear();
		g_say.waiting.clear();
		g_out = nullptr;
		g_stopAt[0] = g_stopAt[1] = 0;
		OpenAsync(old);
		return;
	}
	if (bool av = Available(); av != s_declared) {
		// Abriu ou falhou depois do Hello: a capacidade aparece ou some.
		s_declared = av;
		Runtime::Get().RefreshCapabilities("saída de som da voz");
	}
	if (state != kFailed) g_retryAt = now + 60000;
	else if (now >= g_retryAt) {
		OpenAsync(nullptr);
		return;
	}
	std::erase_if(g_grave, [now](auto& g) { return now >= g.second; });
	if (!g_out) return;
	for (int i = 0; i < 2; ++i) {
		if (g_stopAt[i] && now >= g_stopAt[i]) {
			g_out->source[i]->Stop();
			g_out->source[i]->FlushSourceBuffers();
			g_stopAt[i] = 0;
		}
	}
	static int64_t s_lastMs = 0;
	const int64_t step = s_lastMs ? std::min<int64_t>(now - s_lastMs, 1000) : 0;
	s_lastMs = now;
	g_paused = GamePaused();
	if (!g_say.active) return;
	if (g_paused) {
		g_say.pausedMs += step;
		g_say.lastPieceAt += step;   // a pausa não conta como fala abandonada
	}
	if (!game::InWorld()) {
		// Tela de carregamento: o host não consegue mais mandar nem cortar; ele segue no PC.
		Silence(now);
		return;
	}
	Mix(a, now);
	if (!Feed(now)) Silence(now);
}

void Cut() { Silence(NowMs()); }

Mouth CurrentMouth()
{
	Mouth m;
	m.speaking = g_say.active;
	m.paused = g_paused;
	if (!g_say.active) return m;
	m.emotion = g_say.emotion;
	if (!g_say.running && !g_paused) return m;   // juntando som: boca fechada
	const double at = double(g_say.played) / kMouthStep;
	const size_t i = static_cast<size_t>(at);
	if (i >= g_say.mouth.size()) return m;
	const uint8_t now = g_say.mouth[i], next = i + 1 < g_say.mouth.size() ? g_say.mouth[i + 1] : 0;
	const float t = static_cast<float>(at - double(i));
	m.open = ((now & 15) * (1.0f - t) + (next & 15) * t) / 15.0f;
	const int shape = (t < 0.5f ? now : next) >> 4;
	m.shape = shape <= 5 ? static_cast<Shape>(shape) : Shape::Neutral;
	return m;
}

}  // namespace mb::voice
