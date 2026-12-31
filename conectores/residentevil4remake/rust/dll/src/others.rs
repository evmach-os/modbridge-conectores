//! O corpo de um amigo, ou de quem acompanha, some enquanto a cabeça de quem joga em VR está dentro dele ([`mb_vr_hands::inside`]).
//! Somem as malhas presas a ele, com a arma e a sombra. A colisão e o que o co-op liga e desliga no objeto (`DrawSelf`) ficam como estão.
//! Só quem está do lado de quem joga: um inimigo que agarra continua à vista.

use std::collections::HashMap;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::{Joints, numbers};
use mb_re_types::list::objects;
use mb_re_types::object::{Four, function, some};
use mb_vr::math::Vec3;
use mb_vr_hands::inside::Inside;

use crate::player::part;

const MANAGER: &str = "chainsaw.CharacterManager";
const WHO: &str = "chainsaw.CharacterContext";
const MESH: &str = "via.render.Mesh";
const SPOT: &str = "via.Transform";
/// Um corpo tem umas 25 partes.
const PARTS: usize = 256;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);

pub struct Others {
    manager: GetStatic,
    people: Get,
    partner: Get,
    position: GetFour,
    body: Get,
    transform: Get,
    child: Get,
    next: Get,
    mesh: u64,
    /// A imagem e a sombra.
    switches: [(Is, Set); 2],
    joints: Joints,
    head: Vec<u32>,
}

/// Quem está escondido, pelo endereço da ficha dele, e as malhas que nós escondemos.
#[derive(Default)]
pub struct Near(HashMap<usize, (Inside, Vec<(usize, usize)>)>);

impl Others {
    pub fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            let switch = |name: &str| -> Result<(Is, Set), String> {
                Ok((
                    function(types, MESH, &format!("get_{name}"), &[])?,
                    function(types, MESH, &format!("set_{name}"), &["System.Boolean"])?,
                ))
            };
            Ok(Self {
                manager: function(types, MANAGER, "get_Instance", &[])?,
                people: function(types, MANAGER, "get_DollNpcContextList", &[])?,
                partner: function(types, MANAGER, "getPartnerContextRef", &[])?,
                position: function(types, WHO, "get_Position", &[])?,
                body: function(types, WHO, "get_BodyGameObject", &[])?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                child: function(types, SPOT, "get_Child", &[])?,
                next: function(types, SPOT, "get_Next", &[])?,
                mesh: types.record(types.find(MESH).ok_or("sem o tipo das malhas")?),
                switches: [switch("DrawDefault")?, switch("DrawShadowCast")?],
                joints: Joints::find(types)?,
                head: numbers(&["Head"]),
            })
        }
    }

    /// Uma vez por imagem, antes do primeiro olho. `eyes`: o meio dos olhos; `None` = a vista não é a de quem joga, e todos aparecem.
    pub fn step(&self, c: Object, eyes: Option<Vec3>, near: &mut Near) {
        if eyes.is_none() && near.0.is_empty() {
            return;
        }
        let Some(manager) = some((self.manager)(c)) else {
            near.0.clear();
            return;
        };
        let mut all = some((self.people)(c, manager))
            .map(objects)
            .unwrap_or_default();
        all.extend(some((self.partner)(c, manager)));
        // Quem foi embora levou as malhas com ele.
        near.0.retain(|who, _| all.iter().any(|a| a.addr() == *who));
        for who in all {
            self.one(c, who, eyes, near);
        }
    }

    fn one(&self, c: Object, who: Object, eyes: Option<Vec3>, near: &mut Near) -> Option<()> {
        let body = some((self.body)(c, who))?;
        let root = some((self.transform)(c, body))?;
        let (inside, hid) = near.0.entry(who.addr()).or_default();
        let gone = match eyes {
            Some(eyes) => {
                let mut feet = Four([0.0; 4]);
                (self.position)(&mut feet, c, who);
                let feet = Vec3::new(feet.0[0], feet.0[1], feet.0[2]);
                let head = self.joints.of(c, root, &self.head);
                let head = head.map_or(feet + Vec3::new(0.0, 1.6, 0.0), |j| {
                    let [x, y, z] = self.joints.world(c, j[0]).position;
                    Vec3::new(x, y, z)
                });
                inside.step(eyes, feet, head)
            }
            None => {
                *inside = Inside::default();
                false
            }
        };
        #[cfg(debug_assertions)]
        if gone == hid.is_empty() {
            let does = if gone { "some" } else { "volta" };
            crate::arms::tell(&format!(
                "corpo colado: {does} a {:.3} m dos olhos",
                inside.away
            ));
        }
        if gone {
            // A cada imagem: ele pode ter trocado de roupa.
            for mesh in self.meshes(c, root) {
                for (n, (get, set)) in self.switches.iter().enumerate() {
                    if get(c, mesh) {
                        set(c, mesh, false);
                        if !hid.contains(&(mesh.addr(), n)) {
                            hid.push((mesh.addr(), n));
                        }
                    }
                }
            }
        } else if !hid.is_empty() {
            for mesh in self.meshes(c, root) {
                for (n, (_, set)) in self.switches.iter().enumerate() {
                    if hid.contains(&(mesh.addr(), n)) {
                        set(c, mesh, true);
                    }
                }
            }
            hid.clear();
        }
        Some(())
    }

    /// Tudo o que se desenha preso a este corpo.
    fn meshes(&self, c: Object, root: Object) -> Vec<Object> {
        let mut found: Vec<_> = part(root, self.mesh).into_iter().collect();
        let mut left = vec![(self.child)(c, root)];
        for _ in 0..PARTS {
            let Some(at) = left.pop() else { break };
            let Some(at) = some(at) else { continue };
            found.extend(part(at, self.mesh));
            left.push((self.next)(c, at));
            left.push((self.child)(c, at));
        }
        found
    }
}
