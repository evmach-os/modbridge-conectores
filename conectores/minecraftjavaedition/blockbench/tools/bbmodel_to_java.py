"""Converte blockbench/companion.bbmodel (editado no Blockbench) para o código Java do mod.

Gera/atualiza, a partir do .bbmodel:
  1. CompanionModel.java      -> só o trecho entre "// <bb-mesh>" e "// </bb-mesh>"
                                 (o método createBodyLayer(), no mesmo formato do export
                                 "Modded Entity" do Blockbench com nomes Mojang);
  2. CompanionAnimations.java -> inteiro (keyframes no sistema de animação próprio do mod);
  3. CompanionAnimationSpecs.java (lado servidor) -> nomes, durações e modo de loop.

Convenções (iguais às do export Java do Blockbench para "Modded Entity" com Y invertido):
  * pivô do osso raiz:   ( -px, 24 - py,  pz )
  * pivô de osso filho:  ( -(px - ppx), -(py - ppy), pz - ppz )
  * cubo: addBox(px - to.x, py - to.y, from.z - pz, largura, altura, profundidade)
  * rotação do osso: (-rx, -ry, rz) em radianos.
  As animações ficam com os valores do Blockbench (graus/pixels); a conversão de eixos é
  feita em tempo de execução pela classe KeyframeAnimation.

Uso:  python bbmodel_to_java.py [arquivo.bbmodel] [raiz_src_de_games/minecraft]
"""
import json
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
DEFAULT_BBMODEL = os.path.join(REPO, "blockbench", "companion.bbmodel")
DEFAULT_SRC = os.path.join(REPO, "fabric", "src")

MODEL_JAVA = os.path.join("client", "java", "com", "evmach", "modbridge", "features", "client", "CompanionModel.java")
ANIM_JAVA = os.path.join("client", "java", "com", "evmach", "modbridge", "features", "client", "anim",
                         "CompanionAnimations.java")
SPEC_JAVA = os.path.join("main", "java", "com", "evmach", "modbridge", "features", "companion",
                         "CompanionAnimationSpecs.java")


def f(v):
    v = float(v)
    if abs(v) < 1e-9:
        v = 0.0
    s = ("%.4f" % v).rstrip("0")
    if s.endswith("."):
        s += "0"
    return s + "F"


def to_float(v, where):
    if isinstance(v, (int, float)):
        return float(v)
    try:
        return float(str(v).strip() or "0")
    except ValueError:
        print("AVISO: valor não numérico (Molang?) em %s: %r -> 0" % (where, v), file=sys.stderr)
        return 0.0


def load(path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def collect_groups(model):
    """Devolve lista de grupos (dicts com name, origin, rotation, children, parent) na ordem do outliner."""
    elements = {e["uuid"]: e for e in model.get("elements", [])}
    group_defs = {g["uuid"]: g for g in model.get("groups", [])}  # formato 5.x
    out = []

    def visit(node, parent):
        if isinstance(node, str):
            return
        g = dict(group_defs.get(node.get("uuid"), {}))
        g.update({k: v for k, v in node.items() if k != "children"})
        name = g.get("name")
        entry = {
            "name": name,
            "origin": [float(x) for x in g.get("origin", [0, 0, 0])],
            "rotation": [float(x) for x in g.get("rotation", [0, 0, 0])],
            "parent": parent,
            "cubes": [],
            "uuid": g.get("uuid"),
        }
        out.append(entry)
        for child in node.get("children", []):
            if isinstance(child, str):
                if child in elements:
                    entry["cubes"].append(elements[child])
            else:
                visit(child, entry)

    for node in model.get("outliner", []):
        visit(node, None)
    return out


def java_ident(name):
    s = re.sub(r"[^A-Za-z0-9_]", "_", name)
    if s[0].isdigit():
        s = "_" + s
    return s


def mesh_java(model):
    groups = collect_groups(model)
    w = int(model.get("resolution", {}).get("width", 64))
    h = int(model.get("resolution", {}).get("height", 64))
    lines = [
        "    public static LayerDefinition createBodyLayer() {",
        "        MeshDefinition meshdefinition = new MeshDefinition();",
        "        PartDefinition partdefinition = meshdefinition.getRoot();",
        "",
    ]
    for g in groups:
        px, py, pz = g["origin"]
        if g["parent"] is None:
            ox, oy, oz = -px, 24.0 - py, pz
            parent_var = "partdefinition"
        else:
            qx, qy, qz = g["parent"]["origin"]
            ox, oy, oz = -(px - qx), -(py - qy), pz - qz
            parent_var = java_ident(g["parent"]["name"])
        cubes = "CubeListBuilder.create()"
        for c in g["cubes"]:
            fr = [float(x) for x in c["from"]]
            to = [float(x) for x in c["to"]]
            uv = c.get("uv_offset", [0, 0])
            inflate = float(c.get("inflate", 0))
            mirror = bool(c.get("mirror_uv", False))
            bx, by, bz = px - to[0], py - to[1], fr[2] - pz
            sx, sy, sz = to[0] - fr[0], to[1] - fr[1], to[2] - fr[2]
            part = ".texOffs(%d, %d)" % (int(uv[0]), int(uv[1]))
            if mirror:
                part += ".mirror()"
            part += ".addBox(%s, %s, %s, %s, %s, %s, new CubeDeformation(%s))" % (
                f(bx), f(by), f(bz), f(sx), f(sy), f(sz), f(inflate))
            if mirror:
                part += ".mirror(false)"
            cubes += "\n            " + part
        rx, ry, rz = g["rotation"]
        if abs(rx) + abs(ry) + abs(rz) > 1e-9:
            pose = "PartPose.offsetAndRotation(%s, %s, %s, %s, %s, %s)" % (
                f(ox), f(oy), f(oz), f(math.radians(-rx)), f(math.radians(-ry)), f(math.radians(rz)))
        else:
            pose = "PartPose.offset(%s, %s, %s)" % (f(ox), f(oy), f(oz))
        lines.append("        PartDefinition %s = %s.addOrReplaceChild(\"%s\", %s,\n            %s);" % (
            java_ident(g["name"]), parent_var, g["name"], cubes, pose))
        lines.append("")
    lines.append("        return LayerDefinition.create(meshdefinition, %d, %d);" % (w, h))
    lines.append("    }")
    return "\n".join(lines)


INTERP = {"linear": "LINEAR", "catmullrom": "CATMULLROM", "step": "STEP", "bezier": "LINEAR"}
CHANNEL = {"rotation": "ROTATION", "position": "POSITION", "scale": "SCALE"}
LOOP = {"loop": "LOOP", "once": "ONCE", "hold": "HOLD"}


def animations(model):
    groups = {g["uuid"]: g["name"] for g in collect_groups(model)}
    out = []
    for a in model.get("animations", []):
        name = a["name"]
        length = to_float(a.get("length", 0), name + ".length")
        loop = a.get("loop", "once")
        if isinstance(loop, bool):
            loop = "loop" if loop else "once"
        override = bool(a.get("override", False))
        tracks = []
        for key, animator in (a.get("animators") or {}).items():
            if animator.get("type", "bone") != "bone":
                continue
            bone = animator.get("name") or groups.get(key)
            by_channel = {}
            for kf in animator.get("keyframes", []):
                ch = kf.get("channel")
                if ch not in CHANNEL:
                    continue
                dp = (kf.get("data_points") or [{}])[0]
                where = "%s/%s/%s@%s" % (name, bone, ch, kf.get("time"))
                interp = kf.get("interpolation", "linear")
                if interp == "bezier":
                    print("AVISO: interpolação bezier em %s tratada como linear" % where, file=sys.stderr)
                by_channel.setdefault(ch, []).append((
                    to_float(kf.get("time", 0), where),
                    to_float(dp.get("x", 0), where), to_float(dp.get("y", 0), where), to_float(dp.get("z", 0), where),
                    INTERP.get(interp, "LINEAR")))
            for ch in ("rotation", "position", "scale"):
                if ch in by_channel:
                    tracks.append((bone, ch, sorted(by_channel[ch], key=lambda k: k[0])))
        out.append({"name": name, "length": length, "loop": LOOP.get(loop, "ONCE"), "override": override,
                    "tracks": tracks})
    return out


def const_name(name):
    return re.sub(r"[^A-Za-z0-9]", "_", name).upper()


def animations_java(anims):
    L = []
    L.append("package com.evmach.modbridge.features.client.anim;")
    L.append("")
    L.append("import java.util.Collections;")
    L.append("import java.util.LinkedHashMap;")
    L.append("import java.util.Map;")
    L.append("")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.POSITION;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.ROTATION;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.SCALE;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.CATMULLROM;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.LINEAR;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.STEP;")
    L.append("import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.kf;")
    L.append("")
    L.append("/**")
    L.append(" * Animações do companheiro. ARQUIVO GERADO por blockbench/tools/bbmodel_to_java.py a partir de")
    L.append(" * blockbench/companion.bbmodel; não edite à mão (edite no Blockbench e rode o script).")
    L.append(" * Valores na convenção do Blockbench (graus / pixels / multiplicador).")
    L.append(" */")
    L.append("@SuppressWarnings(\"unused\")")
    L.append("public final class CompanionAnimations {")
    for a in anims:
        L.append("    public static final KeyframeAnimation %s = KeyframeAnimation.builder(\"%s\", %s, KeyframeAnimation.LoopMode.%s, %s)" % (
            const_name(a["name"]), a["name"], f(a["length"]), a["loop"], "true" if a["override"] else "false"))
        for bone, ch, frames in a["tracks"]:
            L.append("        .add(\"%s\", %s," % (bone, CHANNEL[ch]))
            for i, (t, x, y, z, interp) in enumerate(frames):
                sep = "," if i < len(frames) - 1 else ")"
                L.append("            kf(%s, %s, %s, %s, %s)%s" % (f(t), f(x), f(y), f(z), interp, sep))
        L.append("        .build();")
        L.append("")
    L.append("    private static final Map<String, KeyframeAnimation> BY_NAME;")
    L.append("")
    L.append("    static {")
    L.append("        Map<String, KeyframeAnimation> map = new LinkedHashMap<>();")
    for a in anims:
        L.append("        map.put(%s.name(), %s);" % (const_name(a["name"]), const_name(a["name"])))
    L.append("        BY_NAME = Collections.unmodifiableMap(map);")
    L.append("    }")
    L.append("")
    L.append("    private CompanionAnimations() {")
    L.append("    }")
    L.append("")
    L.append("    /** Animação pelo nome (null se não existir). */")
    L.append("    public static KeyframeAnimation get(String name) {")
    L.append("        return name == null ? null : BY_NAME.get(name);")
    L.append("    }")
    L.append("")
    L.append("    public static Map<String, KeyframeAnimation> all() {")
    L.append("        return BY_NAME;")
    L.append("    }")
    L.append("}")
    L.append("")
    return "\n".join(L)


def specs_java(anims):
    L = []
    L.append("package com.evmach.modbridge.features.companion;")
    L.append("")
    L.append("import java.util.Collections;")
    L.append("import java.util.LinkedHashMap;")
    L.append("import java.util.Map;")
    L.append("import java.util.Set;")
    L.append("")
    L.append("/**")
    L.append(" * Nomes, durações e modo de loop das animações do companheiro, para o lado servidor (que não")
    L.append(" * conhece os keyframes). ARQUIVO GERADO por blockbench/tools/bbmodel_to_java.py; não edite à mão.")
    L.append(" */")
    L.append("public final class CompanionAnimationSpecs {")
    L.append("    public enum LoopMode { ONCE, LOOP, HOLD }")
    L.append("")
    L.append("    /** override = substitui a base procedural (idle/walk) em vez de somar. */")
    L.append("    public record Spec(String name, float lengthSeconds, LoopMode loopMode, boolean override) {")
    L.append("        public int lengthTicks() {")
    L.append("            return Math.max(1, Math.round(this.lengthSeconds * 20.0F));")
    L.append("        }")
    L.append("    }")
    L.append("")
    L.append("    private static final Map<String, Spec> SPECS;")
    L.append("")
    L.append("    static {")
    L.append("        Map<String, Spec> map = new LinkedHashMap<>();")
    for a in anims:
        L.append("        map.put(\"%s\", new Spec(\"%s\", %s, LoopMode.%s, %s));" % (
            a["name"], a["name"], f(a["length"]), a["loop"], "true" if a["override"] else "false"))
    L.append("        SPECS = Collections.unmodifiableMap(map);")
    L.append("    }")
    L.append("")
    L.append("    private CompanionAnimationSpecs() {")
    L.append("    }")
    L.append("")
    L.append("    /** Especificação pelo nome (null se não existir). */")
    L.append("    public static Spec get(String name) {")
    L.append("        return name == null ? null : SPECS.get(name);")
    L.append("    }")
    L.append("")
    L.append("    public static Set<String> names() {")
    L.append("        return SPECS.keySet();")
    L.append("    }")
    L.append("}")
    L.append("")
    return "\n".join(L)


def patch_model(path, mesh):
    with open(path, "r", encoding="utf-8") as fh:
        text = fh.read()
    start = text.find("// <bb-mesh>")
    end = text.find("// </bb-mesh>")
    if start < 0 or end < 0:
        raise SystemExit("marcadores // <bb-mesh> ... // </bb-mesh> não encontrados em " + path)
    start = text.index("\n", start) + 1
    end = text.rfind("\n", 0, end) + 1
    text = text[:start] + mesh + "\n" + text[end:]
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)


def write(path, content):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(content)


def main():
    bb = sys.argv[1] if len(sys.argv) > 1 else DEFAULT_BBMODEL
    src = sys.argv[2] if len(sys.argv) > 2 else DEFAULT_SRC
    model = load(bb)
    mesh = mesh_java(model)
    anims = animations(model)
    model_path = os.path.join(src, MODEL_JAVA)
    if os.path.exists(model_path):
        patch_model(model_path, mesh)
        print("atualizado:", model_path)
    else:
        print("CompanionModel.java não encontrado; createBodyLayer():\n" + mesh)
    write(os.path.join(src, ANIM_JAVA), animations_java(anims))
    print("gerado:", os.path.join(src, ANIM_JAVA))
    write(os.path.join(src, SPEC_JAVA), specs_java(anims))
    print("gerado:", os.path.join(src, SPEC_JAVA))


if __name__ == "__main__":
    main()
