"""Extrai as listas do Dark Souls III dos arquivos dele (uns 25 segundos).

    python conectores/darksouls3/dados/extrair.py <arquivo das chaves> [pasta do jogo]

As chaves dos pacotes só existem com o jogo aberto, e não vão para o repositório. Como pegá-las: tools/leitores/from_software.py, do ModBridge.
"""
import re
import struct
import sys
from collections import Counter
from pathlib import Path

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI.parents[2] / "ferramentas"))
from comum import leitores  # noqa: E402
from listas import gravar, juntar  # noqa: E402

sys.path.insert(0, leitores())
from from_software import Jogo, bnd, fmg, msb, param, tabelas, tae  # noqa: E402

PASTA = "C:/Program Files (x86)/Steam/steamapps/common/DARK SOULS III/Game"
PESSOA = ["numero", "codigo", "nome", "time", "muda_de_lado", "como", "nota"]
ITEM = ["numero", "nome", "tipo", "como", "nota"]
# Os textos de cada assunto: o do jogo e os das duas expansões.
GENTE, LUGARES, MENU = (18, 215, 255), (19, 216, 256), (200, 232, 272)
BENS, ARMAS, ROUPAS, ANEIS, MAGIAS = (10, 210, 250), (11, 211, 251), (12, 212, 252), (13, 213, 253), (14, 214, 254)
# O começo do número de um item diz o tipo dele.
CATEGORIA = {"arma": 0, "armadura": 0x10000000, "anel": 0x20000000, "objeto": 0x40000000}
# O time de um personagem (byte 303 de NpcParam): quem luta ao lado de quem joga, quem só conversa, e quem é contra.
AMIGOS, DE_CONVERSA, CONTRA = {2, 8, 12, 28}, {1, 26}, {6, 7, 16, 27, 30, 31, 32, 33}
# O que o nome de quem fez o mapa diz de uma coisa que se aciona.
ACAO = {"扉": "porta", "門": "portão", "格子": "grade", "はしご": "escada", "梯子": "escada", "レバー": "alavanca", "エレベータ": "elevador", "宝箱": "baú", "鐘": "sino", "橋": "ponte"}
PASSAGEM = {"porta", "portão", "grade", "escada"}


def principal(chaves, pasta=PASTA):
    jogo, tabela = Jogo(pasta, chaves), {n.removesuffix(".param"): param(b) for n, b in tabelas(pasta, "DarkSoulsIII.exe", b"ds3#jn").items() if n.endswith(".param")}
    textos = {}
    for arquivo in ("item", "menu"):
        for _, numero, b in bnd(jogo.ler(f"/msg/porbr/{arquivo}_dlc2.msgbnd.dcx")):
            textos[numero] = fmg(b)
    texto = lambda onde, n: next((re.sub(r"\s+", " ", t).strip() for o in onde if (t := textos[o].get(n))), "")
    inteiro = lambda linha, o: struct.unpack_from("<i", linha, o)[0]

    mapas = {}
    for area in range(30, 60):
        for parte in range(10):
            if b := jogo.ler(f"/map/mapstudio/m{area}_{parte:02}_00_00.msb.dcx"):
                mapas[f"m{area}_{parte:02}"] = msb(b)

    # Um lugar de número 3705 fica no mapa m37_00.
    nomes = {}
    for o in LUGARES:
        for n, t in sorted(textos[o].items()):
            mapa = f"m{n // 100}_{n // 10 % 10:02}"
            if t.strip():
                nomes.setdefault({"m30_04": "m34_01"}.get(mapa, mapa), {})[t.strip()] = None  # o texto 3040 é o nome da biblioteca, que fica no m34_01
    juntar(AQUI / "mapas.csv", ["codigo", "nome", "como", "nota"], [{"codigo": m, "nome": " / ".join(nomes.get(m, {})), "como": "lido"} for m in sorted({*mapas, *nomes})], ("codigo",))

    gente = tabela["NpcParam"]
    modelo, onde_esta = {}, []
    for mapa, (pecas, _) in mapas.items():
        for tipo, nome, codigo, lugar, _, marca, dados in pecas:
            if tipo == "inimigo" and (quem := inteiro(dados, 12)) in gente:
                modelo.setdefault(quem, Counter())[codigo] += 1
                onde_esta.append({"numero": marca if marca > 0 else "", "codigo": codigo, "quem": quem, "nome": texto(GENTE, inteiro(gente[quem], 8)), "mapa": mapa, **posicao(lugar), "como": "lido"})

    times = {}
    for linha in gente.values():
        times.setdefault(inteiro(linha, 8), set()).add(linha[303])
    listas = {}
    for n, linha in gente.items():
        nome_dele, time = inteiro(linha, 8), linha[303]
        nome = texto(GENTE, nome_dele)
        if n < 1000 and not nome and n not in modelo:
            continue  # linhas de prova
        muda = bool(nome) and bool(times[nome_dele] & CONTRA) and bool(times[nome_dele] & (AMIGOS | {26}))
        if 901000 <= nome_dele < 907000 or linha[302] == 1 and nome:
            lista = "chefes"
        elif time in AMIGOS:
            lista = "aliados"
        elif time in DE_CONVERSA and nome:
            lista = "neutros"
        else:
            lista = "inimigos"
        listas.setdefault(lista, []).append({
            "numero": n, "codigo": modelo[n].most_common(1)[0][0] if n in modelo else "", "nome": nome, "time": time, "muda_de_lado": "sim" if muda else "", "como": "lido",
            "nota": "" if n in modelo else "não está posto em nenhum mapa lido",
        })
    for nome, linhas in listas.items():
        juntar(AQUI / f"{nome}.csv", PESSOA, linhas)

    itens = [{"numero": CATEGORIA[tipo] + n, "nome": nome, "tipo": tipo, "como": "lido"}
             for tipo, t, onde in (("armadura", "EquipParamProtector", ROUPAS), ("anel", "EquipParamAccessory", ANEIS), ("objeto", "EquipParamGoods", BENS)) for n in tabela[t] if (nome := texto(onde, n))]
    chave = {CATEGORIA["objeto"] + n for n, linha in tabela["EquipParamGoods"].items() if linha[58] == 1}
    juntar(AQUI / "itens.csv", ITEM, [i for i in itens if i["numero"] not in chave])
    juntar(AQUI / "itens-chave.csv", ITEM, [i | {"tipo": "chave"} for i in itens if i["numero"] in chave])
    # O número de uma arma é o dela + 100 por tipo de infusão + o reforço: aqui vai só a arma sem nada.
    juntar(AQUI / "armas.csv", ITEM, [{"numero": n, "nome": nome, "tipo": "arma" if n >= 1_000_000 else "munição", "como": "lido"} for n in tabela["EquipParamWeapon"] if (n < 1_000_000 or n % 10000 == 0) and (nome := texto(ARMAS, n))])
    juntar(AQUI / "magias.csv", ["numero", "nome", "como", "nota"], [{"numero": n, "nome": nome, "como": "lido"} for n in tabela["Magic"] if (nome := texto(MAGIAS, n))])

    por_marca = {p[5]: (m, p[3]) for m, (pecas, _) in mapas.items() for p in pecas if p[5] > 0}
    fogueiras = {}
    for linha in tabela["BonfireWarpParam"].values():
        acesa, objeto, nome = struct.unpack_from("<3i", linha)
        mapa, lugar = por_marca.get(objeto, ("", None))
        if acesa > 0:
            fogueiras.setdefault(acesa, {"numero": acesa, "objeto": objeto, "nome": texto(MENU, nome), "mapa": mapa, **(posicao(lugar) if lugar else {}), "como": "lido"})
    juntar(AQUI / "fogueiras.csv", ["numero", "objeto", "nome", "mapa", "x", "y", "z", "como", "nota"], list(fogueiras.values()))

    no_mapa, tesouros = [], []
    de_onde = {v: k for k, v in CATEGORIA.items()}
    nome_do_item = {i["numero"]: i["nome"] for i in itens}
    for mapa, (pecas, eventos) in mapas.items():
        for tipo, nome, dados in eventos:
            if tipo == 7 and len(dados) >= 20:
                objeto, peca, acao, _, marca = struct.unpack_from("<5i", dados)
                achada = pecas[peca] if 0 <= peca < len(pecas) else next((p for p in pecas if objeto > 0 and p[5] == objeto), None)
                oque = next((v for k, v in ACAO.items() if k in nome), "")
                no_mapa.append({"numero": marca if marca > 0 else "", "codigo": achada[2] if achada else "", "nome": oque, "mapa": mapa, **(posicao(achada[3]) if achada else {}), "objeto": objeto if objeto > 0 else "", "acao": acao if acao > 0 else "", "como": "lido"})
            elif tipo == 4:
                _, _, peca, _, lote = struct.unpack_from("<5i", dados)
                while (linha := tabela["ItemLotParam"].get(lote)) is not None:  # os lotes seguidos saem juntos
                    dentro = [CATEGORIA[de_onde[c]] + i for i, c in zip(struct.unpack_from("<8i", linha), struct.unpack_from("<8I", linha, 32)) if i > 0 and c in de_onde]
                    dentro = list(dict.fromkeys(dentro))
                    nomes_dele = " / ".join(filter(None, (nome_do_item.get(i) or texto(ARMAS, i) for i in dentro)))
                    lugar = posicao(pecas[peca][3]) if 0 <= peca < len(pecas) else {}
                    tesouros.append({"numero": inteiro(linha, 128), "lote": lote, "itens": " ".join(map(str, dentro)), "nome": nomes_dele, "mapa": mapa, **lugar, "como": "lido"})
                    lote += 1
    for arquivo, colunas, linhas in (
        ("portas-no-mapa", ["numero", "codigo", "nome", "mapa", "x", "y", "z", "objeto", "acao", "como"], [l for l in no_mapa if l["nome"] in PASSAGEM]),
        ("pecas-no-mapa", ["numero", "codigo", "nome", "mapa", "x", "y", "z", "objeto", "acao", "como"], [l for l in no_mapa if l["nome"] not in PASSAGEM]),
        ("itens-no-mapa", ["numero", "lote", "itens", "nome", "mapa", "x", "y", "z", "como"], tesouros),
        ("personagens-no-mapa", ["numero", "codigo", "quem", "nome", "mapa", "x", "y", "z", "como"], onde_esta),
    ):
        unicas = {tuple(l.items()): l for l in linhas}
        gravar(AQUI / f"{arquivo}.csv", colunas, sorted(unicas.values(), key=lambda l: (l["mapa"], l["numero"] or 0, l.get("x", 0), l.get("y", 0), l.get("z", 0))))
        print(f"{arquivo}.csv: {len(unicas)} linhas")
    acoes(jogo)
    animacoes(jogo)
    if jogo.fechados:
        print("pacotes que as chaves não abriram:", ", ".join(f for f in jogo.fechados if f != "Data0.bhd"))


def acoes(jogo):
    """Os pedidos que mudam o que um personagem faz ("W_Attack3000"). A numeração é uma só, para a pessoa e para todas as criaturas."""
    texto = jogo.ler("/action/eventnameid.txt").decode("ascii", "ignore")
    juntar(AQUI / "acoes.csv", ["numero", "codigo", "como", "nota"], [{"numero": int(n), "codigo": nome, "como": "lido"} for n, nome in re.findall(r'^(\d+) *= "(.+)"', texto, re.M)])


def animacoes(jogo):
    """As animações de cada modelo. Na pessoa (c0000), os milhões do número são o grupo, que nos golpes é o tipo da arma (23 = espada reta)."""
    linhas = {}
    for n in range(8000):
        modelo = f"c{n:04}"
        for parte in [""] if n else ["", "_a00_hi", "_a00_md", "_a00_lo", *(f"_a{i}x" for i in range(10)), "_dlc1", "_dlc2"]:
            if not (b := jogo.ler(f"/chr/{modelo}{parte}.anibnd.dcx")):
                continue
            for nome, _, dentro in bnd(b):
                nome = nome.rsplit("\\", 1)[-1].lower()
                if achado := re.fullmatch(r"a(\d+)_(\d+)\.hkx", nome):
                    linhas.setdefault((modelo, int(achado[1]) * 1_000_000 + int(achado[2])), {})
                elif nome.endswith(".tae"):
                    grupo = int(nome[1:-4]) * 1_000_000 if n == 0 else 0
                    for numero, (eventos, copia) in tae(dentro).items():
                        linha = linhas.setdefault((modelo, grupo + numero), {})
                        linha["copia"] = copia or ""
                        for tipo, coluna in ((1, "golpes"), (2, "tiros")):
                            linha[coluna] = " ".join(dict.fromkeys(str(struct.unpack_from("<i", dados, 8)[0]) for t, _, _, dados in eventos if t == tipo))
    juntar(AQUI / "animacoes.csv", ["personagem", "numero", "codigo", "golpes", "tiros", "copia", "como", "nota"],
           [{"personagem": m, "numero": n, "codigo": f"a{n // 1_000_000:03}_{n % 1_000_000:06}", **resto, "como": "lido"} for (m, n), resto in sorted(linhas.items())], ("personagem", "numero"))


def posicao(lugar):
    return {e: round(v, 2) + 0.0 for e, v in zip("xyz", lugar)}


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        raise SystemExit(__doc__)
    principal(*sys.argv[1:])
