"""Definição de origem do companheiro "player 2" (ModBridge).

Tudo em coordenadas do Blockbench (formato "Modded Entity", Y para cima, pés em y = 0,
X espelhado em relação ao ModelPart do Java). Os scripts usam este arquivo para:

  * gen_texture.py      -> pinta a textura 64x64 seguindo o layout de UV (box UV) de cada cubo;
  * gen_bbmodel.py      -> monta blockbench/companion.bbmodel (modelo + animações + textura embutida);
  * bbmodel_to_java.py  -> lê um .bbmodel (editado no Blockbench) e gera o Java.

Só biblioteca padrão do Python.
"""

# ---------------------------------------------------------------------------
# Ossos (grupos do Blockbench). pivot = "origin" do grupo no Blockbench.
# Cubos: from/to em coordenadas do Blockbench, uv = uv_offset (box UV), inflate opcional.
# ---------------------------------------------------------------------------
BONES = [
    {"name": "root", "parent": None, "pivot": [0, 0, 0], "cubes": []},
    {"name": "body", "parent": "root", "pivot": [0, 12, 0], "cubes": [
        {"name": "torso", "from": [-4, 12, -2], "to": [4, 24, 2], "uv": [16, 16]},
    ]},
    {"name": "head", "parent": "body", "pivot": [0, 24, 0], "cubes": [
        {"name": "skull", "from": [-4, 24, -4], "to": [4, 32, 4], "uv": [0, 0]},
        {"name": "visor", "from": [-3, 27, -4.5], "to": [3, 29, -3.5], "uv": [32, 0]},
        {"name": "right_ear", "from": [4, 27, -1], "to": [5, 29, 1], "uv": [32, 4]},
        {"name": "left_ear", "from": [-5, 27, -1], "to": [-4, 29, 1], "uv": [40, 4]},
    ]},
    {"name": "antenna", "parent": "head", "pivot": [0, 32, 0], "cubes": [
        {"name": "antenna_stem", "from": [-0.5, 32, -0.5], "to": [0.5, 35, 0.5], "uv": [48, 0]},
        {"name": "antenna_tip", "from": [-1, 35, -1], "to": [1, 37, 1], "uv": [52, 0]},
    ]},
    {"name": "right_arm", "parent": "body", "pivot": [5, 22, 0], "cubes": [
        {"name": "right_arm", "from": [4, 12, -2], "to": [8, 24, 2], "uv": [40, 16]},
    ]},
    {"name": "left_arm", "parent": "body", "pivot": [-5, 22, 0], "cubes": [
        {"name": "left_arm", "from": [-8, 12, -2], "to": [-4, 24, 2], "uv": [32, 48]},
    ]},
    {"name": "backpack", "parent": "body", "pivot": [0, 22, 2], "cubes": [
        {"name": "pack", "from": [-3, 15, 2], "to": [3, 22, 5], "uv": [0, 32]},
        {"name": "pocket", "from": [-2, 16, 5], "to": [2, 19, 6], "uv": [18, 32]},
        {"name": "bedroll", "from": [-3.5, 22, 2.5], "to": [3.5, 24, 4.5], "uv": [0, 42]},
    ]},
    {"name": "right_leg", "parent": "root", "pivot": [1.9, 12, 0], "cubes": [
        {"name": "right_leg", "from": [-0.1, 0, -2], "to": [3.9, 12, 2], "uv": [0, 16]},
    ]},
    {"name": "left_leg", "parent": "root", "pivot": [-1.9, 12, 0], "cubes": [
        {"name": "left_leg", "from": [-3.9, 0, -2], "to": [0.1, 12, 2], "uv": [16, 48]},
    ]},
]

TEXTURE_SIZE = (64, 64)

# ---------------------------------------------------------------------------
# Animações, em valores do Blockbench (os mesmos do painel de keyframes):
#   rotation = graus; position = pixels; scale = multiplicador.
# Cada canal: lista de (tempo_s, (x, y, z), interpolação) com interpolação
# "linear" | "catmullrom" | "step".
# loop: "loop" | "once" | "hold". override = true: a animação substitui a base
# procedural (idle/walk) em vez de somar a ela.
# ---------------------------------------------------------------------------
L = "linear"
C = "catmullrom"

ANIMATIONS = [
    {"name": "idle", "loop": "loop", "length": 3.0, "override": False, "bones": {
        "head": {"rotation": [(0.0, (0, 0, 0), C), (1.5, (2, 0, 0), C), (3.0, (0, 0, 0), C)]},
        "body": {"scale": [(0.0, (1, 1, 1), C), (1.5, (1, 1.015, 1), C), (3.0, (1, 1, 1), C)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 3), C), (1.5, (0, 0, 6), C), (3.0, (0, 0, 3), C)]},
        "left_arm": {"rotation": [(0.0, (0, 0, -3), C), (1.5, (0, 0, -6), C), (3.0, (0, 0, -3), C)]},
        "antenna": {"rotation": [(0.0, (0, 0, -8), C), (1.5, (0, 0, 8), C), (3.0, (0, 0, -8), C)]},
    }},
    {"name": "walk", "loop": "loop", "length": 1.0, "override": False, "bones": {
        "right_leg": {"rotation": [(0.0, (-30, 0, 0), C), (0.5, (30, 0, 0), C), (1.0, (-30, 0, 0), C)]},
        "left_leg": {"rotation": [(0.0, (30, 0, 0), C), (0.5, (-30, 0, 0), C), (1.0, (30, 0, 0), C)]},
        "right_arm": {"rotation": [(0.0, (30, 0, 0), C), (0.5, (-30, 0, 0), C), (1.0, (30, 0, 0), C)]},
        "left_arm": {"rotation": [(0.0, (-30, 0, 0), C), (0.5, (30, 0, 0), C), (1.0, (-30, 0, 0), C)]},
        "root": {"position": [(0.0, (0, 0, 0), C), (0.25, (0, 0.5, 0), C), (0.5, (0, 0, 0), C),
                              (0.75, (0, 0.5, 0), C), (1.0, (0, 0, 0), C)]},
        "antenna": {"rotation": [(0.0, (0, 0, 0), C), (0.25, (0, 0, 6), C), (0.5, (0, 0, 0), C),
                                 (0.75, (0, 0, -6), C), (1.0, (0, 0, 0), C)]},
    }},
    {"name": "wave", "loop": "once", "length": 1.6, "override": False, "bones": {
        "right_arm": {"rotation": [(0.0, (0, 0, 0), L), (0.2, (10, 0, 150), C), (0.45, (10, 0, 125), C),
                                   (0.7, (10, 0, 160), C), (0.95, (10, 0, 125), C), (1.2, (10, 0, 160), C),
                                   (1.6, (0, 0, 0), L)]},
        "head": {"rotation": [(0.0, (0, 0, 0), L), (0.3, (0, 0, 8), L), (1.3, (0, 0, 8), L), (1.6, (0, 0, 0), L)]},
        "antenna": {"rotation": [(0.0, (0, 0, 0), C), (0.4, (0, 0, 12), C), (0.8, (0, 0, -12), C),
                                 (1.2, (0, 0, 12), C), (1.6, (0, 0, 0), C)]},
    }},
    {"name": "attack", "loop": "once", "length": 0.5, "override": False, "bones": {
        "right_arm": {"rotation": [(0.0, (0, 0, 0), L), (0.1, (110, 0, 0), L), (0.25, (20, 0, 0), L), (0.5, (0, 0, 0), L)]},
        "body": {"rotation": [(0.0, (0, 0, 0), L), (0.1, (0, 15, 0), L), (0.25, (0, -15, 0), L), (0.5, (0, 0, 0), L)]},
    }},
    {"name": "pickup", "loop": "once", "length": 1.0, "override": False, "bones": {
        "body": {"rotation": [(0.0, (0, 0, 0), C), (0.35, (-40, 0, 0), C), (0.65, (-40, 0, 0), C), (1.0, (0, 0, 0), C)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.35, (40, 0, 0), C), (0.65, (40, 0, 0), C), (1.0, (0, 0, 0), C)]},
        "left_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.35, (30, 0, 0), C), (0.65, (30, 0, 0), C), (1.0, (0, 0, 0), C)]},
        "root": {"position": [(0.0, (0, 0, 0), C), (0.35, (0, -1.5, 0), C), (0.65, (0, -1.5, 0), C), (1.0, (0, 0, 0), C)]},
    }},
    {"name": "give", "loop": "once", "length": 1.0, "override": False, "bones": {
        "right_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.3, (75, 0, 0), C), (0.7, (75, 0, 0), C), (1.0, (0, 0, 0), C)]},
        "left_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.3, (60, 0, 0), C), (0.7, (60, 0, 0), C), (1.0, (0, 0, 0), C)]},
        "body": {"rotation": [(0.0, (0, 0, 0), C), (0.3, (-10, 0, 0), C), (0.7, (-10, 0, 0), C), (1.0, (0, 0, 0), C)]},
    }},
    {"name": "talk", "loop": "loop", "length": 0.8, "override": False, "bones": {
        "head": {"rotation": [(0.0, (0, 0, 0), C), (0.2, (6, 0, 0), C), (0.4, (-2, 0, 0), C),
                              (0.6, (4, 0, 0), C), (0.8, (0, 0, 0), C)]},
        "antenna": {"rotation": [(0.0, (0, 0, 0), C), (0.2, (0, 0, 10), C), (0.4, (0, 0, 0), C),
                                 (0.6, (0, 0, -10), C), (0.8, (0, 0, 0), C)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.4, (15, 0, 12), C), (0.8, (0, 0, 0), C)]},
    }},
    {"name": "sit", "loop": "hold", "length": 0.5, "override": True, "bones": {
        "root": {"position": [(0.0, (0, 0, 0), L), (0.5, (0, -10, 0), L)]},
        "right_leg": {"rotation": [(0.0, (0, 0, 0), L), (0.5, (90, -10, 0), L)]},
        "left_leg": {"rotation": [(0.0, (0, 0, 0), L), (0.5, (90, 10, 0), L)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 0), L), (0.5, (20, 0, 0), L)]},
        "left_arm": {"rotation": [(0.0, (0, 0, 0), L), (0.5, (20, 0, 0), L)]},
    }},
    {"name": "dance", "loop": "loop", "length": 1.2, "override": True, "bones": {
        "root": {"position": [(0.0, (0, 0, 0), C), (0.3, (0, -1, 0), C), (0.6, (0, 0, 0), C),
                              (0.9, (0, -1, 0), C), (1.2, (0, 0, 0), C)]},
        "body": {"rotation": [(0.0, (0, 0, -10), C), (0.6, (0, 0, 10), C), (1.2, (0, 0, -10), C)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 110), C), (0.6, (0, 0, 140), C), (1.2, (0, 0, 110), C)]},
        "left_arm": {"rotation": [(0.0, (0, 0, -140), C), (0.6, (0, 0, -110), C), (1.2, (0, 0, -140), C)]},
        "head": {"rotation": [(0.0, (0, 0, 8), C), (0.6, (0, 0, -8), C), (1.2, (0, 0, 8), C)]},
        "antenna": {"rotation": [(0.0, (0, 0, -15), C), (0.6, (0, 0, 15), C), (1.2, (0, 0, -15), C)]},
        "right_leg": {"rotation": [(0.0, (0, 0, 0), C), (0.3, (-15, 0, 0), C), (0.6, (0, 0, 0), C), (1.2, (0, 0, 0), C)]},
        "left_leg": {"rotation": [(0.0, (0, 0, 0), C), (0.6, (0, 0, 0), C), (0.9, (-15, 0, 0), C), (1.2, (0, 0, 0), C)]},
    }},
    {"name": "celebrate", "loop": "once", "length": 1.5, "override": True, "bones": {
        "root": {"position": [(0.0, (0, 0, 0), C), (0.25, (0, -1, 0), C), (0.5, (0, 4, 0), C), (0.75, (0, 0, 0), C),
                              (1.0, (0, 3, 0), C), (1.25, (0, 0, 0), C), (1.5, (0, 0, 0), C)]},
        "right_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.4, (0, 0, 160), C), (1.2, (0, 0, 160), C), (1.5, (0, 0, 0), C)]},
        "left_arm": {"rotation": [(0.0, (0, 0, 0), C), (0.4, (0, 0, -160), C), (1.2, (0, 0, -160), C), (1.5, (0, 0, 0), C)]},
        "head": {"rotation": [(0.0, (0, 0, 0), C), (0.4, (10, 0, 0), C), (1.2, (10, 0, 0), C), (1.5, (0, 0, 0), C)]},
        "antenna": {"rotation": [(0.0, (0, 0, 0), C), (0.3, (0, 0, 20), C), (0.6, (0, 0, -20), C),
                                 (0.9, (0, 0, 20), C), (1.2, (0, 0, -20), C), (1.5, (0, 0, 0), C)]},
    }},
]


def bone(name):
    for b in BONES:
        if b["name"] == name:
            return b
    raise KeyError(name)
