"""Extrai as listas do Resident Evil 4 (remake) do banco de tipos e dos arquivos dele, sem abrir o jogo.

    python conectores/residentevil4remake/dados/extrair.py <executável> <versão> [pasta do jogo]

O executável do disco vem embaralhado: use uma cópia da memória, tirada com o jogo aberto. Ela não vai para o repositório. <versão> é a marca que
o modbridge.log escreve, como 69A8F652-E405000. Precisa do Python 3.14 ou mais novo.
"""
import re
import struct
import subprocess
import sys
from pathlib import Path

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI.parents[2] / "ferramentas"))
from comum import leitores, raiz_do_modbridge  # noqa: E402
from listas import gravar, juntar  # noqa: E402

sys.path.insert(0, leitores())
from re_engine import Jogo, murmur  # noqa: E402

PESSOA = ["numero", "codigo", "nome", "muda_de_lado", "como", "nota"]
ITEM = ["numero", "codigo", "nome", "tipo", "uma_vez_so", "como", "nota"]
TIPOS = {"sm70": "munição", "sm71": "cura", "sm72": "peça de arma", "sm73": "material", "sm74": "chave", "sm75": "tesouro", "sm76": "tesouro", "sm79": "amuleto"}
CHEFES = {"ch1_f0z0", "ch1_f1z0", "ch1_b7z0", "ch1_f7z0", "ch1_f2z0", "ch1_f6z0", "ch1_f8z0", "ch1_b5z1", "ch1_f4z1", "ch1_f5z1", "ch1_fcz0", "ch1_fdz0", "ch4_f9z0", "ch4_faz0", "ch4_faz1", "ch4_fez0", "ch4_fbz0"}
# Quem o começo do código põe do lado errado, pelo nome que a galeria do jogo dá.
LADO = {"ch2_b300": "inimigos", "ch2_b400": "inimigos", "ch2_b600": "inimigos", "ch2_b8z0": "inimigos", "ch2_a7z0": "neutros", "ch2_a600": "neutros", "ch3_a8z0": "principais", "ch7_k0z0": "inimigos"}
CAMPANHAS = {"cp10": "principal", "cp11": "Separate Ways", "cp12": "Mercenários", "cp13": "outra"}
PASTA = "C:/Program Files (x86)/Steam/steamapps/common/RESIDENT EVIL 4  BIOHAZARD RE4"
INICIO_DA_CHAVE = "7D0BF8C17C23FD3BD47516D23321D810"
DE_QUEM = {"_Chainsaw": "principal", "_AnotherOrder": "Separate Ways", "_Mercenaries": "Mercenários"}
ENFEITE = re.compile(r"GmWave|GmJetSki")  # a água, e a pista do jet ski: milhares, e ninguém mexe
NO_MAPA = ["numero", "codigo", "peca", "mapa", "x", "y", "z", "opcoes", "campanha", "como"]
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


def lista_de(numero, codigo):
    """Em que lista um personagem entra. O jogo só diz o tipo; o lado sai do começo do código."""
    if codigo in CHEFES:
        return "chefes"
    if codigo in LADO:
        return LADO[codigo]
    return {"ch0": "principais", "ch1": "inimigos", "ch2": "aliados", "ch4": "inimigos", "ch6": "principais"}.get(codigo[:3], "neutros")


def nome_do_personagem(bonecos, codigo):
    """ch1_d3z0 -> os bonecos de modelo d3. Os corpos c0 são divididos por aldeões, fanáticos e soldados: por eles não dá para saber quem é."""
    quem = codigo[4:6]
    if quem == "c0":
        return ""
    todos = dict.fromkeys(n for m, nomes in bonecos.items() if m[:2] == quem for n in nomes)
    if len(todos) == 1:
        return next(iter(todos))
    return " / ".join(dict.fromkeys(re.sub(r" \(.*\)$", "", n) for n in todos))


def tipo_do_item(codigo):
    return "arma" if codigo.startswith("it_wp") else TIPOS.get(codigo[3:7], "")


def nomes_do_jogo(lidos):
    """código do texto -> o nome em português, com as referências a outro texto já trocadas."""
    textos = {c: pt or en for c, (_, en, pt) in lidos.items()}

    def limpo(t, vezes=4):
        while vezes and (r := re.search(r"<REF (\w+)>", t)):
            t, vezes = t.replace(r[0], textos.get(r[1], "")), vezes - 1
        return "" if "#Rejected#" in t else re.sub(r"\s+", " ", re.sub(r"<[^>]*>", "", t)).strip()

    return {c: limpo(t) for c, t in textos.items()}


def nome_do_item(nomes, codigo):
    """it_sm70_500_00_0 e wp4000 -> o texto deles, na campanha principal, na de Ada, nos Mercenários ou num conteúdo extra."""
    c = codigo.removeprefix("it_")
    fim = f"WEAPON_NAME_{c.upper()}" + ("" if "_" in c else "_00_0") if c.startswith("wp") else f"ITEM_NAME_{c[2:]}"
    for antes in ("CH_Mes_Main", "AO_Mes_Main", "MC_Mes_Main"):
        if nome := nomes.get(f"{antes}_{fim}_000"):
            return nome
    return next((n for t, n in nomes.items() if n and t.startswith("CH_Mes_DLC_") and t.endswith(f"{fim}_000")), "")


def da_marca(jogo, nomes, marcas, caminho, classe):
    """Cada texto citado num arquivo de dados: (onde está, o nome). O arquivo guarda a marca do texto, e não o código."""
    classes, d = jogo.dados(caminho)
    assert classe in classes, caminho
    for o in range(0, len(d) - 15, 4):
        if d[o : o + 16] in marcas and (nome := nomes[marcas[d[o : o + 16]]]):
            yield d, o, nome


def nomes_dos_mapas(jogo, nomes, marcas):
    """Os nomes que o mapa do menu escreve: mapa -> nomes dos lugares dele."""
    saida = {}
    for caminho in sorted(c for c in jogo.caminhos if re.search(r"/Map/Point/[^/]+\.user$", c)):
        for d, o, nome in da_marca(jogo, nomes, marcas, caminho, "chainsaw.LevelMapData.PointText"):
            for q in range(o - 4, max(3, o - 90), -4):
                icone, mapa = struct.unpack_from("<2i", d, q - 4)
                if 40000 <= mapa < 70000 and 0 <= icone < 40:
                    saida.setdefault(mapa, {})[nome] = None
                    break
    return {m: " / ".join(n) for m, n in saida.items()}


def nomes_dos_personagens(jogo, nomes, marcas):
    """Os nomes da galeria de bonecos: modelo (c000) -> nomes. O arquivo de cada boneco cita o modelo que ele usa."""
    saida = {}
    for caminho in sorted(c for c in jogo.caminhos if re.search(r"/FigureSettingUserData\w*\.user$", c)):
        for d, o, nome in da_marca(jogo, nomes, marcas, caminho, "chainsaw.FigureSetting"):
            n, = struct.unpack_from("<i", d, o - 4 if struct.unpack_from("<i", d, o - 4)[0] else o - 8)
            boneco = f"Figure{n // 10000:02}_{n % 10000:03}"
            arquivo = next((c for c in jogo.caminhos if c.endswith(f"/FigureModel_{boneco}.pfb")), None)
            if arquivo:
                b = jogo.ler(arquivo)
                modelos = set(re.findall(r"ch([a-z0-9]\w\d\d)(?=[_/.])", b.decode("utf-16le", "ignore") + b[1:].decode("utf-16le", "ignore")))
                for m in modelos:
                    saida.setdefault(m, []).append(nome)
    return saida


def no_mapa(jogo):
    """Cada peça posta nos mapas, com a marca com que o jogo a salva. Lida nas cenas; quem nasce ou anda no meio do jogo não está aqui."""
    vistas = {}
    for caminho in sorted(c for c in jogo.caminhos if re.search(r"/Gimmick/.*\.scn$", c)):
        campanha, cena = DE_QUEM.get(caminho.split("/")[0]), re.search(r"st(\d\d)_(\d\d\d)", caminho)
        if not campanha or not cena:
            continue  # a cópia das cenas do modo VR do próprio jogo, e cenas de prova
        objetos = jogo.cena(caminho)
        if objetos is None:
            raise SystemExit(f"{caminho}: não deu para ler")
        for o in objetos:
            classes = [c.removeprefix("chainsaw.") for c in o.classes if c.startswith("chainsaw.Gm")]
            tipo = next((c for c in classes if not c.startswith("GmOption")), None)
            if not tipo or ENFEITE.match(tipo):
                continue
            peca = re.match(r"gm\d\d_\d\d\d", o.nome)
            linha = {
                "numero": marca_da_peca(o.bytes) if "chainsaw.GimmickCore" in o.classes else "",
                "codigo": tipo, "peca": peca[0] if peca else "", "mapa": int(cena[1] + cena[2]),
                **{e: round(v, 2) + 0.0 for e, v in zip("xyz", o.lugar)},
                "opcoes": " ".join(c.removeprefix("GmOption") for c in classes if c.startswith("GmOption")), "campanha": campanha, "como": "lido",
            }
            vistas.setdefault(tuple(linha[c] for c in ("numero", "codigo", "mapa", "x", "y", "z")), linha)
    return sorted(vistas.values(), key=lambda l: (l["mapa"], l["codigo"], l["numero"] or 0, l["x"], l["y"], l["z"]))


def marca_da_peca(b):
    """A marca (ContextID) vem no começo da peça: um sinal, o grupo e o índice. Vazio: a peça não é salva por marca."""
    for o in range(4, min(len(b) - 7, 400), 4):
        grupo, indice = struct.unpack_from("<2i", b, o)
        if b[o - 4 : o] == b"\0\0\1\0" and 0 < grupo < 4096 and 0 <= indice < 65536:
            return 1 << 29 | grupo << 16 | indice
    return ""


def principal(memoria, versao, pasta):
    banco = Banco(memoria)
    jogo = Jogo(pasta, memoria, INICIO_DA_CHAVE, banco("?"))
    lidos = jogo.textos(1, 10)
    nomes, marcas = nomes_do_jogo(lidos), {m: c for c, (m, *_) in lidos.items()}
    bonecos, lugares_do_mapa = nomes_dos_personagens(jogo, nomes, marcas), nomes_dos_mapas(jogo, nomes, marcas)
    pessoas = {}
    for n, c in banco.numeros("chainsaw.CharacterKindID"):
        pessoas.setdefault(lista_de(n, c), []).append({"numero": n, "codigo": c, "nome": nome_do_personagem(bonecos, c), "como": "lido"})
    for nome, linhas in pessoas.items():
        juntar(AQUI / f"{nome}.csv", PESSOA, linhas)

    itens = [{"numero": n, "codigo": c, "nome": nome_do_item(nomes, c), "tipo": tipo_do_item(c), "como": "lido"} for n, c in banco.numeros("chainsaw.ItemID")]
    juntar(AQUI / "itens-chave.csv", ITEM, [i for i in itens if i["tipo"] == "chave"])
    juntar(AQUI / "itens.csv", ITEM, [i for i in itens if i["tipo"] != "chave"])
    juntar(AQUI / "armas.csv", ["numero", "codigo", "nome", "item", "como", "nota"], [
        {"numero": n, "codigo": c, "nome": nome_do_item(nomes, c), "item": next((i["numero"] for i in itens if i["codigo"] == f"it_{c}_00_0"), ""), "como": "lido"} for n, c in banco.numeros("chainsaw.WeaponID")
    ])
    juntar(AQUI / "mapas.csv", ["numero", "codigo", "nome", "como", "nota"], [{"numero": n, "codigo": c, "nome": lugares_do_mapa.get(n, ""), "como": "lido"} for n, c in banco.numeros("chainsaw.StageID")])
    juntar(AQUI / "capitulos.csv", ["numero", "codigo", "nome", "campanha", "como", "nota"], [
        {"numero": n, "codigo": c, "campanha": CAMPANHAS.get(c[:4], ""), "como": "lido", "nota": "" if c[:4] in CAMPANHAS else "antigo, de desenvolvimento"} for n, c in banco.numeros("chainsaw.ChapterID")
    ])

    todas = no_mapa(jogo)
    for arquivo, quais in (("portas-no-mapa", True), ("pecas-no-mapa", False)):
        linhas = [l for l in todas if bool(PASSAGEM.search(l["codigo"])) == quais]
        gravar(AQUI / f"{arquivo}.csv", NO_MAPA, linhas)
        print(f"{arquivo}.csv: {len(linhas)} linhas, {sum(l['numero'] != '' for l in linhas)} com marca")

    classes = [n for n in banco("?chainsaw.Gm") if re.fullmatch(r"chainsaw\.Gm\w+", n)]
    pecas = banco.classes(*classes)
    vem = lambda n: n == "chainsaw.GmBase" or n in pecas and vem(pecas[n][0])
    linhas = [{"codigo": n.removeprefix("chainsaw."), "vem_de": pecas[n][0].removeprefix("chainsaw."), "como": "lido"} for n in pecas if vem(n)]
    for nome, quais in (("portas", True), ("pecas", False)):
        juntar(AQUI / f"{nome}.csv", ["codigo", "vem_de", "nome", "como", "nota"], [l for l in linhas if bool(PASSAGEM.search(l["codigo"])) == quais], ("codigo",))

    acoes = []
    for classe, (_, campos, _) in banco.classes(*(n for n in banco("?ActionHash") if re.fullmatch(r"chainsaw\.(character\.\w+\.ActionHash|IntelligentActionHash)", n))).items():
        quem = classe.split(".")[2] if classe.count(".") > 2 else "companheiro"
        quem = {"player": "jogador"}.get(quem, re.sub(r"^(ch\d)", r"\1_", quem))
        for c in dict.fromkeys(re.sub(r"^<(.+)>k__BackingField$", r"\1", c) for c in campos):
            acoes.append({"personagem": quem, "numero": murmur(c.encode("utf-16le")), "codigo": c, "como": "lido"})
    juntar(AQUI / "acoes.csv", ["personagem", "numero", "codigo", "como", "nota"], acoes, ("personagem", "numero"))

    # Os lugares só das funções que o conector chama: ele as acha pelo nome; o número serve para ler uma queda ou o código do jogo.
    fonte = "\n".join(p.read_text("utf-8") for p in (AQUI.parent / "rust").rglob("*.rs"))
    textos = set(re.findall(r'"([^"\s]+)"', fonte))
    lugares = []
    for classe, (_, _, funcoes) in banco.classes(*sorted(t for t in textos if re.fullmatch(r"(via|chainsaw|System|soundlib|share)\.[\w.`]+", t))).items():
        lugares += [{"classe": classe, "funcao": f"{n}({p})", "endereco": e, "devolve": d} for e, n, p, d in funcoes if n in textos]
    juntar(AQUI / f"enderecos-{versao}.csv", ["classe", "funcao", "endereco", "devolve"], lugares, ("classe", "funcao", "endereco"))


if __name__ == "__main__":
    if len(sys.argv) not in (3, 4):
        raise SystemExit(__doc__)
    principal(Path(sys.argv[1]).resolve(), sys.argv[2], *(sys.argv[3:] or [PASTA]))
