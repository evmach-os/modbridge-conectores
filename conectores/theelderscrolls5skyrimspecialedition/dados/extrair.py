"""Extrai as listas do Skyrim Special Edition dos arquivos dele, sem abrir o jogo (uns 30 segundos).

    python conectores/theelderscrolls5skyrimspecialedition/dados/extrair.py [pasta do jogo]
"""
import struct
import sys
from pathlib import Path

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI.parents[2] / "ferramentas"))
from comum import leitores  # noqa: E402
from listas import gravar, juntar  # noqa: E402

sys.path.insert(0, leitores())
from bethesda import Jogo  # noqa: E402

PASTA = "C:/Program Files (x86)/Steam/steamapps/common/Skyrim Special Edition"
ARQUIVOS = ["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"]
ITENS = {"ARMO": "armadura", "ALCH": "poção ou comida", "INGR": "ingrediente", "BOOK": "livro", "MISC": "diverso", "AMMO": "munição", "SLGM": "gema de alma", "SCRL": "pergaminho"}
JOGADOR, GRUPO_DO_JOGADOR = 0x7, 0xDB1
PODE_SEGUIR = {0x5C84D, 0x5C84E}  # PotentialFollowerFaction e CurrentFollowerFaction
DRAGOES = 0x32D9C  # DragonFaction: quem manda o dragão atacar é o script, e não os dados dele
PESSOA = ["numero", "codigo", "nome", "muda_de_lado", "como", "nota"]
hexa = "{:08X}".format  # como o console do jogo escreve


class Personagens:
    def __init__(self, jogo, registros):
        self.jogo, self.r = jogo, registros
        self.contra = set()
        for f in registros.values():
            for v in f.campos.get("XNAM", []) if f.tipo == "FACT" else []:
                outro, _, reacao = struct.unpack_from("<IiI", v)
                if reacao == 1 and GRUPO_DO_JOGADOR in (par := (f.numero, f.arquivo[1](outro))):
                    self.contra |= set(par) - {GRUPO_DO_JOGADOR}

    def de(self, r, marca, vezes=12):
        """De onde vem uma parte do personagem: dele, ou do modelo de que foi copiado. Um modelo que é sorteio vale pelo primeiro da lista."""
        while vezes and r.tipo != "NPC_" or "TPLT" in r.campos and struct.unpack_from("<H", r.campos["ACBS"][0], 18)[0] & marca:
            vezes -= 1
            proximo = self.r.get(next(iter(self.jogo.numeros(r, *(("TPLT",) if r.tipo == "NPC_" else ("LVLO", 4)))), 0))
            if proximo is None or not vezes:
                break
            r = proximo
        return r

    def linha(self, r):
        j = self.jogo
        grupos = set(j.numeros(self.de(r, 4), "SNAM"))
        mente = self.de(r, 0x10).campos.get("AIDT", [bytes(20)])[0]
        # Bicho que não caça ninguém, mas ataca quem passa desta distância.
        perto = struct.unpack_from("<I", mente, 16)[0] if len(mente) >= 20 and mente[6] & 1 else 0
        unico = struct.unpack_from("<I", r.campos["ACBS"][0])[0] & 0x20
        crime = next((self.r[c] for c in j.numeros(self.de(r, 4), "CRIF") if c in self.r), None)
        # 0 não ataca; 1 ataca inimigo; 2 ataca também quem é neutro; 3 ataca todos.
        inimigo = mente[0] >= 2 or mente[0] == 1 and bool(grupos & self.contra) or perto > 0 or DRAGOES in grupos
        if r.numero == JOGADOR:
            lista = "principais"
        elif grupos & PODE_SEGUIR:
            lista = "aliados"
        elif inimigo:
            lista = "chefes" if unico else "inimigos"
        else:
            lista = "neutros"
        nota = "pode seguir o jogador" if lista == "aliados" else f"ataca quem comete crime: {j.codigo(crime)}" if crime and lista == "neutros" else ""
        if perto and lista in ("inimigos", "chefes") and not mente[0]:
            nota = f"ataca quem chega a {perto} de distância"
        nome = j.texto(r, "FULL") or j.texto(self.de(r, 0x80), "FULL")
        return lista, {"numero": hexa(r.numero), "codigo": j.codigo(r), "nome": nome, "muda_de_lado": "sim" if nota and lista in ("aliados", "neutros") else "", "como": "lido", "nota": nota}


def principal(pasta):
    jogo = Jogo(Path(pasta) / "Data", ARQUIVOS, "Skyrim - Interface.bsa", "english")
    r = jogo.registros({"NPC_", "LVLN", "FACT", "WEAP", "KEYM", "QUST", "CELL", "WRLD", "DOOR", "REFR", *ITENS})
    de = lambda *tipos: [x for x in sorted(r.values(), key=lambda x: x.numero) if x.tipo in tipos]
    simples = lambda x: {"numero": hexa(x.numero), "codigo": jogo.codigo(x), "nome": jogo.texto(x, "FULL"), "como": "lido"}

    pessoas, listas = Personagens(jogo, r), {}
    for x in de("NPC_"):
        lista, linha = pessoas.linha(x)
        listas.setdefault(lista, []).append(linha)
    for nome, linhas in listas.items():
        juntar(AQUI / f"{nome}.csv", PESSOA, linhas)
    juntar(AQUI / "grupos.csv", ["numero", "codigo", "nome", "contra_o_jogador", "como", "nota"], [simples(x) | {"contra_o_jogador": "sim" if x.numero in pessoas.contra else "não"} for x in de("FACT")])

    # Sem nome, é roupa de corpo, arma de criatura ou peça de cenário: não aparece na mochila.
    com_nome = lambda *tipos: [l | {"tipo": ITENS.get(x.tipo, "arma" if x.tipo == "WEAP" else "chave")} for x in de(*tipos) if (l := simples(x))["nome"]]
    for nome, tipos in (("itens", tuple(ITENS)), ("armas", ("WEAP",)), ("itens-chave", ("KEYM",))):
        juntar(AQUI / f"{nome}.csv", ["numero", "codigo", "nome", "tipo", "como", "nota"], com_nome(*tipos))
    juntar(AQUI / "missoes.csv", ["numero", "codigo", "nome", "como", "nota"], [simples(x) for x in de("QUST")])

    dentro = lambda c: c.tipo == "CELL" and c.campos.get("DATA", [b"\0"])[0][0] & 1
    mapas = [simples(x) | {"tipo": "mundo" if x.tipo == "WRLD" else "interior" if dentro(x) else "exterior"} for x in de("WRLD", "CELL") if jogo.codigo(x)]
    juntar(AQUI / "mapas.csv", ["numero", "codigo", "nome", "tipo", "como", "nota"], mapas)

    def mapa(x):
        """O interior, ou o mundo, em que está um objeto: um pedaço de mundo aberto não tem nome."""
        c = r.get(x.lugar)
        c = c if c is None or c.tipo == "WRLD" or dentro(c) else r.get(c.lugar, c)
        return jogo.codigo(c) if c else ""

    portas = []
    for x in de("REFR"):
        base = r.get(next(iter(jogo.numeros(x, "NAME")), 0))
        if base is None or base.tipo != "DOOR" or x.marcas & 0x20:  # 0x20: apagada por um arquivo depois
            continue
        outra = r.get(next(iter(jogo.numeros(x, "XTEL")), 0))
        tranca = x.campos.get("XLOC", [b""])[0]
        chave = r.get(jogo.numeros(x, "XLOC", 4)[0]) if len(tranca) >= 8 else None
        portas.append({
            "numero": hexa(x.numero), "codigo": jogo.codigo(base), "nome": jogo.texto(base, "FULL"), "mapa": mapa(x),
            **{e: round(v, 1) + 0.0 for e, v in zip("xyz", struct.unpack_from("<3f", x.campos["DATA"][0]))},
            "leva_para": hexa(outra.numero) if outra else "", "mapa_de_la": mapa(outra) if outra else "",
            "tranca": tranca[0] if tranca else "", "chave": jogo.codigo(chave) if chave else "", "como": "lido",
        })
    gravar(AQUI / "portas-no-mapa.csv", ["numero", "codigo", "nome", "mapa", "x", "y", "z", "leva_para", "mapa_de_la", "tranca", "chave", "como"], portas)
    print(f"portas-no-mapa.csv: {len(portas)} linhas, {sum(bool(p['leva_para']) for p in portas)} levam a outro lugar, {sum(p['tranca'] != '' for p in portas)} com tranca")


if __name__ == "__main__":
    principal(*(sys.argv[1:] or [PASTA]))
