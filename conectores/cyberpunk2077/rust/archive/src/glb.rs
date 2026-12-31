//! O modelo pronto (`.glb`), só com o que vai para o jogo: malhas com ossos, cores e texturas.

use anyhow::{Context, Result, ensure};
use serde_json::Value as Json;

pub type V3 = [f32; 3];

#[derive(Debug, Clone, Default)]
pub struct Vertex {
    pub at: V3,
    pub normal: V3,
    pub uv: [f32; 2],
    pub bones: [u16; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub material: usize,
}

impl Part {
    /// Repete a parte virada para o outro lado: o material do jogo só desenha a frente das faces.
    pub fn double(&mut self) {
        let first = self.vertices.len() as u32;
        let back: Vec<_> = self
            .vertices
            .iter()
            .map(|v| Vertex {
                normal: v.normal.map(|n| -n),
                ..v.clone()
            })
            .collect();
        self.vertices.extend(back);
        let back: Vec<_> = self
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|t| [t[0], t[2], t[1]])
            .collect();
        self.indices.extend(back.into_iter().map(|i| i + first));
    }
}

#[derive(Debug, Clone, Default)]
pub struct Material {
    pub name: String,
    pub color: [f32; 4],
    pub metal: f32,
    pub rough: f32,
    pub glow: Option<V3>,
    pub cutout: bool,
    pub both_sides: bool,
    pub image: Option<usize>,
}

#[derive(Default)]
pub struct Model {
    /// Nome do osso e onde ele está na pose de origem.
    pub bones: Vec<(String, V3)>,
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    /// Arquivos PNG.
    pub images: Vec<Vec<u8>>,
}

struct Glb<'a> {
    json: Json,
    bin: &'a [u8],
}

fn list(v: &Json) -> &[Json] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn index(v: &Json) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}
fn floats<const N: usize>(v: &Json) -> Option<[f32; N]> {
    let all: Vec<f32> = list(v)
        .iter()
        .filter_map(Json::as_f64)
        .map(|f| f as f32)
        .collect();
    all.try_into().ok()
}

impl Glb<'_> {
    fn view(&self, i: usize) -> Result<&[u8]> {
        let v = &self.json["bufferViews"][i];
        let from = index(&v["byteOffset"]).unwrap_or(0);
        let len = index(&v["byteLength"]).context("trecho sem tamanho")?;
        self.bin
            .get(from..from + len)
            .context("trecho fora do arquivo")
    }

    /// Uma lista de números, `n` por linha.
    fn numbers(&self, accessor: &Json) -> Result<(Vec<f32>, usize)> {
        let a = &self.json["accessors"][index(accessor).context("modelo sem um dos dados")?];
        let n = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => 16,
        };
        let view = index(&a["bufferView"]).context("lista sem dados")?;
        ensure!(
            self.json["bufferViews"][view]["byteStride"].is_null(),
            "dados intercalados"
        );
        let bytes = self
            .view(view)?
            .get(index(&a["byteOffset"]).unwrap_or(0)..)
            .context("lista cortada")?;
        let total = n * index(&a["count"]).context("lista sem tamanho")?;
        let unit = if a["normalized"] == true { 1.0 } else { 0.0 };
        let scale = |max: f32| if unit > 0.0 { 1.0 / max } else { 1.0 };
        let all: Vec<f32> = match a["componentType"].as_u64() {
            Some(5121) => bytes
                .iter()
                .take(total)
                .map(|b| f32::from(*b) * scale(255.0))
                .collect(),
            Some(5123) => {
                let words = bytes.as_chunks::<2>().0.iter().take(total);
                words
                    .map(|b| f32::from(u16::from_le_bytes(*b)) * scale(65535.0))
                    .collect()
            }
            // índices até 2^24 cabem exatos em f32
            Some(5125) => {
                let words = bytes.as_chunks::<4>().0.iter().take(total);
                words.map(|b| u32::from_le_bytes(*b) as f32).collect()
            }
            _ => {
                let words = bytes.as_chunks::<4>().0.iter().take(total);
                words.map(|b| f32::from_le_bytes(*b)).collect()
            }
        };
        ensure!(all.len() == total, "lista cortada");
        Ok((all, n))
    }
}

pub fn read(bytes: &[u8]) -> Result<Model> {
    ensure!(
        bytes.starts_with(b"glTF") && bytes.len() > 28,
        "não é um .glb"
    );
    let size = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
    let json = serde_json::from_slice(bytes.get(20..20 + size).context("modelo cortado")?)?;
    let g = Glb {
        json,
        bin: bytes.get(28 + size..).context("modelo sem dados")?,
    };
    let mut m = Model::default();

    let skin = &g.json["skins"][0];
    let (inverse, _) = g.numbers(&skin["inverseBindMatrices"])?;
    for (joint, i) in list(&skin["joints"])
        .iter()
        .zip(inverse.as_chunks::<16>().0)
    {
        let name = g.json["nodes"][index(joint).unwrap_or(0)]["name"]
            .as_str()
            .unwrap_or_default();
        // a origem do osso é o ponto que a matriz leva a zero
        let at = |c: usize| -(0..3).map(|r| i[c * 4 + r] * i[12 + r]).sum::<f32>();
        m.bones.push((name.into(), [at(0), at(1), at(2)]));
    }
    for image in list(&g.json["images"]) {
        m.images.push(
            g.view(index(&image["bufferView"]).context("imagem fora do modelo")?)?
                .to_vec(),
        );
    }
    for v in list(&g.json["materials"]) {
        let pbr = &v["pbrMetallicRoughness"];
        let texture = index(&pbr["baseColorTexture"]["index"]);
        m.materials.push(Material {
            name: v["name"].as_str().unwrap_or_default().into(),
            color: floats(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]),
            metal: pbr["metallicFactor"].as_f64().unwrap_or(1.0) as f32,
            rough: pbr["roughnessFactor"].as_f64().unwrap_or(1.0) as f32,
            glow: floats(&v["emissiveFactor"]).filter(|c| *c != [0.0; 3]),
            both_sides: v["doubleSided"] == true,
            cutout: v["alphaMode"].as_str().is_some_and(|m| m != "OPAQUE"),
            image: texture.and_then(|t| index(&g.json["textures"][t]["source"])),
        });
    }
    for p in list(&g.json["meshes"])
        .iter()
        .flat_map(|m| list(&m["primitives"]))
    {
        let of = &p["attributes"];
        let (at, _) = g.numbers(&of["POSITION"])?;
        let (normal, _) = g.numbers(&of["NORMAL"])?;
        let (bones, _) = g.numbers(&of["JOINTS_0"])?;
        let (weights, _) = g.numbers(&of["WEIGHTS_0"])?;
        let uv = g
            .numbers(&of["TEXCOORD_0"])
            .map(|v| v.0)
            .unwrap_or_default();
        let mut part = Part {
            material: index(&p["material"]).unwrap_or(0),
            ..Part::default()
        };
        for i in 0..at.len() / 3 {
            let mut v = Vertex {
                uv: [
                    uv.get(i * 2).copied().unwrap_or(0.0),
                    uv.get(i * 2 + 1).copied().unwrap_or(0.0),
                ],
                ..Vertex::default()
            };
            v.at.copy_from_slice(&at[i * 3..][..3]);
            v.normal
                .copy_from_slice(normal.get(i * 3..i * 3 + 3).context("faltam normais")?);
            v.weights
                .copy_from_slice(weights.get(i * 4..i * 4 + 4).context("faltam pesos")?);
            v.bones = std::array::from_fn(|k| bones.get(i * 4 + k).map_or(0, |b| *b as u16));
            part.vertices.push(v);
        }
        part.indices = g
            .numbers(&p["indices"])?
            .0
            .into_iter()
            .map(|i| i as u32)
            .collect();
        ensure!(
            part.indices
                .iter()
                .all(|i| (*i as usize) < part.vertices.len()),
            "índice fora da malha"
        );
        m.parts.push(part);
    }
    ensure!(
        !m.parts.is_empty() && !m.bones.is_empty(),
        "modelo sem malha ou sem ossos"
    );
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parte_dobrada_tem_as_costas() {
        let v = Vertex {
            normal: [0.0, 1.0, 0.0],
            ..Vertex::default()
        };
        let mut p = Part {
            vertices: vec![v; 3],
            indices: vec![0, 1, 2],
            material: 0,
        };
        p.double();
        assert_eq!(p.indices, [0, 1, 2, 3, 5, 4]);
        assert_eq!(p.vertices[3].normal, [0.0, -1.0, 0.0]);
        assert!(read(b"glTF").is_err());
    }
}
