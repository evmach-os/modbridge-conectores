"""Qual ModBridge os conectores usam.

    python ferramentas/vizinho.py                      diz qual vale agora
    python ferramentas/vizinho.py ligar                usa ../modbridge, com o que estiver lá sem commit (só neste computador)
    python ferramentas/vizinho.py desligar             volta ao commit preso
    python ferramentas/vizinho.py prender <commit>     troca o commit preso, para todos os conectores

Ligado, o Cargo.lock muda; ao desligar ele volta a ser o de antes. Nada do modo ligado pode ir para o commit: ferramentas/conferir.py e a CI recusam.
"""
import re
import shutil
import sys
import tomllib

from comum import LIGADO, MODBRIDGE, RAIZ, VIZINHO, e_o_modbridge, preso, rodar

TRAVA = RAIZ / "Cargo.lock"
GUARDADA = LIGADO.with_name("vizinho.lock")


def ligar():
    if not e_o_modbridge(VIZINHO):
        raise SystemExit(f"não achei o ModBridge em {VIZINHO}. Baixe-o ao lado: git clone {MODBRIDGE} \"{VIZINHO}\"")
    crates = tomllib.loads((RAIZ / "Cargo.toml").read_text("utf-8"))["workspace"]["dependencies"]
    nossos = {n for n, d in crates.items() if isinstance(d, dict) and d.get("git") == MODBRIDGE}
    linhas = ["# Escrito por ferramentas/vizinho.py. Não vai para o commit.", f'[patch."{MODBRIDGE}"]']
    # Todos os crates de lá, e não só os usados direto: um deles pode depender de outro.
    for arquivo in sorted((VIZINHO / "bridge").glob("*/Cargo.toml")) + sorted((VIZINHO / "bridge").glob("*/*/Cargo.toml")):
        nome = tomllib.loads(arquivo.read_text("utf-8"))["package"]["name"]
        if nome in nossos:
            linhas.append(f'{nome} = {{ path = "{arquivo.parent.as_posix()}" }}')
            nossos.discard(nome)
    if nossos:
        raise SystemExit(f"o ModBridge ao lado não tem: {', '.join(sorted(nossos))}")
    if not LIGADO.exists() and TRAVA.exists():
        shutil.copyfile(TRAVA, GUARDADA)
    LIGADO.write_text("\n".join(linhas) + "\n", "utf-8", newline="\n")
    print(f"ligado: os conectores usam {VIZINHO}")


def desligar():
    LIGADO.unlink(missing_ok=True)
    if GUARDADA.exists():
        shutil.move(GUARDADA, TRAVA)
    print(f"desligado: vale o commit {preso()[:12]} do ModBridge")


def prender(commit):
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise SystemExit("use o commit inteiro, com 40 letras e números (git rev-parse HEAD)")
    if LIGADO.exists():
        desligar()
    arquivo = RAIZ / "Cargo.toml"
    texto = arquivo.read_text("utf-8")
    novo, vezes = re.subn(rf'(git = "{re.escape(MODBRIDGE)}", rev = ")[0-9a-f]{{40}}"', rf'\g<1>{commit}"', texto)
    if not vezes:
        raise SystemExit("não achei o ModBridge no Cargo.toml")
    arquivo.write_text(novo, "utf-8", newline="\n")
    rodar("cargo", "metadata", "--format-version", "1", "-q", ler=True)  # refaz o Cargo.lock
    print(f"preso ao commit {commit[:12]}; leve o Cargo.toml e o Cargo.lock para o commit")


match sys.argv[1:]:
    case []:
        print(f"ligado: {VIZINHO}" if LIGADO.exists() else f"desligado: vale o commit {preso()[:12]} do ModBridge")
    case ["ligar"]:
        ligar()
    case ["desligar"]:
        desligar()
    case ["prender", commit]:
        prender(commit)
    case _:
        raise SystemExit(__doc__)
