// Cloth.cpp — física de tecido da companheira (ver Cloth.h).
//
// Momento da escrita: a bomba roda por tarefa do SKSE, uma vez por frame. Os ossos de saia vanilla (SkirtF/B/L/R)
// não são chaveados pelas animações, então a rotação local escrita aqui sobrevive e a passada de UpdateWorldData do
// motor propaga o mundo a partir dela. Além da local, a mundial dos ossos da cadeia também é escrita (vale já neste
// frame). As cápsulas usam a pose do frame (um frame de atraso) e são previstas pela velocidade do osso.
//
// Proteções: passo fixo de 1/60 s com acumulador (no máximo 4 passos por frame; frame de mais de 0,25 s = reinício),
// nada com o jogo pausado (menu que pausa), reinício em teleporte (raiz andou mais de 1 m num frame; correndo a 30 FPS são ~0,13 m), troca de célula,
// carregamento e troca de avatar; NaN ou distância absurda volta ao repouso; só com ela carregada e a até 40 m do
// jogador; custo medido (média a cada 10 s no log, nível debug). Só os ossos da companheira são tocados.

#include "Cloth.h"
#include "ClothSolver.h"

#include "Game.h"
#include "Log.h"
#include "Runtime.h"

#include "skse64/NiNodes.h"
#include "skse64/NiObjects.h"

#include <algorithm>
#include <filesystem>
#include <fstream>
#include <sstream>

namespace mb::cloth {

namespace {

using json = nlohmann::json;

// ---- vetores e matrizes (NiMatrix33: data[linha][coluna]; mundo = pai.rot * local.rot) ----

using solver::V3;
using solver::Cross;
using solver::Dot;
using solver::Finite;
using solver::Len;
using solver::Norm;
V3 FromNi(const NiPoint3& p) { return {p.x, p.y, p.z}; }

struct M3 {
	float m[3][3];
};
M3 FromNi(const NiMatrix33& r)
{
	M3 o;
	for (int i = 0; i < 3; ++i)
		for (int j = 0; j < 3; ++j) o.m[i][j] = r.data[i][j];
	return o;
}
void ToNi(const M3& a, NiMatrix33& r)
{
	for (int i = 0; i < 3; ++i)
		for (int j = 0; j < 3; ++j) r.data[i][j] = a.m[i][j];
}
M3 Mul(const M3& a, const M3& b)
{
	M3 o;
	for (int i = 0; i < 3; ++i)
		for (int j = 0; j < 3; ++j) o.m[i][j] = a.m[i][0] * b.m[0][j] + a.m[i][1] * b.m[1][j] + a.m[i][2] * b.m[2][j];
	return o;
}
V3 Mul(const M3& a, V3 v)
{
	return {a.m[0][0] * v.x + a.m[0][1] * v.y + a.m[0][2] * v.z, a.m[1][0] * v.x + a.m[1][1] * v.y + a.m[1][2] * v.z,
		a.m[2][0] * v.x + a.m[2][1] * v.y + a.m[2][2] * v.z};
}
M3 T(const M3& a)
{
	M3 o;
	for (int i = 0; i < 3; ++i)
		for (int j = 0; j < 3; ++j) o.m[i][j] = a.m[j][i];
	return o;
}
// Rotação que leva a direção a até b (Rodrigues).
M3 RotBetween(V3 a, V3 b)
{
	a = Norm(a);
	b = Norm(b);
	V3 v = Cross(a, b);
	float c = Dot(a, b);
	M3 r = {{{1, 0, 0}, {0, 1, 0}, {0, 0, 1}}};
	if (c > 0.99999f) return r;
	if (c < -0.9999f) return r;   // oposto: não gira (o limite de ângulo não deixa chegar aqui)
	float k = 1.0f / (1.0f + c);
	float vx[3][3] = {{0, -v.z, v.y}, {v.z, 0, -v.x}, {-v.y, v.x, 0}};
	for (int i = 0; i < 3; ++i)
		for (int j = 0; j < 3; ++j) {
			float vv = 0;
			for (int t = 0; t < 3; ++t) vv += vx[i][t] * vx[t][j];
			r.m[i][j] += vx[i][j] + vv * k;
		}
	return r;
}

// ---- definição (arquivo) e estado ----

constexpr size_t kMaxChains = 16;
constexpr size_t kMaxBones = 8;      // por cadeia
constexpr size_t kMaxLinks = 32;
constexpr size_t kMaxCapsules = 16;
using solver::kStep;

struct ChainDef {
	std::string name, root;
	std::vector<std::string> bones;
	float stiffness = 0.35f, damping = 0.25f, gravity = 1.0f, maxAngleDeg = 60.0f, radius = 1.5f;
};
struct LinkDef {
	int a = -1, b = -1;
	float stiffness = 0.3f;
};
struct CapsuleDef {
	std::string bone;
	float radius = 5.0f;
	V3 a, b;   // espaço local do osso
};

struct Chain {
	ChainDef def;
	NiAVObject* root = nullptr;
	std::vector<NiAVObject*> bones;
	std::vector<NiMatrix33> restLocal;   // rotação local original de cada osso (devolvida ao parar)
	std::vector<V3> restPos;             // translação local de cada osso (no pai)
	V3 tipLocal;                         // ponta além do último osso, no espaço dele
	solver::Sim sim;                     // partículas e parâmetros (ClothSolver.h)
	float maxTip = 0;                    // maior deslocamento da ponta desde o último log (depuração)
};
struct Capsule {
	CapsuleDef def;
	NiAVObject* bone = nullptr;
	V3 a, b, lastA, lastB;   // mundo
	bool hasLast = false;
};

struct State {
	std::string avatar;          // avatar cujo arquivo está carregado
	std::vector<ChainDef> chains;
	std::vector<LinkDef> links;
	std::vector<CapsuleDef> capsules;
	bool loaded = false;         // arquivo lido e válido

	UInt32 actor = 0;            // ossos ligados a este ator (e a este 3D)
	NiNode* root3d = nullptr;
	TESObjectCELL* cell = nullptr;
	std::vector<Chain> live;
	std::vector<Capsule> caps;
	bool bound = false;
	bool needReset = true;
	float acc = 0;
	int64_t lastMs = 0;
	V3 lastRootPos;
	// custo
	double costUs = 0;
	int frames = 0;
	int64_t costLogAt = 0;
	// [dev] cloth_reload: data de modificação do physics.json carregado e a próxima conferência
	std::filesystem::file_time_type loadedMtime{};
	int64_t reloadCheckAt = 0;
} g;

bool Enabled() { return Runtime::Get().config.clothPhysics; }

float Clamp01(float v) { return std::isfinite(v) ? std::clamp(v, 0.0f, 1.0f) : 0.0f; }

std::string PhysicsPath(const std::string& avatar)
{
	return "Data\\Meshes\\modbridge\\avatar\\" + avatar + "\\" + avatar + ".physics.json";
}

bool ParseV3(const json& j, V3& out)
{
	if (!j.is_array() || j.size() != 3) return false;
	for (auto& x : j)
		if (!x.is_number()) return false;
	out = {j[0].get<float>(), j[1].get<float>(), j[2].get<float>()};
	return Finite(out) && Len(out) < 1000.0f;
}

void Load(const std::string& avatar)
{
	g.chains.clear();
	g.links.clear();
	g.capsules.clear();
	g.loaded = false;
	g.avatar = avatar;
	if (avatar.empty()) return;
	std::string path = PhysicsPath(avatar);
	std::error_code ec;
	g.loadedMtime = std::filesystem::last_write_time(path, ec);
	std::ifstream f(path, std::ios::binary);
	if (!f) {
		log::Debug("tecido: sem {} (avatar sem física)", path);
		return;
	}
	std::stringstream ss;
	ss << f.rdbuf();
	if (ss.str().size() > 256 * 1024) {
		log::Warn("tecido: {} maior que 256 KiB; ignorado", path);
		return;
	}
	json j = json::parse(ss.str(), nullptr, false);
	if (j.is_discarded() || !j.is_object()) {
		log::Warn("tecido: {} não é JSON válido; sem física", path);
		return;
	}
	if (j.value("versao", 0) != 1) {
		log::Warn("tecido: {}: versao {} não suportada (só 1); sem física", path, j.value("versao", 0));
		return;
	}
	std::map<std::string, int> chainIndex;
	if (j.contains("cadeias") && j["cadeias"].is_array()) {
		for (auto& c : j["cadeias"]) {
			if (g.chains.size() >= kMaxChains) {
				log::Warn("tecido: {}: mais de {} cadeias; o resto foi ignorado", path, kMaxChains);
				break;
			}
			if (!c.is_object() || !c.contains("ossos") || !c["ossos"].is_array()) {
				log::Warn("tecido: {}: cadeia sem \"ossos\"; ignorada", path);
				continue;
			}
			ChainDef d;
			d.name = c.value("nome", std::string("cadeia") + std::to_string(g.chains.size()));
			d.root = c.value("raiz", std::string());
			for (auto& b : c["ossos"]) {
				if (b.is_string() && d.bones.size() < kMaxBones) d.bones.push_back(b.get<std::string>());
			}
			auto num = [&](const char* k, float def) {
				return c.contains(k) && c[k].is_number() ? c[k].get<float>() : def;
			};
			d.stiffness = Clamp01(num("rigidez", d.stiffness));
			d.damping = Clamp01(num("amortecimento", d.damping));
			d.gravity = std::clamp(num("gravidade", d.gravity), -4.0f, 4.0f);
			d.maxAngleDeg = std::clamp(num("angulo_max_graus", d.maxAngleDeg), 0.0f, 175.0f);
			d.radius = std::clamp(num("raio", d.radius), 0.0f, 50.0f);
			if (d.bones.empty() || d.root.empty()) {
				log::Warn("tecido: {}: cadeia \"{}\" sem raiz ou ossos; ignorada", path, d.name);
				continue;
			}
			chainIndex[d.name] = int(g.chains.size());
			g.chains.push_back(std::move(d));
		}
	}
	if (j.contains("elos") && j["elos"].is_array()) {
		for (auto& e : j["elos"]) {
			if (g.links.size() >= kMaxLinks) break;
			if (!e.is_object()) continue;
			auto a = chainIndex.find(e.value("a", std::string()));
			auto b = chainIndex.find(e.value("b", std::string()));
			if (a == chainIndex.end() || b == chainIndex.end() || a->second == b->second) {
				log::Warn("tecido: {}: elo com cadeia inexistente; ignorado", path);
				continue;
			}
			LinkDef l;
			l.a = a->second;
			l.b = b->second;
			l.stiffness = Clamp01(e.contains("rigidez") && e["rigidez"].is_number() ? e["rigidez"].get<float>() : 0.3f);
			g.links.push_back(l);
		}
	}
	if (j.contains("capsulas") && j["capsulas"].is_array()) {
		for (auto& c : j["capsulas"]) {
			if (g.capsules.size() >= kMaxCapsules) break;
			if (!c.is_object() || !c.contains("osso") || !c["osso"].is_string()) continue;
			CapsuleDef d;
			d.bone = c["osso"].get<std::string>();
			d.radius = std::clamp(c.contains("raio") && c["raio"].is_number() ? c["raio"].get<float>() : 5.0f, 0.0f, 60.0f);
			if ((c.contains("a") && !ParseV3(c["a"], d.a)) || (c.contains("b") && !ParseV3(c["b"], d.b))) {
				log::Warn("tecido: {}: cápsula de \"{}\" com a/b inválido; ignorada", path, d.bone);
				continue;
			}
			g.capsules.push_back(d);
		}
	}
	g.loaded = !g.chains.empty();
	log::Info("tecido: {}: {} cadeia(s), {} elo(s), {} cápsula(s)", path, g.chains.size(), g.links.size(), g.capsules.size());
}

NiAVObject* FindBone(NiNode* root, const std::string& name)
{
	if (!root || name.empty()) return nullptr;
	BSFixedString s(name.c_str());
	NiAVObject* o = root->GetObjectByName(&s.data);
	s.Release();
	return o;
}

// Devolve os ossos à rotação original (só se o 3D ligado ainda é o dela: com o 3D trocado/descarregado os ponteiros
// não valem mais) e solta os ponteiros.
void Unbind()
{
	TESForm* f = g.actor ? LookupFormByID(g.actor) : nullptr;
	Actor* a = f ? DYNAMIC_CAST(f, TESForm, Actor) : nullptr;
	bool same3d = a && g.root3d && a->GetNiNode() == g.root3d;
	if (g.bound && same3d) {
		for (auto& c : g.live) {
			for (size_t i = 0; i < c.bones.size(); ++i) {
				if (c.bones[i]) c.bones[i]->m_localTransform.rot = c.restLocal[i];
			}
		}
	}
	g.live.clear();
	g.caps.clear();
	g.bound = false;
	g.root3d = nullptr;
	g.actor = 0;
	g.needReset = true;
}

bool Bind(Actor* a, NiNode* root3d)
{
	Unbind();
	g.actor = a->formID;
	g.root3d = root3d;
	g.cell = a->parentCell;
	for (auto& d : g.chains) {
		Chain c;
		c.def = d;
		c.sim.def = {d.stiffness, d.damping, d.gravity, d.maxAngleDeg, d.radius};
		c.root = FindBone(root3d, d.root);
		if (!c.root) {
			log::Warn("tecido: osso raiz \"{}\" não existe no esqueleto; cadeia \"{}\" ignorada", d.root, d.name);
			continue;
		}
		bool ok = true;
		for (auto& name : d.bones) {
			NiAVObject* b = FindBone(root3d, name);
			if (!b) {
				log::Warn("tecido: osso \"{}\" não existe no esqueleto; cadeia \"{}\" ignorada", name, d.name);
				ok = false;
				break;
			}
			c.bones.push_back(b);
			c.restLocal.push_back(b->m_localTransform.rot);
			c.restPos.push_back(FromNi(b->m_localTransform.pos));
		}
		if (!ok) continue;
		// Ponta: o último segmento repetido no espaço do último osso (sem filho que diga onde a saia acaba).
		V3 lastSeg = c.restPos.size() >= 2 ? c.restPos.back() : V3{0, 0, -8};
		if (Len(lastSeg) < 0.5f) lastSeg = {0, 0, -8};
		c.tipLocal = Mul(T(FromNi(c.restLocal.back())), lastSeg);
		g.live.push_back(std::move(c));
	}
	for (auto& d : g.capsules) {
		Capsule cp;
		cp.def = d;
		cp.bone = FindBone(root3d, d.bone);
		if (!cp.bone) {
			log::Warn("tecido: osso de cápsula \"{}\" não existe; cápsula ignorada", d.bone);
			continue;
		}
		g.caps.push_back(cp);
	}
	g.bound = !g.live.empty();
	g.needReset = true;
	log::Info("tecido: {} cadeia(s) e {} cápsula(s) ligadas à companheira", g.live.size(), g.caps.size());
	return g.bound;
}

// Pose de repouso no mundo (posições de cada partícula) a partir do mundo atual da raiz e das rotações originais.
void RestPose(const Chain& c, std::vector<V3>& out, std::vector<M3>* worldRots = nullptr)
{
	const NiTransform& rw = c.root->m_worldTransform;
	M3 rot = FromNi(rw.rot);
	V3 pos = FromNi(rw.pos);
	float scale = rw.scale;
	out.clear();
	if (worldRots) worldRots->clear();
	for (size_t i = 0; i < c.bones.size(); ++i) {
		pos = pos + Mul(rot, c.restPos[i] * scale);
		rot = Mul(rot, FromNi(c.restLocal[i]));
		out.push_back(pos);
		if (worldRots) worldRots->push_back(rot);
	}
	out.push_back(pos + Mul(rot, c.tipLocal * scale));
}

void ResetChains()
{
	for (auto& c : g.live) {
		std::vector<V3> rest;
		RestPose(c, rest);
		solver::Reset(c.sim, rest);
	}
	for (auto& cp : g.caps) cp.hasLast = false;
	g.acc = 0;
	g.needReset = false;
}

void UpdateCapsules(float frameDt)
{
	for (auto& cp : g.caps) {
		const NiTransform& w = cp.bone->m_worldTransform;
		M3 r = FromNi(w.rot);
		V3 a = FromNi(w.pos) + Mul(r, cp.def.a * w.scale);
		V3 b = FromNi(w.pos) + Mul(r, cp.def.b * w.scale);
		// Previsão pelo movimento do osso (a pose é do frame anterior): metade do deslocamento do último frame.
		V3 va = cp.hasLast ? a - cp.lastA : V3{}, vb = cp.hasLast ? b - cp.lastB : V3{};
		cp.lastA = a;
		cp.lastB = b;
		cp.hasLast = true;
		if (Len(va) > 200.0f || Len(vb) > 200.0f) va = vb = V3{};   // teleporte
		cp.a = a + va * 0.5f;
		cp.b = b + vb * 0.5f;
		(void)frameDt;
	}
}

void Step()
{
	std::vector<solver::Sim*> sims;
	std::vector<std::vector<V3>> rests(g.live.size());
	std::vector<solver::Link> links;
	std::vector<solver::Capsule> caps;
	for (size_t i = 0; i < g.live.size(); ++i) {
		RestPose(g.live[i], rests[i]);
		sims.push_back(&g.live[i].sim);
	}
	for (auto& l : g.links) links.push_back({l.a, l.b, l.stiffness});
	for (auto& cp : g.caps) caps.push_back({cp.a, cp.b, cp.def.radius});
	solver::Step(sims, rests, links, caps);
	for (size_t i = 0; i < g.live.size(); ++i) {
		g.live[i].maxTip = std::max(g.live[i].maxTip, solver::TipOffset(g.live[i].sim, rests[i]));
	}
}

// Escreve as rotações: cada osso gira da direção de repouso para a simulada (no mundo), convertido para local.
void Write()
{
	std::vector<V3> rest;
	std::vector<M3> restRot;
	for (auto& c : g.live) {
		RestPose(c, rest, &restRot);
		M3 parentRot = FromNi(c.root->m_worldTransform.rot);
		V3 parentPos = FromNi(c.root->m_worldTransform.pos);
		float scale = c.root->m_worldTransform.scale;
		for (size_t i = 0; i < c.bones.size(); ++i) {
			V3 pos = parentPos + Mul(parentRot, c.restPos[i] * scale);
			M3 q = RotBetween(rest[i + 1] - rest[i], c.sim.p[i + 1] - c.sim.p[i]);
			M3 world = Mul(q, restRot[i]);
			M3 local = Mul(T(parentRot), world);
			NiAVObject* b = c.bones[i];
			ToNi(local, b->m_localTransform.rot);
			ToNi(world, b->m_worldTransform.rot);
			b->m_worldTransform.pos = NiPoint3(pos.x, pos.y, pos.z);
			parentRot = world;
			parentPos = pos;
		}
	}
}

bool Sane()
{
	for (auto& c : g.live) {
		if (!solver::Sane(c.sim)) return false;
	}
	return true;
}

bool GamePaused()
{
	MenuManager* mm = MenuManager::GetSingleton();
	// MenuManager::numPauseGame (+0x160, privado no cabeçalho do SKSE): quantos menus abertos pausam o jogo.
	return mm && *reinterpret_cast<const UInt32*>(reinterpret_cast<const uint8_t*>(mm) + 0x160) > 0;
}

}  // namespace

void SetAvatar(const std::string& avatar)
{
	if (avatar == g.avatar) return;   // o mesmo avatar vestido de novo (vigia, carregar): segue a simulação
	Unbind();
	Load(avatar);
}

void Reset()
{
	Unbind();
}

void Update(Actor* a, int64_t now)
{
	// [dev] cloth_reload: confere o physics.json a cada 1 s e, se mudou, lê de novo e religa (regular rigidez e
	// amortecimento em jogo sem reiniciar). Também volta a tentar um arquivo que estava inválido.
	if (Runtime::Get().config.devClothReload && !g.avatar.empty() && now >= g.reloadCheckAt) {
		g.reloadCheckAt = now + 1000;
		std::error_code ec;
		auto mtime = std::filesystem::last_write_time(PhysicsPath(g.avatar), ec);
		if (!ec && mtime != g.loadedMtime) {
			std::string avatar = g.avatar;
			Unbind();
			Load(avatar);
			log::Info("tecido: [dev] {} recarregado ({})", PhysicsPath(avatar), g.loaded ? "ok" : "inválido");
		}
	}
	if (!Enabled() || !g.loaded) {
		if (g.bound) Unbind();
		return;
	}
	float dt = g.lastMs ? float(now - g.lastMs) / 1000.0f : 0.0f;
	g.lastMs = now;
	if (!a || !game::InWorld() || GamePaused()) return;
	NiNode* root3d = a->GetNiNode();
	if (!root3d) {
		if (g.bound) Unbind();
		return;
	}
	PlayerCharacter* p = game::Player();
	if (p && game::DistanceM(a, p) > 40.0) return;
	if (!g.bound || g.actor != a->formID || g.root3d != root3d) {
		if (!Bind(a, root3d)) {
			g.loaded = false;   // nada ligou: não tenta de novo até trocar de avatar
			return;
		}
	}
	auto t0 = std::chrono::steady_clock::now();
	V3 rootPos = FromNi(root3d->m_worldTransform.pos);
	if (a->parentCell != g.cell || Len(rootPos - g.lastRootPos) > 70.0f || dt > 0.25f) {
		g.cell = a->parentCell;
		g.needReset = true;
	}
	g.lastRootPos = rootPos;
	UpdateCapsules(dt);
	if (g.needReset) ResetChains();
	g.acc = std::min(g.acc + dt, 4 * kStep);
	while (g.acc >= kStep) {
		Step();
		g.acc -= kStep;
	}
	if (!Sane()) {
		log::Warn("tecido: valor inválido na simulação; cadeias de volta ao repouso");
		ResetChains();
	}
	Write();
	g.costUs += std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - t0).count();
	++g.frames;
	if (now >= g.costLogAt) {
		if (g.frames > 0 && g.costLogAt) {
			log::Debug("tecido: {:.1f} µs por frame (média de {} frames)", g.costUs / g.frames, g.frames);
			// Maior deslocamento da ponta de cada cadeia em relação ao repouso nos últimos 10 s (unidades; 70 = 1 m).
			std::string tips;
			for (auto& c : g.live) {
				tips += std::format("{}{}={:.1f}", tips.empty() ? "" : " ", c.def.name, c.maxTip);
				c.maxTip = 0;
			}
			log::Debug("tecido: ponta máx. (u) {}", tips);
		}
		g.costUs = 0;
		g.frames = 0;
		g.costLogAt = now + 10000;
	}
}

}  // namespace mb::cloth
