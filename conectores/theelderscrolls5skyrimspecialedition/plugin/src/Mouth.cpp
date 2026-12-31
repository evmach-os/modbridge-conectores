#include "Mouth.h"

#include "Game.h"
#include "Log.h"
#include "Runtime.h"
#include "Voice.h"

#include "skse64/NiExtraData.h"
#include "skse64/NiGeometry.h"
#include "skse64/NiNodes.h"
#include "skse64/NiObjects.h"

#include <algorithm>
#include <array>
#include <fstream>
#include <sstream>

namespace mb::mouth {

namespace {

constexpr int kShapes = 6;   // voice::Shape: neutro, A, E, I, O, U
constexpr const char* kShapeNames[kShapes] = {"neutro", "A", "E", "I", "O", "U"};
constexpr const char* kHeadBone = "NPC Head [Head]";
constexpr size_t kMaxBones = 12;
constexpr size_t kMaxForms = 24;

// ---- arquivo --------------------------------------------------------------------------------------------------------

struct BonePose {
	float rot[3] = {}, pos[3] = {};   // graus (x, y, z do osso da cabeça) e unidades
};
struct FormDef {
	std::string name;                 // BSTriShape
	std::vector<UInt32> bones;        // posição de cada osso da boca na lista de ossos da malha
};
struct Def {
	bool loaded = false;
	std::vector<std::array<float, 3>> pivots;                  // um por osso, no espaço da cabeça
	std::array<std::vector<BonePose>, kShapes> poses;          // por formato, um por osso, com a boca toda aberta
	std::vector<FormDef> forms;
	std::array<std::string, kShapes> drawings;                 // desenhos (plano B); neutro vazio
} g_def;
std::string g_avatar;

bool Floats(const json& j, float* out, size_t n, float limit)
{
	if (!j.is_array() || j.size() != n) return false;
	for (size_t i = 0; i < n; ++i) {
		if (!j[i].is_number()) return false;
		out[i] = j[i].get<float>();
		if (!std::isfinite(out[i]) || std::abs(out[i]) > limit) return false;
	}
	return true;
}

bool Parse(const json& j, Def& d)
{
	if (!j.is_object() || j.value("versao", 0) != 1 || !j.contains("ossos") || !j["ossos"].is_array()) return false;
	for (auto& b : j["ossos"]) {
		std::array<float, 3> p{};
		if (!b.is_object() || !b.contains("pivo") || !Floats(b["pivo"], p.data(), 3, 100.0f)) return false;
		d.pivots.push_back(p);
	}
	if (d.pivots.empty() || d.pivots.size() > kMaxBones) return false;
	if (!j.contains("poses") || !j["poses"].is_object()) return false;
	for (int s = 0; s < kShapes; ++s) {
		auto it = j["poses"].find(kShapeNames[s]);
		if (it == j["poses"].end() || !it->is_array() || it->size() != d.pivots.size()) return false;
		for (auto& row : *it) {
			float v[6];
			if (!Floats(row, v, 6, 90.0f)) return false;
			BonePose p;
			std::copy(v, v + 3, p.rot);
			std::copy(v + 3, v + 6, p.pos);
			d.poses[s].push_back(p);
		}
	}
	if (!j.contains("formas") || !j["formas"].is_array() || j["formas"].size() > kMaxForms) return false;
	for (auto& f : j["formas"]) {
		FormDef fd;
		if (!f.is_object() || !f.contains("ossos") || !f["ossos"].is_array()) return false;
		fd.name = f.value("nome", std::string());
		for (auto& i : f["ossos"]) {
			if (!i.is_number_unsigned() || i.get<UInt32>() > 255) return false;
			fd.bones.push_back(i.get<UInt32>());
		}
		if (fd.name.empty() || fd.bones.size() != d.pivots.size()) return false;
		d.forms.push_back(std::move(fd));
	}
	if (j.contains("desenhos") && j["desenhos"].is_object()) {
		for (int s = 1; s < kShapes; ++s) d.drawings[s] = j["desenhos"].value(kShapeNames[s], std::string());
	}
	return true;
}

void Load(const std::string& avatar)
{
	g_def = Def{};
	if (avatar.empty()) return;
	std::string path = "Data\\Meshes\\modbridge\\avatar\\" + avatar + "\\" + avatar + ".mouth.json";
	std::ifstream f(path, std::ios::binary);
	if (!f) {
		log::Debug("boca: sem {} (avatar de boca parada)", path);
		return;
	}
	std::stringstream ss;
	ss << f.rdbuf();
	Def d;
	bool ok = false;
	try {
		json j = json::parse(ss.str(), nullptr, false);
		ok = !j.is_discarded() && Parse(j, d);
	} catch (const std::exception&) {
	}
	if (!ok) {
		log::Warn("boca: {} inválido; boca parada", path);
		return;
	}
	d.loaded = true;
	g_def = std::move(d);
	log::Info("boca: {}: {} osso(s), {} forma(s)", path, g_def.pivots.size(), g_def.forms.size());
}

// ---- pesos dos formatos, suavizados -----------------------------------------------------------------------------------

std::array<float, kShapes> g_weight{};
int64_t g_lastMs = 0;

float UpdateWeights(const voice::Mouth& m, int64_t now)
{
	const float dt = g_lastMs ? std::clamp(float(now - g_lastMs) / 1000.0f, 0.0f, 0.2f) : 0.0f;
	g_lastMs = now;
	const float k = 1.0f - std::exp(-dt / 0.035f);
	float total = 0.0f;
	for (int s = 0; s < kShapes; ++s) {
		float target = m.speaking && int(m.shape) == s ? m.open : 0.0f;
		g_weight[s] += (target - g_weight[s]) * k;
		if (g_weight[s] < 0.002f) g_weight[s] = 0.0f;
		total += g_weight[s];
	}
	return total;
}

// ---- ossos ------------------------------------------------------------------------------------------------------------

struct Slot {
	NiSkinInstance* skin = nullptr;   // com referência nossa: vale mesmo se o 3D dela sair
	UInt32 index = 0;
	size_t bone = 0;
	NiAVObject* oldBone = nullptr;
	NiTransform* oldWorld = nullptr;
};
struct Bound {
	UInt32 actor = 0;
	NiNode* root = nullptr;
	NiNode* head = nullptr;           // com referência nossa
	std::vector<NiNode*> nodes;       // idem
	std::vector<Slot> slots;
} g_bound;
std::vector<std::pair<NiNode*, int64_t>> g_dead;   // nós soltos: o desenho do frame ainda pode estar lendo
int64_t g_checkAt = 0;
int64_t g_warnAt = 0;

template <class F> void EachGeometry(NiAVObject* o, F&& visit, int depth = 0)
{
	if (!o || depth > 64) return;
	if (NiNode* n = o->GetAsNiNode()) {
		for (UInt32 i = 0; i < n->m_children.m_emptyRunStart; ++i) EachGeometry(n->m_children.m_data[i], visit, depth + 1);
	} else if (BSGeometry* g = o->GetAsBSGeometry()) {
		visit(g);
	}
}

// O osso i da malha é (ainda) o da cabeça? Só tipos simples aqui dentro (SEH).
bool ReadSlot(NiSkinInstance* skin, UInt32 i, NiAVObject* head, NiAVObject** bone, NiTransform** world)
{
	__try {
		NiAVObject* b = skin->m_ppkBones[i];
		NiTransform* w = skin->m_worldTransforms[i];
		if (!b || w != &b->m_worldTransform) return false;
		if (b != head && (!b->m_name || std::strcmp(b->m_name, kHeadBone) != 0)) return false;
		*bone = b;
		*world = w;
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

void Unbind(int64_t now)
{
	for (Slot& s : g_bound.slots) {
		// Só devolve o que ainda é nosso.
		if (s.skin->m_ppkBones && s.skin->m_ppkBones[s.index] == g_bound.nodes[s.bone]) {
			s.skin->m_ppkBones[s.index] = s.oldBone;
			s.skin->m_worldTransforms[s.index] = s.oldWorld;
		}
		s.skin->DecRef();
	}
	for (NiNode* n : g_bound.nodes) {
		if (n->m_parent) n->m_parent->RemoveChild(n);
		g_dead.emplace_back(n, now + 5000);
	}
	if (g_bound.head) g_bound.head->DecRef();
	g_bound = Bound{};
}

bool Bind(Actor* a, NiNode* root, int64_t now)
{
	Unbind(now);
	BSFixedString name(kHeadBone);
	NiAVObject* found = root->GetObjectByName(&name.data);
	name.Release();
	NiNode* head = found ? found->GetAsNiNode() : nullptr;
	if (!head) return false;

	struct Hit {
		NiSkinInstance* skin;
		const FormDef* form;
	};
	std::vector<Hit> hits;
	EachGeometry(root, [&](BSGeometry* g) {
		if (!g->m_name || !g->m_spSkinInstance) return;
		for (const FormDef& f : g_def.forms) {
			if (f.name == g->m_name) hits.push_back({g->m_spSkinInstance, &f});
		}
	});
	std::vector<Slot> slots;
	for (const Hit& h : hits) {
		std::vector<Slot> mine;
		for (size_t b = 0; b < h.form->bones.size(); ++b) {
			Slot s;
			s.skin = h.skin;
			s.index = h.form->bones[b];
			s.bone = b;
			if (!ReadSlot(h.skin, s.index, head, &s.oldBone, &s.oldWorld)) break;
			mine.push_back(s);
		}
		if (mine.size() == h.form->bones.size()) slots.insert(slots.end(), mine.begin(), mine.end());
	}
	if (slots.empty()) {
		if (now - g_warnAt > 60000) {
			g_warnAt = now;
			log::Warn("boca: {} malha(s) do avatar achada(s), nenhuma com os ossos de boca esperados; boca parada", hits.size());
		}
		return false;
	}
	g_bound.actor = a->formID;
	g_bound.root = root;
	g_bound.head = head;
	head->IncRef();
	for (size_t b = 0; b < g_def.pivots.size(); ++b) {
		NiNode* n = NiNode::Create(0);
		n->IncRef();
		head->AttachChild(n, true);
		n->m_worldTransform = head->m_worldTransform;
		g_bound.nodes.push_back(n);
	}
	for (Slot& s : slots) {
		s.skin->IncRef();
		s.skin->m_ppkBones[s.index] = g_bound.nodes[s.bone];
		s.skin->m_worldTransforms[s.index] = &g_bound.nodes[s.bone]->m_worldTransform;
	}
	g_bound.slots = std::move(slots);
	log::Debug("boca: {} malha(s) ligadas", hits.size());
	return true;
}

// R = Rz·Ry·Rx (graus).
void Rotation(const float* deg, float r[3][3])
{
	const float cx = std::cos(float(DegToRad(deg[0]))), sx = std::sin(float(DegToRad(deg[0])));
	const float cy = std::cos(float(DegToRad(deg[1]))), sy = std::sin(float(DegToRad(deg[1])));
	const float cz = std::cos(float(DegToRad(deg[2]))), sz = std::sin(float(DegToRad(deg[2])));
	const float m[3][3] = {{cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx},
		{sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx}, {-sy, cy * sx, cy * cx}};
	std::memcpy(r, m, sizeof(m));
}

void WriteBones()
{
	const NiTransform& hw = g_bound.head->m_worldTransform;
	for (size_t b = 0; b < g_bound.nodes.size(); ++b) {
		BonePose p;
		for (int s = 0; s < kShapes; ++s) {
			for (int i = 0; i < 3; ++i) {
				p.rot[i] += g_def.poses[s][b].rot[i] * g_weight[s];
				p.pos[i] += g_def.poses[s][b].pos[i] * g_weight[s];
			}
		}
		float r[3][3];
		Rotation(p.rot, r);
		const auto& pv = g_def.pivots[b];
		float t[3];
		for (int i = 0; i < 3; ++i) t[i] = pv[i] + p.pos[i] - (r[i][0] * pv[0] + r[i][1] * pv[1] + r[i][2] * pv[2]);
		NiNode* n = g_bound.nodes[b];
		n->m_localTransform.pos = NiPoint3(t[0], t[1], t[2]);
		n->m_localTransform.scale = 1.0f;
		// O mundo também, para valer já neste frame.
		float w[3];
		for (int i = 0; i < 3; ++i) {
			w[i] = hw.scale * (hw.rot.data[i][0] * t[0] + hw.rot.data[i][1] * t[1] + hw.rot.data[i][2] * t[2]);
			for (int j = 0; j < 3; ++j) {
				n->m_localTransform.rot.data[i][j] = r[i][j];
				n->m_worldTransform.rot.data[i][j] = hw.rot.data[i][0] * r[0][j] + hw.rot.data[i][1] * r[1][j] + hw.rot.data[i][2] * r[2][j];
			}
		}
		n->m_worldTransform.pos = NiPoint3(hw.pos.x + w[0], hw.pos.y + w[1], hw.pos.z + w[2]);
		n->m_worldTransform.scale = hw.scale;
	}
}

// ---- desenhos (plano B) ---------------------------------------------------------------------------------------------------

int g_drawn = 0;              // formato à mostra (0 = nenhum)
int64_t g_drawCheckAt = 0;
NiNode* g_drawRoot = nullptr;

// Deixa à mostra só o desenho pedido. Os outros ficam escondidos também com a boca por ossos.
void ShowDrawing(NiNode* root, int shape, int64_t now)
{
	if (shape == g_drawn && root == g_drawRoot && now < g_drawCheckAt) return;
	g_drawn = shape;
	g_drawRoot = root;
	g_drawCheckAt = now + 1000;
	EachGeometry(root, [&](BSGeometry* g) {
		if (!g->m_name) return;
		for (int s = 1; s < kShapes; ++s) {
			if (g_def.drawings[s].empty() || g_def.drawings[s] != g->m_name) continue;
			if (s == shape) g->m_flags &= ~UInt32(1);
			else g->m_flags |= 1;     // NiAVObject: escondido
		}
	});
}

// ---- rosto do jogo -----------------------------------------------------------------------------------------------------------

struct Face {
	UInt32 actor = 0;
	bool wrote = false;
	int expression = -1;
	int64_t at = 0, lineAt = 0;
	bool gameLine = false;    // o jogo está falando por ela: não encosta
} g_face;

bool SetKey(BSFaceGenAnimationData* d, int type, UInt32 index, float v)
{
	BSFaceGenKeyframeMultiple& k = d->keyFrames[type];
	if (!k.values || index >= k.count || k.count > 64) return false;
	k.values[index] = v;
	k.isUpdated = 0;
	return true;
}

void ApplyFace(Actor* a)
{
	FaceGen::GetSingleton()->isReset = 0;
	if (NiNode* face = a->GetFaceGenNiNode()) UpdateModelFace(face);
}

int ExpressionOf(const std::string& emotion)
{
	// Expressões de diálogo do jogo: raiva, medo, alegria, tristeza, surpresa.
	return emotion == "angry" ? 0 : emotion == "afraid" ? 1 : emotion == "happy" ? 2 : emotion == "sad" ? 3 : emotion == "surprised" ? 4 : -1;
}

void ReleaseFace(Actor* a)
{
	if (!g_face.wrote) return;
	if (a && a->formID == g_face.actor) {
		if (BSFaceGenAnimationData* d = a->GetFaceGenAnimationData()) {
			for (UInt32 i = 0; i < 16; ++i) SetKey(d, BSFaceGenAnimationData::kKeyframeType_Phoneme, i, 0.0f);
			if (g_face.expression >= 0) SetKey(d, BSFaceGenAnimationData::kKeyframeType_Expression, g_face.expression, 0.0f);
			ApplyFace(a);
		}
	}
	g_face = Face{};
}

void UpdateFace(Actor* a, const voice::Mouth& m, float total, int64_t now)
{
	if (g_face.wrote && g_face.actor != a->formID) g_face = Face{};
	if (!m.speaking && total <= 0.0f) return ReleaseFace(a);
	if (now - g_face.at < 25) return;
	g_face.at = now;
	if (now >= g_face.lineAt) {
		g_face.lineAt = now + 250;
		g_face.gameLine = !game::SubtitleFor(a->formID).empty();
	}
	if (g_face.gameLine) return ReleaseFace(a);
	BSFaceGenAnimationData* d = a->GetFaceGenAnimationData();
	if (!d || !a->GetFaceGenNiNode()) return;
	// Fonemas do jogo: 0 Aah, 1 BigAah, 5 Eee, 6 Eh, 8 I, 11 Oh, 12 OohQ.
	float p[16] = {};
	const auto& w = g_weight;
	p[6] = 0.5f * w[0] + 0.9f * w[2];
	p[0] = 0.3f * w[0] + 0.4f * w[1];
	p[1] = 0.7f * w[1];
	p[5] = 0.3f * w[2] + 0.8f * w[3];
	p[8] = 0.3f * w[3];
	p[11] = w[4];
	p[12] = w[5];
	for (UInt32 i = 0; i < 16; ++i) SetKey(d, BSFaceGenAnimationData::kKeyframeType_Phoneme, i, std::clamp(p[i], 0.0f, 1.0f));
	const int e = m.speaking ? ExpressionOf(m.emotion) : g_face.expression;
	if (e >= 0) SetKey(d, BSFaceGenAnimationData::kKeyframeType_Expression, e, 0.5f);
	if (g_face.expression >= 0 && g_face.expression != e) SetKey(d, BSFaceGenAnimationData::kKeyframeType_Expression, g_face.expression, 0.0f);
	g_face.expression = e;
	g_face.actor = a->formID;
	g_face.wrote = true;
	ApplyFace(a);
}

}  // namespace

void SetAvatar(const std::string& avatar)
{
	if (avatar == g_avatar) return;
	Unbind(NowMs());
	g_drawRoot = nullptr;
	g_avatar = avatar;
	Load(avatar);
}

void Reset()
{
	Unbind(NowMs());
	g_drawRoot = nullptr;
	g_face = Face{};
	g_weight = {};
}

void Update(Actor* a, int64_t now)
{
	std::erase_if(g_dead, [now](auto& d) {
		if (now < d.second) return false;
		d.first->DecRef();
		return true;
	});
	NiNode* root = a && game::InWorld() ? a->GetNiNode() : nullptr;
	if (g_bound.root && (g_bound.root != root || g_bound.actor != a->formID)) Unbind(now);
	if (!root) return;
	const voice::Mouth m = voice::CurrentMouth();
	if (m.paused) {
		g_lastMs = now;
		return;   // jogo parado: a boca também
	}
	const Config& cfg = Runtime::Get().config;
	const float total = UpdateWeights(m, now);

	if (g_avatar.empty()) {
		if (cfg.npcFace) UpdateFace(a, m, total, now);
		return;
	}
	if (g_face.wrote) ReleaseFace(a);
	if (!g_def.loaded) return;

	int drawing = 0;
	if (cfg.mouthMode == "texture" && total > 0.15f) {
		for (int s = 1; s < kShapes; ++s) {
			if (g_weight[s] > g_weight[drawing] || (!drawing && g_weight[s] >= g_weight[0])) drawing = s;
		}
		if (!drawing) drawing = int(voice::Shape::E);   // neutro: a boca entreaberta
	}
	ShowDrawing(root, drawing, now);

	if (cfg.mouthMode != "bones" || (!m.speaking && total <= 0.0f)) {
		if (g_bound.root) Unbind(now);
		return;
	}
	// Vestir de novo troca as malhas: confere a cada meio segundo.
	if (now >= g_checkAt) {
		g_checkAt = now + 500;
		bool ok = g_bound.root != nullptr;
		for (Slot& s : g_bound.slots) ok = ok && s.skin->m_ppkBones[s.index] == g_bound.nodes[s.bone] && s.skin->m_uiRefCount > 1;
		if (!ok) Bind(a, root, now);
	}
	if (g_bound.root) WriteBones();
}

}  // namespace mb::mouth
