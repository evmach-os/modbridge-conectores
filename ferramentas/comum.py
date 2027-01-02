"""O que as ferramentas dividem: os conectores daqui, o ModBridge que eles usam e o jeito de rodar um programa."""
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
CONECTORES = RAIZ / "conectores"
MODBRIDGE = "https://github.com/evmach-os/modbridge"
REPOSITORIO = "evmach-os/modbridge-conectores"
VIZINHO = RAIZ.parent / "modbridge"
LIGADO = RAIZ / ".cargo" / "vizinho.toml"  # existe = usa o ModBridge ao lado (ferramentas/vizinho.py); nunca vai para o commit
VERSAO = r"(?:0|[1-9]\d{0,5})(?:\.(?:0|[1-9]\d{0,5})){2}(?:-beta\.(?:0|[1-9]\d{0,5}))?"
TAG = re.compile(rf"([a-z0-9]{{1,64}})-v({VERSAO})")

for saida in (sys.stdout, sys.stderr):
    saida.reconfigure(encoding="utf-8", errors="replace")


def rodar(*comando, pasta=RAIZ, env=None, ler=False):
    """Roda e para com erro se falhar. `ler` devolve o que ele escreveu."""
    comando = [str(c) for c in comando]
    if not ler:
        print("$", " ".join(comando), file=sys.stderr, flush=True)  # a saída é da resposta: a CI a lê
    programa = shutil.which(comando[0]) or comando[0]
    r = subprocess.run([programa, *comando[1:]], cwd=pasta, env={**os.environ, **(env or {})}, text=True, encoding="utf-8", stdout=subprocess.PIPE if ler else None)
    if r.returncode:
        raise SystemExit(f"falhou ({r.returncode}): {' '.join(comando)}")
    return r.stdout.strip() if ler else ""


def jogos():
    """id -> manifesto, dos conectores deste repositório."""
    return {p.parent.name: json.loads(p.read_text("utf-8")) for p in sorted(CONECTORES.glob("*/manifest.json"))}


def como_compilar(jogo):
    """O compilar.json do conector; vazio = não há nada para compilar."""
    arquivo = CONECTORES / jogo / "compilar.json"
    return json.loads(arquivo.read_text("utf-8")) if arquivo.exists() else {}


def preso():
    """O commit do ModBridge a que os conectores estão presos (Cargo.toml). Um só, para todos."""
    deps = tomllib.loads((RAIZ / "Cargo.toml").read_text("utf-8"))["workspace"]["dependencies"]
    revs = {d.get("rev") for d in deps.values() if isinstance(d, dict) and d.get("git") == MODBRIDGE}
    if len(revs) != 1 or not re.fullmatch(r"[0-9a-f]{40}", next(iter(revs)) or ""):
        raise SystemExit("o Cargo.toml precisa prender o ModBridge a um commit só, inteiro (ferramentas/vizinho.py prender <commit>)")
    return revs.pop()


def e_o_modbridge(pasta):
    """A pasta é mesmo o repositório do ModBridge? Confere pelo endereço do git, e não só pelo nome."""
    if not (pasta / "bridge" / "Cargo.toml").exists():
        return False
    r = subprocess.run(["git", "-C", str(pasta), "remote", "get-url", "origin"], capture_output=True, text=True)
    return re.search(r"[:/]evmach-os/modbridge(\.git)?/?$", r.stdout.strip()) is not None


def raiz_do_modbridge():
    """A pasta do ModBridge que vale agora: a do vizinho, se ligada, ou uma cópia do commit preso, baixada uma vez em .modbridge/."""
    if LIGADO.exists():
        if not e_o_modbridge(VIZINHO):
            raise SystemExit(f"o modo de desenvolvimento está ligado, e {VIZINHO} não é o ModBridge")
        return VIZINHO
    rev = preso()
    pasta = RAIZ / ".modbridge" / rev
    if not (pasta / "bridge" / "Cargo.toml").exists():
        shutil.rmtree(pasta, ignore_errors=True)
        pasta.mkdir(parents=True)
        rodar("git", "init", "-q", pasta=pasta)
        rodar("git", "fetch", "-q", "--depth", "1", MODBRIDGE, rev, pasta=pasta)
        rodar("git", "checkout", "-q", "FETCH_HEAD", pasta=pasta)
    return pasta


def leitores():
    """Onde estão os leitores de cada motor (tools/leitores, do ModBridge). O vizinho serve mesmo sem estar ligado: eles só leem o jogo, e não entram no mod."""
    for pasta in (os.environ.get("MODBRIDGE_LEITORES"), VIZINHO / "tools" / "leitores", raiz_do_modbridge() / "tools" / "leitores"):
        if pasta and Path(pasta).is_dir():
            return str(pasta)
    raise SystemExit("atualize o ModBridge ao lado deste repositório: falta tools/leitores")


def conferir_com_o_modbridge(*argumentos):
    """Chama o ModBridge.Conector: o mesmo código que o programa usa ao baixar."""
    rodar("dotnet", "run", "--project", raiz_do_modbridge() / "host/tools/ModBridge.Conector", "-c", "Release", "-v", "q", "--", *argumentos)
