"""Diz quais conectores os arquivos alterados podem afetar. Usado por .github/workflows/ci.yml.

    git diff --name-only A B | python ferramentas/partes.py      só os afetados
    python ferramentas/partes.py --tudo                          todos
    python ferramentas/partes.py --jogo <id>                     um (a versão dele)
    python ferramentas/partes.py --conferir                      os testes daqui

Na dúvida, todos: um arquivo que ninguém reconhece (Cargo.toml, ferramentas, a própria CI) vale para todos.
"""
import json
import sys
import tomllib

from comum import CONECTORES, RAIZ, como_compilar, jogos

SEM_TESTE = ("docs/", ".claude/", ".github/ISSUE_TEMPLATE/")
SOLTOS = {"LICENSE", ".gitignore", ".gitattributes", ".github/CODEOWNERS", "LICENCAS-DEPENDENCIAS.txt"}


def crates(pasta):
    return sorted(tomllib.loads(p.read_text("utf-8"))["package"]["name"] for p in (RAIZ / pasta).glob("**/Cargo.toml") if "target" not in p.parts)


def partes(ids):
    """Uma máquina por conector e por jeito de compilar; `provas` são os testes com o bridge inteiro, dos conectores que os têm."""
    rust, gradle, conteudo, provas = [], [], [], set()
    for jogo in sorted(ids):
        como = como_compilar(jogo)
        nomes = crates(CONECTORES / jogo / "rust") if (CONECTORES / jogo / "rust").is_dir() else []
        if nomes:
            rust.append({"jogo": jogo, "crates": " ".join(f"-p {n}" for n in nomes)})
        if "gradle" in como:
            gradle.append({"jogo": jogo, "pasta": f"conectores/{jogo}/{como['gradle']}"})
        if "conferir" in como:
            conteudo.append({"jogo": jogo})
        provas |= set(como.get("provas", []))
    return {"rust": rust, "gradle": gradle, "conteudo": conteudo, "provas": " ".join(f"--test {p}" for p in sorted(provas))}


def afetados(arquivos):
    todos, ids = set(jogos()), set()
    for a in arquivos:
        if a.endswith(".md") or a.startswith(SEM_TESTE) or a in SOLTOS:
            continue
        inicio, _, resto = a.partition("/")
        jogo = resto.partition("/")[0]
        if inicio == "conectores" and jogo in todos:
            ids.add(jogo)
        elif inicio == "conectores":
            continue  # um conector que saiu
        else:
            return todos
    return ids


def conferir():
    todos = set(jogos())
    um = sorted(todos)[0]
    assert afetados([f"conectores/{um}/manifest.json"]) == {um}
    assert afetados([f"conectores/{um}/README.md", "docs/VERSOES.md", "README.md"]) == set()
    assert afetados(["Cargo.lock"]) == afetados(["ferramentas/pacote.py"]) == afetados(["arquivo-novo.xyz"]) == todos
    assert afetados(["conectores/jogoquesaiu/manifest.json"]) == set()
    completo = partes(todos)
    com_rust = {j for j in todos if (CONECTORES / j / "rust").is_dir()}
    assert {r["jogo"] for r in completo["rust"]} == com_rust and all(r["crates"] for r in completo["rust"])
    assert not any(partes(set()).values())
    print("ok")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["--conferir"]:
            conferir()
        case ["--tudo"] | ["--jogo", _] | []:
            ids = set(jogos()) if "--tudo" in sys.argv else {sys.argv[2]} if "--jogo" in sys.argv else afetados([l.strip() for l in sys.stdin if l.strip()])
            for nome, valor in partes(ids).items():
                print(f"{nome}={valor if isinstance(valor, str) else json.dumps(valor)}")
        case _:
            raise SystemExit(__doc__)
