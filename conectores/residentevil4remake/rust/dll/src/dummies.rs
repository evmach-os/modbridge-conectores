//! Os cubos que o jogo prende ao corpo de Leon só para carregar texturas à frente dele. No monitor nunca entram na vista; em VR a cabeça
//! é livre, e aparecia uma caixinha lilás flutuando. Escondidos só em VR: continuam no lugar, e as texturas carregam como antes.

use std::time::{Duration, Instant};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};
use mb_re_types::words::Words;

/// Procurar na cena inteira custa: basta de vez em quando, porque os cubos nascem com cada área.
const EVERY: Duration = Duration::from_secs(2);

const KEEPER: &str = "chainsaw.StreamingDummyController";
const MESH: &str = "via.render.Mesh";

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Scene = extern "system-unwind" fn(Object) -> Object;
type With = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);

pub struct Dummies {
    scene: Scene,
    all: With,
    owner: Get,
    part: With,
    drawn: Is,
    draw: Set,
    words: Words,
}

/// Quais o mod escondeu, e quando olhou.
pub struct Hidden {
    meshes: Vec<usize>,
    looked: Option<Instant>,
}

impl Hidden {
    /// Só para os testes: as malhas escondidas.
    #[cfg(debug_assertions)]
    pub fn all(&self) -> &[usize] {
        &self.meshes
    }

    pub const fn new() -> Self {
        Self {
            meshes: Vec::new(),
            looked: None,
        }
    }
}

impl Dummies {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                scene: function(types, "via.SceneManager", "get_CurrentScene", &[])?,
                all: function(types, "via.Scene", "findComponents", &["System.Type"])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                part: function(types, OBJECT, "getComponent", &["System.Type"])?,
                drawn: function(types, MESH, "get_DrawDefault", &[])?,
                draw: function(types, MESH, "set_DrawDefault", &["System.Boolean"])?,
                words: Words::find(types)?,
            })
        }
    }

    /// Os cubos desta cena.
    fn meshes(&self, c: Object) -> Option<Vec<Object>> {
        let scene = some((self.scene)(c))?;
        let (keeper, mesh) = (self.words.class(c, KEEPER)?, self.words.class(c, MESH)?);
        let keepers = mb_re_types::list::array(some((self.all)(c, scene, keeper))?);
        let of = |k: Object| some((self.part)(c, some((self.owner)(c, k))?, mesh));
        Some(
            keepers
                .into_iter()
                .filter_map(some)
                .filter_map(of)
                .collect(),
        )
    }

    /// Só dentro de uma etapa do motor, com o ambiente da thread.
    pub fn step(&self, c: Object, vr: bool, hidden: &mut Hidden) {
        let recent = hidden.looked.is_some_and(|at| at.elapsed() < EVERY);
        if if vr { recent } else { hidden.meshes.is_empty() } {
            return;
        }
        hidden.looked = vr.then(Instant::now);
        let Some(meshes) = self.meshes(c) else {
            return;
        };
        if vr {
            // Os das áreas que saíram não existem mais: só ficam na lista os que ainda estão na cena.
            let here = |at: &usize| meshes.iter().any(|m| m.addr() == *at);
            hidden.meshes.retain(here);
            for mesh in meshes {
                if (self.drawn)(c, mesh) {
                    (self.draw)(c, mesh, false);
                    hidden.meshes.push(mesh.addr());
                }
            }
        } else {
            let ours = |m: &&Object| hidden.meshes.contains(&m.addr());
            for mesh in meshes.iter().filter(ours) {
                (self.draw)(c, *mesh, true);
            }
            hidden.meshes.clear();
        }
    }
}
