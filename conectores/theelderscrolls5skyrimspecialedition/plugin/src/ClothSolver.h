// ClothSolver.h — núcleo da física de tecido (Cloth.cpp), sem nada do jogo: vetores, um passo fixo do solver e as
// medidas. Separado para o teste isolado (tests/cloth_solver_test.cpp) rodar o mesmo código fora do jogo.
//
// Um passo (kStep = 1/60 s), por cadeia, partícula a partícula a partir da raiz (a partícula 0 segue o osso):
//   1. inércia (Verlet, velocidade × (1 − amortecimento)) + gravidade;
//   2. rigidez: puxa a fração `stiffness` do caminho até a pose de repouso;
//   3. cone: a direção do segmento fica a até `maxAngleDeg` da direção de repouso; comprimento do segmento fixo;
// depois os elos entre cadeias vizinhas e o comprimento de novo; o limite do deslize lateral; e por último a colisão com as
// cápsulas (atravessar o corpo é o pior erro; o comprimento que a colisão estica volta no passo seguinte). A colisão
// empurra para FORA do corpo (radial), não pelo caminho mais curto: a saia passa por cima da perna em vez de escorregar
// para o vão entre as duas. E testa também o pano ENTRE as colunas ligadas: a coxa que avança passa bem no meio delas.
// O mesmo algoritmo, na mesma ordem, está em tools/mb-avatar/mb_avatar/cloth.py (a prévia): mude os dois juntos.
#pragma once

#include <algorithm>
#include <cmath>
#include <vector>

namespace mb::cloth::solver {

constexpr float kStep = 1.0f / 60.0f;
constexpr float kGravity = 686.0f;   // 9,8 m/s² em unidades do jogo (70 por metro)

struct V3 {
	float x = 0, y = 0, z = 0;
};
inline V3 operator+(V3 a, V3 b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
inline V3 operator-(V3 a, V3 b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
inline V3 operator*(V3 a, float s) { return {a.x * s, a.y * s, a.z * s}; }
inline float Dot(V3 a, V3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
inline V3 Cross(V3 a, V3 b) { return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; }
inline float Len(V3 a) { return std::sqrt(Dot(a, a)); }
inline V3 Norm(V3 a)
{
	float l = Len(a);
	return l > 1e-6f ? a * (1.0f / l) : V3{0, 0, -1};
}
inline bool Finite(V3 a) { return std::isfinite(a.x) && std::isfinite(a.y) && std::isfinite(a.z); }
inline double DegToRadD(double d) { return d * 3.14159265358979323846 / 180.0; }

struct Params {
	float stiffness = 0.35f, damping = 0.25f, gravity = 1.0f, maxAngleDeg = 60.0f, radius = 1.5f;
};
struct Sim {
	Params def;
	std::vector<V3> p, prev;   // partículas: 0 = início do osso 0 ... n = ponta
	std::vector<float> len;    // comprimento de cada segmento (repouso)
};
struct Link {
	int a = -1, b = -1;
	float stiffness = 0.3f;
};
struct Capsule {
	V3 a, b;   // mundo
	float radius = 5.0f;
};

// Começa na pose de repouso, parada.
inline void Reset(Sim& s, const std::vector<V3>& rest)
{
	s.p = rest;
	s.prev = rest;
	s.len.assign(rest.size(), 0.0f);
	for (size_t i = 1; i < rest.size(); ++i) s.len[i] = Len(rest[i] - rest[i - 1]);
}

// Empurra p para fora das cápsulas (raio da cápsula + raio da partícula). Devolve o empurrão total.
inline V3 Collide(V3& p, float radius, const std::vector<Capsule>& caps)
{
	V3 start = p;
	for (auto& cp : caps) {
		V3 ab = cp.b - cp.a;
		float t = Dot(ab, ab) > 1e-6f ? std::clamp(Dot(p - cp.a, ab) / Dot(ab, ab), 0.0f, 1.0f) : 0.0f;
		V3 q = cp.a + ab * t;
		V3 d = p - q;
		float min = cp.radius + radius;
		float l = Len(d);
		if (l < min) p = q + (l > 1e-4f ? d * (1.0f / l) : V3{0, 0, -1}) * min;
	}
	return p - start;
}

constexpr float kLateral = 4.0f;   // quanto uma coluna pode deslizar de lado, em unidades (o anel de tecido segura)
constexpr int kExitSteps = 8;
constexpr float kHardConeDeg = 10.0f;   // graus além de maxAngleDeg que a colisão ainda pode abrir
constexpr float kMaxStretch = 1.15f;    // quanto a colisão pode esticar um segmento
constexpr float kPanelT[] = {0.25f, 0.5f, 0.75f};   // pontos testados no pano entre duas colunas ligadas

// Tira p das cápsulas andando só na direção u (unitária, para fora do corpo). Devolve o empurrão total.
inline V3 Exit(V3& p, V3 u, float radius, const std::vector<Capsule>& caps)
{
	V3 start = p;
	for (int step = 0; step < kExitSteps; ++step) {
		float worst = 1e-3f, dirn = 1.0f;
		for (auto& cp : caps) {
			V3 ab = cp.b - cp.a;
			float t = Dot(ab, ab) > 1e-6f ? std::clamp(Dot(p - cp.a, ab) / Dot(ab, ab), 0.0f, 1.0f) : 0.0f;
			V3 d = p - (cp.a + ab * t);
			float l = Len(d), in = cp.radius + radius - l;
			if (in > worst) {
				worst = in;
				dirn = l > 1e-4f ? Dot(d, u) / l : 0.0f;
			}
		}
		if (worst <= 1e-3f) break;
		p = p + u * (worst / std::max(dirn, 0.35f));
	}
	return p - start;
}

// Quanto p ainda está dentro da cápsula mais funda (0 = fora de todas).
inline float Penetration(V3 p, float radius, const std::vector<Capsule>& caps)
{
	float worst = 0;
	for (auto& cp : caps) {
		V3 ab = cp.b - cp.a;
		float t = Dot(ab, ab) > 1e-6f ? std::clamp(Dot(p - cp.a, ab) / Dot(ab, ab), 0.0f, 1.0f) : 0.0f;
		float in = cp.radius + radius - Len(p - (cp.a + ab * t));
		worst = std::max(worst, in);
	}
	return worst;
}

// Um passo de kStep para todas as cadeias. rests[i] = pose de repouso (mundo) da cadeia i neste passo.
inline void Step(std::vector<Sim*>& chains, const std::vector<std::vector<V3>>& rests, const std::vector<Link>& links,
	const std::vector<Capsule>& caps)
{
	for (size_t ci = 0; ci < chains.size(); ++ci) {
		Sim& c = *chains[ci];
		const std::vector<V3>& rest = rests[ci];
		const float damp = 1.0f - c.def.damping;
		const V3 grav = {0, 0, -kGravity * c.def.gravity * kStep * kStep};
		c.p[0] = rest[0];
		c.prev[0] = rest[0];
		for (size_t i = 1; i < c.p.size(); ++i) {
			V3 v = (c.p[i] - c.prev[i]) * damp;
			c.prev[i] = c.p[i];
			c.p[i] = c.p[i] + v + grav;
			c.p[i] = c.p[i] + (rest[i] - c.p[i]) * c.def.stiffness;
		}
		const float maxCos = float(std::cos(DegToRadD(c.def.maxAngleDeg)));
		const float maxSin = float(std::sin(DegToRadD(c.def.maxAngleDeg)));
		for (size_t i = 1; i < c.p.size(); ++i) {
			V3 restDir = Norm(rest[i] - rest[i - 1]);
			V3 dir = Norm(c.p[i] - c.p[i - 1]);
			if (Dot(dir, restDir) < maxCos) {
				// Puxa a direção para a borda do cone em volta da direção de repouso.
				V3 axis = Norm(dir - restDir * Dot(dir, restDir));
				dir = Norm(restDir * maxCos + axis * maxSin);
			}
			c.p[i] = c.p[i - 1] + dir * c.len[i];
		}
	}
	// Elos: cadeias vizinhas, partícula a partícula, puxadas para a distância de repouso entre elas.
	for (auto& l : links) {
		if (l.a < 0 || l.b < 0 || l.a >= int(chains.size()) || l.b >= int(chains.size())) continue;
		Sim& A = *chains[l.a];
		Sim& B = *chains[l.b];
		size_t n = std::min(A.p.size(), B.p.size());
		for (size_t i = 1; i < n; ++i) {
			float restD = Len(rests[l.a][i] - rests[l.b][i]);
			V3 d = B.p[i] - A.p[i];
			float cur = Len(d);
			if (cur < 1e-4f) continue;
			V3 corr = d * ((cur - restD) / cur * 0.5f * l.stiffness);
			A.p[i] = A.p[i] + corr;
			B.p[i] = B.p[i] - corr;
		}
	}
	// Comprimento de novo (os elos esticam), mantendo a direção de cada segmento.
	if (!links.empty()) {
		for (Sim* c : chains) {
			for (size_t i = 1; i < c->p.size(); ++i) c->p[i] = c->p[i - 1] + Norm(c->p[i] - c->p[i - 1]) * c->len[i];
		}
	}
	// Centro do anel de colunas em cada altura (repouso): a direção "para fora" de cada partícula sai dele.
	size_t rings = rests.empty() ? 0 : rests[0].size();
	for (auto& r : rests) rings = std::min(rings, r.size());
	std::vector<V3> mid(rings);
	for (size_t i = 0; i < rings; ++i) {
		for (auto& r : rests) mid[i] = mid[i] + r[i];
		mid[i] = mid[i] * (1.0f / float(rests.size()));
	}
	const bool ring = chains.size() > 1;   // uma cadeia só não tem "para fora"
	for (size_t ci = 0; ring && ci < chains.size(); ++ci) {
		Sim& c = *chains[ci];
		for (size_t i = 1; i < rings; ++i) {
			V3 u = Norm(rests[ci][i] - mid[i]);
			V3 side = Norm(Cross(Norm(rests[ci][i] - rests[ci][i - 1]), u));
			float x = Dot(c.p[i] - rests[ci][i], side);
			V3 fix = side * (std::clamp(x, -kLateral, kLateral) - x);
			c.p[i] = c.p[i] + fix;
			c.prev[i] = c.prev[i] + fix;
		}
	}
	for (auto& l : links) {
		if (caps.empty() || l.a < 0 || l.b < 0 || l.a >= int(chains.size()) || l.b >= int(chains.size())) continue;
		Sim& A = *chains[l.a];
		Sim& B = *chains[l.b];
		for (size_t i = 1; i < rings; ++i) {
			V3 da = rests[l.a][i] - mid[i], db = rests[l.b][i] - mid[i];
			for (float t : kPanelT) {
				// O pano fica no arco entre as colunas, não na corda.
				V3 chord = da * (1 - t) + db * t;
				float cl = Len(chord), rad = Len(da) * (1 - t) + Len(db) * t;
				V3 off = cl > 1e-3f ? chord * (rad / cl - 1) : V3{};
				V3 q = A.p[i] * (1 - t) + B.p[i] * t + off;
				float amount = Len(Exit(q, Norm(chord), 0.5f * (A.def.radius + B.def.radius), caps));
				if (amount <= 0) continue;
				// Cada coluna sai na SUA direção para fora: levada pela diagonal, ela escorregaria de lado.
				float n = (1 - t) * (1 - t) + t * t;
				V3 ma = Norm(da) * (amount * (1 - t) / n), mb = Norm(db) * (amount * t / n);
				A.p[i] = A.p[i] + ma;
				A.prev[i] = A.prev[i] + ma;
				B.p[i] = B.p[i] + mb;
				B.prev[i] = B.prev[i] + mb;
			}
		}
	}
	// Colisão por último, em 2 passadas (cápsulas vizinhas: coxa com coxa). O empurrão também vai para prev: a correção
	// não vira velocidade no Verlet (sem isso, com amortecimento baixo, a saia quica na coxa e treme parada).
	if (!caps.empty()) {
		for (size_t ci = 0; ci < chains.size(); ++ci) {
			Sim* c = chains[ci];
			for (size_t i = 1; i < c->p.size(); ++i) {
				if (ring && i < rings) {
					V3 push = Exit(c->p[i], Norm(rests[ci][i] - mid[i]), c->def.radius, caps);
					c->prev[i] = c->prev[i] + push;
				}
				for (int pass = 0; pass < 2; ++pass) {
					V3 push = Collide(c->p[i], c->def.radius, caps);
					c->prev[i] = c->prev[i] + push;
				}
			}
		}
	}
	// Teto rígido: nem a colisão levanta a barra além do cone (+ kHardConeDeg) ou estica demais o segmento. Em cima da
	// coxa quem cobre a perna são os pesos dela na malha, não a coluna.
	for (size_t ci = 0; ci < chains.size(); ++ci) {
		Sim& c = *chains[ci];
		const double hard = DegToRadD(std::min(c.def.maxAngleDeg + kHardConeDeg, 180.0f));
		const float hardCos = float(std::cos(hard)), hardSin = float(std::sin(hard));
		for (size_t i = 1; i < c.p.size(); ++i) {
			V3 start = c.p[i];
			V3 restDir = Norm(rests[ci][i] - rests[ci][i - 1]);
			V3 dir = Norm(c.p[i] - c.p[i - 1]);
			if (Dot(dir, restDir) < hardCos) {
				V3 axis = Norm(dir - restDir * Dot(dir, restDir));
				c.p[i] = c.p[i - 1] + Norm(restDir * hardCos + axis * hardSin) * c.len[i];
			} else if (Len(c.p[i] - c.p[i - 1]) > kMaxStretch * c.len[i]) {
				c.p[i] = c.p[i - 1] + dir * (kMaxStretch * c.len[i]);
			} else {
				continue;
			}
			c.prev[i] = c.prev[i] + (c.p[i] - start);
		}
	}
}

// Valores sãos: finitos e a menos de 2000 unidades da raiz.
inline bool Sane(const Sim& c)
{
	for (size_t i = 0; i < c.p.size(); ++i) {
		if (!Finite(c.p[i]) || (i > 0 && Len(c.p[i] - c.p[0]) > 2000.0f)) return false;
	}
	return true;
}

// Deslocamento da ponta em relação à pose de repouso (a medida do log de depuração).
inline float TipOffset(const Sim& c, const std::vector<V3>& rest)
{
	return c.p.empty() ? 0.0f : Len(c.p.back() - rest.back());
}

}  // namespace mb::cloth::solver
