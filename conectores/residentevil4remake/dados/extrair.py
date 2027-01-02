"""Extrai as listas do Resident Evil 4 (remake) do banco de tipos dele, sem abrir o jogo.

    python conectores/residentevil4remake/dados/extrair.py <executável> <versão>

O executável do disco vem embaralhado: use uma cópia da memória, tirada com o jogo aberto. Ela não vai para o repositório. <versão> é a marca que
o modbridge.log escreve, como 69A8F652-E405000. Os nomes em português só existem com o jogo aberto: LEIA-ME.md.
"""
import re
import subprocess
import sys
from pathlib import Path

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI.parents[2] / "ferramentas"))
from comum import raiz_do_modbridge  # noqa: E402
from listas import juntar  # noqa: E402

PESSOA = ["numero", "codigo", "nome", "muda_de_lado", "como", "nota"]
ITEM = ["numero", "codigo", "nome", "tipo", "uma_vez_so", "como", "nota"]
TIPOS = {"sm70": "munição", "sm71": "cura", "sm72": "peça de arma", "sm73": "material", "sm74": "chave", "sm75": "tesouro", "sm76": "tesouro", "sm79": "amuleto"}
CHEFES = {"ch1_f0z0", "ch1_f1z0", "ch1_b7z0", "ch1_f7z0", "ch1_f2z0", "ch1_f6z0", "ch1_f8z0", "ch1_b5z1", "ch1_f4z1", "ch1_f5z1", "ch1_fcz0", "ch1_fdz0", "ch4_f9z0", "ch4_faz0", "ch4_faz1", "ch4_fez0", "ch4_fbz0"}
CAMPANHAS = {"cp10": "principal", "cp11": "Separate Ways", "cp12": "Mercenários", "cp13": "outra"}
PASSAGEM = re.compile(r"Door|Gate|Hatch|Padlock|KeyHole|CardKey|Drawbridge|Ladder|Barricade")


class Banco:
    def __init__(self, jogo):
        self.jogo = jogo
        self.de = raiz_do_modbridge() / "bridge"
        subprocess.run(["cargo", "build", "-q", "--release", "-p", "mb-re-types", "--example", "banco"], cwd=self.de, check=True)

    def __call__(self, *perguntas):
        saida = []
        for i in range(0, len(perguntas), 150):  # a linha de comando do Windows tem limite
            comando = [self.de / "target/release/examples/banco.exe", self.jogo, *perguntas[i : i + 150]]
            r = subprocess.run(comando, capture_output=True, text=True, encoding="utf-8")
            saida += [l for l in r.stdout.splitlines() if not re.match(r"Places \{|\d+ tipos$", l)]
        return saida

    def numeros(self, enum):
        for linha in self("=" + enum):
            numero, _, codigo = linha.partition(" ")
            if codigo not in ("Invalid", "Dummy"):
                yield int(numero), codigo

    def classes(self, *nomes):
        """classe -> (de quem ela vem, os campos, as funções com o endereço)."""
        todas, agora = {}, None
        for linha in self(*nomes):
            if linha.startswith("  "):
                if agora is None:
                    continue
                campo = re.match(r"  \+\w+ (?:static )?([^:]+): ", linha)
                funcao = re.match(r"  ([0-9a-f]+) (?:static )?([^(]+)\((.*)\): (.*)", linha)
                if campo:
                    agora[1].append(campo[1])
                elif funcao:
                    agora[2].append(funcao.groups())
            else:
                nome, tem, pai = linha.partition(" : ")
                agora = todas.setdefault(nome, (pai, [], [])) if tem else None
        return todas


def murmur(texto):
    """O número que o motor dá a um nome: murmur3 de 32 bits, em UTF-16."""
    b, m, h = texto.encode("utf-16le"), 0xFFFFFFFF, 0xFFFFFFFF
    gira = lambda x, n: (x << n | x >> 32 - n) & m
    for i in range(0, len(b) // 4 * 4, 4):
        h = (gira(h ^ gira(int.from_bytes(b[i : i + 4], "little") * 0xCC9E2D51 & m, 15) * 0x1B873593 & m, 13) * 5 + 0xE6546B64) & m
    if resto := b[len(b) // 4 * 4 :]:
        h ^= gira(int.from_bytes(resto, "little") * 0xCC9E2D51 & m, 15) * 0x1B873593 & m
    h ^= len(b)
    h = (h ^ h >> 16) * 0x85EBCA6B & m
    h = (h ^ h >> 13) * 0xC2B2AE35 & m
    return h ^ h >> 16


def lista_de(numero, codigo):
    """Em que lista um personagem entra. O jogo só diz o tipo; o lado sai do começo do código."""
    if codigo in CHEFES:
        return "chefes"
    return {"ch0": "principais", "ch1": "inimigos", "ch2": "aliados", "ch4": "inimigos", "ch6": "principais"}.get(codigo[:3], "neutros")


def tipo_do_item(codigo):
    return "arma" if codigo.startswith("it_wp") else TIPOS.get(codigo[3:7], "")


def principal(jogo, versao):
    banco = Banco(jogo)
    pessoas = {}
    for n, c in banco.numeros("chainsaw.CharacterKindID"):
        pessoas.setdefault(lista_de(n, c), []).append({"numero": n, "codigo": c, "como": "lido"})
    for nome, linhas in pessoas.items():
        juntar(AQUI / f"{nome}.csv", PESSOA, linhas)

    itens = [{"numero": n, "codigo": c, "tipo": tipo_do_item(c), "como": "lido"} for n, c in banco.numeros("chainsaw.ItemID")]
    juntar(AQUI / "itens-chave.csv", ITEM, [i for i in itens if i["tipo"] == "chave"])
    juntar(AQUI / "itens.csv", ITEM, [i for i in itens if i["tipo"] != "chave"])
    juntar(AQUI / "armas.csv", ["numero", "codigo", "nome", "item", "como", "nota"], [
        {"numero": n, "codigo": c, "item": next((i["numero"] for i in itens if i["codigo"] == f"it_{c}_00_0"), ""), "como": "lido"} for n, c in banco.numeros("chainsaw.WeaponID")
    ])
    juntar(AQUI / "mapas.csv", ["numero", "codigo", "nome", "como", "nota"], [{"numero": n, "codigo": c, "como": "lido"} for n, c in banco.numeros("chainsaw.StageID")])
    juntar(AQUI / "capitulos.csv", ["numero", "codigo", "nome", "campanha", "como", "nota"], [
        {"numero": n, "codigo": c, "campanha": CAMPANHAS.get(c[:4], ""), "como": "lido", "nota": "" if c[:4] in CAMPANHAS else "antigo, de desenvolvimento"} for n, c in banco.numeros("chainsaw.ChapterID")
    ])

    nomes = [n for n in banco("?chainsaw.Gm") if re.fullmatch(r"chainsaw\.Gm\w+", n)]
    pecas = banco.classes(*nomes)
    vem = lambda n: n == "chainsaw.GmBase" or n in pecas and vem(pecas[n][0])
    linhas = [{"codigo": n.removeprefix("chainsaw."), "vem_de": pecas[n][0].removeprefix("chainsaw."), "como": "lido"} for n in pecas if vem(n)]
    for nome, quais in (("portas", True), ("pecas", False)):
        juntar(AQUI / f"{nome}.csv", ["codigo", "vem_de", "nome", "como", "nota"], [l for l in linhas if bool(PASSAGEM.search(l["codigo"])) == quais], ("codigo",))

    acoes = []
    for classe, (_, campos, _) in banco.classes(*(n for n in banco("?ActionHash") if re.fullmatch(r"chainsaw\.(character\.\w+\.ActionHash|IntelligentActionHash)", n))).items():
        quem = classe.split(".")[2] if classe.count(".") > 2 else "companheiro"
        quem = {"player": "jogador"}.get(quem, re.sub(r"^(ch\d)", r"\1_", quem))
        for c in dict.fromkeys(re.sub(r"^<(.+)>k__BackingField$", r"\1", c) for c in campos):
            acoes.append({"personagem": quem, "numero": murmur(c), "codigo": c, "como": "lido"})
    juntar(AQUI / "acoes.csv", ["personagem", "numero", "codigo", "como", "nota"], acoes, ("personagem", "numero"))

    # Os lugares só das funções que o conector chama: ele as acha pelo nome; o número serve para ler uma queda ou o código do jogo.
    fonte = "\n".join(p.read_text("utf-8") for p in (AQUI.parent / "rust").rglob("*.rs"))
    textos = set(re.findall(r'"([^"\s]+)"', fonte))
    lugares = []
    for classe, (_, _, funcoes) in banco.classes(*sorted(t for t in textos if re.fullmatch(r"(via|chainsaw|System|soundlib|share)\.[\w.`]+", t))).items():
        lugares += [{"classe": classe, "funcao": f"{n}({p})", "endereco": e, "devolve": d} for e, n, p, d in funcoes if n in textos]
    juntar(AQUI / f"enderecos-{versao}.csv", ["classe", "funcao", "endereco", "devolve"], lugares, ("classe", "funcao", "endereco"))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    principal(Path(sys.argv[1]).resolve(), sys.argv[2])
