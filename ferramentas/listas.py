"""As listas do jogo: conectores/<id>/dados/*.csv (docs/DADOS.md).

    python ferramentas/listas.py                 quantas linhas tem cada lista, e quantas ainda sem nome
    python ferramentas/listas.py --conferir      prova que extrair de novo não perde o que a lista sabia
    python ferramentas/listas.py procurar <texto> [id]   acha um número, um código ou um nome em todas as listas

Quem extrai usa `juntar`: o que veio do jogo agora vale, e o que só o arquivo sabia (nome, nota) continua.
"""
import csv
import sys
import tempfile
from pathlib import Path

from comum import CONECTORES

COMO = ("lido", "visto", "suposto")  # lido nos dados ou no código do jogo; visto com o jogo aberto; dedução
CHAVES = ("numero", "codigo", "funcao")


def ler(arquivo):
    with open(arquivo, encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


def gravar(arquivo, colunas, linhas):
    arquivo.parent.mkdir(parents=True, exist_ok=True)
    with open(arquivo, "w", encoding="utf-8", newline="") as f:
        saida = csv.DictWriter(f, colunas, lineterminator="\n")
        saida.writeheader()
        saida.writerows(linhas)


def chave(linha, com):
    return tuple(linha.get(c) or "" for c in com)


def juntar(arquivo, colunas, novas, com=("numero",)):
    """Atualiza a lista e diz o que mudou. Um valor novo vazio não apaga o que o arquivo já tinha, e uma linha que não veio desta vez fica."""
    antes = {chave(l, com): l for l in ler(arquivo)} if arquivo.exists() else {}
    depois = dict(antes)
    contas = {"novas": 0, "mudaram": 0}
    for nova in novas:
        nova = {c: str(nova.get(c) or "") if nova.get(c) != 0 else "0" for c in colunas}
        k = chave(nova, com)
        velha = depois.get(k)
        if velha is None:
            contas["novas"] += 1
            depois[k] = nova
            continue
        junta = {c: nova[c] or velha.get(c) or "" for c in colunas}
        # O nome que já estava lá guarda o "como se sabe" dele, e o que foi visto no jogo vale mais que o lido nos arquivos.
        if velha.get("nome") and "como" in colunas and (not nova.get("nome") or velha["como"] == "visto"):
            if nova.get("nome") and nova["nome"] != velha["nome"]:
                print(f"  {arquivo.name}: {'/'.join(k)}: fica o nome visto, {velha['nome']}; o arquivo do jogo diz {nova['nome']}")
            junta["nome"], junta["como"] = velha["nome"], velha["como"]
        if any(junta[c] != (velha.get(c) or "") for c in colunas):
            contas["mudaram"] += 1
            print(f"  {arquivo.name}: {'/'.join(k)}: {[f'{c}: {velha.get(c)} -> {junta[c]}' for c in colunas if junta[c] != (velha.get(c) or '')]}")
        depois[k] = junta
    faltaram = len(antes.keys() - {chave(n, com) if all(isinstance(n.get(c), str) for c in com) else tuple(str(n.get(c, "")) for c in com) for n in novas})
    numero = all(l.get("numero", "0").lstrip("-").isdigit() for l in depois.values())  # há jogo que escreve o número em hexadecimal
    ordem = lambda l: [(0, int(v), "") if numero and v.lstrip("-").isdigit() else (1, 0, v) for v in chave(l, com)]
    gravar(arquivo, colunas, sorted(depois.values(), key=ordem))
    print(f"{arquivo.name}: {len(depois)} linhas, {contas['novas']} novas, {contas['mudaram']} mudaram, {faltaram} não vieram desta vez")


def conferir(pasta):
    """O que está errado nas listas de um conector."""
    erros = []
    for arquivo in sorted((pasta / "dados").glob("*.csv")):
        onde = f"{pasta.name}/dados/{arquivo.name}"
        try:
            linhas = ler(arquivo)
        except (UnicodeDecodeError, csv.Error) as e:
            erros.append(f"{onde}: {e}")
            continue
        colunas = list(linhas[0]) if linhas else []
        if not linhas:
            erros.append(f"{onde}: vazia")
        elif not set(CHAVES) & set(colunas):
            erros.append(f"{onde}: falta a coluna `numero`, `codigo` ou `funcao`")
        for n, linha in enumerate(linhas, 2):
            if None in linha or None in linha.values():
                erros.append(f"{onde}:{n}: colunas a mais ou a menos")
            elif "como" in linha and linha["como"] not in COMO:
                erros.append(f"{onde}:{n}: `como` é {', '.join(COMO)}")
        vistas = set()
        for n, linha in enumerate(linhas, 2):
            k = tuple(v for c, v in linha.items() if c in ("numero", "codigo", "funcao", "classe", "personagem", "banco", "endereco", "mapa", "x", "y", "z", "lote", "objeto", "acao"))
            if k in vistas:
                erros.append(f"{onde}:{n}: linha repetida")
            vistas.add(k)
    return erros


def provar():
    with tempfile.TemporaryDirectory() as pasta:
        lista, colunas = Path(pasta) / "a.csv", ["numero", "codigo", "nome", "como", "nota"]
        gravar(lista, colunas, [
            {"numero": "2", "codigo": "velho", "nome": "Chefe, o", "como": "visto", "nota": "minha"},
            {"numero": "10", "codigo": "sumiu", "nome": "", "como": "lido", "nota": ""},
        ])
        novas = [{"numero": 2, "codigo": "novo", "nome": "Chefe", "como": "lido"}, {"numero": 0, "codigo": "zero", "como": "lido"}]
        for _ in range(2):  # repetir não muda nada
            juntar(lista, colunas, novas)
            assert [list(l.values()) for l in ler(lista)] == [["0", "zero", "", "lido", ""], ["2", "novo", "Chefe, o", "visto", "minha"], ["10", "sumiu", "", "lido", ""]]


def principal(args):
    if args == ["--conferir"]:
        return provar()
    if args[:1] == ["procurar"] and len(args) in (2, 3):
        texto = args[1].casefold()
        for arquivo in sorted(CONECTORES.glob(f"{args[2] if len(args) == 3 else '*'}/dados/*.csv")):
            for linha in ler(arquivo):
                if any(texto in (v or "").casefold() for v in linha.values()):
                    print(f"{arquivo.parent.parent.name}/{arquivo.stem}: " + "; ".join(f"{c}={v}" for c, v in linha.items() if v))
        return
    if args:
        raise SystemExit(__doc__)
    for arquivo in sorted(CONECTORES.glob("*/dados/*.csv")):
        linhas = ler(arquivo)
        sem = sum(not l["nome"] for l in linhas) if linhas and "nome" in linhas[0] else 0
        print(f"{arquivo.parent.parent.name}/{arquivo.stem}: {len(linhas)}" + (f", {sem} sem nome" if sem else ""))


if __name__ == "__main__":
    principal(sys.argv[1:])
