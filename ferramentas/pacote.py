"""Compila o mod de um jogo e monta o pacote dele.

    python ferramentas/pacote.py <id>                 compila e deixa em conectores/<id>/dist, onde o ModBridge compilado aqui o acha
    python ferramentas/pacote.py <id> <versão>        também monta saida/: o .zip, a ficha e o SHA256SUMS.txt, iguais aos da CI
    ... --pronto                                      usa o que já está em dist, sem compilar
    python ferramentas/pacote.py <id> --conferir      só confere o que é versionado pronto (o `conferir` do compilar.json)

O jeito de compilar está no compilar.json do conector (docs/CONECTOR.md).
"""
import base64
import datetime
import hashlib
import json
import os
import re
import shutil
import sys
import zipfile
from pathlib import Path

from comum import CONECTORES, LIGADO, RAIZ, VERSAO, como_compilar, conferir_com_o_modbridge, jogos, raiz_do_modbridge, rodar

ALVO = RAIZ / "target"


def compilar(jogo, m, versao):
    como, pasta, dist = como_compilar(jogo), CONECTORES / jogo, CONECTORES / jogo / "dist"
    if not como:
        return
    raiz = raiz_do_modbridge()
    env = {"MODBRIDGE_VERSAO": versao, "MODBRIDGE_RAIZ": raiz.as_posix()}
    if "crate" in como:
        shutil.rmtree(dist, ignore_errors=True)
        destino = dist / m["install"]["to"]
        destino.mkdir(parents=True)
        alvo = como.get("alvo")
        extra = ["--target", alvo] if alvo else []
        if alvo and shutil.which("rustup"):
            rodar("rustup", "target", "add", alvo)
        rodar("cargo", "build", "--release", *trancado(), "-p", como["crate"], *extra, env=env)
        proxy, arquivos = m["install"]["proxy"], m["install"]["files"]
        mod = next(f for f in arquivos if f != proxy and f.endswith(".dll"))
        shutil.copy2(ALVO / (alvo or "") / "release" / mod, destino / mod)
        # A proxy e os programas são do ModBridge: compilados de lá, com a trava de lá.
        manifesto, la = raiz / "bridge/Cargo.toml", ALVO / "modbridge"
        nomes = {"MODBRIDGE_PROXY_DLL": proxy, "MODBRIDGE_PROXY_PAYLOAD": mod}
        rodar("cargo", "build", "--release", "--locked", "--manifest-path", manifesto, "--target-dir", la, "-p", "mb-proxy", *extra, env={**env, **nomes}, pasta=raiz / "bridge")
        shutil.copy2(la / (alvo or "") / "release" / "mb_proxy.dll", destino / proxy)
        for arquivo, crate in como.get("programas", {}).items():
            rodar("cargo", "build", "--release", "--locked", "--manifest-path", manifesto, "--target-dir", la, "-p", crate, env=env, pasta=raiz / "bridge")
            shutil.copy2(la / "release" / arquivo, destino / arquivo)
        falta = [f for f in arquivos if not (destino / f).is_file()]
        if falta:
            raise SystemExit(f"faltou compilar: {', '.join(falta)}")
    elif "gradle" in como:
        onde = pasta / como["gradle"]
        env["JAVA_HOME"] = str(java(como.get("java", 0)))
        rodar(onde / ("gradlew.bat" if os.name == "nt" else "gradlew"), "build", "--console=plain", pasta=onde, env=env)
        shutil.rmtree(dist, ignore_errors=True)
        dist.mkdir()
        shutil.copy2(onde / "build/libs" / f"modbridge-{versao}.jar", dist)
    elif "script" in como:
        powershell(pasta, como["script"], env)


def java(minimo):
    """Um JDK que serve: o do JAVA_HOME ou, neste Windows, o que estiver em Arquivos de Programas."""
    pastas = [Path(os.environ.get("JAVA_HOME") or "."), *sorted(Path(os.environ.get("ProgramFiles", "/usr/lib/jvm")).glob("*/jdk-*"), reverse=True)]
    for p in pastas:
        achado = re.search(r'^JAVA_VERSION="(\d+)', (p / "release").read_text("utf-8", errors="replace"), re.M) if (p / "release").is_file() else None
        if achado and int(achado[1]) >= minimo:
            return p
    raise SystemExit(f"instale o JDK {minimo} (e, se quiser, aponte o JAVA_HOME para ele)")


def powershell(pasta, chamada, env):
    script, *resto = chamada.split()
    rodar("powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", pasta / script, *resto, env=env)


def trancado():
    return [] if LIGADO.exists() else ["--locked"]  # com o vizinho, a trava muda


def sha(dados):
    return hashlib.sha256(dados).hexdigest()


def notas(jogo, versao):
    """O que mudou desde a versão anterior deste jogo: os assuntos dos commits que tocaram nele."""
    tags = [t for t in rodar("git", "tag", "--list", f"{jogo}-v*", "--sort=-v:refname", ler=True).splitlines() if t != f"{jogo}-v{versao}" and "-beta." not in t]
    if not tags:
        return "Primeira versão deste mod no repositório dos conectores."
    linhas = rodar("git", "log", "--no-merges", "--format=* %s", f"{tags[0]}..HEAD", "--", f"conectores/{jogo}", "Cargo.toml", ler=True)
    return linhas[:15_000] or "Sem mudança no mod."


def empacotar(jogo, m, versao):
    saida = RAIZ / "saida"
    shutil.rmtree(saida, ignore_errors=True)
    saida.mkdir()
    pasta, sem = CONECTORES / jogo, m["install"].get("noPackage")
    m = {**m, "connector": versao}
    arte = m.get("screen", {}).get("art")
    arquivos = {"manifest.json": json.dumps(m, ensure_ascii=False, indent=2).encode() + b"\n"}
    if arte:
        arquivos[arte] = (pasta / arte).read_bytes()
    if saber := m.get("knowledge"):
        arquivos[saber] = (pasta / saber).read_bytes()
    if plugin := m["install"].get("avatars"):
        arquivos |= {p.relative_to(pasta).as_posix(): p.read_bytes() for p in sorted((pasta / plugin).iterdir())}
    for nome in ("LICENSE", "LICENCA.md", "AVISOS-DE-TERCEIROS.md", "LICENCAS-DEPENDENCIAS.txt"):
        arquivos[nome] = (RAIZ / nome).read_bytes()
    dist = pasta / "dist"
    if m["install"]["kind"] != "none" and not sem:
        achados = sorted(p for p in dist.rglob("*") if p.is_file())
        if not achados:
            raise SystemExit("não há nada em dist: compile antes")
        for p in achados:
            nome = p.relative_to(dist).as_posix()
            # Só o que o manifesto declara, e nada da NVIDIA ou do jogo.
            if "files" in m["install"] and p.name not in m["install"]["files"]:
                raise SystemExit(f"{nome} está em dist e não está em install.files")
            if re.match(r"(nvngx|sl\.|nvapi|nvlowlatency)", p.name.lower()):
                raise SystemExit(f"{nome} é da NVIDIA: não vai no pacote")
            arquivos[f"mod/{nome}"] = p.read_bytes()
    arquivos["PACOTE.txt"] = "".join([f"# {jogo} {versao}\n", *(f"{sha(d)}  {n}\n" for n, d in sorted(arquivos.items()))]).encode()

    zip_ = saida / f"modbridge-{jogo}-{versao}.zip"
    with zipfile.ZipFile(zip_, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for nome, dados in sorted(arquivos.items()):
            z.writestr(zipfile.ZipInfo(nome, (2026, 1, 1, 0, 0, 0)), dados, zipfile.ZIP_DEFLATED)

    # No catálogo, o desenho vai dentro do manifesto: o jogo aparece na tela antes de baixar.
    if arte:
        tipo = "svg+xml" if arte.endswith(".svg") else "png"
        m = {**m, "screen": {**m["screen"], "art": f"data:image/{tipo};base64,{base64.b64encode(arquivos[arte]).decode()}"}}
    dados = zip_.read_bytes()
    ficha = {"format": 1, "games": [{"id": jogo, "game": m.get("game", jogo), "name": m["name"], "versions": [{
        "version": versao, "at": datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ"), "file": zip_.name, "size": len(dados), "sha256": sha(dados),
        "needs": {"format": m["format"], "protocol": m["needs"]["protocol"], "modbridge": m["needs"]["modbridge"], "kind": m["install"]["kind"]},
        "notes": notas(jogo, versao), "manifest": m}]}]}
    ficha_ = saida / f"{jogo}-{versao}.json"
    ficha_.write_text(json.dumps(ficha, ensure_ascii=False), "utf-8", newline="\n")
    (saida / "SHA256SUMS.txt").write_text(f"{sha(dados)}  {zip_.name}\n{sha(ficha_.read_bytes())}  {ficha_.name}\n", "utf-8", newline="\n")
    (saida / "notas.md").write_text(ficha["games"][0]["versions"][0]["notes"] + "\n", "utf-8", newline="\n")
    conferir_com_o_modbridge("pacote", zip_, ficha_, saida / "conferido")
    shutil.rmtree(saida / "conferido")
    print(f"{zip_} ({len(dados) / 1_000_000:.1f} MB)")


if __name__ == "__main__":
    pronto = "--pronto" in sys.argv
    pedido = [a for a in sys.argv[1:] if a not in ("--pronto", "--conferir")]
    todos = jogos()
    if len(pedido) not in (1, 2) or pedido[0] not in todos or (len(pedido) == 2 and not re.fullmatch(VERSAO, pedido[1])):
        raise SystemExit(f"{__doc__}\nconectores: {', '.join(todos)}")
    jogo, manifesto = pedido[0], todos[pedido[0]]
    if "--conferir" in sys.argv:
        powershell(CONECTORES / jogo, como_compilar(jogo)["conferir"], {"MODBRIDGE_RAIZ": raiz_do_modbridge().as_posix()})
        raise SystemExit
    if not pronto and not manifesto["install"].get("noPackage"):
        compilar(jogo, manifesto, pedido[1] if len(pedido) == 2 else "0.0.0-dev")
    if len(pedido) == 2:
        empacotar(jogo, manifesto, pedido[1])
