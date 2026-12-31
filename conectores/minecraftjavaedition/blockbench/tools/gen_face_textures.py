"""Gera as camadas emissivas do companheiro (protocolo 1.6): expressões da viseira e antena acesa.

Saída em conectores/minecraftjavaedition/fabric/src/main/resources/assets/modbridge/textures/entity/:

  * companion_face_<quadro>.png  (64x64, transparente fora da tela do rosto)
  * companion_antenna_on.png     (64x64, só a ponta da antena, verde-ciano)

O mod desenha essas texturas por cima do modelo com o render type "eyes" (brilho próprio, como os
olhos da aranha), escolhendo o quadro pelo tempo de jogo (CompanionFaceTextures no cliente). A
textura base (companion.png, gen_texture.py) tem a viseira e a tela apagadas: sem camada = desligado.

A tela do rosto é uma grade 6x5 (colunas 0-5, linhas 0-4) no mesmo layout de box UV do modelo:

    linha 0     -> frente da cabeça (skull), linha 2 da face  (acima da viseira)
    linhas 1-2  -> frente do cubo "visor" (6x2, saliente 0,5 px)
    linhas 3-4  -> frente da cabeça, linhas 5-6 da face        (abaixo da viseira)

coluna c = coluna c da viseira = coluna c+1 da frente da cabeça (desenhada como vista de frente).

Uso:  python gen_face_textures.py [pasta_de_saida]
Só biblioteca padrão; reaproveita faces()/cube()/write_png() de gen_texture.py.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen_texture as gt  # noqa: E402

W, H = gt.W, gt.H
DEFAULT_DIR = os.path.dirname(gt.DEFAULT_OUT)


def rgba(s, a=255):
    r, g, b, _ = gt.hexc(s)
    return (r, g, b, a)


# Fundo da tela ligada: um brilho azulado fraco (translúcido) por trás dos traços.
BACKLIGHT = rgba("#2C5A8C", 70)

PALETTE = {
    "c": rgba("#4FE3F0"),  # ciano (olhos/boca, como os olhos originais)
    "h": rgba("#C8FBFF"),  # ciano claro (brilho do olho)
    "d": rgba("#2A9FB0"),  # ciano escuro
    "p": rgba("#F29BA5"),  # bochecha rosa
    "r": rgba("#FF554A"),  # vermelho (bravo)
    "R": rgba("#FFB0A0"),  # vermelho claro
    "o": rgba("#FF8A3D"),  # laranja (dor)
    "O": rgba("#FFD2A8"),  # laranja claro
    "l": rgba("#FF4F7A"),  # coração
    "L": rgba("#FFC2D4"),  # brilho do coração
    "t": rgba("#7FC8FF"),  # lágrima
    "z": rgba("#A8D8FF"),  # zZ
    "Z": rgba("#5C8CC0"),  # zZ apagando
}

# ------------------------------------------------------------------ quadros (6 colunas x 5 linhas)
FRAMES = {
    "neutral": [
        "......",
        ".h..h.",
        ".c..c.",
        "pc..cp",
        "..cc..",
    ],
    "neutral_blink": [
        "......",
        "......",
        ".c..c.",
        "pc..cp",
        "..cc..",
    ],
    "happy": [
        "......",
        ".h..h.",
        "pc..cp",
        "c....c",
        ".cccc.",
    ],
    "angry": [
        "r....r",
        "rR..Rr",
        ".r..r.",
        "......",
        ".rrrr.",
    ],
    "thinking_0": [
        "......",
        "..h..h",
        "..d..d",
        "......",
        "......",
    ],
    "thinking_1": [
        "......",
        "..h..h",
        "..d..d",
        "......",
        ".c....",
    ],
    "thinking_2": [
        "......",
        "..h..h",
        "..d..d",
        "......",
        ".c.c..",
    ],
    "thinking_3": [
        "......",
        "..h..h",
        "..d..d",
        "......",
        ".c.c.c",
    ],
    "focused": [
        "......",
        "dd..dd",
        ".h..h.",
        "......",
        "..cc..",
    ],
    "focused_blink": [
        "......",
        "dd..dd",
        ".d..d.",
        "......",
        "..cc..",
    ],
    "surprised": [
        ".c..c.",
        ".h..h.",
        ".c..c.",
        "..cc..",
        "..cc..",
    ],
    "hurt_0": [
        "o....o",
        ".O..O.",
        "o....o",
        "..o.o.",
        ".o.o..",
    ],
    "hurt_1": [
        "o....o",
        ".o..o.",
        "o....o",
        "...o.o",
        "..o.o.",
    ],
    "sad_0": [
        "......",
        ".d..d.",
        ".c..c.",
        "..cc..",
        ".c..c.",
    ],
    "sad_1": [
        "......",
        ".d..d.",
        ".c..c.",
        "t.cc..",
        ".c..c.",
    ],
    "sad_2": [
        "......",
        ".d..d.",
        ".c..c.",
        "..cc..",
        "tc..c.",
    ],
    "love_0": [
        "ll..ll",
        "lLllll",
        "llllll",
        ".llll.",
        "..ll..",
    ],
    "love_1": [
        "......",
        ".l..l.",
        ".lLll.",
        "..ll..",
        "......",
    ],
    "talking_0": [
        "......",
        ".h..h.",
        ".c..c.",
        "......",
        "..cc..",
    ],
    "talking_1": [
        "......",
        ".h..h.",
        ".c..c.",
        "......",
        ".cccc.",
    ],
    "talking_2": [
        "......",
        ".h..h.",
        ".c..c.",
        "..cc..",
        ".cccc.",
    ],
}

# Falando com a trilha da boca (protocolo 1.11): boca fechada, meio aberta, aberta e redonda (O/U), com os olhos de cada
# emoção em talking_<emoção>_<boca>. "m" = a cor da boca.
MOUTHS = [["......", "..mm.."], ["......", ".mmmm."], ["..mm..", ".mmmm."], ["..mm..", "..mm.."]]
FRAMES["talking_3"] = FRAMES["talking_0"][:3] + [r.replace("m", "c") for r in MOUTHS[3]]
for _emotion, _eyes, _mouth in (
    ("happy", ["......", ".h..h.", "pc..cp"], "c"),
    ("sad", ["......", ".d..d.", ".c..c."], "c"),
    ("angry", ["r....r", "rR..Rr", ".r..r."], "r"),
    ("afraid", [".h..h.", ".c..c.", "......"], "d"),
    ("surprised", [".c..c.", ".h..h.", ".c..c."], "c"),
):
    for _i, _rows in enumerate(MOUTHS):
        FRAMES["talking_%s_%d" % (_emotion, _i)] = _eyes + [r.replace("m", _mouth) for r in _rows]

# resting: olhos fechados embaixo e um "Z" (3x3, como a peça Z do Tetris) subindo pela viseira, em 5 quadros.
_Z = ["zz.", ".z.", ".zz"]
for i, top in enumerate((2, 1, 0, -1, -2)):
    rows = [list("......") for _ in range(5)]
    for gy, line in enumerate(_Z):
        y = top + gy
        if 0 <= y <= 2:
            for gx, ch in enumerate(line):
                if ch != ".":
                    # entrando (embaixo) e saindo (em cima) mais apagado
                    rows[y][3 + gx] = "Z" if top in (2, -2) else "z"
    rows[3] = list("dd..dd")
    FRAMES["resting_%d" % i] = ["".join(r) for r in rows]

# booting ("inicializando", ~2 s): barra de progresso na viseira, 6 quadros.
for i in range(6):
    bar = "c" * (i + 1) + "d" * (5 - i)
    FRAMES["booting_%d" % i] = ["......", bar, bar, "......", "......"]


# ------------------------------------------------------------------ pintura
def screen_cells():
    """(coluna, linha) da grade -> pixel (x, y) da textura."""
    hx, hy, _, _ = gt.faces(gt.cube("skull"))["front"]
    vx, vy, _, _ = gt.faces(gt.cube("visor"))["front"]
    cells = {}
    for r in range(5):
        for c in range(6):
            if r in (1, 2):
                cells[(c, r)] = (vx + c, vy + r - 1)
            else:
                cells[(c, r)] = (hx + 1 + c, hy + 2 + r)
    return cells


def blank():
    return [[(0, 0, 0, 0) for _ in range(W)] for _ in range(H)]


def paint_face(rows):
    assert len(rows) == 5 and all(len(r) == 6 for r in rows), rows
    px = blank()
    for (c, r), (x, y) in screen_cells().items():
        ch = rows[r][c]
        px[y][x] = PALETTE[ch] if ch != "." else BACKLIGHT
    return px


def paint_antenna_on():
    on = rgba("#3CF5C8")
    hi = rgba("#C4FFEE")
    dim = rgba("#22B896")
    px = blank()
    for name, (x, y, w, h) in gt.faces(gt.cube("antenna_tip")).items():
        col = dim if name == "bottom" else on
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                px[yy][xx] = col
    fx, fy, _, _ = gt.faces(gt.cube("antenna_tip"))["front"]
    px[fy][fx] = hi
    tx, ty, _, _ = gt.faces(gt.cube("antenna_tip"))["top"]
    px[ty][tx] = hi
    px[ty + 1][tx + 1] = hi
    return px


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else DEFAULT_DIR
    os.makedirs(out_dir, exist_ok=True)
    for name, rows in FRAMES.items():
        gt.write_png(os.path.join(out_dir, "companion_face_%s.png" % name), paint_face(rows))
    gt.write_png(os.path.join(out_dir, "companion_antenna_on.png"), paint_antenna_on())
    print("%d quadros de expressão + antena gravados em %s" % (len(FRAMES), out_dir))


if __name__ == "__main__":
    main()
