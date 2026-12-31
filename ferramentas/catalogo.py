"""Refaz o catalogo.json a partir das versões publicadas. Ninguém o edita à mão.

    python ferramentas/catalogo.py <fichas> <catálogo anterior> <saída>

`fichas` é uma pasta com as fichas (<id>-<versão>.json) de todas as versões no ar. O número é o do anterior mais um, ou o mesmo se nada mudou: o
ModBridge recusa um catálogo de número menor que o já visto. Cada jogo leva as 5 estáveis e as 3 de teste mais novas.
"""
import json
import sys
from pathlib import Path

from comum import conferir_com_o_modbridge, jogos
from tag import ordem


def juntar(fichas, anterior):
    achados = {}
    for f in fichas:
        for g in f["games"]:
            jogo = achados.setdefault(g["id"], {**g, "versions": []})
            jogo["versions"] += g["versions"]
            if max(g["versions"], key=lambda v: ordem(v["version"])) == max(jogo["versions"], key=lambda v: ordem(v["version"])):
                jogo |= {"game": g["game"], "name": g["name"]}  # vale o nome da mais nova
    for g in achados.values():
        novas = sorted(g["versions"], key=lambda v: ordem(v["version"]), reverse=True)
        estaveis, testes = [v for v in novas if "-" not in v["version"]][:5], [v for v in novas if "-" in v["version"]][:3]
        g["versions"] = [v for v in novas if v in estaveis or v in testes]
    lista = [achados[i] for i in sorted(achados)]
    if anterior and anterior["games"] == lista:
        return anterior
    return {"format": 1, "number": (anterior["number"] if anterior else 0) + 1, "games": lista}


def conferir():
    ficha = lambda i, v: {"format": 1, "games": [{"id": i, "game": i, "name": i + v, "versions": [{"version": v}]}]}
    um = juntar([ficha("b", "1.0.0"), ficha("a", "1.10.0"), ficha("a", "1.9.0"), ficha("a", "1.10.0-beta.1")], None)
    assert (um["number"], [g["id"] for g in um["games"]], um["games"][0]["name"]) == (1, ["a", "b"], "a1.10.0")
    assert [v["version"] for v in um["games"][0]["versions"]] == ["1.10.0", "1.10.0-beta.1", "1.9.0"]
    assert juntar([ficha("b", "1.0.0"), ficha("a", "1.9.0"), ficha("a", "1.10.0-beta.1"), ficha("a", "1.10.0")], um) == um
    assert juntar([ficha("b", "1.0.0")], um)["number"] == 2  # uma versão saiu do ar
    assert len(juntar([ficha("a", f"1.{n}.0") for n in range(9)], None)["games"][0]["versions"]) == 5
    print("ok")


if __name__ == "__main__":
    if sys.argv[1:] == ["--conferir"]:
        conferir()
    else:
        pasta, antes, saida = map(Path, sys.argv[1:4])
        fichas = [json.loads(p.read_text("utf-8")) for p in sorted(pasta.rglob("*.json"))]
        fora = {g["id"] for f in fichas for g in f["games"]} - set(jogos())
        if fora:
            print(f"aviso: publicados e sem pasta aqui: {', '.join(sorted(fora))}")
        if not fichas:
            raise SystemExit("nenhuma ficha: o catálogo não fica vazio")
        saida.write_text(json.dumps(juntar(fichas, json.loads(antes.read_text("utf-8")) if antes.exists() else None), ensure_ascii=False), "utf-8", newline="\n")
        conferir_com_o_modbridge("catalogo", saida)
