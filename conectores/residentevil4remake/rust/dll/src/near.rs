//! Só para os testes: o que está desenhado perto da câmera, e de quem é. Serve para dar nome a uma coisa que não devia aparecer, como o
//! cubo lilás. Escreva o raio em metros em `perto.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`; a lista sai em `perto-resposta.txt`,
//! da mais perto para a mais longe. O outro olho da mesma imagem sai em `perto-resposta-2.txt`: os dois têm de dizer o mesmo.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use std::sync::Mutex;

use mb_re_types::joints::{Joints, numbers};
use mb_re_types::list::array;
use mb_re_types::object::{function, record_of, some, text};
use mb_re_types::words::Words;

const MESH: &str = "via.render.Mesh";
/// Mais do que isto ninguém lê.
const SHOWN: usize = 200;
const PARENTS: usize = 8;

#[repr(C, align(16))]
struct Four([f32; 4]);

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Scene = extern "system-unwind" fn(Object) -> Object;
type With = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Nth = extern "system-unwind" fn(Object, Object, u32) -> Object;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;

pub struct Near {
    scene: Scene,
    all: With,
    owner: Get,
    name: Get,
    drawn: Is,
    transform: Get,
    folder: Get,
    path: Get,
    parts: Get,
    parent: Get,
    place: GetFour,
    scale: GetFour,
    shown: Is,
    ready: Is,
    /// Tem expressões de rosto (ou outra deformação misturada), e tem ossos.
    morphs: Is,
    bones: Is,
    model: Get,
    file: Get,
    materials: Count,
    material: Nth,
    look: Get,
    words: Words,
    joints: Joints,
    head: Vec<u32>,
    /// O primeiro olho respondeu com este raio: falta o segundo.
    again: Mutex<Option<f32>>,
}

impl Near {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        const SPOT: &str = "via.Transform";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                scene: function(types, "via.SceneManager", "get_CurrentScene", &[])?,
                all: function(types, "via.Scene", "findComponents", &["System.Type"])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                name: function(types, OBJECT, "get_Name", &[])?,
                drawn: function(types, OBJECT, "get_Draw", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                folder: function(types, OBJECT, "get_Folder", &[])?,
                path: function(types, "via.Folder", "get_Path", &[])?,
                parts: function(types, OBJECT, "get_Components", &[])?,
                parent: function(types, SPOT, "get_Parent", &[])?,
                place: function(types, SPOT, "get_Position", &[])?,
                scale: function(types, SPOT, "get_Scale", &[])?,
                shown: function(types, MESH, "get_DrawDefault", &[])?,
                ready: function(types, MESH, "get_ReadyToDraw", &[])?,
                morphs: function(types, MESH, "get_BlendShapeMesh", &[])?,
                bones: function(types, MESH, "get_SkinningMesh", &[])?,
                model: function(types, MESH, "getMesh", &[])?,
                file: function(types, "via.ResourceHolder", "get_ResourcePath", &[])?,
                materials: function(types, MESH, "get_MaterialNum", &[])?,
                material: function(types, MESH, "getMaterialName", &["System.UInt32"])?,
                look: function(types, MESH, "get_Material", &[])?,
                words: Words::find(types)?,
                joints: Joints::find(types)?,
                head: numbers(&["Head"]),
                again: Mutex::new(None),
            })
        }
    }

    /// Só dentro de uma etapa do motor. `at`: a câmera; `hid`: as malhas que o mod escondeu.
    pub fn step(&self, types: &Db, c: Object, at: [f32; 3], hid: &[usize], second: bool) {
        let Some(file) = std::env::var_os("MODBRIDGE_PERGUNTA") else {
            return;
        };
        let asked = std::path::Path::new(&file).with_file_name("perto.txt");
        if second {
            let asked_for = self.again.lock().ok().and_then(|mut a| a.take());
            if let Some(radius) = asked_for {
                let said = self.list(types, c, at, radius, hid);
                crate::carry::answer(asked.with_file_name("perto-resposta-2.txt"), said);
            }
            return;
        }
        let Ok(radius) = std::fs::read_to_string(&asked) else {
            return;
        };
        _ = std::fs::remove_file(&asked);
        let said = match radius.trim().replace(',', ".").parse() {
            Ok(radius) => {
                if let Ok(mut again) = self.again.lock() {
                    *again = Some(radius);
                }
                self.list(types, c, at, radius, hid)
            }
            Err(e) => format!("raio: {e}\n"),
        };
        crate::carry::answer(asked.with_file_name("perto-resposta.txt"), said);
    }

    fn list(&self, types: &Db, c: Object, at: [f32; 3], radius: f32, hid: &[usize]) -> String {
        let found = some((self.scene)(c))
            .zip(self.words.class(c, MESH))
            .and_then(|(scene, mesh)| some((self.all)(c, scene, mesh)));
        let all: Vec<_> = found.map(array).unwrap_or_default();
        // Um raio negativo pede outra lista: tudo o que se deforma na cena inteira.
        if radius < 0.0 {
            let all: Vec<_> = all.iter().copied().filter_map(some).collect();
            let bones = all.iter().filter(|m| (self.bones)(c, **m)).count();
            let mut said = format!("{} malhas na cena, {bones} com ossos\n", all.len());
            for mesh in all.into_iter().filter(|m| (self.morphs)(c, *m)) {
                let spot = some((self.owner)(c, mesh)).and_then(|o| some((self.transform)(c, o)));
                let up = spot.map(|s| self.parents(c, s)).unwrap_or_default();
                let far = spot.map(|s| far(at, self.four(self.place, c, s)));
                said += &format!(
                    "{far:.1?} m; à vista {}; {}; dentro de {up}\n",
                    (self.shown)(c, mesh),
                    self.path_of(c, (self.model)(c, mesh)),
                );
            }
            return said;
        }
        let mut near: Vec<_> = (all.iter().copied().filter_map(some))
            .filter_map(|mesh| {
                let owner = some((self.owner)(c, mesh))?;
                let spot = some((self.transform)(c, owner))?;
                let far = far(at, self.four(self.place, c, spot));
                (far <= radius).then_some((far, mesh, owner, spot))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut said = format!(
            "câmera em {at:.2?}; {} malhas na cena, {} a até {radius} m\n",
            all.len(),
            near.len()
        );
        for (far, mesh, owner, spot) in near.into_iter().take(SHOWN) {
            let ours = if hid.contains(&mesh.addr()) {
                ", escondida pelo ModBridge"
            } else {
                ""
            };
            said += &format!(
                "\n{far:.2} m: {} em {:.2?}, escala {:.2?}, junta da cabeça {:.2?}\n  desenhada: objeto {}, malha {}, pronta {}{ours}\n  malha: {}\n  materiais: {} ({})\n  dentro de: {}\n  pasta: {}\n  partes: {}\n",
                self.named(c, owner),
                self.four(self.place, c, spot),
                self.four(self.scale, c, spot),
                (self.joints.of(c, spot, &self.head)).map(|j| self.joints.world(c, j[0]).position),
                (self.drawn)(c, owner),
                (self.shown)(c, mesh),
                (self.ready)(c, mesh),
                self.path_of(c, (self.model)(c, mesh)),
                self.path_of(c, (self.look)(c, mesh)),
                self.looks(c, mesh),
                self.parents(c, spot),
                some((self.folder)(c, owner))
                    .and_then(|f| text((self.path)(c, f)))
                    .unwrap_or_default(),
                self.parts_of(types, c, owner),
            );
        }
        said
    }

    fn four(&self, get: GetFour, c: Object, spot: Object) -> [f32; 3] {
        let mut four = Four([0.0; 4]);
        get(&mut four, c, spot);
        let [x, y, z, _] = four.0;
        [x, y, z]
    }

    fn named(&self, c: Object, owner: Object) -> String {
        text((self.name)(c, owner)).unwrap_or_else(|| "sem nome".into())
    }

    fn path_of(&self, c: Object, holder: Object) -> String {
        let path = some(holder).and_then(|h| text((self.file)(c, h)));
        path.unwrap_or_else(|| "NENHUM".into())
    }

    fn looks(&self, c: Object, mesh: Object) -> String {
        let all = (0..(self.materials)(c, mesh).min(16))
            .map(|n| text((self.material)(c, mesh, n)).unwrap_or_else(|| "?".into()));
        all.collect::<Vec<_>>().join(", ")
    }

    /// Em que ele está preso, do mais perto ao mais de fora: diz se é do corpo, de uma arma ou do cenário.
    fn parents(&self, c: Object, spot: Object) -> String {
        let up = |spot: &Object| some((self.parent)(c, *spot));
        let all = std::iter::successors(up(&spot), up).take(PARENTS);
        let all = all.filter_map(|s| some((self.owner)(c, s)));
        let all: Vec<_> = all.map(|o| self.named(c, o)).collect();
        if all.is_empty() {
            "nada".into()
        } else {
            all.join(" < ")
        }
    }

    /// As classes ligadas a ele: é por elas que se sabe quem o criou.
    fn parts_of(&self, types: &Db, c: Object, owner: Object) -> String {
        let all = some((self.parts)(c, owner)).map(array).unwrap_or_default();
        let class = |o: Object| types.name(types.at_record(record_of(o)?)?);
        all.into_iter()
            .filter_map(class)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    let sum: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    sum.sqrt()
}
