// cloth_solver_test — teste isolado do solver de tecido (src/ClothSolver.h), fora do jogo.
//
// Uma saia de 4 cadeias (frente, trás, esquerda, direita; 4 ossos de 8 unidades cada) com elos entre vizinhas e duas
// cápsulas de coxa que balançam ao andar. A raiz segue um roteiro: parada 3 s, anda 3 s (1,5 m/s), vira 180° andando,
// corre 2 s (4 m/s), para de repente, parada 5 s com um soluço de FPS (quadro de 0,2 s e outro de 0,4 s), teleporte
// de 60 unidades (abaixo do limite de reinício do plugin, 70; o solver tem de aguentar sozinho), parada 5 s e teleporte
// de 3000 unidades (o plugin reinicia). Quadros de 1/30, 1/60 e 1/144 s com o mesmo acumulador do Cloth.cpp (passo
// fixo de 1/60, no máximo 4 passos por quadro; quadro > 0,25 s ou raiz > 70 unidades num quadro = reinício).
//
// Passa quando, para cada conjunto de parâmetros e cada FPS: valores sempre sãos; nenhuma partícula dentro de uma
// cápsula depois do passo (fora do 1 s que segue o teleporte de 60 u, impresso à parte: "pen_tp"); parada sem tremor (no último 1 s parada, a ponta anda < 0,05 unidade por quadro); depois do
// teleporte de 60 u ela assenta em até 5 s (último 1 s sem tremor). Imprime a ponta máxima andando/correndo e o erro de
// comprimento, para comparar os parâmetros macios com os atuais.
#include "ClothSolver.h"

#include <cmath>
#include <cstdio>
#include <string>
#include <vector>

using namespace mb::cloth::solver;

namespace {

constexpr double kPi = 3.14159265358979323846;

struct Body {
	V3 pos{0, 0, 0};
	double yaw = 0;      // radianos; frente = +y girado
	double legSwing = 0; // radianos (coxas para frente/trás)
};

V3 RotZ(V3 v, double yaw)
{
	float c = float(std::cos(yaw)), s = float(std::sin(yaw));
	return {v.x * c - v.y * s, v.x * s + v.y * c, v.z};
}

// Pose de repouso das 4 cadeias (mundo).
std::vector<std::vector<V3>> Rests(const Body& b)
{
	std::vector<std::vector<V3>> out;
	for (int k = 0; k < 4; ++k) {
		double phi = k * kPi / 2.0;   // 0 frente, 90 esquerda, 180 trás, 270 direita
		V3 outward{float(-std::sin(phi)), float(std::cos(phi)), 0};
		V3 start = outward * 14.0f + V3{0, 0, 100};   // cintura de raio 14 (a saia começa fora das coxas)
		V3 dir = Norm(outward * 0.25f + V3{0, 0, -1});
		std::vector<V3> r;
		for (int i = 0; i <= 4; ++i) r.push_back(b.pos + RotZ(start + dir * (8.0f * i), b.yaw));
		out.push_back(r);
	}
	return out;
}

// Coxas: quadril (±7, 0, 95) → joelho 40 unidades abaixo, raio 5 (vão de 14 entre os eixos: cabe uma partícula de
// raio 1,5 entre elas), balançando em volta do eixo x (frente/trás).
std::vector<Capsule> Thighs(const Body& b)
{
	std::vector<Capsule> caps;
	for (int side = -1; side <= 1; side += 2) {
		double sw = b.legSwing * side;
		V3 hip{float(7 * side), 0, 95};
		V3 knee = hip + V3{0, float(std::sin(sw) * 40), float(-std::cos(sw) * 40)};
		caps.push_back({b.pos + RotZ(hip, b.yaw), b.pos + RotZ(knee, b.yaw), 5.0f});
	}
	return caps;
}

struct Result {
	bool ok = true;
	std::string why;
	float tipWalk = 0, tipRun = 0, tremorStill = 0, tremorAfterTp = 0, maxPen = 0, penTp = 0, maxLenErr = 0;
	double lenErrAt = 0;
};

Result Run(Params prm, double frameDt)
{
	Result res;
	std::vector<Sim> sims(4);
	for (auto& s : sims) s.def = prm;
	std::vector<Sim*> ptrs;
	for (auto& s : sims) ptrs.push_back(&s);
	std::vector<Link> links = {{0, 1, 0.3f}, {1, 2, 0.3f}, {2, 3, 0.3f}, {3, 0, 0.3f}};
	Body b;
	auto reset = [&] {
		auto r = Rests(b);
		for (int k = 0; k < 4; ++k) Reset(sims[k], r[k]);
	};
	reset();
	float acc = 0;
	V3 lastRoot = b.pos;
	std::vector<V3> lastTip(4);
	bool hadLast = false;
	double t = 0;
	bool hitch1 = false, hitch2 = false, tp1 = false, tp2 = false;
	while (t < 23.0) {
		double dt = frameDt;
		if (!hitch1 && t >= 12.0) { dt = 0.2; hitch1 = true; }
		else if (!hitch2 && t >= 13.0) { dt = 0.4; hitch2 = true; }
		t += dt;
		// Roteiro da raiz.
		double speed = 0;
		if (t >= 3 && t < 8) speed = 105;        // anda (1,5 m/s)
		else if (t >= 8 && t < 10) speed = 280;  // corre (4 m/s)
		if (t >= 6 && t < 8) b.yaw += kPi / 2.0 * dt;   // vira 180° em 2 s
		V3 fwd = RotZ({0, 1, 0}, b.yaw);
		b.pos = b.pos + fwd * float(speed * dt);
		b.legSwing = speed > 0 ? 0.44 * std::sin(2 * kPi * (speed > 150 ? 2.5 : 1.5) * t) : 0.0;
		if (!tp1 && t >= 15.0) { b.pos = b.pos + V3{60, 0, 0}; tp1 = true; }
		if (!tp2 && t >= 20.0) { b.pos = b.pos + V3{3000, 0, 0}; tp2 = true; }
		// Regras do Cloth.cpp::Update.
		if (Len(b.pos - lastRoot) > 70.0f || dt > 0.25) reset(), acc = 0, hadLast = false;
		lastRoot = b.pos;
		acc = std::min(acc + float(dt), 4 * kStep);
		auto caps = Thighs(b);
		std::vector<std::vector<V3>> rests;
		while (acc >= kStep) {
			rests = Rests(b);
			Step(ptrs, rests, links, caps);
			acc -= kStep;
			for (auto& s : sims) {
				if (!Sane(s)) { res.ok = false; res.why = "valor insano"; return res; }
				for (size_t i = 1; i < s.p.size(); ++i) {
					// No 1 s depois do teleporte de 60 u a perna aparece do outro lado do tecido: o teto do ângulo vence e ela
					// pode atravessar até a saia assentar. Fora dali, nunca.
					float pen = Penetration(s.p[i], s.def.radius, caps);
					(t >= 15.0 && t < 16.0 ? res.penTp : res.maxPen) = std::max(t >= 15.0 && t < 16.0 ? res.penTp : res.maxPen, pen);
					float e = std::abs(Len(s.p[i] - s.p[i - 1]) - s.len[i]);
					if (e > res.maxLenErr) res.maxLenErr = e, res.lenErrAt = t;
				}
			}
		}
		if (rests.empty()) rests = Rests(b);
		// Medidas por quadro.
		float tip = 0, move = 0;
		for (int k = 0; k < 4; ++k) {
			tip = std::max(tip, TipOffset(sims[k], rests[k]));
			if (hadLast) move = std::max(move, Len(sims[k].p.back() - lastTip[k]));
			lastTip[k] = sims[k].p.back();
		}
		hadLast = true;
		if (t >= 3 && t < 8) res.tipWalk = std::max(res.tipWalk, tip);
		if (t >= 8 && t < 10) res.tipRun = std::max(res.tipRun, tip);
		if (t >= 14.0 && t < 15.0) res.tremorStill = std::max(res.tremorStill, move);
		if (t >= 19.0 && t < 20.0) res.tremorAfterTp = std::max(res.tremorAfterTp, move);
	}
	if (res.maxPen > 1e-3f) { res.ok = false; res.why = "partícula dentro da cápsula"; }
	if (res.tremorStill >= 0.05f) { res.ok = false; res.why = "tremor parada"; }
	if (res.tremorAfterTp >= 0.05f) { res.ok = false; res.why = "não assentou depois do teleporte"; }
	return res;
}

}  // namespace

int main()
{
	struct Case {
		const char* name;
		Params p;
	};
	std::vector<Case> cases = {{"padrao 0.35/0.25/60", {0.35f, 0.25f, 1.0f, 60.0f, 1.5f}},
		{"saia 0.07/0.12/30", {0.07f, 0.12f, 1.0f, 30.0f, 1.5f}}, {"abas 0.06/0.12/35", {0.06f, 0.12f, 1.0f, 35.0f, 1.5f}}};
	for (float st : {0.02f, 0.06f})
		for (float dm : {0.05f, 0.10f})
			for (float ang : {30.0f, 45.0f}) {
				static char names[16][48];
				static int n = 0;
				std::snprintf(names[n], sizeof(names[n]), "macio %.2f/%.2f/%.0f", st, dm, ang);
				cases.push_back({names[n++], {st, dm, 1.0f, ang, 1.5f}});
			}
	int failures = 0;
	std::printf("%-22s %6s %9s %9s %10s %10s %9s %7s %9s  %s\n", "parametros", "fps", "ponta_and", "ponta_cor", "tremor_par", "tremor_tp",
		"penetr", "pen_tp", "erro_comp", "resultado");
	for (auto& c : cases) {
		for (double fps : {30.0, 60.0, 144.0}) {
			Result r = Run(c.p, 1.0 / fps);
			std::printf("%-22s %6.0f %9.2f %9.2f %10.4f %10.4f %9.4f %7.3f %6.3f@%4.1f  %s%s\n", c.name, fps, r.tipWalk, r.tipRun, r.tremorStill,
				r.tremorAfterTp, r.maxPen, r.penTp, r.maxLenErr, r.lenErrAt, r.ok ? "ok" : "FALHA: ", r.why.c_str());
			if (!r.ok) ++failures;
		}
	}
	std::printf("%s (%d falha(s))\n", failures ? "FALHOU" : "PASSOU", failures);
	return failures ? 1 : 0;
}
