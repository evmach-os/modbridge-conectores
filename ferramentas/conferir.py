"""Confere o repositório inteiro, sem compilar nada: manifestos, o que não pode estar aqui e o ModBridge preso.

    python ferramentas/conferir.py            o que roda em todo PR
    python ferramentas/conferir.py --modbridge   também com o código do ModBridge (precisa do .NET 10)
"""
import json
import re
import sys
from pathlib import PurePosixPath

from comum import CONECTORES, LIGADO, MODBRIDGE, RAIZ, TAG, VIZINHO, como_compilar, conferir_com_o_modbridge, jogos, preso, rodar
from listas import conferir as conferir_listas

erros = []
quer = lambda ok, texto: ok or erros.append(texto)

# ---- os manifestos -------------------------------------------------------------------------------------------------
todos = jogos()
pastas = {p.name for p in CONECTORES.iterdir() if p.is_dir()}
quer(todos, "nenhum conector em conectores/")
quer(pastas == set(todos), f"pasta sem manifest.json: {', '.join(sorted(pastas - set(todos)))}")
nomes = {}
for pasta, m in todos.items():
    jogo = m.get("game", m.get("id"))
    quer(m.get("id") == pasta, f"{pasta}: a pasta tem de se chamar como o `id` do manifesto ({m.get('id')})")
    quer(re.fullmatch(r"[a-z0-9]{1,64}", pasta), f"{pasta}: o nome é o do jogo, minúsculo e tudo junto")
    quer(nomes.setdefault(jogo, pasta) == pasta, f"{pasta}: o `game` \"{jogo}\" já é de {nomes.get(jogo)}")
    quer(m.get("connector") == "0.0.0", f"{pasta}: `connector` fica 0.0.0; a versão vem da tag")
    quer(re.fullmatch(r"\d+\.\d+\.\d+", m.get("needs", {}).get("modbridge", "")), f"{pasta}: diga em `needs.modbridge` a versão mínima do ModBridge")
    arte = m.get("screen", {}).get("art")
    quer(arte is None or (CONECTORES / pasta / arte).is_file(), f"{pasta}: falta o desenho {arte}")
    if saber := m.get("knowledge"):
        try:
            json.loads((CONECTORES / pasta / saber).read_text("utf-8"))
        except (OSError, ValueError) as e:
            erros.append(f"{pasta}: {saber}: {e}")
    if plugin := m["install"].get("avatars"):
        quer((CONECTORES / pasta / plugin / "ModBridge.esp.toml").is_file(), f"{pasta}: falta a descrição do plugin em {plugin}/")
    quer(m["install"]["kind"] == "none" or como_compilar(pasta), f"{pasta}: falta o compilar.json, que diz como fazer o mod")
    erros += conferir_listas(CONECTORES / pasta)
    quer(TAG.fullmatch(f"{pasta}-v1.0.0"), f"{pasta}: não dá para fazer uma tag com esse nome")

# ---- o que nunca entra ---------------------------------------------------------------------------------------------
# Arquivos de jogos e da NVIDIA, e tudo o que se compila. Os que são mesmo daqui estão nomeados.
NOSSOS = ("*/gradle/wrapper/gradle-wrapper.jar", "*/esp/ModBridge.esp", "*/papyrus/compiled/MB_*.pex")
BINARIO = {".dll", ".exe", ".jar", ".esp", ".esm", ".esl", ".pex", ".bsa", ".ba2", ".archive", ".pak", ".bin", ".bdt", ".bhd", ".sav", ".sl2", ".ess", ".pdb", ".lib", ".zip", ".7z", ".rar"}
for nome in rodar("git", "ls-files", "-co", "--exclude-standard", ler=True).splitlines():
    p = PurePosixPath(nome.strip('"'))
    if p.suffix.lower() in BINARIO and not any(p.match(n) for n in NOSSOS):
        erros.append(f"{nome}: programa, pacote ou arquivo de jogo não entra no repositório")
    if re.match(r"(nvngx|sl\.|nvapi|nvlowlatency)", p.name.lower()):
        erros.append(f"{nome}: arquivo da NVIDIA não entra no repositório")
    if (RAIZ / nome).is_file() and (RAIZ / nome).stat().st_size > 5_000_000:
        erros.append(f"{nome}: mais de 5 MB")

# ---- o ModBridge preso ---------------------------------------------------------------------------------------------
rev = preso()
trava = (RAIZ / "Cargo.lock").read_text("utf-8") if (RAIZ / "Cargo.lock").exists() else ""
if LIGADO.exists():
    print(f"aviso: o modo de desenvolvimento está ligado ({VIZINHO}); rode `python ferramentas/vizinho.py desligar` antes do commit")
else:
    fontes = set(re.findall(re.escape(f"git+{MODBRIDGE}") + r"\?rev=([0-9a-f]+)#([0-9a-f]+)", trava))
    quer(fontes == {(rev, rev)}, "o Cargo.lock não está preso ao mesmo commit do ModBridge que o Cargo.toml (python ferramentas/vizinho.py desligar)")
    soltos = [n for n, resto in re.findall(r'name = "(mb-[^"]+|modbridge-[^"]+)"\nversion = "[^"]+"\n(source)?', trava) if not resto]
    daqui = {n for p in RAIZ.glob("**/Cargo.toml") if not {"target", ".modbridge"} & set(p.relative_to(RAIZ).parts) for n in re.findall(r'^name = "([^"]+)"', p.read_text("utf-8"), re.M)}
    quer(set(soltos) <= daqui, f"no Cargo.lock, sem endereço: {', '.join(sorted(set(soltos) - daqui))} (é do modo de desenvolvimento)")
quer("[patch" not in (RAIZ / "Cargo.toml").read_text("utf-8"), "o Cargo.toml não pode ter [patch]")

if erros:
    raise SystemExit("\n".join(["recusado:", *erros]))
if "--modbridge" in sys.argv:
    conferir_com_o_modbridge("manifesto", *(CONECTORES / j for j in todos))
print(json.dumps({"conectores": len(todos), "modbridge": rev[:12]}))
