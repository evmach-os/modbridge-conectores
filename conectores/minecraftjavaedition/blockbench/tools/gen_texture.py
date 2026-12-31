"""Gera as texturas 64x64 do companheiro (conectores/minecraftjavaedition/fabric/.../textures/entity/companion*.png).

Só biblioteca padrão (zlib + struct). Pinta cada face de cada cubo seguindo o layout de
box UV do Minecraft/Blockbench a partir do uv_offset definido em companion_def.py:

    topo   = (u+d,     v,   w, d)      base  = (u+d+w,   v,   w, d)
    direita= (u,       v+d, d, h)      frente= (u+d,     v+d, w, h)
    esquerda=(u+d+w,   v+d, d, h)      costas= (u+2d+w,  v+d, w, h)

("direita/esquerda" = lado direito/esquerdo do personagem; a frente é desenhada como vista
de frente, igual a uma skin de jogador.)

Protocolo 1.6: a viseira e a tela do rosto ficam ESCURAS (apagadas) e a ponta da antena CINZA
(antena "off"). Olhos, boca, expressões e a antena acesa vêm das camadas emissivas
companion_face_*.png e companion_antenna_on.png, geradas por gen_face_textures.py.

Cores do parceiro: o corpo/roupa (macacão, gola, emblema do "2", calça, cinto, luvas, faixa das
botas e mochila) tem uma paleta por cor (SKINS). A cabeça, a viseira, o rosto e a antena são iguais
em todas. Saída: companion.png (a padrão, azul — o mod usa quando o parceiro não tem cor escolhida;
resource packs antigos continuam valendo) e companion_<cor>.png para cada cor da paleta
(azul, vermelho, verde, amarelo, roxo, laranja, rosa, grafite). companion_azul.png sai igual a
companion.png.

Uso:  python gen_texture.py                    # companion.png + companion_<cor>.png (pasta do mod)
      python gen_texture.py saida.png          # só a textura padrão (azul), neste arquivo
      python gen_texture.py --preview cores.png
          # prévia lado a lado (frente e costas de cada cor, com a viseira acesa); não grava texturas
"""
import os
import struct
import sys
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import companion_def as cd  # noqa: E402

W, H = cd.TEXTURE_SIZE
REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DEFAULT_OUT = os.path.join(REPO, "fabric", "src", "main", "resources", "assets", "modbridge",
                           "textures", "entity", "companion.png")


def hexc(s):
    s = s.lstrip("#")
    return (int(s[0:2], 16), int(s[2:4], 16), int(s[4:6], 16), 255)


# Paleta fixa (cabeça, viseira, antena, botas, detalhes): igual em todas as cores.
CREAM = hexc("#EDE6D6")
CREAM_D = hexc("#CFC6B0")
SCREEN = hexc("#1F2A44")
CYAN = hexc("#4FE3F0")
CYAN_D = hexc("#2A9FB0")
WHITE = hexc("#FFFFFF")
PINK = hexc("#F29BA5")
ORANGE = hexc("#F39C34")
ORANGE_D = hexc("#C9761C")
GREY = hexc("#8E9AA6")
TIP = hexc("#FF6B3D")
TIP_HI = hexc("#FFD08A")
# Protocolo 1.6: viseira apagada (vidro escuro + moldura) e ponta da antena desligada (cinza).
GLASS = hexc("#18213A")
GLASS_HI = hexc("#34476E")
BEZEL = hexc("#2A3450")
TIP_OFF = hexc("#77828F")
TIP_OFF_HI = hexc("#B3BCC6")
BUCKLE = hexc("#E0B23C")
BOOT = hexc("#D9DDE3")
SOLE = hexc("#3B3F47")
ROLL = hexc("#5BA35B")
ROLL_D = hexc("#3F7A3F")
STRAP = hexc("#5A3B2E")

# Paleta do corpo/roupa (o que muda com a cor). Esta é a padrão (azul) = companion.png.
BODY = {
    "SUIT": hexc("#2F80C8"),     # macacão (tronco e mangas)
    "SUIT_D": hexc("#2566A3"),   # gola
    "GLYPH": hexc("#2566A3"),    # o "2" (player 2) do emblema
    "EMBLEM": hexc("#FFD447"),   # círculo do emblema (e o ponto do distintivo do braço)
    "NAVY": hexc("#24344D"),     # calça
    "BELT": hexc("#2A2F3A"),     # cinto
    "GLOVE": hexc("#F2B134"),    # luvas
    "STRIPE": hexc("#F39C34"),   # faixa das botas
    "PACK": hexc("#E8743B"),     # mochila
    "PACK_D": hexc("#C25A27"),   # aba/topo da mochila
    "POCKET": hexc("#F39A5B"),   # bolso da mochila
}

# Cores do parceiro (EntityState.extra.skin / CompanionExpression.skin): o que cada uma troca em BODY.
SKINS = {
    "azul": {},
    "vermelho": {
        "SUIT": hexc("#D23C3C"),
        "SUIT_D": hexc("#A82C30"),
        "GLYPH": hexc("#9A2329"),
        "NAVY": hexc("#2F2A36"),
    },
    "verde": {
        "SUIT": hexc("#3FA45B"),
        "SUIT_D": hexc("#2E8046"),
        "GLYPH": hexc("#236A39"),
        "NAVY": hexc("#26372F"),
    },
    "amarelo": {
        # emblema invertido (círculo azul com o "2" amarelo) e luvas azul-marinho, para não sumirem no amarelo
        "SUIT": hexc("#F2C12E"),
        "SUIT_D": hexc("#C99A14"),
        "EMBLEM": hexc("#2F6FB8"),
        "GLYPH": hexc("#FFE680"),
        "GLOVE": hexc("#35507A"),
    },
    "roxo": {
        "SUIT": hexc("#8052C8"),
        "SUIT_D": hexc("#633CA3"),
        "GLYPH": hexc("#55308F"),
        "NAVY": hexc("#2B2540"),
    },
    "laranja": {
        # emblema creme e luvas/faixa/mochila azul-petróleo, para não sumirem no laranja
        "SUIT": hexc("#EE7D2B"),
        "SUIT_D": hexc("#C25E16"),
        "EMBLEM": hexc("#FFF1D6"),
        "GLYPH": hexc("#B4520F"),
        "GLOVE": hexc("#2A7C88"),
        "STRIPE": hexc("#2F8C99"),
        "PACK": hexc("#2F8C99"),
        "PACK_D": hexc("#226873"),
        "POCKET": hexc("#45A9B5"),
    },
    "rosa": {
        "SUIT": hexc("#E4669F"),
        "SUIT_D": hexc("#C04A84"),
        "GLYPH": hexc("#9C2F62"),
        "NAVY": hexc("#3B2B47"),
    },
    "grafite": {
        "SUIT": hexc("#575E6A"),
        "SUIT_D": hexc("#40464F"),
        "GLYPH": hexc("#363B44"),
        "NAVY": hexc("#24272D"),
        "BELT": hexc("#15171B"),
    },
}

# Paleta em uso (render() troca) e a textura sendo pintada.
P = dict(BODY)
canvas = [[(0, 0, 0, 0) for _ in range(W)] for _ in range(H)]


def shade(c, f):
    return (max(0, min(255, int(c[0] * f))), max(0, min(255, int(c[1] * f))), max(0, min(255, int(c[2] * f))), c[3])


def noise(x, y):
    # ruído determinístico pequeno (±3%) para a cor não ficar chapada
    n = (x * 73856093) ^ (y * 19349663)
    return 0.97 + ((n >> 3) % 7) * 0.01


def put(x, y, c):
    if 0 <= x < W and 0 <= y < H:
        canvas[y][x] = c


def fill(x0, y0, w, h, c, outline=None, noisy=True):
    for yy in range(y0, y0 + h):
        for xx in range(x0, x0 + w):
            col = shade(c, noise(xx, yy)) if noisy else c
            if outline is not None and w >= 3 and h >= 3 and (xx in (x0, x0 + w - 1) or yy in (y0, y0 + h - 1)):
                col = shade(col, outline)
            put(xx, yy, col)


def faces(cube):
    u, v = cube["uv"]
    f, t = cube["from"], cube["to"]
    w = int(round(t[0] - f[0]))
    h = int(round(t[1] - f[1]))
    d = int(round(t[2] - f[2]))
    return {
        "top": (u + d, v, w, d),
        "bottom": (u + d + w, v, w, d),
        "right": (u, v + d, d, h),
        "front": (u + d, v + d, w, h),
        "left": (u + d + w, v + d, d, h),
        "back": (u + 2 * d + w, v + d, w, h),
    }


FACE_SHADE = {"top": 1.08, "bottom": 0.72, "right": 0.9, "front": 1.0, "left": 0.9, "back": 0.86}


def paint_box(cube, base, outline=0.88):
    for name, (x, y, w, h) in faces(cube).items():
        fill(x, y, w, h, shade(base, FACE_SHADE[name]), outline)


def cubes():
    for b in cd.BONES:
        for c in b["cubes"]:
            yield c


def cube(name):
    for c in cubes():
        if c["name"] == name:
            return c
    raise KeyError(name)


# ----------------------------------------------------------------- cabeça
def paint_head():
    c = cube("skull")
    paint_box(c, CREAM)
    x, y, w, h = faces(c)["front"]
    # tela escura (apagada): o rosto aceso vem da camada emissiva companion_face_*.png
    for yy in range(2, 7):
        for xx in range(1, 7):
            put(x + xx, y + yy, shade(SCREEN, noise(xx, yy)))
    # costas: parafusos/painel
    bx, by, bw, bh = faces(c)["back"]
    fill(bx + 2, by + 2, 4, 3, CREAM_D, 0.9)
    put(bx + 1, by + 6, GREY)
    put(bx + 6, by + 6, GREY)
    # topo: anel onde entra a antena
    tx, ty, tw, th = faces(c)["top"]
    fill(tx + 3, ty + 3, 2, 2, GREY, None)

    # viseira: vidro escuro com moldura e um reflexo (os olhos acesos vêm da camada emissiva)
    v = cube("visor")
    paint_box(v, BEZEL, 0.95)
    fx, fy, fw, fh = faces(v)["front"]
    fill(fx, fy, fw, fh, GLASS, None)
    put(fx + fw - 1, fy, GLASS_HI)

    for name in ("right_ear", "left_ear"):
        e = cube(name)
        paint_box(e, ORANGE)
    for name, side in (("right_ear", "right"), ("left_ear", "left")):
        sx, sy, sw, sh = faces(cube(name))[side]
        fill(sx, sy, sw, sh, ORANGE_D, None)

    s = cube("antenna_stem")
    paint_box(s, GREY, 0.95)
    # ponta da antena desligada (cinza); acesa = camada emissiva companion_antenna_on.png
    tip = cube("antenna_tip")
    paint_box(tip, TIP_OFF, 0.95)
    fx, fy, fw, fh = faces(tip)["front"]
    put(fx, fy, TIP_OFF_HI)
    tx, ty, tw, th = faces(tip)["top"]
    put(tx, ty, TIP_OFF_HI)
    put(tx + 1, ty + 1, TIP_OFF_HI)


# ----------------------------------------------------------------- corpo
GLYPH_2 = [
    "###",
    "..#",
    "###",
    "#..",
    "###",
]


def paint_body():
    c = cube("torso")
    paint_box(c, P["SUIT"])
    f = faces(c)
    for face in ("front", "back", "right", "left"):
        x, y, w, h = f[face]
        # cinto na linha 8, calça abaixo
        for xx in range(w):
            put(x + xx, y + 8, shade(P["BELT"], noise(xx, 8)))
            for yy in range(9, h):
                put(x + xx, y + yy, shade(P["NAVY"], FACE_SHADE[face] * noise(xx, yy)))
    x, y, w, h = f["front"]
    put(x + 3, y + 8, BUCKLE)
    put(x + 4, y + 8, BUCKLE)
    # gola
    for xx in range(2, 6):
        put(x + xx, y, shade(P["SUIT_D"], 1.0))
    # emblema "2" (player 2) num círculo
    for yy in range(1, 8):
        for xx in range(1, 7):
            corner = (xx in (1, 6)) and (yy in (1, 7))
            if not corner:
                put(x + xx, y + yy, shade(P["EMBLEM"], noise(xx, yy)))
    for gy, row in enumerate(GLYPH_2):
        for gx, ch in enumerate(row):
            if ch == "#":
                put(x + 2 + gx + 0, y + 2 + gy, P["GLYPH"])
    # costas: alças da mochila
    bx, by, bw, bh = f["back"]
    for yy in range(0, 8):
        put(bx + 1, by + yy, STRAP)
        put(bx + 6, by + yy, STRAP)


def paint_limb(name, sleeve, hand, badge_side=None, stripe=None):
    c = cube(name)
    f = faces(c)
    for face, (x, y, w, h) in f.items():
        if face in ("top",):
            fill(x, y, w, h, shade(sleeve, FACE_SHADE[face]), 0.88)
        elif face == "bottom":
            fill(x, y, w, h, shade(hand if stripe is None else SOLE, FACE_SHADE[face]), 0.88)
        else:
            for yy in range(h):
                for xx in range(w):
                    if yy < 7:
                        col = sleeve
                    elif yy == 7:
                        col = stripe if stripe is not None else CREAM
                    else:
                        col = hand
                    col = shade(col, FACE_SHADE[face] * noise(x + xx, y + yy))
                    if xx in (0, w - 1) and w >= 3:
                        col = shade(col, 0.9)
                    put(x + xx, y + yy, col)
    if badge_side is not None:
        x, y, w, h = f[badge_side]
        fill(x + 1, y + 2, 2, 2, WHITE, None, noisy=False)
        put(x + 1, y + 2, P["EMBLEM"])


def paint_arms():
    paint_limb("right_arm", P["SUIT"], P["GLOVE"])
    paint_limb("left_arm", P["SUIT"], P["GLOVE"], badge_side="left")


def paint_legs():
    for name in ("right_leg", "left_leg"):
        c = cube(name)
        f = faces(c)
        for face, (x, y, w, h) in f.items():
            if face == "top":
                fill(x, y, w, h, shade(P["NAVY"], FACE_SHADE[face]), 0.88)
            elif face == "bottom":
                fill(x, y, w, h, SOLE, 0.85)
            else:
                for yy in range(h):
                    for xx in range(w):
                        if yy < 8:
                            col = P["NAVY"]
                        elif yy == 8:
                            col = P["STRIPE"]
                        elif yy < 11:
                            col = BOOT
                        else:
                            col = SOLE
                        col = shade(col, FACE_SHADE[face] * noise(x + xx, y + yy))
                        put(x + xx, y + yy, col)
                # joelheira
                if face == "front":
                    fill(x + 1, y + 4, 2, 2, GREY, None)


def paint_backpack():
    p = cube("pack")
    paint_box(p, P["PACK"])
    f = faces(p)
    x, y, w, h = f["top"]
    fill(x, y, w, h, P["PACK_D"], None)
    x, y, w, h = f["back"]
    for xx in range(w):
        put(x + xx, y + 1, P["PACK_D"])  # aba
    put(x + 2, y + 2, BUCKLE)
    put(x + 3, y + 2, BUCKLE)
    q = cube("pocket")
    paint_box(q, P["POCKET"], 0.9)
    x, y, w, h = faces(q)["back"]
    for xx in range(w):
        put(x + xx, y, WHITE)  # zíper
    r = cube("bedroll")
    paint_box(r, ROLL, 0.92)
    for face in ("top", "bottom", "front", "back"):
        x, y, w, h = faces(r)[face]
        for yy in range(h):
            put(x + 1, y + yy, STRAP)
            put(x + w - 2, y + yy, STRAP)
    for face in ("right", "left"):
        x, y, w, h = faces(r)[face]
        fill(x, y, w, h, ROLL_D, None)


def render(skin=None):
    """Pinta a textura inteira com a paleta da cor (None = a padrão, azul) e devolve as linhas de pixels."""
    global canvas, P
    P = dict(BODY)
    if skin is not None:
        P.update(SKINS[skin])
    canvas = [[(0, 0, 0, 0) for _ in range(W)] for _ in range(H)]
    paint_head()
    paint_body()
    paint_arms()
    paint_legs()
    paint_backpack()
    return canvas


def write_png(path, pixels):
    width, height = len(pixels[0]), len(pixels)
    raw = bytearray()
    for row in pixels:
        raw.append(0)
        for (r, g, b, a) in row:
            raw += bytes((r, g, b, a))

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    png += chunk(b"IEND", b"")
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "wb") as fh:
        fh.write(png)


# ----------------------------------------------------------------- prévia (--preview)
def read_png(path):
    """Lê um PNG RGBA 8 bits sem entrelaçamento (o formato que write_png grava) -> linhas de pixels."""
    with open(path, "rb") as fh:
        data = fh.read()
    pos, idat, width, height = 8, b"", 0, 0
    while pos < len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        tag = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + length]
        if tag == b"IHDR":
            width, height, depth, ctype = struct.unpack(">IIBB", body[:10])
            if depth != 8 or ctype != 6:
                raise ValueError("só PNG RGBA 8 bits: " + path)
        elif tag == b"IDAT":
            idat += body
        pos += 12 + length
    raw = zlib.decompress(idat)
    stride = width * 4
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(height):
        kind = raw[i]
        line = bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - 4] if x >= 4 else 0
            b = prev[x]
            c = prev[x - 4] if x >= 4 else 0
            if kind == 1:
                line[x] = (line[x] + a) & 255
            elif kind == 2:
                line[x] = (line[x] + b) & 255
            elif kind == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x:x + 4]) for x in range(0, stride, 4)])
        prev = line
    return rows


def over(dst, src):
    """src por cima de dst (alfa)."""
    a = src[3] / 255.0
    if a <= 0:
        return dst
    return (int(src[0] * a + dst[0] * (1 - a)), int(src[1] * a + dst[1] * (1 - a)),
            int(src[2] * a + dst[2] * (1 - a)), 255)


def draw_view(img, ox, oy, tex, scale, side):
    """Vista ortográfica de frente ("front") ou de costas ("back") do modelo parado, em img a partir de (ox, oy)."""
    order = sorted(cubes(), key=lambda c: -c["from"][2] if side == "front" else c["to"][2])
    for c in order:
        fx, fy, fw, fh = faces(c)[side]
        f, t = c["from"], c["to"]
        # de frente o lado direito do personagem (x+) fica à esquerda; de costas, à direita
        left = (8 - t[0]) if side == "front" else (f[0] + 8)
        x0, x1 = int(round(left * scale)), int(round((left + t[0] - f[0]) * scale))
        y0, y1 = int(round((37 - t[1]) * scale)), int(round((37 - f[1]) * scale))
        for py in range(y0, y1):
            v = min(fh - 1, (py - y0) * fh // max(1, y1 - y0))
            for px in range(x0, x1):
                u = min(fw - 1, (px - x0) * fw // max(1, x1 - x0))
                col = tex[fy + v][fx + u]
                if col[3] > 0:
                    img[oy + py][ox + px] = over(img[oy + py][ox + px], col)


def write_preview(path):
    """Prévia: as 8 cores em 2 linhas de 4 (ordem de SKINS), cada uma de frente e de costas, viseira acesa."""
    tex_dir = os.path.dirname(DEFAULT_OUT)
    face_path = os.path.join(tex_dir, "companion_face_neutral.png")
    face = read_png(face_path) if os.path.exists(face_path) else None
    scale, gap, pad, cols = 5, 10, 16, 4
    view_w, view_h = 16 * scale, 37 * scale
    cell_w, cell_h = 2 * view_w + gap + 2 * pad, view_h + 2 * pad + 4 * scale
    names = list(SKINS)
    rows_n = (len(names) + cols - 1) // cols
    bg, cell_bg = hexc("#D9DEE4"), hexc("#EEF1F4")
    img = [[bg for _ in range(cols * cell_w)] for _ in range(rows_n * cell_h)]
    for i, name in enumerate(names):
        tex = [row[:] for row in render(name)]
        if face is not None:
            for y in range(H):
                for x in range(W):
                    tex[y][x] = over(tex[y][x], face[y][x]) if face[y][x][3] else tex[y][x]
        cx, cy = (i % cols) * cell_w, (i // cols) * cell_h
        for y in range(cy + 4, cy + cell_h - 4):
            for x in range(cx + 4, cx + cell_w - 4):
                img[y][x] = cell_bg
        draw_view(img, cx + pad, cy + pad, tex, scale, "front")
        draw_view(img, cx + pad + view_w + gap, cy + pad, tex, scale, "back")
        # faixa com a cor principal (no lugar do nome; a ordem é a de SKINS)
        suit = P["SUIT"]
        for y in range(cy + cell_h - pad - 2 * scale, cy + cell_h - pad):
            for x in range(cx + pad, cx + cell_w - pad):
                img[y][x] = suit
    write_png(path, img)
    print("prévia gravada em", path, "(ordem:", ", ".join(names) + ")")


def main():
    args = sys.argv[1:]
    if len(args) == 2 and args[0] == "--preview":
        write_preview(args[1])
        return
    if args:
        write_png(args[0], render())
        print("textura gravada em", args[0])
        return
    write_png(DEFAULT_OUT, render())
    print("textura gravada em", DEFAULT_OUT)
    out_dir = os.path.dirname(DEFAULT_OUT)
    for name in SKINS:
        out = os.path.join(out_dir, "companion_%s.png" % name)
        write_png(out, render(name))
    print("%d cores gravadas em %s (companion_<cor>.png: %s)" % (len(SKINS), out_dir, ", ".join(SKINS)))


if __name__ == "__main__":
    main()
