"""Monta blockbench/companion.bbmodel a partir de companion_def.py e da textura gerada.

O arquivo resultante abre no Blockbench (formato "Modded Entity", box UV, 64x64) com os
grupos/ossos, cubos, textura embutida (data URI) e todas as animações.

Uso:  python gen_bbmodel.py [textura.png] [saida.bbmodel]
"""
import base64
import json
import os
import sys
import uuid

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import companion_def as cd  # noqa: E402
import gen_texture  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_OUT = os.path.abspath(os.path.join(HERE, "..", "companion.bbmodel"))
NS = uuid.UUID("6d6f6462-7269-6467-652d-636f6d70616e")


def uid(*parts):
    return str(uuid.uuid5(NS, "/".join(parts)))


def num(v):
    f = float(v)
    return int(f) if f.is_integer() else round(f, 4)


def box_faces(c):
    u, v = c["uv"]
    f, t = c["from"], c["to"]
    w = t[0] - f[0]
    h = t[1] - f[1]
    d = t[2] - f[2]
    r = lambda a: [num(x) for x in a]  # noqa: E731
    return {
        "north": {"uv": r([u + d, v + d, u + d + w, v + d + h]), "texture": 0},
        "east": {"uv": r([u, v + d, u + d, v + d + h]), "texture": 0},
        "south": {"uv": r([u + 2 * d + w, v + d, u + 2 * d + 2 * w, v + d + h]), "texture": 0},
        "west": {"uv": r([u + d + w, v + d, u + 2 * d + w, v + d + h]), "texture": 0},
        "up": {"uv": r([u + d + w, v + d, u + d, v]), "texture": 0},
        "down": {"uv": r([u + d + 2 * w, v, u + d + w, v + d]), "texture": 0},
    }


def build(texture_path):
    elements = []
    groups = {}
    for b in cd.BONES:
        groups[b["name"]] = {
            "name": b["name"],
            "origin": [num(x) for x in b["pivot"]],
            "rotation": [0, 0, 0],
            "color": 0,
            "uuid": uid("group", b["name"]),
            "export": True,
            "mirror_uv": False,
            "isOpen": True,
            "locked": False,
            "visibility": True,
            "autouv": 0,
            "children": [],
        }
    for b in cd.BONES:
        g = groups[b["name"]]
        for i, c in enumerate(b["cubes"]):
            e = {
                "name": c["name"],
                "box_uv": True,
                "rescale": False,
                "locked": False,
                "light_emission": 0,
                "render_order": "default",
                "allow_mirror_modeling": True,
                "from": [num(x) for x in c["from"]],
                "to": [num(x) for x in c["to"]],
                "autouv": 0,
                "color": i % 8,
                "inflate": num(c.get("inflate", 0)),
                "mirror_uv": bool(c.get("mirror", False)),
                "origin": [num(x) for x in b["pivot"]],
                "uv_offset": [int(c["uv"][0]), int(c["uv"][1])],
                "faces": box_faces(c),
                "type": "cube",
                "uuid": uid("cube", b["name"], c["name"]),
            }
            elements.append(e)
            g["children"].append(e["uuid"])
    outliner = []
    for b in cd.BONES:
        g = groups[b["name"]]
        if b["parent"] is None:
            outliner.append(g)
        else:
            groups[b["parent"]]["children"].append(g)

    with open(texture_path, "rb") as fh:
        png = fh.read()
    texture = {
        "path": "",
        "name": "companion.png",
        "folder": "entity",
        "namespace": "modbridge",
        "id": "0",
        "group": "",
        "width": cd.TEXTURE_SIZE[0],
        "height": cd.TEXTURE_SIZE[1],
        "uv_width": cd.TEXTURE_SIZE[0],
        "uv_height": cd.TEXTURE_SIZE[1],
        "particle": False,
        "use_as_default": True,
        "layers_enabled": False,
        "sync_to_project": "",
        "render_mode": "default",
        "render_sides": "auto",
        "frame_time": 1,
        "frame_order_type": "loop",
        "frame_order": "",
        "frame_interpolate": False,
        "visible": True,
        "internal": True,
        "saved": True,
        "uuid": uid("texture", "companion"),
        "relative_path": "../fabric/src/main/resources/assets/modbridge/textures/entity/companion.png",
        "source": "data:image/png;base64," + base64.b64encode(png).decode("ascii"),
    }

    animations = []
    for a in cd.ANIMATIONS:
        animators = {}
        for bone_name, channels in a["bones"].items():
            kfs = []
            for channel, frames in channels.items():
                for (t, (x, y, z), interp) in frames:
                    kfs.append({
                        "channel": channel,
                        "data_points": [{"x": num(x), "y": num(y), "z": num(z)}],
                        "uuid": uid("kf", a["name"], bone_name, channel, str(t)),
                        "time": num(t),
                        "color": -1,
                        "interpolation": interp,
                    })
            animators[groups[bone_name]["uuid"]] = {"name": bone_name, "type": "bone", "keyframes": kfs}
        animations.append({
            "uuid": uid("anim", a["name"]),
            "name": a["name"],
            "loop": a["loop"],
            "override": bool(a["override"]),
            "length": num(a["length"]),
            "snapping": 20,
            "selected": False,
            "anim_time_update": "",
            "blend_weight": "",
            "start_delay": "",
            "loop_delay": "",
            "animators": animators,
        })

    return {
        "meta": {"format_version": "4.10", "model_format": "modded_entity", "box_uv": True},
        "name": "companion",
        "model_identifier": "companion",
        "modded_entity_entity_class": "CompanionEntity",
        "modded_entity_version": "1.17",
        "modded_entity_flip_y": True,
        "visible_box": [1, 2, 0],
        "variable_placeholders": "",
        "variable_placeholder_buttons": [],
        "timeline_setups": [],
        "unhandled_root_fields": {},
        "resolution": {"width": cd.TEXTURE_SIZE[0], "height": cd.TEXTURE_SIZE[1]},
        "elements": elements,
        "outliner": outliner,
        "textures": [texture],
        "animations": animations,
    }


def main():
    tex = sys.argv[1] if len(sys.argv) > 1 else gen_texture.DEFAULT_OUT
    out = sys.argv[2] if len(sys.argv) > 2 else DEFAULT_OUT
    model = build(tex)
    with open(out, "w", encoding="utf-8", newline="\n") as fh:
        json.dump(model, fh, indent="\t", ensure_ascii=False)
        fh.write("\n")
    print("bbmodel gravado em", out)


if __name__ == "__main__":
    main()
