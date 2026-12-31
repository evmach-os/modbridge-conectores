//! Monta um personagem com o nosso modelo a partir de um do jogo de quem joga. O corpo do jogo ganha uma aparência a mais,
//! com nome próprio; as que ele já tem continuam iguais. Nela, uma das peças vira o nosso modelo e as outras, uma malha
//! vazia. Nada do jogo é distribuído: o pacote é feito no computador de quem joga.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result, ensure};

use crate::archive::Resource;
use crate::cr2w::{Cr2w, Import, crc32};
use crate::fit;
use crate::glb::{Material, Model, Part, V3, Vertex};
use crate::hash::{fnv1a, path_hash};
use crate::package::Package;
use crate::texture;
use crate::value::{self, Class, Value};

const BASE_MATERIAL: &str = "engine\\materials\\metal_base.remt";
const WHITE: &str = "engine\\textures\\editor\\white.xbm";
/// Referência que carrega só quando precisa (`raRef`).
const SOFT: u16 = 4;

/// O formato de vértice que escrevemos: posição, 8 ossos e pesos; textura; normal e tangente; cor.
const LAYOUT: u64 = 2_701_281_915;
/// Os campos do cabeçalho da malha que valem para qualquer uma, ou que escrevemos.
const HEADER: [&str; 10] = [
    "version",
    "dataProcessing",
    "bonePositions",
    "renderLODs",
    "renderChunkInfos",
    "topology",
    "quantizationScale",
    "quantizationOffset",
    "vertexBufferSize",
    "indexBufferSize",
];

fn layout(chunk: &Value) -> Option<u64> {
    chunk
        .class()?
        .at("chunkVertices.vertexLayout.hash")?
        .number()
}

/// O que copiar e como chamar.
pub struct Order<'a> {
    /// Corpos do jogo que ganham a aparência nova. O primeiro serve de molde. O jogo base e a expansão usam arquivos
    /// diferentes para a mesma pessoa.
    pub entities: &'a [u64],
    /// A aparência dele que serve de molde.
    pub from: &'a str,
    /// Nome da nova.
    pub name: &'a str,
    /// Textura do jogo que serve de molde (BC3, sem níveis).
    pub texture: u64,
    pub flip_v: bool,
}

/// Lê um recurso do jogo, com os buffers já abertos.
pub type Read<'a> = &'a dyn Fn(u64) -> Result<Resource>;

fn name(file: &mut Cr2w, text: &str) -> Result<Value> {
    file.name(text).map(Value::from)
}

fn import(file: &mut Cr2w, path: &str, flags: u16) -> Result<Value> {
    file.imports.push(Import {
        path: path.into(),
        class: 0,
        flags,
    });
    Ok(u16::try_from(file.imports.len())?.into())
}

fn class(fields: Vec<(&str, &str, Value)>) -> Class {
    let mut c = Class::default();
    for (n, k, v) in fields {
        c.set(n, k, v);
    }
    c
}

fn vector(v: [f32; 4]) -> Value {
    Value::Class(class(
        ["X", "Y", "Z", "W"]
            .into_iter()
            .zip(v)
            .map(|(n, v)| (n, "Float", v.into()))
            .collect(),
    ))
}

/// Passa por todos os números de objeto dentro de um valor.
fn handles(v: &mut Value, kind: &str, go: &mut dyn FnMut(&mut u32)) {
    match v {
        Value::Plain(b) if kind.starts_with("handle:") || kind.starts_with("whandle:") => {
            if let Ok(mut n) = b.as_slice().try_into().map(u32::from_le_bytes) {
                go(&mut n);
                *b = n.to_le_bytes().to_vec();
            }
        }
        Value::List(all) => {
            let kind = kind.strip_prefix("array:").unwrap_or(kind);
            all.iter_mut().for_each(|v| handles(v, kind, go));
        }
        Value::Class(c) => c
            .fields
            .iter_mut()
            .for_each(|p| handles(&mut p.value, &p.kind, go)),
        _ => {}
    }
}

/// Tira os objetos que ninguém mais usa.
fn prune(file: &mut Cr2w) -> Result<()> {
    let (mut seen, mut todo) = (HashSet::from([0usize]), vec![0usize]);
    let mut classes = BTreeMap::new();
    while let Some(i) = todo.pop() {
        let mut c = value::read(file, i).with_context(|| format!("objeto {i}"))?;
        for p in &mut c.fields {
            handles(&mut p.value, &p.kind, &mut |n| {
                if *n > 0 && seen.insert(*n as usize - 1) {
                    todo.push(*n as usize - 1);
                }
            });
        }
        classes.insert(i, c);
    }
    let order: Vec<usize> = classes.keys().copied().collect();
    let place = |n: u32| {
        order
            .binary_search(&(n as usize - 1))
            .map_or(0, |i| i as u32 + 1)
    };
    for (i, c) in &mut classes {
        for p in &mut c.fields {
            handles(&mut p.value, &p.kind, &mut |n| {
                if *n > 0 {
                    *n = place(*n);
                }
            });
        }
        value::write(file, *i, c)?;
    }
    let all = std::mem::take(&mut file.objects);
    file.objects = all
        .into_iter()
        .enumerate()
        .filter(|(i, _)| classes.contains_key(i))
        .map(|(_, o)| o)
        .collect();
    Ok(())
}

/// Fecha um recurso: grava os buffers sem comprimir e anota de quem ele depende.
fn close(mut file: Cr2w, buffers: Vec<Vec<u8>>) -> Result<Resource> {
    let flags = file.buffers.first().map_or(0, |b| b.flags);
    file.buffers.clear();
    for b in &buffers {
        let size = u32::try_from(b.len())?;
        file.buffers.push(crate::cr2w::Buffer {
            flags,
            index: 0,
            stored: size,
            size,
            crc: crc32(b),
        });
    }
    Ok(Resource {
        main: file.write()?,
        // Só o que é obrigatório: com o resto na lista, o jogo não usa o recurso.
        dependencies: file
            .imports
            .iter()
            .filter(|i| i.flags & SOFT == 0)
            .map(|i| path_hash(&i.path))
            .collect(),
        on_demand: false,
        buffers: buffers
            .into_iter()
            .map(|b| (b.len() as u32, b))
            .map(|(n, b)| (b, n))
            .collect(),
    })
}

/// Um material do jogo com a nossa cor.
fn material(m: &Material, picture: Option<&str>) -> Result<Vec<u8>> {
    let mut f = Cr2w {
        version: 195,
        flags: 0,
        time: 0,
        build: 0,
        names: vec![String::new(), "CMaterialInstance".into()],
        imports: vec![],
        properties: vec![],
        buffers: vec![],
        embedded: vec![],
        objects: vec![crate::cr2w::Object {
            class: 1,
            flags: 0,
            parent: 0,
            template: 0,
            data: vec![],
        }],
    };
    let mut c = Class::default();
    c.set(
        "cookingPlatform",
        "ECookingPlatform",
        name(&mut f, "PLATFORM_PC")?,
    );
    c.set(
        "baseMaterial",
        "rRef:IMaterial",
        import(&mut f, BASE_MATERIAL, 0)?,
    );
    if m.cutout {
        c.set("enableMask", "Bool", 1u8);
    }
    c.set("resourceVersion", "Uint8", 4u8);
    value::write(&mut f, 0, &c)?;

    let scale = if picture.is_some() {
        [1.0; 4]
    } else {
        [m.color[0], m.color[1], m.color[2], 1.0]
    };
    let mut all = vec![
        (
            "BaseColor",
            "rRef:ITexture",
            import(&mut f, picture.unwrap_or(WHITE), 0)?,
        ),
        ("BaseColorScale", "Vector4", vector(scale)),
        ("MetalnessScale", "Float", 0f32.into()),
        ("MetalnessBias", "Float", m.metal.into()),
        ("RoughnessScale", "Float", 0f32.into()),
        ("RoughnessBias", "Float", m.rough.into()),
    ];
    if m.cutout {
        all.push(("AlphaThreshold", "Float", 0.4f32.into()));
    }
    if let Some(glow) = m.glow {
        let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        let color = ["Red", "Green", "Blue"]
            .into_iter()
            .zip(glow)
            .map(|(n, v)| (n, "Uint8", part(v).into()));
        let color = color.chain([("Alpha", "Uint8", 255u8.into())]).collect();
        all.push(("Emissive", "rRef:ITexture", import(&mut f, WHITE, 0)?));
        all.push(("EmissiveColor", "Color", Value::Class(class(color))));
        all.push(("EmissiveEV", "Float", 3f32.into()));
    }
    // Os valores vêm depois dos campos: quantos são e, em cada um, tamanho, nome, tipo e valor.
    let mut tail = (all.len() as u32).to_le_bytes().to_vec();
    for (n, k, v) in all {
        let mut one = Vec::new();
        value::put_class(&mut f, &class(vec![(n, k, v)]), &mut one)?;
        // o mesmo campo de sempre (nome, tipo, tamanho, valor), só que com o tamanho na frente
        let (head, body) = (&one[1..5], &one[9..one.len() - 2]);
        tail.extend((body.len() as u32 + 8).to_le_bytes());
        tail.extend(head);
        tail.extend(body);
    }
    f.objects[0].data.extend(tail);
    f.write()
}

/// Onde o osso está, pela matriz que leva a malha até ele.
fn place(m: &Class) -> Option<V3> {
    let row = |r: &str| -> Option<V3> {
        let c = m.get(r)?.class()?;
        Some([
            c.get("X")?.float()?,
            c.get("Y")?.float()?,
            c.get("Z")?.float()?,
        ])
    };
    let w = row("W")?;
    let rows = [row("X")?, row("Y")?, row("Z")?];
    Some(rows.map(|r| -r.iter().zip(w).map(|(a, b)| a * b).sum::<f32>()))
}

/// Os ossos de uma malha do jogo.
fn bones(file: &Cr2w) -> Result<Vec<(String, Class)>> {
    let mesh = value::read(file, 0)?;
    let names = mesh
        .get("boneNames")
        .and_then(Value::list)
        .unwrap_or_default();
    let rows = mesh
        .get("boneRigMatrices")
        .and_then(Value::list)
        .unwrap_or_default();
    let one = |(n, m): (&Value, &Value)| {
        Some((
            file.name_of(n.number()? as u16).to_string(),
            m.class()?.clone(),
        ))
    };
    Ok(names.iter().zip(rows).filter_map(one).collect())
}

fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let (sign, e) = ((b >> 16 & 0x8000) as u16, (b >> 23 & 255) as i32 - 112);
    match e {
        ..=0 => sign,
        31.. => sign | 0x7BFF,
        _ => sign | ((((e as u32) << 23 | b & 0x7F_FFFF) + 0x1000) >> 13).min(0x7BFF) as u16,
    }
}

/// Direção em 10 bits por eixo.
fn packed(v: V3, top: u32) -> u32 {
    let one = |v: f32| ((v.clamp(-1.0, 1.0) + 1.0) * 511.5).round() as u32;
    one(v[0]) | one(v[1]) << 10 | one(v[2]) << 20 | top << 30
}

/// Quatro pesos que somam 255.
fn weights(w: [f32; 4]) -> [u8; 4] {
    let mut out = w.map(|w| (w * 255.0).round().clamp(0.0, 255.0) as i32);
    let most = (0..4).max_by_key(|i| out[*i]).unwrap_or(0);
    out[most] += 255 - out.iter().sum::<i32>();
    out.map(|w| w.clamp(0, 255) as u8)
}

/// Nome e bytes de um material, na ordem das partes.
type Dress<'a> = &'a [(String, Vec<u8>)];

/// Uma malha nossa no molde de uma do jogo. `appearance` é o nome pelo qual a peça a procura.
fn mesh(
    mold: &Cr2w,
    parts: &[Part],
    skeleton: &[(String, Class)],
    dress: Dress,
    appearance: &str,
    flip_v: bool,
) -> Result<Resource> {
    let mut f = mold.clone();
    let mut c = value::read(&f, 0)?;
    let handle = |v: Option<&Value>| v.and_then(Value::number).map(|n| n as usize - 1);
    let blob = handle(c.get("renderResourceBlob")).context("molde sem malha")?;
    let look = handle(
        c.get("appearances")
            .and_then(Value::list)
            .and_then(<[_]>::first),
    )
    .context("molde sem aparência")?;
    ensure!(
        skeleton.len() <= 255 && parts.len() == dress.len(),
        "ossos ou materiais demais"
    );

    // Vértices em quatro faixas por parte, e os índices no fim.
    let every = || parts.iter().flat_map(|p| &p.vertices);
    let edge = |pick: fn(f32, f32) -> f32, start: f32| -> V3 {
        every().fold([start; 3], |m, v| {
            std::array::from_fn(|i| pick(m[i], v.at[i]))
        })
    };
    let (low, high) = (edge(f32::min, f32::MAX), edge(f32::max, f32::MIN));
    let center: V3 = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
    let size: V3 = std::array::from_fn(|i| ((high[i] - low[i]) / 2.0).max(1e-4));
    let (mut data, mut indices, mut places) = (Vec::<u8>::new(), Vec::<u8>::new(), Vec::new());
    for p in parts {
        ensure!(p.vertices.len() < 65_535, "parte com vértices demais");
        let mut streams: [Vec<u8>; 4] = Default::default();
        for v in &p.vertices {
            let at = |i: usize| ((v.at[i] - center[i]) / size[i] * 32767.0).round() as i16;
            for n in [at(0), at(1), at(2), 32767] {
                streams[0].extend(n.to_le_bytes());
            }
            streams[0].extend(v.bones.map(|b| b as u8));
            streams[0].extend([0; 4]);
            streams[0].extend(weights(v.weights));
            streams[0].extend([0; 12]);
            let up = if flip_v { 1.0 - v.uv[1] } else { v.uv[1] };
            streams[1].extend(
                [half(v.uv[0]), half(up)]
                    .into_iter()
                    .flat_map(u16::to_le_bytes),
            );
            let n = v.normal;
            let side = if n[2].abs() < 0.9 {
                [-n[1], n[0], 0.0]
            } else {
                [0.0, -n[2], n[1]]
            };
            streams[2].extend(packed(n, 1).to_le_bytes());
            streams[2].extend(packed(fit::unit(side), 0).to_le_bytes());
            streams[3].extend([0; 8]);
        }
        let mut from = [0u32; 5];
        for (s, from) in streams.iter().zip(&mut from) {
            *from = u32::try_from(data.len())?;
            data.extend(s);
            data.resize(data.len().next_multiple_of(16), 0);
        }
        places.push((from, u32::try_from(indices.len())?));
        // o jogo desenha as faces no sentido contrário ao do nosso modelo
        for t in p.indices.as_chunks::<3>().0 {
            indices.extend(
                [t[0], t[2], t[1]]
                    .into_iter()
                    .flat_map(|i| (i as u16).to_le_bytes()),
            );
        }
    }
    let vertex_size = data.len() as u32;
    data.extend(&indices);

    let mut b = value::read(&f, blob)?;
    let h = b.class_mut("header")?;
    let first = |v: Option<&Value>| v.and_then(Value::list).and_then(<[_]>::first).cloned();
    let chunk = first(h.get("renderChunkInfos")).context("molde sem partes")?;
    // o molde pode trazer a topologia dele, que não serve para a nossa malha
    let topology = Value::Class(Class::default());
    ensure!(
        layout(&chunk) == Some(LAYOUT),
        "o molde tem outro formato de vértice"
    );
    // o resto do cabeçalho (transparência para ray tracing, por exemplo) descreve a malha do molde
    h.fields.retain(|p| HEADER.contains(&p.name.as_str()));
    let mut chunks = Vec::new();
    for (p, (from, start)) in parts.iter().zip(&places) {
        let Value::Class(mut one) = chunk.clone() else {
            continue;
        };
        let offsets = from.map(Value::from).to_vec();
        one.class_mut("chunkVertices")?
            .set("byteOffsets", "static:5,Uint32", Value::List(offsets));
        one.class_mut("chunkIndices")?
            .set("teOffset", "Uint32", *start);
        one.set("numVertices", "Uint16", p.vertices.len() as u16);
        one.set("numIndices", "Uint32", p.indices.len() as u32);
        one.set("lodMask", "Uint8", 1u8);
        chunks.push(Value::Class(one));
    }
    let spots = skeleton
        .iter()
        .map(|(_, m)| place(m).map(|p| vector([p[0], p[1], p[2], 1.0])));
    h.set(
        "bonePositions",
        "array:Vector4",
        Value::List(spots.collect::<Option<_>>().context("osso sem lugar")?),
    );
    h.set("renderLODs", "array:Float", Value::List(vec![0f32.into()]));
    h.set("renderChunkInfos", "array:rendChunk", Value::List(chunks));
    h.set(
        "topology",
        "array:rendTopologyData",
        Value::List(vec![topology; parts.len()]),
    );
    h.set(
        "quantizationScale",
        "Vector4",
        vector([size[0], size[1], size[2], 0.0]),
    );
    h.set(
        "quantizationOffset",
        "Vector4",
        vector([center[0], center[1], center[2], 1.0]),
    );
    h.set("vertexBufferSize", "Uint32", vertex_size);
    h.set("indexBufferSize", "Uint32", indices.len() as u32);
    h.set("indexBufferOffset", "Uint32", vertex_size);
    value::write(&mut f, blob, &b)?;

    let (mut raw, mut heads, mut entries, mut uses) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, (n, bytes)) in dress.iter().enumerate() {
        let n = name(&mut f, n)?;
        let size = ("size", "Uint32", (bytes.len() as u32).into());
        heads.push(Value::Class(class(vec![
            ("offset", "Uint32", (raw.len() as u32).into()),
            size,
        ])));
        let local = ("isLocalInstance", "Bool", 1u8.into());
        entries.push(Value::Class(class(vec![
            ("name", "CName", n.clone()),
            ("index", "Uint16", (i as u16).into()),
            local,
        ])));
        raw.extend(bytes);
        uses.push(n);
    }
    let mut a = value::read(&f, look)?;
    a.set("name", "CName", name(&mut f, appearance)?);
    a.set("chunkMaterials", "array:CName", Value::List(uses));
    value::write(&mut f, look, &a)?;

    c.fields.retain(|p| p.name != "parameters");
    c.set(
        "materialEntries",
        "array:CMeshMaterialEntry",
        Value::List(entries),
    );
    c.class_mut("localMaterialBuffer")?.set(
        "rawDataHeaders",
        "array:meshLocalMaterialHeader",
        Value::List(heads),
    );
    c.set(
        "appearances",
        "array:handle:meshMeshAppearance",
        Value::List(vec![(look as u32 + 1).into()]),
    );
    c.set(
        "lodLevelInfo",
        "array:Float",
        Value::List(vec![0f32.into()]),
    );
    let names = skeleton
        .iter()
        .map(|(n, _)| name(&mut f, n))
        .collect::<Result<_>>()?;
    c.set("boneNames", "array:CName", Value::List(names));
    c.set(
        "boneRigMatrices",
        "array:Matrix",
        Value::List(
            skeleton
                .iter()
                .map(|(_, m)| Value::Class(m.clone()))
                .collect(),
        ),
    );
    c.set(
        "boneVertexEpsilons",
        "array:Float",
        Value::List(vec![0.02f32.into(); skeleton.len()]),
    );
    c.set(
        "lodBoneMask",
        "array:Uint8",
        Value::List(vec![1u8.into(); skeleton.len()]),
    );
    c.set("geometryHash", "Uint64", fnv1a(&data));
    let around = |v: V3| vector([v[0], v[1], v[2], 1.0]);
    c.set(
        "boundingBox",
        "Box",
        Value::Class(class(vec![
            ("Min", "Vector4", around(low)),
            ("Max", "Vector4", around(high)),
        ])),
    );
    value::write(&mut f, 0, &c)?;
    prune(&mut f)?;
    close(f, vec![raw, data])
}

fn picture(mold: &Resource, png: &[u8]) -> Result<Resource> {
    let all = texture::levels(texture::open(png)?);
    let first = all.first().context("textura vazia")?;
    let (w, h) = (first.width as u32, first.height as u32);
    // os níveis vão seguidos, do maior para o menor
    let (mut data, mut rows) = (Vec::new(), Vec::new());
    for i in &all {
        let bytes = texture::bc3(i);
        let size = bytes.len() as u32;
        let layout = class(vec![
            ("rowPitch", "Uint32", (i.width as u32 * 4).into()),
            ("slicePitch", "Uint32", size.into()),
        ]);
        let mut place = vec![("size", "Uint32", size.into())];
        if !data.is_empty() {
            place.insert(0, ("offset", "Uint32", (data.len() as u32).into()));
        }
        rows.push(Value::Class(class(vec![
            (
                "layout",
                "rendRenderTextureBlobMemoryLayout",
                Value::Class(layout),
            ),
            (
                "placement",
                "rendRenderTextureBlobPlacement",
                Value::Class(class(place)),
            ),
        ])));
        data.extend(bytes);
    }
    let size = data.len() as u32;
    let mut f = Cr2w::read(&mold.main)?;
    let mut c = value::read(&f, 0)?;
    c.set("width", "Uint32", w);
    c.set("height", "Uint32", h);
    c.class_mut("setup")?.set("hasMipchain", "Bool", 1u8);
    value::write(&mut f, 0, &c)?;
    let mut b = value::read(&f, 1)?;
    let head = b.class_mut("header")?;
    let sides = head.class_mut("sizeInfo")?;
    sides.set("width", "Uint16", w as u16);
    sides.set("height", "Uint16", h as u16);
    let info = head.class_mut("textureInfo")?;
    info.set("textureDataSize", "Uint32", size);
    info.set("sliceSize", "Uint32", size);
    info.set("mipCount", "Uint8", all.len() as u8);
    head.set(
        "mipMapInfo",
        "array:rendRenderTextureBlobMipMapInfo",
        Value::List(rows),
    );
    value::write(&mut f, 1, &b)?;
    if f.build != 0 {
        f.build = size;
    }
    close(f, vec![data])
}

/// O pacote inteiro. Cada recurso vem com o caminho dele no jogo.
pub fn build(read: Read, order: &Order, model: &mut Model) -> Result<Vec<(u64, Resource)>> {
    let folder = format!("modbridge\\{}", order.name);
    let mut out = Vec::new();

    // Do corpo à aparência que serve de molde.
    let entity = read(*order.entities.first().context("falta o corpo do jogo")?)?;
    let ent = Cr2w::read(&entity.main)?;
    let ent_root = value::read(&ent, 0)?;
    let named = |f: &Cr2w, c: &Class, field: &str| {
        c.get(field)
            .and_then(Value::number)
            .map(|n| f.name_of(n as u16).to_string())
    };
    let looks = ent_root
        .get("appearances")
        .and_then(Value::list)
        .context("corpo sem aparências")?;
    let from = looks
        .iter()
        .filter_map(Value::class)
        .find(|c| named(&ent, c, "name").as_deref() == Some(order.from));
    let from = from.with_context(|| format!("o corpo não tem a aparência {}", order.from))?;
    let source = from
        .get("appearanceResource")
        .and_then(Value::number)
        .context("aparência sem recurso")?;
    let source = ent
        .imports
        .get(source as usize - 1)
        .context("aparência sem recurso")?
        .path
        .clone();
    let wanted = named(&ent, from, "appearanceName").unwrap_or_default();

    let app_file = read(path_hash(&source))?;
    let mut app = Cr2w::read(&app_file.main)?;
    let mut app_root = value::read(&app, 0)?;
    let all = app_root
        .get("appearances")
        .and_then(Value::list)
        .context("arquivo sem aparências")?;
    let mut found = None;
    for h in all.iter().filter_map(Value::number) {
        let c = value::read(&app, h as usize - 1)?;
        if named(&app, &c, "name").as_deref() == Some(&wanted) {
            found = Some((h as u32, c));
        }
    }
    let (handle, mut look) = found.with_context(|| format!("{source} não tem {wanted}"))?;
    let slot = match look.get("compiledData") {
        Some(Value::Raw(b) | Value::Plain(b)) if b.len() == 2 => {
            usize::from(u16::from_le_bytes([b[0], b[1]]))
        }
        _ => anyhow::bail!("aparência sem peças compiladas"),
    };
    let mut pieces = Package::read(
        app_file
            .buffers
            .get(slot - 1)
            .context("peças fora do arquivo")?
            .0
            .clone(),
    )?;

    // As malhas que ela usa, e os ossos de todas.
    let uses = pieces.references();
    let mut meshes = HashMap::new();
    for hash in &uses {
        if let Ok(r) = read(*hash) {
            let c = Cr2w::read(&r.main)?;
            if c.objects
                .first()
                .is_some_and(|o| c.name_of(o.class) == "CMesh")
            {
                meshes.insert(*hash, c);
            }
        }
    }
    let mut skeleton: Vec<(String, Class)> = Vec::new();
    for hash in &uses {
        for (n, m) in meshes.get(hash).map(bones).transpose()?.unwrap_or_default() {
            if !skeleton.iter().any(|(s, _)| *s == n) {
                skeleton.push((n, m));
            }
        }
    }

    // A peça que vira o nosso modelo: presa ao esqueleto do corpo (a cabeça segue o do rosto), sem partes
    // escondidas e com malha só dela.
    let mut options = Vec::new();
    for p in pieces
        .pieces
        .iter()
        .filter(|p| p.class.contains("SkinnedMeshComponent"))
    {
        let Some(at) = p.field("mesh") else { continue };
        let i = pieces.u16(at)?;
        let hash = *uses
            .get(i)
            .with_context(|| format!("peça aponta para a referência {i}"))?;
        // a ligação com o esqueleto é outra peça: o número dela tem de ter `bindName`
        let bind = p
            .field("skinning")
            .map(|at| pieces.u16(at))
            .transpose()?
            .and_then(|i| pieces.pieces.get(i));
        let root = match bind.and_then(|b| b.field("bindName")) {
            Some(at) => pieces.name(pieces.u16(at)?)? == "root",
            None => false,
        };
        let title = p
            .field("name")
            .map(|at| pieces.name(pieces.u16(at)?))
            .transpose()?
            .unwrap_or_default();
        let dress = p
            .field("meshAppearance")
            .map(|at| pieces.name(pieces.u16(at)?))
            .transpose()?;
        options.push((
            hash,
            title,
            dress.unwrap_or_else(|| "default".into()),
            root && p.field("chunkMask").is_none(),
        ));
    }
    let alone = |hash: u64| options.iter().filter(|o| o.0 == hash).count() == 1;
    let good = |o: &&(u64, String, String, bool)| o.3 && alone(o.0) && meshes.contains_key(&o.0);
    let body = options
        .iter()
        .filter(good)
        .max_by_key(|o| meshes[&o.0].objects[0].data.len());
    let (ours, title, dress, _) = body.context("nenhuma peça serve")?;
    println!(
        "peça trocada: {title} (aparência {dress}); {} malhas da aparência ficam vazias",
        meshes.len() - 1
    );

    // O nosso modelo no esqueleto do jogo.
    let spots = skeleton
        .iter()
        .filter_map(|(n, m)| Some((n.clone(), place(m)?)))
        .collect();
    let used = fit::fit(model, &spots)?;
    let skeleton: Vec<_> = used
        .iter()
        .filter_map(|n| skeleton.iter().find(|(s, _)| s == n).cloned())
        .collect();
    ensure!(skeleton.len() == used.len(), "faltou um osso");

    let mold = read(order.texture)?;
    let mut pictures = HashMap::new();
    for i in model.materials.iter().filter_map(|m| m.image) {
        if let std::collections::hash_map::Entry::Vacant(e) = pictures.entry(i) {
            let path = format!("{folder}\\cor_{i}.xbm");
            out.push((path_hash(&path), picture(&mold, &model.images[i])?));
            e.insert(path);
        }
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut clothes = Vec::new();
    for (i, m) in model.materials.iter().enumerate() {
        let mut whole = Part {
            material: i,
            ..Part::default()
        };
        for p in model.parts.iter().filter(|p| p.material == i) {
            let first = whole.vertices.len() as u32;
            whole.vertices.extend(p.vertices.iter().cloned());
            whole.indices.extend(p.indices.iter().map(|i| i + first));
        }
        if m.both_sides {
            whole.double();
        }
        if !whole.indices.is_empty() {
            parts.push(whole);
            clothes.push((
                format!("mb_{i}"),
                material(
                    m,
                    m.image.and_then(|i| pictures.get(&i)).map(String::as_str),
                )?,
            ));
        }
    }
    let body_mold = &meshes[ours];
    let (mesh_path, empty_path) = (
        format!("{folder}\\corpo.mesh"),
        format!("{folder}\\vazio.mesh"),
    );
    out.push((
        path_hash(&mesh_path),
        mesh(body_mold, &parts, &skeleton, &clothes, dress, order.flip_v)?,
    ));

    // Um triângulo sem área: a peça existe, mas não aparece.
    let dot = Vertex {
        at: [0.0, 0.0, 1.0],
        normal: [0.0, 0.0, 1.0],
        weights: [1.0, 0.0, 0.0, 0.0],
        ..Vertex::default()
    };
    let nothing = Part {
        vertices: vec![dot; 3],
        indices: vec![0, 1, 2],
        material: 0,
    };
    let plain = vec![(
        "mb_vazio".into(),
        material(
            &Material {
                color: [1.0; 4],
                rough: 1.0,
                ..Material::default()
            },
            None,
        )?,
    )];
    out.push((
        path_hash(&empty_path),
        mesh(
            body_mold,
            &[nothing],
            &skeleton[..1],
            &plain,
            "default",
            false,
        )?,
    ));

    // A aparência nova, num arquivo só dela.
    for (i, hash) in uses.iter().enumerate() {
        if meshes.contains_key(hash) {
            pieces.set_reference(
                i,
                path_hash(if hash == ours {
                    &mesh_path
                } else {
                    &empty_path
                }),
            )?;
        }
    }
    look.fields
        .retain(|p| !["proxyMesh", "forcedLodDistance"].contains(&p.name.as_str()));
    look.set("name", "CName", name(&mut app, order.name)?);
    look.set(
        "compiledData",
        "serializationDeferredDataBuffer",
        Value::Raw(vec![1, 0]),
    );
    // Os parâmetros das peças ficam em outros buffers, que vêm junto, com o número novo. Um número sem buffer derruba o jogo.
    let mut buffers = vec![pieces.bytes];
    if let Some(Value::Class(parameters)) = look.get_mut("parametersBuffer")
        && let Some(Value::Raw(list) | Value::Plain(list)) = parameters.get_mut("parameterBuffers")
    {
        for slot in list.get_mut(4..).unwrap_or_default().as_chunks_mut::<2>().0 {
            let old = usize::from(u16::from_le_bytes([slot[0], slot[1]]));
            let old = old.checked_sub(1).and_then(|i| app_file.buffers.get(i));
            buffers.push(old.context("parâmetros fora do arquivo")?.0.clone());
            slot.copy_from_slice(&u16::try_from(buffers.len())?.to_le_bytes());
        }
    }
    let more = [
        import(&mut app, &mesh_path, SOFT)?,
        import(&mut app, &empty_path, SOFT)?,
    ];
    if let Some(Value::List(all)) = look.get_mut("resolvedDependencies") {
        all.extend(more);
    }
    value::write(&mut app, handle as usize - 1, &look)?;
    app_root.set(
        "appearances",
        "array:handle:appearanceAppearanceDefinition",
        Value::List(vec![handle.into()]),
    );
    value::write(&mut app, 0, &app_root)?;
    prune(&mut app)?;
    let app_path = format!("{folder}\\{}.app", order.name);
    let app = Resource {
        on_demand: true,
        ..close(app, buffers)?
    };
    out.push((path_hash(&app_path), app));

    // E os corpos do jogo, com ela na lista.
    for id in order.entities {
        out.push((*id, listed(read(*id)?, order.name, &app_path)?));
    }
    Ok(out)
}

/// O corpo do jogo com mais uma aparência na lista.
fn listed(entity: Resource, look: &str, app: &str) -> Result<Resource> {
    let mut file = Cr2w::read(&entity.main)?;
    let mut root = value::read(&file, 0)?;
    let entry = class(vec![
        ("name", "CName", name(&mut file, look)?),
        (
            "appearanceResource",
            "raRef:appearanceAppearanceResource",
            import(&mut file, app, SOFT)?,
        ),
        ("appearanceName", "CName", name(&mut file, look)?),
    ]);
    let Some(Value::List(all)) = root.get_mut("appearances") else {
        anyhow::bail!("corpo sem aparências");
    };
    all.push(Value::Class(entry));
    value::write(&mut file, 0, &root)?;
    close(file, entity.buffers.into_iter().map(|b| b.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_pequenos() {
        assert_eq!([0.0, 1.0, -2.0, 0.5].map(half), [0, 0x3C00, 0xC000, 0x3800]);
        assert_eq!(
            weights([0.333, 0.333, 0.334, 0.0])
                .iter()
                .map(|w| u32::from(*w))
                .sum::<u32>(),
            255
        );
        assert_eq!(packed([-1.0, 1.0, -1.0], 1), 1023 << 10 | 1 << 30);
    }

    #[test]
    fn material_tem_os_valores_no_fim() {
        let m = Material {
            cutout: true,
            glow: Some([1.0, 0.0, 0.0]),
            ..Material::default()
        };
        let f = Cr2w::read(&material(&m, Some("a\\b.xbm")).unwrap()).unwrap();
        assert_eq!(
            f.imports
                .iter()
                .map(|i| i.path.as_str())
                .collect::<Vec<_>>(),
            [BASE_MATERIAL, "a\\b.xbm", WHITE]
        );
        assert!(f.names.iter().any(|n| n == "enableMask"));
    }

    #[test]
    fn so_ficam_os_objetos_usados() {
        let object = || crate::cr2w::Object {
            class: 0,
            flags: 0,
            parent: 0,
            template: 0,
            data: vec![0, 0, 0],
        };
        let mut f = Cr2w {
            version: 195,
            flags: 0,
            time: 0,
            build: 0,
            names: vec![String::new()],
            imports: vec![],
            properties: vec![],
            buffers: vec![],
            embedded: vec![],
            objects: vec![object(), object(), object()],
        };
        value::write(
            &mut f,
            0,
            &class(vec![(
                "a",
                "array:handle:B",
                Value::List(vec![3u32.into()]),
            )]),
        )
        .unwrap();
        prune(&mut f).unwrap();
        assert_eq!(f.objects.len(), 2);
        let first = value::read(&f, 0).unwrap();
        assert_eq!(
            first
                .get("a")
                .and_then(Value::list)
                .and_then(|l| l[0].number()),
            Some(2)
        );
    }
}
