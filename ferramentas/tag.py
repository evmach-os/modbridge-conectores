"""Confere a tag de uma versão antes de compilar: `<id>-v<versão>`. Usado por .github/workflows/versao.yml.

    python ferramentas/tag.py <tag> [--publicadas <arquivo>]     escreve jogo=, versao= e previa=

O arquivo tem as tags já publicadas, uma por linha. Recusa um jogo que não existe, uma versão repetida ou mais velha que a já publicada, um
commit fora da main e um ModBridge preso fora da main dele.
"""
import contextlib
import io
import json
import sys
import urllib.request

from comum import MODBRIDGE, TAG, jogos, preso, rodar


def ordem(versao):
    numeros, _, beta = versao.partition("-beta.")
    return [int(n) for n in numeros.split(".")] + [int(beta) if beta else float("inf")]


def conferir(tag, publicadas):
    m = TAG.fullmatch(tag)
    if not m:
        raise SystemExit("a tag precisa ser <jogo>-v<versão>, como residentevil4remake-v1.4.0 ou residentevil4remake-v1.4.0-beta.1")
    jogo, versao = m.groups()
    if jogo not in jogos():
        raise SystemExit(f"não existe o conector \"{jogo}\". Os que existem: {', '.join(jogos())}")
    if ordem(versao) < [1, 0, 0]:
        raise SystemExit("a primeira versão de um conector é a 1.0.0: o mod que o ModBridge trazia dentro chegou à 0.9.2")
    saiu = [p.group(2) for t in publicadas if (p := TAG.fullmatch(t)) and p.group(1) == jogo]
    if versao in saiu:
        raise SystemExit(f"a versão {versao} já foi publicada. Uma versão nunca muda: use um número novo")
    if saiu and ordem(versao) < max(map(ordem, saiu)):
        raise SystemExit(f"já existe uma versão mais nova que a {versao}")
    return jogo, versao


def na_main_do_modbridge(rev):
    pedido = urllib.request.Request(f"{MODBRIDGE.replace('github.com', 'api.github.com/repos')}/compare/{rev}...main", headers={"User-Agent": "modbridge-conectores"})
    with urllib.request.urlopen(pedido, timeout=30) as r:
        return json.load(r)["status"] in ("ahead", "identical")


if __name__ == "__main__":
    if sys.argv[1:] == ["--conferir"]:
        um = next(iter(jogos()))
        assert conferir(f"{um}-v1.0.0", []) == (um, "1.0.0")
        assert conferir(f"{um}-v1.1.0-beta.2", [f"{um}-v1.0.0", "outro-v9.0.0"]) == (um, "1.1.0-beta.2")
        for ruim, antes in [("v1.0.0", []), (f"{um}-1.0.0", []), (f"{um}-v1.0", []), (f"{um}-v01.0.0", []), (f"{um}-v0.9.0", []), ("naoexiste-v1.0.0", []),
                            (f"{um}-v1.0.0", [f"{um}-v1.0.0"]), (f"{um}-v1.0.0", [f"{um}-v1.0.1"]), (f"{um}-v1.0.0-beta.1", [f"{um}-v1.0.0"])]:
            try:
                conferir(ruim, antes)
            except SystemExit:
                continue
            raise AssertionError(ruim)
        with contextlib.redirect_stdout(io.StringIO()) as saida:
            rodar("git", "merge-base", "--is-ancestor", "HEAD", "HEAD")
        assert not saida.getvalue(), "a CI lê esta saída: só a resposta pode ir nela"
        print("ok")
        raise SystemExit
    publicadas = open(sys.argv[3], encoding="utf-8").read().split() if sys.argv[2:3] == ["--publicadas"] else []
    jogo, versao = conferir(sys.argv[1], publicadas)
    rodar("git", "merge-base", "--is-ancestor", "HEAD", "origin/main")
    if not na_main_do_modbridge(preso()):
        raise SystemExit("os conectores estão presos a um commit do ModBridge que não está na main dele")
    print(f"jogo={jogo}\nversao={versao}\nprevia={'true' if '-' in versao else 'false'}")
